// SPDX-License-Identifier: GPL-2.0-or-later
//! The process of one relay. `keeper` starts it from `lumo-desktop` itself with `MODE` as its
//! first argument, and it never runs as root: its user changes before the program begins, so
//! every socket that it opens belongs to 26200 or 26201 and the rules of `lumo-net` hold.
//!
//! | Descriptor | What |
//! | --- | --- |
//! | 0 | The grant. Its end means that the relay has to stop, see `Grant` |
//! | 1 | Says `READY` once. Its end tells the keeper that the relay is gone |
//! | the four in the arguments | The tab's listener, two channels for names, the network as `Around::text` |
//!
//! No address or name is ever in the arguments, the environment or a message. The process
//! ends with the thread that started it. Outgoing connections close hard then, see `connect`.
use super::{Client, Grant, HOME_UID, INTERNET_UID, Relay, around::Around, dns::Endpoint};
use std::fs;
use std::io::{self, Error, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{self, Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

/// First argument of a relay, see `super::supervise`.
pub(super) const MODE: &str = "--desktop-relay";
pub(super) const READY: u8 = b'R';
/// 32 connections with 4 descriptors each, 48 that wait, and the relay's own.
const FILES: libc::rlim_t = 256;
/// How long to wait if the TV has no memory or descriptor for another connection.
const PAUSE: Duration = Duration::from_millis(50);

fn require(ok: bool) -> io::Result<()> {
    ok.then_some(())
        .ok_or_else(|| ErrorKind::PermissionDenied.into())
}

/// The process, and a stream that has `READY` and later its end.
pub(super) fn spawn(
    user: u32,
    control: UnixStream,
    listener: &TcpListener,
    names: [OwnedFd; 2],
    around: &Around,
) -> io::Result<(Child, UnixStream)> {
    require(matches!(user, INTERNET_UID | HOME_UID))?;
    let (ready, signal) = UnixStream::pair()?;
    // All of it fits into the kernel's buffer. If not, this fails and nobody waits.
    let (mut writer, reader) = UnixStream::pair()?;
    writer.set_nonblocking(true)?;
    writer.write_all(around.text().as_bytes())?;
    drop(writer);

    let [first, second] = &names;
    let handed = [
        listener.as_raw_fd(),
        first.as_raw_fd(),
        second.as_raw_fd(),
        reader.as_raw_fd(),
    ];
    let parent = process::id() as libc::pid_t;
    let mut command = Command::new("/proc/self/exe");
    command
        .arg(MODE)
        .args(handed.map(|fd| fd.to_string()))
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::from(OwnedFd::from(control)))
        .stdout(Stdio::from(OwnedFd::from(signal)))
        .stderr(Stdio::null())
        .gid(user)
        .uid(user); // This also clears the other groups. The relay checks all of it again.
    // SAFETY: only system calls after fork. A change of the user takes the death signal away,
    // so it is set here, after `Command` has changed it. The four descriptors live until the
    // child runs, and only its own copies lose the flag.
    unsafe {
        command.pre_exec(move || {
            let limit = |kind, most| {
                let limit = libc::rlimit {
                    rlim_cur: most,
                    rlim_max: most,
                };
                libc::setrlimit(kind, &raw const limit) == 0
            };
            let ok = libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
                && libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) == 0
                && limit(libc::RLIMIT_NOFILE, FILES)
                && limit(libc::RLIMIT_CORE, 0)
                && limit(libc::RLIMIT_FSIZE, 0)
                && handed
                    .iter()
                    .all(|fd| libc::fcntl(*fd, libc::F_SETFD, 0) == 0);
            if !ok {
                return Err(Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(Error::from_raw_os_error(libc::ECHILD));
            }
            Ok(())
        });
    }
    Ok((command.spawn()?, ready))
}

/// Take the descriptor with this number, which nobody else in this process has.
fn take(number: Option<String>) -> io::Result<OwnedFd> {
    let number: RawFd = number
        .and_then(|number| number.parse().ok())
        .filter(|number| *number > 2)
        .ok_or(ErrorKind::InvalidInput)?;
    // SAFETY: a call that fails if nothing is open there. Afterwards the number is ours.
    unsafe {
        if libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) != 0 {
            return Err(Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(number))
    }
}

/// Close everything that is neither standard nor in `keep`.
fn close_others(keep: &[RawFd]) -> io::Result<()> {
    let mut others = Vec::new();
    for entry in fs::read_dir("/proc/self/fd")? {
        let name = entry?.file_name();
        let number: Option<RawFd> = name.to_str().and_then(|name| name.parse().ok());
        let number = number.ok_or(ErrorKind::InvalidData)?;
        if number > 2 && !keep.contains(&number) {
            others.push(number);
        }
    }
    for number in others {
        // SAFETY: nothing in this process uses these. One was the folder, closed by now.
        unsafe { libc::close(number) };
    }
    Ok(())
}

/// The relay itself. `super::supervise` calls it before anything else runs in the process.
/// It ends without an error when its grant does.
pub(super) fn run(mut args: impl Iterator<Item = String>) -> io::Result<()> {
    let mut signal = 0;
    // SAFETY: reads and sets only properties of this process. `Relay::start` checks the
    // user, the groups and the lost privileges.
    require(unsafe {
        libc::prctl(libc::PR_GET_PDEATHSIG, &raw mut signal, 0, 0, 0) == 0
            && signal == libc::SIGKILL
            && libc::getppid() > 1
    })?;
    let handed = [
        take(args.next())?,
        take(args.next())?,
        take(args.next())?,
        take(args.next())?,
    ];
    require(args.next().is_none())?;
    close_others(&handed.each_ref().map(AsRawFd::as_raw_fd))?;
    // If memory gets short, the kernel ends the desktop's programs before those of the TV.
    crate::policy::oom()?;
    // SAFETY: as above. From here on nobody else with this user can look into the process.
    require(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } == 0)?;

    let [listener, first, second, around] = handed;
    let listener = TcpListener::from(listener);
    require(listener.local_addr()?.ip().is_loopback())?;
    let mut text = String::new();
    UnixStream::from(around).read_to_string(&mut text)?;
    let around = Around::from_text(&text)?;
    let control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let grant = Grant::receive(Client::Browser, control)?;
    let names = Arc::new(Endpoint::new([first, second]));
    let relay = Relay::start(around.routes()?, grant.clone(), names)?;
    // The keeper has the same listener. A caller can be gone before `accept`, which must not
    // keep this thread from seeing the end of the grant.
    listener.set_nonblocking(true)?;
    let mut out = io::stdout();
    out.write_all(&[READY])?;
    out.flush()?;
    while grant.wait(listener.as_fd())? {
        match listener.accept() {
            // The tab hears itself what went wrong with one connection.
            Ok((stream, _)) => drop(relay.browser(stream)),
            Err(error) => match error.kind() {
                ErrorKind::WouldBlock | ErrorKind::ConnectionAborted | ErrorKind::Interrupted => {}
                _ => std::thread::sleep(PAUSE),
            },
        }
    }
    Ok(())
}
