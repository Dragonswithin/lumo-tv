// SPDX-License-Identifier: GPL-2.0-or-later
//! Who may use the chips of the TV and read its private keys.
//!
//! The locked part of the system lets every program open the registers, the I2C buses and
//! the ways to the processors for picture and power. An order to them can damage the TV.
//! The maker's record about this TV, with its private keys, is also open to all. So this
//! module leaves all this to root, which this program is, together with the socket for the
//! properties of `init`. A program of Lumo that listens to a network can give up root, and
//! then a fault in it ends there.
use std::fs::{Permissions, read_dir, set_permissions};
use std::io::Result;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;

const FOLDER: &str = "/dev";
const RECORD: &str = "/tmp/platform_config";
const OWNER_ONLY: u32 = 0o600;
/// The rights of everybody who is neither the owner nor in the group.
const OTHERS: u32 = 0o007;
/// What every program may use on any computer. None of it leads to a chip.
const HARMLESS: [&str; 7] = ["full", "null", "ptmx", "random", "tty", "urandom", "zero"];

/// Leave the chips and the record to root. Their files are made anew at each start of the
/// TV, so this has to happen each time, and before other programs start.
pub fn protect() -> Result<()> {
    let record = set_permissions(RECORD, Permissions::from_mode(OWNER_ONLY));
    close(Path::new(FOLDER)).and(record)
}

/// Close the devices and sockets in this folder, and in those below it, for everybody
/// else.
fn close(folder: &Path) -> Result<()> {
    for file in read_dir(folder)? {
        let file = file?;
        let about = file.metadata()?;
        if about.is_dir() {
            close(&file.path())?;
            continue;
        }
        let (kind, rights) = (about.file_type(), about.permissions().mode());
        let is_way = kind.is_char_device() || kind.is_block_device() || kind.is_socket();
        if is_way && is_too_open(&file.file_name().to_string_lossy(), rights) {
            set_permissions(file.path(), Permissions::from_mode(rights & !OTHERS))?;
        }
    }
    Ok(())
}

fn is_too_open(name: &str, rights: u32) -> bool {
    rights & OTHERS != 0 && !HARMLESS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn only_harmless_devices_stay_open() {
        assert!(is_too_open("hidtvreg", 0o666));
        assert!(is_too_open("alarm", 0o664));
        assert!(!is_too_open("uinput", 0o660));
        assert!(!is_too_open("urandom", 0o666));
    }

    #[test]
    fn a_way_into_another_program_is_closed_in_every_folder() {
        let folder = std::env::temp_dir().join(format!("lumo-devices-{}", std::process::id()));
        let below = folder.join("below");
        std::fs::create_dir_all(&below).unwrap();
        let (socket, file) = (below.join("socket"), below.join("file"));
        let _listener = UnixListener::bind(&socket).unwrap();
        std::fs::write(&file, "").unwrap();
        for path in [&socket, &file] {
            set_permissions(path, Permissions::from_mode(0o666)).unwrap();
        }
        close(&folder).unwrap();
        let rights = [&socket, &file].map(|path| {
            let rights = path.metadata().unwrap().permissions().mode();
            rights & 0o777
        });
        std::fs::remove_dir_all(folder).unwrap();
        // A file is no way to anything.
        assert_eq!(rights, [0o660, 0o666]);
    }
}
