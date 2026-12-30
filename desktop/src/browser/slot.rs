// SPDX-License-Identifier: GPL-2.0-or-later
//! The memory slot of one engine: a control group below the session's `browser` group with a
//! hard limit, and what it counts. There are as many as `TAB_NAMES`. `budget` decides how
//! large a slot may be, `engine` starts processes in it and watches them.
//!
//! A slot can only go when its last process has ended. `release` tries once and never waits.
use super::{budget, check};
use crate::session::{MIB, Session, TAB_NAMES, TAB_SIZE, memory, retire, set_limit};
use std::fs;
use std::io::{ErrorKind, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Mutex;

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
            if !path.try_exists()? {
                continue;
            }
            let read = |field| -> Result<u64> {
                fs::read_to_string(path.join(field))?
                    .trim()
                    .parse()
                    .map_err(|_| ErrorKind::InvalidData.into())
            };
            let cap = read("memory.limit_in_bytes")?;
            if cap > TAB_SIZE {
                return Err(ErrorKind::OutOfMemory.into());
            }
            unspent += cap.saturating_sub(read("memory.usage_in_bytes")?);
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
    /// One attempt to give the slot back. False as long as a process of the tab is still
    /// ending. On 3.10 the last one can linger after its launcher.
    pub fn release(&mut self) -> Result<bool> {
        if self.path.as_os_str().is_empty() {
            return Ok(true);
        }
        match fs::remove_dir(&self.path) {
            Err(e) if e.raw_os_error() == Some(libc::EBUSY) => return Ok(false),
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => self.path.clear(),
        }
        Ok(true)
    }
}

/// This one waits for the last process, up to two seconds.
impl Drop for Slot {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = retire(&self.path);
        }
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
}
