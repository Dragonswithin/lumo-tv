// SPDX-License-Identifier: GPL-2.0-or-later
//! The memory slot of one engine: a control group below the session's `browser` group with a
//! hard limit, and what it counts. There are as many as `TAB_NAMES`. `budget` decides how
//! large a slot may be, `engine` starts processes in it and watches them.
//!
//! A slot can only go when its last process has ended. Both that and the kernel's own work
//! take time, so `release` belongs on the thread that watches the tab.
use super::{budget, check};
use crate::session::{MIB, Session, TAB_NAMES, TAB_SIZE, memory, retire, set_limit};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

/// Whether a file of a group could not be read because the group is gone. The kernel says
/// `ENODEV` if that happens while the file is open.
fn is_gone(error: &Error) -> bool {
    error.kind() == ErrorKind::NotFound || error.raw_os_error() == Some(libc::ENODEV)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Usage {
    /// Hard accounting includes reclaimable file cache.
    pub tab_bytes: u64,
    /// RSS plus shmem where the v1 kernel breaks it out separately.
    pub anon_bytes: u64,
}

pub(super) fn anon(stat: &str) -> Result<u64> {
    let mut rss = None;
    let mut shmem = 0;
    for line in stat.lines() {
        let mut fields = line.split_ascii_whitespace();
        let field = fields.next();
        let mut value = || {
            fields
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .ok_or(ErrorKind::InvalidData)
        };
        match field {
            Some("rss") => rss = Some(value()?),
            Some("shmem") => shmem = value()?,
            _ => {}
        }
    }
    rss.and_then(|n| n.checked_add(shmem))
        .ok_or_else(|| ErrorKind::InvalidData.into())
}

pub(super) struct Slot {
    pub path: PathBuf,
    pub limit: Mutex<budget::Budget>,
    is_released: AtomicBool,
    // A frozen child may outlive its `Engine` handle. Preserve the directory
    // until reaped so delayed cleanup can never act on a reused fd.
    _budget: fs::File,
}

impl Slot {
    fn admission(owner: &Session) -> Result<()> {
        let base = PathBuf::from(format!(
            "/proc/self/fd/{}/browser",
            owner.budget.as_raw_fd()
        ));
        let mut unspent = 0;
        for name in TAB_NAMES {
            let path = base.join(name);
            let read = |field| -> Result<u64> {
                fs::read_to_string(path.join(field))?
                    .trim()
                    .parse()
                    .map_err(|_| ErrorKind::InvalidData.into())
            };
            let both = read("memory.limit_in_bytes")
                .and_then(|cap| Ok((cap, read("memory.usage_in_bytes")?)));
            let (cap, used) = match both {
                Ok(both) => both,
                // Not in use, or its watching thread is giving it back right now.
                Err(e) if is_gone(&e) => continue,
                Err(e) => return Err(e),
            };
            if cap > TAB_SIZE {
                return Err(ErrorKind::OutOfMemory.into());
            }
            unspent += cap.saturating_sub(used);
        }
        if !budget::admit(memory::available(), unspent) {
            return Err(ErrorKind::OutOfMemory.into());
        }
        Ok(())
    }

    pub fn reserve(owner: &Session, cap: u64, adaptive: bool) -> Result<Self> {
        if !(MIB..=TAB_SIZE).contains(&cap) {
            return Err(ErrorKind::InvalidInput.into());
        }
        if adaptive {
            Self::admission(owner)?;
        }
        let budget = owner.budget.try_clone()?;
        let base = PathBuf::from(format!("/proc/self/fd/{}/browser", budget.as_raw_fd()));
        for name in TAB_NAMES {
            let path = base.join(name);
            match fs::create_dir(&path) {
                Ok(()) => {
                    let slot = Self {
                        path,
                        limit: Mutex::new(budget::Budget::new(cap, adaptive)),
                        is_released: AtomicBool::new(false),
                        _budget: budget,
                    };
                    set_limit(&slot.path, cap)?;
                    return Ok(slot);
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    pub fn usage(&self) -> Result<Usage> {
        Ok(Usage {
            tab_bytes: fs::read_to_string(self.path.join("memory.usage_in_bytes"))?
                .trim()
                .parse()
                .map_err(|_| ErrorKind::InvalidData)?,
            anon_bytes: anon(&fs::read_to_string(self.path.join("memory.stat"))?)?,
        })
    }

    // The v1 memory controller signals the event before picking a victim.
    // Subscribe while the leaf is still empty. Do not disable the kernel killer.
    pub fn oom_notification(&self) -> Result<OwnedFd> {
        let control = fs::File::open(self.path.join("memory.oom_control"))?;
        // SAFETY: eventfd returns one new descriptor on success.
        let event = unsafe {
            let fd = libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC);
            check(fd)?;
            OwnedFd::from_raw_fd(fd)
        };
        let pair = format!("{} {}", event.as_raw_fd(), control.as_raw_fd());
        fs::write(self.path.join("cgroup.event_control"), pair)?;
        Ok(event)
    }
    /// Whether the kernel has ended something in the slot. `event` is from
    /// `oom_notification`. Ask before `release`, because removing a group counts too.
    pub fn was_full(&self, event: &OwnedFd) -> Result<bool> {
        let mut p = libc::pollfd {
            fd: event.as_raw_fd(),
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
        Ok(p.revents & libc::POLLIN != 0 && self.path.try_exists()?)
    }

    /// Gives the slot back. It waits up to two seconds for the last process, which on 3.10
    /// can linger after its launcher, and for the kernel to count the memory elsewhere.
    /// After an error it can be called again.
    pub fn release(&self) -> Result<()> {
        if !self.is_released.load(Ordering::Acquire) {
            retire(&self.path)?;
            self.is_released.store(true, Ordering::Release);
        }
        Ok(())
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_is_not_pressure() {
        assert_eq!(
            anon("cache 223346688\nrss 67108864\ntotal_rss 67108864\n").unwrap(),
            64 * MIB
        );
        assert_eq!(
            anon("rss 92274688\nshmem 8388608\n").unwrap(),
            budget::threshold(TAB_SIZE)
        );
        assert!(anon("cache 123\n").is_err());
        assert!(anon("rss -1\n").is_err());
        assert!(anon("rss 18446744073709551615\nshmem 1\n").is_err());
    }

    #[test]
    fn a_slot_goes_back_once_and_only_when_it_is_empty() -> Result<()> {
        let path = std::env::temp_dir().join(format!("lumo-slot-{}", std::process::id()));
        fs::create_dir(&path)?;
        let slot = Slot {
            path: path.clone(),
            limit: Mutex::new(budget::Budget::new(MIB, false)),
            is_released: AtomicBool::new(false),
            _budget: fs::File::open("/dev/null")?,
        };
        let process = path.join("process");
        fs::write(&process, "")?;
        assert!(slot.release().is_err());
        fs::remove_file(process)?;
        slot.release()?;
        assert!(!path.try_exists()?);
        // The next tab has the same name now.
        fs::create_dir(&path)?;
        slot.release()?;
        drop(slot);
        assert!(path.try_exists()?);
        fs::remove_dir(path)
    }
}
