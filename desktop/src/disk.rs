// SPDX-License-Identifier: GPL-2.0-or-later
//! The two loop devices that make files into disks: `IMAGE` for the system, read-only, and
//! `HOME`. Loop device 0 belongs to the Cast receiver and is never touched.
//!
//! Each gets the flag that lets the kernel release it with its last mount. So no program
//! has to be alive for that, and a crash leaves nothing. The one exception is a crash in
//! the moment before that flag is set. `take` recognizes and clears such a rest.
use crate::trouble::Trouble;
use std::fs::File;
use std::io::{Error, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const IMAGE: u32 = 1;
pub const HOME: u32 = 2;
/// The block major number of loop devices, from Linux's list of devices.
pub const MAJOR: u32 = 7;

/// The file behind a loop device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Backing {
    pub device: u64,
    pub inode: u64,
    /// The kernel releases it with the last user.
    pub leaves: bool,
}

pub trait Loops {
    /// None if the device is free.
    fn look(&self, number: u32) -> Result<Option<Backing>>;
    /// Connects a file. The device stays while the answer is open or something is mounted.
    /// EBUSY if another program was faster.
    fn attach(&self, number: u32, file: &File, read_only: bool) -> Result<File>;
    fn clear(&self, number: u32) -> Result<()>;
}

/// Connects `file`. An earlier desktop that is still closing gets `patience`. The same file
/// is never on two devices: two mounts of one Home would destroy it.
pub fn take(
    loops: &impl Loops,
    number: u32,
    file: &File,
    read_only: bool,
    patience: Duration,
) -> std::result::Result<File, Trouble> {
    let m = file.metadata()?;
    let ours = |b: &Backing| (b.device, b.inode) == (m.dev(), m.ino());
    let end = Instant::now() + patience;
    loop {
        let mut found = None;
        for other in [IMAGE, HOME] {
            match loops.look(other)? {
                Some(b) if ours(&b) && !b.leaves => loops.clear(other)?,
                Some(b) if ours(&b) => found = Some(Trouble::InUse),
                Some(_) if other == number => found = Some(Trouble::LoopBusy),
                _ => {}
            }
        }
        if found.is_none() {
            match loops.attach(number, file, read_only) {
                Err(e) if e.raw_os_error() == Some(libc::EBUSY) => found = Some(Trouble::LoopBusy),
                result => return Ok(result?),
            }
        }
        if let Some(trouble) = found
            && Instant::now() >= end
        {
            return Err(trouble);
        }
        sleep(Duration::from_millis(50));
    }
}

/// The TV's own devices. `place` makes their nodes in its private folder.
pub struct Kernel {
    pub nodes: PathBuf,
}

// linux/loop.h. The numbers and the 232 bytes of loop_info64 are the kernel's interface.
const SET_FD: u32 = 0x4c00;
const CLR_FD: u32 = 0x4c01;
const SET_STATUS64: u32 = 0x4c04;
const GET_STATUS64: u32 = 0x4c05;
const READ_ONLY: u32 = 1;
const AUTOCLEAR: u32 = 4;
const INFO: usize = 232;
const FLAGS: usize = 52;

impl Kernel {
    pub fn node(&self, number: u32) -> PathBuf {
        self.nodes.join(format!("loop{number}"))
    }
}

impl Loops for Kernel {
    fn look(&self, number: u32) -> Result<Option<Backing>> {
        let node = File::open(self.node(number))?;
        let mut info = [0u8; INFO];
        // SAFETY: the kernel fills exactly one loop_info64.
        if unsafe { libc::ioctl(node.as_raw_fd(), GET_STATUS64 as _, info.as_mut_ptr()) } != 0 {
            let error = Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::ENXIO) => Ok(None),
                _ => Err(error),
            };
        }
        let number = |at: usize| u64::from_ne_bytes(info[at..at + 8].try_into().unwrap());
        let flags = u32::from_ne_bytes(info[FLAGS..FLAGS + 4].try_into().unwrap());
        Ok(Some(Backing {
            device: number(0),
            inode: number(8),
            leaves: flags & AUTOCLEAR != 0,
        }))
    }

    fn attach(&self, number: u32, file: &File, read_only: bool) -> Result<File> {
        let node = File::options()
            .read(true)
            .write(!read_only)
            .open(self.node(number))?;
        let mut info = [0u8; INFO];
        let flags = AUTOCLEAR | if read_only { READ_ONLY } else { 0 };
        info[FLAGS..FLAGS + 4].copy_from_slice(&flags.to_ne_bytes());
        // SAFETY: a live file for the first call and one whole loop_info64 for the second.
        unsafe {
            if libc::ioctl(node.as_raw_fd(), SET_FD as _, file.as_raw_fd()) != 0 {
                return Err(Error::last_os_error());
            }
            if libc::ioctl(node.as_raw_fd(), SET_STATUS64 as _, info.as_ptr()) != 0 {
                let error = Error::last_os_error();
                libc::ioctl(node.as_raw_fd(), CLR_FD as _, 0);
                return Err(error);
            }
        }
        Ok(node)
    }

    fn clear(&self, number: u32) -> Result<()> {
        let node = File::open(self.node(number))?;
        // SAFETY: no argument. The kernel refuses or defers it while something is mounted.
        if unsafe { libc::ioctl(node.as_raw_fd(), CLR_FD as _, 0) } != 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Folder;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// Loop devices as the kernel behaves, plus the number of looks after which one leaves.
    #[derive(Default)]
    struct Fake {
        bound: RefCell<BTreeMap<u32, Backing>>,
        closing: RefCell<Option<(u32, u32)>>,
        raced: RefCell<bool>,
    }

    impl Loops for Fake {
        fn look(&self, number: u32) -> Result<Option<Backing>> {
            assert!([1, 2].contains(&number));
            let mut closing = self.closing.borrow_mut();
            if let Some((which, looks)) = closing.as_mut()
                && *which == number
            {
                *looks -= 1;
                if *looks == 0 {
                    self.bound.borrow_mut().remove(&number);
                    *closing = None;
                }
            }
            Ok(self.bound.borrow().get(&number).copied())
        }
        fn attach(&self, number: u32, file: &File, _: bool) -> Result<File> {
            assert!([1, 2].contains(&number));
            if self.raced.take() || self.bound.borrow().contains_key(&number) {
                return Err(Error::from_raw_os_error(libc::EBUSY));
            }
            self.bound.borrow_mut().insert(number, backing(file, true));
            file.try_clone()
        }
        fn clear(&self, number: u32) -> Result<()> {
            self.bound.borrow_mut().remove(&number);
            Ok(())
        }
    }

    fn backing(file: &File, leaves: bool) -> Backing {
        let m = file.metadata().unwrap();
        Backing {
            device: m.dev(),
            inode: m.ino(),
            leaves,
        }
    }

    fn files(name: &str) -> (Folder, File, File) {
        let folder = Folder::new(name);
        let new = |name| File::create_new(folder.0.join(name)).unwrap();
        let (home, other) = (new("home"), new("other"));
        (folder, home, other)
    }

    const SOON: Duration = Duration::from_millis(1);

    #[test]
    fn a_file_that_is_still_mounted_is_not_mounted_again() {
        let (_folder, home, _) = files("mounted");
        for device in [IMAGE, HOME] {
            let loops = Fake::default();
            loops
                .bound
                .borrow_mut()
                .insert(device, backing(&home, true));
            let found = take(&loops, HOME, &home, false, SOON);
            assert!(matches!(found, Err(Trouble::InUse)));
        }
    }

    #[test]
    fn a_busy_loop_device_is_left_alone() {
        let (_folder, home, other) = files("busy");
        for leaves in [true, false] {
            let loops = Fake::default();
            loops
                .bound
                .borrow_mut()
                .insert(HOME, backing(&other, leaves));
            let found = take(&loops, HOME, &home, false, SOON);
            assert!(matches!(found, Err(Trouble::LoopBusy)));
            assert_eq!(loops.bound.borrow()[&HOME], backing(&other, leaves));
        }
    }

    #[test]
    fn wait_for_an_earlier_desktop_to_close() {
        let (_folder, home, _) = files("closing");
        let loops = Fake::default();
        loops.bound.borrow_mut().insert(HOME, backing(&home, true));
        *loops.closing.borrow_mut() = Some((HOME, 3));
        assert!(take(&loops, HOME, &home, false, Duration::from_secs(20)).is_ok());
        // Another program was faster once. The next try gets the device.
        let loops = Fake::default();
        loops.raced.replace(true);
        assert!(take(&loops, HOME, &home, false, Duration::from_secs(20)).is_ok());
    }

    #[test]
    fn clear_what_a_crash_left_before_the_mount() {
        let (_folder, home, _) = files("rest");
        let loops = Fake::default();
        loops.bound.borrow_mut().insert(HOME, backing(&home, false));
        assert!(take(&loops, HOME, &home, false, SOON).is_ok());
        assert!(loops.bound.borrow()[&HOME].leaves);
    }
}
