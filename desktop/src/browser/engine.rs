// SPDX-License-Identifier: GPL-2.0-or-later
//! One running web engine, from its start in a memory slot to the moment when nothing of it
//! is left. `child` has what its first process does, `slot` its memory, `tabs` the rules for
//! when it starts and ends.
//!
//! The process on the other end is the engine's launcher, which replaces our own child and
//! keeps its number. Its three programs end with it. A thread of this process looks at the
//! tab's memory 20 times a second and ends the tab if it needs too much, also while nobody
//! calls into this file. The kernel's hard limit stays above that.
//!
//! `start` belongs on the thread that lives as long as the session, because Linux ends the
//! launcher together with the thread that started it. Ending has two steps, `begin_stop` and
//! then `finish` until it says so, and neither waits. A frozen process can't end, so `finish`
//! has nothing to say until the desktop goes on.
use super::slot::{Slot, anon};
use super::tabs::{Gone, Run};
use super::{MODE, Parts, budget, check};
use crate::session::{MIB, Session, TAB_NAMES, TAB_SIZE, memory, set_limit};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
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
    oom: OwnedFd,
    kernel_stop: bool,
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
        let mut command = Command::new("/proc/self/exe");
        command
            .arg(MODE)
            .arg(page)
            .args(folders)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::from(view.try_clone()?))
            .stdout(Stdio::from(view))
            // The launcher writes fixed words only. It disconnects this stream before it
            // starts any of the three programs.
            .stderr(Stdio::inherit());
        let parent = process::id() as libc::pid_t;
        // SAFETY: only system calls before exec. The parent holds both `tasks` files until
        // the child runs. The launcher inherits the two groups and never the files.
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
                Ok(())
            });
        }
        let ended = owner.notification().as_fd().try_clone_to_owned()?;
        let state = owner.freezer.try_clone()?;
        let child = Arc::new(Mutex::new(command.spawn()?));
        let pressure = Arc::new(AtomicBool::new(false));
        let watcher = {
            let (child, slot, pressure) = (child.clone(), slot.clone(), pressure.clone());
            thread::Builder::new().spawn(move || watch(&child, &slot, &pressure, &ended, &state))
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
            oom,
            kernel_stop: false,
            watcher: Some(watcher),
            owner,
        };
        Ok((engine, window))
    }

    /// Whether the kernel ended something in the slot. The count is never read off, and it
    /// has to be asked for before the slot goes, because removing a group counts too.
    fn kernel_pressure(&self) -> Result<bool> {
        if self.kernel_stop || self.watcher.is_none() {
            return Ok(self.kernel_stop);
        }
        let mut p = libc::pollfd {
            fd: self.oom.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one initialized pollfd with a live event descriptor.
        while unsafe { libc::poll(&mut p, 1, 0) } < 0 {
            let e = Error::last_os_error();
            if e.kind() != ErrorKind::Interrupted {
                return Err(e);
            }
        }
        if p.revents & !libc::POLLIN != 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(p.revents & libc::POLLIN != 0 && self.slot.path.try_exists()?)
    }
}

/// Ends the tab if it needs too much memory for too long, or if the session ends.
fn watch(
    child: &Mutex<Child>,
    slot: &Slot,
    pressure: &AtomicBool,
    session: &OwnedFd,
    freezer: &fs::File,
) -> Result<()> {
    let paused = format!("/proc/self/fd/{}/freezer.state", freezer.as_raw_fd());
    let stat = slot.path.join("memory.stat");
    let mut p = libc::pollfd {
        fd: session.as_raw_fd(),
        events: libc::POLLRDHUP,
        revents: 0,
    };
    loop {
        // SAFETY: one borrowed control descriptor, never consumed here.
        let n = unsafe { libc::poll(&mut p, 1, 50) };
        if n < 0 && Error::last_os_error().kind() == ErrorKind::Interrupted {
            continue;
        }
        let ended = n != 0;
        let mut launcher = child.lock().unwrap();
        if launcher.try_wait()?.is_some() {
            return Ok(());
        }
        if !ended && fs::read_to_string(&paused).is_ok_and(|s| s.trim() != "THAWED") {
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
        let ended = self.child.lock().unwrap().try_wait()?.is_some();
        if ended {
            self.kernel_stop = self.kernel_pressure()?;
        }
        Ok(ended)
    }

    fn begin_stop(&mut self) {
        let mut child = self.child.lock().unwrap();
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
    }

    fn finish(&mut self) -> Result<Option<Gone>> {
        if !self.ended()? || self.watcher.as_ref().is_some_and(|w| !w.is_finished()) {
            return Ok(None);
        }
        if let Some(watcher) = self.watcher.take()
            && !matches!(watcher.join(), Ok(Ok(())))
        {
            eprintln!("tab: its memory could not be watched");
        }
        let slot = Arc::get_mut(&mut self.slot).ok_or_else(|| Error::other("slot in use"))?;
        if !slot.release()? {
            return Ok(None);
        }
        let status = self.child.lock().unwrap().try_wait()?;
        Ok(Some(Gone {
            code: status.and_then(|status| status.code()),
            pressure: self.kernel_stop || self.pressure.load(Ordering::Acquire),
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
