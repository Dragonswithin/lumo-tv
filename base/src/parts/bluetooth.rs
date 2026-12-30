// SPDX-License-Identifier: GPL-2.0-or-later
//! Start the optional Bluetooth worker from its supervising thread. The
//! parent never reads radio packets. Closing the child's last handle also
//! releases the USB claim, including after a failed exec or a crash.
use std::ffi::CStr;
use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, chown};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::time::{Duration, Instant};

pub(super) const FOLDER: &str = "/data/lumo-bluetooth";
const BONDS: &str = "/data/lumo-bluetooth/bonds";
// Parent owns both mount points. Only the worker can see live handles,
// never retained on the data partition or treated as active after a crash.
const TEMP: &str = "/tmp/lumo-bluetooth";
const ROOT: &str = "/tmp/lumo-bluetooth/root";
const RUN: &str = "/tmp/lumo-bluetooth/run";
const PROGRAM: &str = "/system/bin/lumo-bluetooth";
// Dedicated to this worker. No TV input, media or network group.
const USER: u32 = 7350;

pub fn present() -> bool {
    fs::metadata(PROGRAM).is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o023 == 1)
}

fn private_directory(path: &str, user: u32) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let info = fs::symlink_metadata(path)?;
    if !info.is_dir() || info.mode() & 0o7777 != 0o700 || (info.uid() != 0 && info.uid() != user) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    if info.uid() != user || info.gid() != user {
        // Only the child directories of FOLDER and TEMP change ownership.
        chown(path, Some(user), Some(user))?;
    }
    Ok(())
}

fn check(value: i32) -> Result<()> {
    if value < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Recheck the device descriptor on the open handle. Only the running
/// radio's interface zero with its exact three HCI endpoints qualifies.
fn matches_radio(all: &[u8]) -> bool {
    let Some((device, config)) = all.split_first_chunk::<18>() else {
        return false;
    };
    if device[..2] != [18, 1]
        || device[8..12] != [0x5c, 0x0a, 0xdc, 0x0b]
        || device[17] != 1
        || config.len() < 9
        || config[..2] != [9, 2]
        || config[4..6] != [3, 1]
    {
        return false;
    }
    let n = usize::from(u16::from_le_bytes([config[2], config[3]]));
    if n != config.len() {
        return false;
    }
    let mut data = config;
    let mut hci = false;
    let mut seen = false;
    let mut endpoints = 0;
    while !data.is_empty() {
        let n = usize::from(data[0]);
        let Some((item, rest)) = data.split_at_checked(n) else {
            return false;
        };
        match item {
            [_, 4, 0, 0, 3, 0xe0, 1, 1, _] if !seen => {
                seen = true;
                hci = true;
            }
            [_, 4, 0, ..] => return false,
            [_, 4, _, ..] => hci = false,
            [_, 5, id, kind, lo, hi, _, ..] if hci => {
                let mark = match (*id, *kind, u16::from_le_bytes([*lo, *hi])) {
                    (0x81, 3, 16) => 1,
                    (0x82, 2, 512) => 2,
                    (0x02, 2, 512) => 4,
                    _ => return false,
                };
                if mark & endpoints != 0 {
                    return false;
                }
                endpoints |= mark;
            }
            [_, 5, ..] if hci => return false,
            [_, _, ..] => {}
            _ => return false,
        }
        data = rest;
    }
    seen && endpoints == 7
}

fn claim() -> Result<File> {
    // The M60-D1 has one built-in radio on the second USB host, port 1.
    // Its device number changes when the Wi-Fi driver starts the firmware.
    let root = std::path::Path::new("/sys/bus/usb/devices/2-1");
    for (file, expected) in [
        ("idVendor", "0a5c"),
        ("idProduct", "0bdc"),
        ("busnum", "2"),
        ("bConfigurationValue", "1"),
    ] {
        if fs::read_to_string(root.join(file))?.trim() != expected {
            return Err(ErrorKind::NotFound.into());
        }
    }
    for interface in ["2-1:1.0", "2-1:1.1"] {
        let path = root.join(interface);
        if !path.is_dir()
            || !matches!(fs::symlink_metadata(path.join("driver")), Err(e) if e.kind()==ErrorKind::NotFound)
        {
            return Err(ErrorKind::ResourceBusy.into());
        }
    }
    let number = fs::read_to_string(root.join("devnum"))?
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|n| (1..=127).contains(n))
        .ok_or(ErrorKind::InvalidData)?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(format!("/dev/bus/usb/002/{number:03}"))?;
    let info = file.metadata()?;
    if !info.file_type().is_char_device()
        || libc::major(info.rdev()) != 189
        || libc::minor(info.rdev()) != 127 + u32::from(number)
    {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut buffer = [0; 4096];
    let n = file.read(&mut buffer)?;
    if !matches_radio(&buffer[..n]) {
        return Err(ErrorKind::InvalidData.into());
    }
    let interface = 0u32;
    // SAFETY: USBDEVFS_CLAIMINTERFACE takes a pointer to one u32. Never
    // detach another driver, change configuration or touch interfaces 1 or 2.
    check(unsafe {
        libc::ioctl(
            file.as_raw_fd(),
            libc::_IOR::<u32>(b'U' as u32, 15),
            &raw const interface,
        )
    })?;
    Ok(file)
}

fn bind(source: &CStr, target: &CStr, flags: libc::c_ulong) -> Result<()> {
    // SAFETY: the two paths are NUL-terminated. Bind mounts use no data.
    unsafe {
        check(libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            libc::MS_BIND,
            ptr::null(),
        ))?;
        check(libc::mount(
            ptr::null(),
            target.as_ptr(),
            ptr::null(),
            libc::MS_BIND | libc::MS_REMOUNT | libc::MS_NOSUID | flags,
            ptr::null(),
        ))
    }
}

/// Called in the child after fork. Only system calls, no allocation or
/// inherited library locks. The new root and its mounts die with the child.
fn isolate(usb: i32, channel: Option<i32>, parent: libc::pid_t, files: &[i32]) -> Result<()> {
    let memory = libc::rlimit {
        rlim_cur: super::MEMORY,
        rlim_max: super::MEMORY,
    };
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: all paths live through the calls. The only descriptors
    // that survive exec are the private channels, the exit record pipe,
    // null output and USB.
    unsafe {
        check(libc::dup2(usb, 3))?;
        for &fd in files {
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0
                && Error::last_os_error().raw_os_error() != Some(libc::EBADF)
            {
                return Err(Error::last_os_error());
            }
        }
        if let Some(stream) = channel {
            // The child end is at least 4, and the USB handle has
            // already moved to 3. dup2(fd, fd) preserves CLOEXEC.
            check(libc::dup2(stream, 4))?;
            check(libc::fcntl(4, libc::F_SETFD, 0))?;
        }
        check(libc::setrlimit(libc::RLIMIT_AS, &raw const memory))?;
        check(libc::setrlimit(libc::RLIMIT_CORE, &raw const none))?;
        check(libc::unshare(
            libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWIPC,
        ))?;
        check(libc::mount(
            ptr::null(),
            c"/".as_ptr(),
            ptr::null(),
            libc::MS_PRIVATE | libc::MS_REC,
            ptr::null(),
        ))?;
        check(libc::mount(
            c"none".as_ptr(),
            c"/tmp/lumo-bluetooth/root".as_ptr(),
            c"tmpfs".as_ptr(),
            libc::MS_NODEV | libc::MS_NOSUID,
            c"mode=0755,size=64k".as_ptr().cast(),
        ))?;
        check(libc::chdir(c"/tmp/lumo-bluetooth/root".as_ptr()))?;
        libc::umask(0o022);
        check(libc::mkdir(c"dev".as_ptr(), 0o755))?;
        check(libc::mkdir(c"bonds".as_ptr(), 0o700))?;
        check(libc::mkdir(c"run".as_ptr(), 0o700))?;
        for path in [c"dev/urandom", c"service"] {
            let fd = libc::open(
                path.as_ptr(),
                libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC,
                0o600u32,
            );
            check(fd)?;
            check(libc::close(fd))?;
        }
        bind(
            c"/dev/urandom",
            c"dev/urandom",
            libc::MS_RDONLY | libc::MS_NOEXEC,
        )?;
        bind(
            c"/system/bin/lumo-bluetooth",
            c"service",
            libc::MS_RDONLY | libc::MS_NODEV,
        )?;
        bind(
            c"/data/lumo-bluetooth/bonds",
            c"bonds",
            libc::MS_NOEXEC | libc::MS_NODEV,
        )?;
        bind(
            c"/tmp/lumo-bluetooth/run",
            c"run",
            libc::MS_NOEXEC | libc::MS_NODEV,
        )?;
        check(libc::chroot(c".".as_ptr()))?;
        check(libc::chdir(c"/bonds".as_ptr()))?;
        libc::umask(0o077);
        check(libc::setgroups(0, ptr::null()))?;
        check(libc::setgid(USER))?;
        check(libc::setuid(USER))?;
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0))?;
        if libc::getppid() != parent {
            return Err(ErrorKind::BrokenPipe.into());
        }
    }
    Ok(())
}

pub struct Session {
    pub socket: UnixStream,
    child: Option<Child>,
}

/// Start only on the explicit settings or passive-check path. Keep this
/// calling thread alive until the child has stopped.
pub fn launch(listen: bool) -> Result<Session> {
    let (socket, child) = spawn(listen.then_some("listen"), None)?;
    Ok(Session {
        socket,
        child: Some(child),
    })
}

/// One control channel and a separate bounded stream for the phone.
/// The worker receives no listener and cannot open a network socket.
pub fn with_remote() -> Result<(Session, UnixStream)> {
    let (parent, worker) = UnixStream::pair()?;
    if worker.as_raw_fd() < 4 {
        return Err(ErrorKind::InvalidData.into());
    }
    let (socket, child) = spawn(Some("remote"), Some(&worker))?;
    Ok((
        Session {
            socket,
            child: Some(child),
        },
        parent,
    ))
}

fn spawn(mode: Option<&str>, channel: Option<&UnixStream>) -> Result<(UnixStream, Child)> {
    if !present() {
        return Err(ErrorKind::NotFound.into());
    }
    private_directory(FOLDER, 0)?;
    private_directory(BONDS, USER)?;
    private_directory(TEMP, 0)?;
    private_directory(ROOT, 0)?;
    private_directory(RUN, USER)?;
    let (socket, control) = UnixStream::pair()?;
    let usb = claim()?;
    let fd = usb.as_raw_fd();
    if fd <= 3 {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir("/proc/self/fd")? {
        if let Ok(n) = entry?.file_name().to_string_lossy().parse::<i32>()
            && n > 3
        {
            files.push(n);
        }
    }
    let mut program = Command::new("/service");
    program
        .env_clear()
        .stdin(Stdio::from(OwnedFd::from(control)))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(value) = mode {
        program.arg(value);
    }
    let channel = channel.map(AsRawFd::as_raw_fd);
    let parent = std::process::id() as libc::pid_t;
    // SAFETY: the file remains open through spawn. The child performs
    // only the system calls in isolate before running its private binary.
    unsafe {
        program.pre_exec(move || isolate(fd, channel, parent, &files));
    }
    let child = program.spawn()?;
    crate::note!("Bluetooth worker started ({})", mode.unwrap_or("devices"));
    Ok((socket, child))
}

/// Run once at Base startup, even if the settings now say Off. A normal
/// exit, or a boot where Bluetooth has never run, needs no worker at all.
pub fn recover() -> Result<()> {
    for (path, owner, directory) in [
        (TEMP, 0, true),
        (RUN, USER, true),
        ("/tmp/lumo-bluetooth/run/active", USER, false),
    ] {
        let info = match fs::symlink_metadata(path) {
            Ok(info) => info,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if info.uid() != owner
            || (if directory {
                !info.is_dir() || info.mode() & 0o7777 != 0o700
            } else {
                !info.is_file() || info.mode() & 0o7777 != 0o600 || info.len() != 0
            })
        {
            return Err(ErrorKind::PermissionDenied.into());
        }
    }
    clean()
}

fn clean() -> Result<()> {
    // A worker killed by parent-death signal can still have a bounded
    // USB transfer in flight. Allow for its final read before claiming.
    let deadline = Instant::now() + Duration::from_millis(900);
    loop {
        match spawn(Some("clean"), None) {
            Ok((_channel, child)) => return reap(child),
            Err(e) if e.kind() == ErrorKind::ResourceBusy && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(40))
            }
            Err(e) => return Err(e),
        }
    }
}

fn read_report(mut pipe: impl Read) -> Result<lumo_line::radio::end::Report> {
    use lumo_line::radio::end::{CONNECTIONS, PREFIX, Report, SIZE, STRAYS};
    let mut raw = [0; SIZE];
    pipe.read_exact(&mut raw[..PREFIX])?;
    // Each older worker may stop after any complete extension.
    for (start, end) in [(PREFIX, CONNECTIONS), (CONNECTIONS, STRAYS), (STRAYS, SIZE)] {
        if pipe.read_exact(&mut raw[start..end]).is_err() {
            raw[start..].fill(0);
            break;
        }
    }
    Ok(Report(raw))
}

fn report(child: &mut Child, status: std::process::ExitStatus) {
    // After wait the only writer has exited. Never log worker text.
    if let Some(report) = child.stderr.take().and_then(|p| read_report(p).ok()) {
        crate::note!("Bluetooth worker {report}");
        if let Some(counts) = report.mismatches() {
            crate::note!("Bluetooth mismatches {counts}");
        }
        if let Some([full, other]) = report.strays() {
            crate::note!("Bluetooth stray bytes after full {full} elsewhere {other}");
        }
        if let Some(counts) = report.connections() {
            crate::note!("Bluetooth connections {counts}");
        }
    } else if !status.success() {
        crate::note!("Bluetooth worker ended without a report ({status})");
    }
}

fn reap(mut child: Child) -> Result<()> {
    // Cover both two-second waits for a lost scan-stop response and
    // the worker's five-second shutdown limit.
    let deadline = Instant::now() + Duration::from_millis(5800);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                report(&mut child, status);
                return if status.success() {
                    Ok(())
                } else {
                    Err(ErrorKind::ConnectionAborted.into())
                };
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            outcome => {
                let _ = child.kill();
                child.wait()?;
                crate::note!("Bluetooth worker exceeded shutdown limit");
                return Err(outcome.err().unwrap_or_else(|| ErrorKind::TimedOut.into()));
            }
        }
    }
}

impl Session {
    pub fn finished(&mut self) -> Result<bool> {
        match &mut self.child {
            Some(child) => Ok(child.try_wait()?.is_some()),
            None => Ok(true),
        }
    }
    pub fn stop(&mut self) -> Result<()> {
        // EOF takes the same path as Stop, including on a full socket.
        // Take the child before any fallible work. Drop cannot run another
        // cleanup. A cleanup process has no Session and cannot recurse.
        let Some(child) = self.child.take() else {
            return Ok(());
        };
        let _ = self.socket.shutdown(Shutdown::Write);
        if let Err(reason) = reap(child) {
            clean().inspect_err(|e| crate::note!("Bluetooth cleanup failed: {:?}", e.kind()))?;
            return Err(reason);
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_accepts_old_workers_and_only_complete_mismatch_tables() {
        use lumo_line::radio::end::{
            BUCKETS, CONNECTIONS, Connections, PREFIX, SIZE, STRAYS, write_mismatches, write_strays,
        };
        let mut raw = [0; SIZE];
        raw[11] = 16;
        let mut rows = [([0; 8], 0); BUCKETS];
        rows[0] = ([62, 2, 1, 1, 45, 0, 29, 0], 7);
        write_mismatches(&mut raw, &rows);
        let counts = Connections {
            attempts: 3,
            cancels: 2,
            complete: Some((62, 553)),
            credits: Some(1),
            zero_credits: 0,
        };
        counts.write(&mut raw);
        write_strays(&mut raw, 358, 1);
        assert!(read_report(&raw[..PREFIX - 1]).is_err());
        for n in PREFIX..SIZE {
            let report = read_report(&raw[..n]).unwrap();
            assert!(report.to_string().contains(" read 16"));
            assert_eq!(report.mismatches().is_some(), n >= CONNECTIONS);
            assert_eq!(report.connections(), (n >= STRAYS).then_some(counts));
            assert!(report.strays().is_none());
        }
        let report = read_report(&raw[..]).unwrap();
        assert_eq!(report.connections(), Some(counts));
        assert_eq!(report.strays(), Some([358, 1]));
        assert!(
            report
                .mismatches()
                .unwrap()
                .to_string()
                .ends_with(" 62/2/1/45/29/1/7")
        );
        raw[PREFIX..].fill(b'x');
        assert!(read_report(&raw[..]).unwrap().mismatches().is_none());
        assert!(read_report(&raw[..]).unwrap().connections().is_none());
        assert!(read_report(&raw[..]).unwrap().strays().is_none());
    }

    fn descriptor() -> Vec<u8> {
        let mut device = vec![0; 18];
        device[..2].copy_from_slice(&[18, 1]);
        device[8..12].copy_from_slice(&[0x5c, 0x0a, 0xdc, 0x0b]);
        device[17] = 1;
        let mut config = vec![9, 2, 0, 0, 3, 1, 0, 0, 0];
        config.extend([9, 4, 0, 0, 3, 0xe0, 1, 1, 0]);
        for (id, kind, size) in [(0x81, 3, 16u16), (2, 2, 512), (0x82, 2, 512)] {
            let [lo, hi] = size.to_le_bytes();
            config.extend([7, 5, id, kind, lo, hi, 0]);
        }
        config[2] = config.len() as u8;
        device.extend(config);
        device
    }

    #[test]
    fn require_the_running_radio_and_all_three_endpoints_on_interface_zero() {
        let input = descriptor();
        assert!(matches_radio(&input));
        for n in 0..input.len() {
            assert!(!matches_radio(&input[..n]));
        }
        for (i, value) in [
            (8, 0xff),
            (10, 0x27),
            (27, 0),
            (29, 2),
            (30, 1),
            (32, 0xff),
            (38, 0x83),
            (39, 2),
            (40, 8),
            (45, 0x04),
            (52, 0x02),
        ] {
            let mut other = input.clone();
            other[i] = value;
            assert!(!matches_radio(&other));
        }
    }
}
