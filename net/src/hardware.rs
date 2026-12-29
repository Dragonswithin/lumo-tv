// SPDX-License-Identifier: GPL-2.0-or-later
//! The hardware address of the cable.
//!
//! A home network knows each device by this address. The router lends it the same address
//! again, and people give it a name or rights there. The maker has written one into the
//! TV's record, and the locked part of the system copies the record into a file at each
//! start. The driver never sees it: the loader passes only zeros, and then the driver takes
//! an address that all these TVs share. So the program sets the right one before it
//! switches the cable on.
//!
//! The TV's private keys are in the same record, so only root can read it. This module reads only
//! the six bytes of the address, before the program gives up its `rights`, and no address goes
//! into the log.
use crate::link::Hardware;
use crate::secret::hmac;
use std::fs::{File, read_to_string};
use std::io::{ErrorKind, Result};
use std::os::unix::fs::FileExt;
use std::path::Path;

/// The number of the storage chip. Its maker gives each chip another one.
pub const CHIP: &str = "/sys/block/mmcblk0/device/cid";
/// Where the address begins in the record, in bytes.
const PLACE: u64 = 4;
/// What the driver takes if the loader passes zeros. It is a part of the locked kernel.
const SHARED: Hardware = [0x00, 0x06, 0x37, 0xff, 0xff, 0x01];

/// Can this address belong to one device alone? An odd first byte is for groups.
fn is_own(address: &Hardware) -> bool {
    address[0] & 1 == 0 && *address != [0; 6] && *address != SHARED
}

/// What is in the maker's record: a good address, or none.
pub type Recorded = Result<Option<Hardware>>;

/// Read the address from the maker's record.
pub fn recorded(record: &Path) -> Recorded {
    let mut address = [0; 6];
    File::open(record)?.read_exact_at(&mut address, PLACE)?;
    Ok(Some(address).filter(is_own))
}

/// An address for a TV whose record has none. It has to be another one in each TV, and the
/// same after each start, or the router would see a new device every time. Both are true
/// for the number of the storage chip, and nothing has to be saved for it. The first byte
/// says that the address is not from a maker (IEEE 802).
fn made(chip: &Path) -> Result<Hardware> {
    let number = read_to_string(chip)?;
    if number.trim().trim_matches('0').is_empty() {
        return Err(ErrorKind::InvalidData.into());
    }
    let sum = hmac(b"cable", &[number.trim().as_bytes()]);
    Ok([2, sum[0], sum[1], sum[2], sum[3], sum[4]])
}

/// Which address the cable gets if it has `now`, and a sentence about that for the log.
pub fn choose(recorded: &Recorded, chip: &Path, now: Hardware) -> (Hardware, String) {
    let why = match recorded {
        Ok(Some(address)) => return (*address, "the maker's record has its address".into()),
        Ok(None) => "the maker's record has no address".into(),
        Err(e) => format!("the maker's record is not readable ({e})"),
    };
    if is_own(&now) {
        return (now, format!("{why}, so the address stays as it is"));
    }
    match made(chip) {
        Ok(address) => (address, format!("{why}, so Lumo makes one")),
        Err(e) => (now, format!("{why}, and Lumo cannot make one ({e})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Addresses for examples, which no device has (RFC 7042).
    const GIVEN: Hardware = [0x00, 0x00, 0x5e, 0x00, 0x53, 0x01];
    const OTHER: Hardware = [0x00, 0x00, 0x5e, 0x00, 0x53, 0x02];
    const GROUP: Hardware = [0x01, 0x00, 0x5e, 0x90, 0x10, 0x01];

    /// A TV with these two files.
    struct Files(PathBuf);

    impl Files {
        fn new(name: &str) -> Self {
            let name = format!("lumo-net-hardware-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            let files = Self(folder);
            files.write("chip", b"0123456789abcdef0123456789abcdef\n");
            files
        }

        fn write(&self, name: &str, content: &[u8]) {
            std::fs::write(self.0.join(name), content).unwrap();
        }

        /// A record with this address. Everything else in it is of no use here.
        fn record(&self, address: Hardware) {
            let mut record = [0xee; 160];
            record[4..10].copy_from_slice(&address);
            self.write("record", &record);
        }

        fn choose(&self, now: Hardware) -> (Hardware, String) {
            choose(&recorded(&self.0.join("record")), &self.0.join("chip"), now)
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_cable_gets_the_address_from_the_record() {
        let files = Files::new("record");
        files.record(GIVEN);
        for now in [SHARED, OTHER, GIVEN] {
            let (address, text) = files.choose(now);
            assert_eq!(address, GIVEN);
            assert_eq!(text, "the maker's record has its address");
        }
    }

    #[test]
    fn without_a_good_record_an_address_of_its_own_stays() {
        let files = Files::new("driver");
        for bad in [[0; 6], [0xff; 6], GROUP, SHARED] {
            files.record(bad);
            let (address, text) = files.choose(OTHER);
            assert_eq!(address, OTHER, "{bad:x?}");
            assert!(text.ends_with("no address, so the address stays as it is"));
        }
    }

    #[test]
    fn an_address_that_all_share_is_replaced_by_one_that_stays() {
        let files = Files::new("made");
        // There is no record at all, then one that is too short, then one of zeros.
        let (address, text) = files.choose(SHARED);
        assert!(text.contains("is not readable") && text.ends_with(", so Lumo makes one"));
        assert!(address[0] == 2 && is_own(&address));
        files.write("record", &[0x02; 9]);
        assert_eq!(files.choose(SHARED).0, address);
        files.record([0; 6]);
        assert_eq!(files.choose(SHARED).0, address);
        // The same after a restart of the program, and another one in another TV.
        assert_eq!(files.choose(address).0, address);
        files.write("chip", b"0123456789abcdef0123456789abcdee\n");
        let (other, _) = files.choose(SHARED);
        assert!(other != address && other[0] == 2);
    }

    #[test]
    fn without_a_number_to_make_one_from_nothing_changes() {
        let files = Files::new("nothing");
        files.record([0; 6]);
        for number in ["", "\n", "00000000000000000000000000000000\n"] {
            files.write("chip", number.as_bytes());
            let (address, text) = files.choose(SHARED);
            assert_eq!(address, SHARED);
            assert!(text.contains("Lumo cannot make one"), "{text}");
        }
        std::fs::remove_file(files.0.join("chip")).unwrap();
        assert_eq!(files.choose(SHARED).0, SHARED);
    }
}
