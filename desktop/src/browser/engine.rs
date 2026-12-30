// SPDX-License-Identifier: GPL-2.0-or-later
//! One running web engine, from its start in a memory slot to the moment when nothing of it
//! is left. `child` has what its first process does, `slot` its memory, `tabs` the rules for
//! when it starts and ends.
//!
//! The process on the other end is the engine's launcher, which replaces our own child and
//! keeps its number. Its three programs end with it. A thread of this process looks at the
//! tab's memory 20 times a second and ends the tab if it needs too much, also while nobody
//! calls into this file. The kernel's hard limit stays above that. When the launcher has
//! ended, the same thread gives the memory slot back, which can take the kernel a while.
//!
//! The same thread takes the tab's listener from `child` and holds its line to a relay. A tab
//! that ends takes its relay along.
//!
//! `start` belongs on the thread that lives as long as the session, because Linux ends the
//! launcher together with the thread that started it. Ending has two steps, `begin_stop` and
//! then `finish` until it says so, and neither waits. A frozen process can't end, so `finish`
//! has nothing to say until the desktop goes on.
use super::slot::{Slot, anon};
use super::tabs::{Gone, Run};
use super::{MODE, Parts, WAY_OUT, budget, check};
use crate::network::{Line, Opener};
use crate::session::{MIB, Session, TAB_NAMES, TAB_SIZE, memory, set_limit};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::net::TcpListener;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{self, Child, Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long dropping an engine may wait for its processes.
const LAST: Duration = Duration::from_secs(3);

fn freezer(owner: &Session) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", owner.freezer.as_raw_fd()))
}

fn thawed(owner: &Session) -> Result<()> {
    match fs::read_to_string(freezer(owner).join("freezer.state"))?.trim() {
        "THAWED" => Ok(()),
        "FREEZING" | "FROZEN" => Err(ErrorKind::WouldBlock.into()),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

/// The page's channel: our end goes to the browser's window, the other one to the page view.
/// Its first packet tells WebKit how much memory it may plan with. That is a hint and never
/// raises the limit.
fn channel() -> Result<(OwnedFd, OwnedFd)> {
    let mut pair = [-1; 2];
    // SAFETY: socketpair initializes both descriptors on success.
    let (window, view) = unsafe {
        check(libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
            0,
            pair.as_mut_ptr(),
        ))?;
        (OwnedFd::from_raw_fd(pair[0]), OwnedFd::from_raw_fd(pair[1]))
    };
    let hint = budget::hint_mib(memory::available(), true).to_le_bytes();
    // SAFETY: one packet on a new private socket, with a live peer.
    let n = unsafe {
        libc::send(
            window.as_raw_fd(),
            hint.as_ptr().cast(),
            hint.len(),
            libc::MSG_NOSIGNAL,
        )
    };
    match n {
        n if n < 0 => Err(Error::last_os_error()),
        n if n != hint.len() as isize => Err(ErrorKind::WriteZero.into()),
        _ => Ok((window, view)),
    }
}

pub(super) struct Engine<'a> {
    child: Arc<Mutex<Child>>,
    slot: Arc<Slot>,
    pressure: Arc<AtomicBool>,
    watcher: Option<JoinHandle<Result<()>>>,
    owner: &'a Session,
}

impl<'a> Engine<'a> {
    /// The engine and the end of its channel for the browser's window. `WouldBlock` means
    /// that the desktop is paused, `OutOfMemory` that there is no room for a tab.
    pub fn start(owner: &'a Session, parts: Parts<'_>, page: &str) -> Result<(Self, OwnedFd)> {
        let folders = [parts.engine, parts.pages, parts.keep];
        if folders.iter().any(|path| !path.is_absolute()) || !cfg!(target_arch = "arm") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if !owner.visible() {
            return Err(ErrorKind::WouldBlock.into());
        }
        thawed(owner)?;
        let (window, view) = channel()?;
        let slot = Arc::new(Slot::reserve(owner, TAB_SIZE, true)?);
        let oom = slot.oom_notification()?;
        let tasks = |folder: PathBuf| fs::File::options().write(true).open(folder.join("tasks"));
        let (freeze, count) = (tasks(freezer(owner))?, tasks(slot.path.clone())?);
        let (freeze_fd, count_fd) = (freeze.as_raw_fd(), count.as_raw_fd());
        let (way, theirs) = UnixStream::pair()?;
        let way_fd = theirs.as_raw_fd();
        let mut command = Command::new("/proc/self/exe");
        command
            .arg(MODE)
            .arg(page)
            .args(folders)
            .arg(way_fd.to_string())
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::from(view.try_clone()?))
            .stdout(Stdio::from(view))
            // The launcher writes fixed words only. It disconnects this stream before it
            // starts any of the three programs.
            .stderr(Stdio::inherit());
        let parent = process::id() as libc::pid_t;
        // SAFETY: only system calls before exec. The parent holds both `tasks` files and
        // `theirs` until the child runs. The launcher inherits the two groups and never a file.
        unsafe {
            command.pre_exec(move || {
                check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL))?;
                if libc::getppid() != parent {
                    return Err(Error::from_raw_os_error(libc::ECHILD));
                }
                crate::policy::oom()?;
                if libc::write(count_fd, c"0".as_ptr().cast(), 1) != 1
                    || libc::write(freeze_fd, c"0".as_ptr().cast(), 1) != 1
                {
                    return Err(Error::last_os_error());
                }
                check(libc::fcntl(way_fd, libc::F_SETFD, 0))
            });
        }
        let ended = owner.notification().as_fd().try_clone_to_owned()?;
        let state = owner.freezer.try_clone()?;
        let child = Arc::new(Mutex::new(command.spawn()?));
        drop(theirs);
        let pressure = Arc::new(AtomicBool::new(false));
        let watcher = {
            let (child, slot, pressure) = (child.clone(), slot.clone(), pressure.clone());
            let opener = parts.network.opener();
            thread::Builder::new().spawn(move || {
                let mut way = Way::Expected(way, opener);
                watch(&child, &slot, &pressure, [&ended, &oom], &state, &mut way)
            })
        };
        let watcher = match watcher {
            Ok(watcher) => watcher,
            Err(e) => {
                let mut child = child.lock().unwrap();
                child.kill()?;
                child.wait()?;
                return Err(e);
            }
        };
        let engine = Self {
            child,
            slot,
            pressure,
            watcher: Some(watcher),
            owner,
        };
        Ok((engine, window))
    }
}

/// A tab's way out.
enum Way {
    /// Its child has not said yet whether there is one.
    Expected(UnixStream, Opener),
    Open(#[expect(dead_code, reason = "dropping it ends the relay")] Line),
    /// A test page has none.
    None,
}

impl Way {
    fn fd(&self) -> i32 {
        match self {
            Self::Expected(from, _) => from.as_raw_fd(),
            _ => -1,
        }
    }

    /// The child has sent its listener, or it has closed its end without one.
    fn arrived(&mut self) {
        let Self::Expected(from, opener) = std::mem::replace(self, Self::None) else {
            return;
        };
        if let Ok(listener) = lumo_line::desktop::receive_file(&from, WAY_OUT, false) {
            match opener.open(TcpListener::from(OwnedFd::from(listener))) {
                Ok(line) => *self = Self::Open(line),
                Err(e) => eprintln!("tab: it has no way out: {e}"),
            }
        }
    }
}

/// The watching thread, from the start of the launcher until the slot is free again.
fn watch(
    child: &Mutex<Child>,
    slot: &Slot,
    pressure: &AtomicBool,
    [session, oom]: [&OwnedFd; 2],
    freezer: &fs::File,
    way: &mut Way,
) -> Result<()> {
    let guarded = guard(child, slot, pressure, session, freezer, way);
    *way = Way::None;
    let was_full = slot.was_full(oom);
    if matches!(was_full, Ok(true)) {
        pressure.store(true, Ordering::Release);
    }
    // In a paused desktop a process that was told to end is still there.
    while let Err(e) = slot.release() {
        if e.raw_os_error() != Some(libc::EBUSY) || !is_paused(freezer) {
            return Err(e);
        }
    }
    guarded.and(was_full.map(drop))
}

/// Whether the desktop stands still, or is about to.
fn is_paused(freezer: &fs::File) -> bool {
    let state = format!("/proc/self/fd/{}/freezer.state", freezer.as_raw_fd());
    fs::read_to_string(state).is_ok_and(|state| state.trim() != "THAWED")
}

/// Ends the tab if it needs too much memory for too long, or if the session ends.
fn guard(
    child: &Mutex<Child>,
    slot: &Slot,
    pressure: &AtomicBool,
    session: &OwnedFd,
    freezer: &fs::File,
    way: &mut Way,
) -> Result<()> {
    let stat = slot.path.join("memory.stat");
    loop {
        let wait = |fd, events| libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        let mut p = [
            wait(session.as_raw_fd(), libc::POLLRDHUP),
            wait(way.fd(), libc::POLLIN),
        ];
        // SAFETY: two borrowed descriptors. The first one is never consumed here.
        let n = unsafe { libc::poll(p.as_mut_ptr(), 2, 50) };
        if n < 0 && Error::last_os_error().kind() == ErrorKind::Interrupted {
            continue;
        }
        if n > 0 && p[1].revents != 0 {
            way.arrived();
        }
        let ended = n < 0 || p[0].revents != 0;
        let mut launcher = child.lock().unwrap();
        if launcher.try_wait()?.is_some() {
            return Ok(());
        }
        if !ended && is_paused(freezer) {
            continue;
        }
        let reason = match fs::read_to_string(&stat).and_then(|data| anon(&data)) {
            Ok(used) => {
                let mut limit = slot.limit.lock().unwrap();
                let over = limit.should_stop(used, memory::available(), Instant::now());
                if !ended && !over {
                    continue;
                }
                pressure.store(over, Ordering::Release);
                Ok(())
            }
            Err(e) => Err(e),
        };
        // A pause between the reading and the signal can delay the end. Never hold the
        // lock while waiting for that.
        launcher.kill()?;
        drop(launcher);
        *way = Way::None;
        while child.lock().unwrap().try_wait()?.is_none() {
            thread::sleep(Duration::from_millis(25));
        }
        return reason;
    }
}

impl Run for Engine<'_> {
    fn expanded(&self) -> bool {
        self.slot.limit.lock().unwrap().cap > TAB_SIZE
    }

    fn needs_memory(&self) -> bool {
        self.slot.limit.lock().unwrap().pending
    }

    fn balance(&mut self) -> Result<bool> {
        if !self.needs_memory() || !self.owner.visible() {
            return Ok(false);
        }
        // The lock keeps the watcher from ending the tab in between.
        let mut child = self.child.lock().unwrap();
        if child.try_wait()?.is_some() {
            return Ok(false);
        }
        let mut limit = self.slot.limit.lock().unwrap();
        if !limit.pending {
            return Ok(false);
        }
        let usage = self.slot.usage()?;
        let old = limit.cap;
        let alone = !TAB_NAMES.iter().any(|name| {
            let other = self.slot.path.parent().unwrap().join(name);
            other != self.slot.path && other.try_exists().unwrap_or(true)
        });
        if budget::wants_growth(old, usage.anon_bytes)
            && let Some(cap) = budget::next(old, usage.tab_bytes, memory::available(), alone)
        {
            match set_limit(&self.slot.path, cap) {
                Ok(()) => {
                    *limit = budget::Budget::new(cap, true);
                    eprintln!("tab: its limit is now {} MB", cap / MIB);
                    return Ok(false);
                }
                Err(error) => {
                    let value = fs::read_to_string(self.slot.path.join("memory.limit_in_bytes"))?;
                    if value.trim() != old.to_string() {
                        return Err(error);
                    }
                }
            }
        }
        Ok(!std::mem::replace(&mut limit.trimmed, true))
    }

    fn ended(&mut self) -> Result<bool> {
        Ok(self.child.lock().unwrap().try_wait()?.is_some())
    }

    fn begin_stop(&mut self) {
        let mut child = self.child.lock().unwrap();
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
    }

    fn finish(&mut self) -> Result<Option<Gone>> {
        let Some(status) = self.child.lock().unwrap().try_wait()? else {
            return Ok(None);
        };
        if let Some(watcher) = self.watcher.take_if(|watcher| watcher.is_finished())
            && !matches!(watcher.join(), Ok(Ok(())))
        {
            eprintln!("tab: its memory could not be watched or given back");
        }
        if self.watcher.is_some() {
            return Ok(None);
        }
        Ok(Some(Gone {
            code: status.code(),
            pressure: self.pressure.load(Ordering::Acquire),
        }))
    }
}

/// Waits for the end, but not for a paused desktop. The watcher then keeps the slot until
/// the kernel has ended the processes.
impl Drop for Engine<'_> {
    fn drop(&mut self) {
        self.begin_stop();
        let until = Instant::now() + LAST;
        while matches!(self.finish(), Ok(None))
            && thawed(self.owner).is_ok()
            && Instant::now() < until
        {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Keeper;
    use lumo_line::desktop::send_file;
    use std::io::Read;
    use std::net::TcpStream;

    fn expected(keeper: &Keeper) -> (Way, UnixStream) {
        let (way, child) = UnixStream::pair().unwrap();
        (Way::Expected(way, keeper.opener()), child)
    }

    #[test]
    fn a_tab_has_a_way_out_only_with_a_listener_on_its_loopback() {
        let keeper = Keeper::start().unwrap();
        let listen = |at: &str| TcpListener::bind((at, 0)).unwrap();
        for (listener, mark) in [
            (None, WAY_OUT),
            (Some(listen("0.0.0.0")), WAY_OUT),
            (Some(listen("127.0.0.1")), WAY_OUT + 1),
        ] {
            let (mut way, child) = expected(&keeper);
            if let Some(listener) = listener {
                send_file(&child, &[mark], Some(listener.as_fd())).unwrap();
            }
            drop(child);
            way.arrived();
            assert!(matches!(way, Way::None));
        }
    }

    #[test]
    fn the_first_page_without_permission_waits_for_the_answer() {
        let keeper = Keeper::start().unwrap();
        let (mut way, child) = expected(&keeper);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        send_file(&child, &[WAY_OUT], Some(listener.as_fd())).unwrap();
        drop((child, listener));
        way.arrived();
        assert!(matches!(way, Way::Open(_)));
        assert!(!keeper.was_asked());
        let call = |seconds: Duration| {
            let page = TcpStream::connect(at).unwrap();
            page.set_read_timeout(Some(seconds)).unwrap();
            page
        };
        let is_open = |page: &mut TcpStream| {
            let end = page.read(&mut [0]);
            end.is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
        };
        let mut first = call(Duration::from_millis(300));
        assert!(is_open(&mut first));
        assert!(keeper.was_asked());
        assert!(!keeper.was_asked());
        keeper.not_now();
        // An end or a reset, but no answer and no waiting.
        let long = Duration::from_secs(5);
        first.set_read_timeout(Some(long)).unwrap();
        assert!(!is_open(&mut first));
        assert!(!is_open(&mut call(long)));
        assert!(keeper.was_asked());
        // The tab has ended, and its port with it.
        drop(way);
        let end = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(at).is_ok() {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
    }
}
