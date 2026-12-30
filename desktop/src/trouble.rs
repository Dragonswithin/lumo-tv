// SPDX-License-Identifier: GPL-2.0-or-later
//! Why the desktop didn't open or had to end. Base gets only the `Why` and shows its own words.
//! The text here is for the log and for a person at a terminal.
use lumo_line::desktop::Why;
use std::fmt;
use std::io;

#[derive(Debug)]
pub enum Trouble {
    NotInstalled,
    /// The image, its stamp or the folder isn't what the installer left.
    WrongStamp,
    /// This desktop is still open, or an earlier one is still closing.
    InUse,
    /// Another program has a loop device that the desktop needs.
    LoopBusy,
    NoSpace,
    /// Home exists but can't be used. It is never replaced without asking.
    HomeDamaged,
    NoMemory,
    /// No picture came in time.
    DidNotStart,
    /// It ran and then ended without being asked to.
    Crashed,
    /// The image and this program are of different versions.
    OtherVersion,
    /// It didn't start after an update, and the image from before is back.
    UpdateFailed,
    Other(io::Error),
}

impl Trouble {
    /// The part that Base gets.
    pub fn why(&self) -> Why {
        match self {
            Self::NotInstalled => Why::NotInstalled,
            Self::WrongStamp => Why::WrongStamp,
            Self::InUse => Why::InUse,
            Self::LoopBusy => Why::LoopBusy,
            Self::NoSpace => Why::NoSpace,
            Self::HomeDamaged => Why::HomeDamaged,
            Self::NoMemory => Why::NoMemory,
            Self::DidNotStart => Why::DidNotStart,
            Self::Crashed => Why::Crashed,
            Self::OtherVersion => Why::OtherVersion,
            Self::UpdateFailed => Why::UpdateFailed,
            Self::Other(_) => Why::Other,
        }
    }
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            Some(libc::ENOSPC | libc::EDQUOT) => Self::NoSpace,
            _ => Self::Other(error),
        }
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotInstalled => "Desktop isn't installed.",
            Self::WrongStamp => "The installed Desktop is damaged. Install it again.",
            Self::InUse => "Desktop is already open or still closing.",
            Self::LoopBusy => "Another program uses a device that Desktop needs.",
            Self::NoSpace => "There isn't enough free storage for Desktop's files.",
            Self::HomeDamaged => "Desktop's files need a repair.",
            Self::NoMemory => "There isn't enough free memory for Desktop.",
            Self::DidNotStart => "Desktop didn't start.",
            Self::Crashed => "Desktop closed unexpectedly.",
            Self::OtherVersion => "The installed Desktop is for another version of Lumo TV.",
            Self::UpdateFailed => "The new Desktop didn't start. The one before is back.",
            Self::Other(error) => return write!(f, "Desktop failed: {error}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_has_its_own_reason() {
        for code in [libc::ENOSPC, libc::EDQUOT] {
            let error = io::Error::from_raw_os_error(code);
            assert!(matches!(Trouble::from(error), Trouble::NoSpace));
        }
        let error = io::Error::from_raw_os_error(libc::EIO);
        assert_eq!(Trouble::from(error).why(), Why::Other);
    }
}
