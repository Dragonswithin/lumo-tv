// SPDX-License-Identifier: GPL-2.0-or-later
//! Which TV this is.
//!
//! A phone finds its TV by the serial number when the address has changed, and it keeps its
//! copies of the settings under that number. Home Assistant knows a TV by it too. The maker
//! wrote the number into a record with the numbers of the TV's parts. At each start, the
//! locked part of the system copies the record into a file before Lumo begins. This module
//! only reads the number from it. The TV's private keys are in the same record, so the file
//! may be for root alone.
use ring::digest::{SHA256, digest};
use std::fs::File;
use std::io::Result;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::Path;

pub const MODEL: &str = "M60-D1";
/// The copy of the maker's record.
pub const RECORD: &str = "/tmp/platform_config";
/// The bytes of the serial number. Zeros fill the rest.
const NUMBER: Range<usize> = 16..48;
const SHORTEST: usize = 8;
/// The TV's first system tells phones a number of this length with two of its signs in front.
const LENGTH: usize = 15;
const FRONT: Range<usize> = 8..10;

/// What the TV says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub version: &'static str,
}

/// The number as phones know it from the TV's first system. With another one, this TV would be
/// a new TV for them.
fn told(number: String) -> String {
    match number.len() {
        LENGTH => [&number[FRONT], &number[..FRONT.start], &number[FRONT.end..]].concat(),
        _ => number,
    }
}

/// Digits that no other TV with Lumo has, as far as anybody can tell.
fn mark(certificate: &[u8]) -> String {
    lumo_line::json::hex(&digest(&SHA256, certificate).as_ref()[..5])
}

/// The TV's name in the home network, without `.local`.
pub fn host(certificate: &[u8]) -> String {
    format!("lumo-tv-{}", &mark(certificate)[..6])
}

impl Device {
    /// Without a number of its own, the TV gets one that goes with its certificate.
    pub fn new(serial: Result<Option<String>>, certificate: &[u8], note: impl Fn(&str)) -> Self {
        let serial = serial.unwrap_or_else(|e| {
            note(&format!("cannot read the serial number: {e}"));
            None
        });
        let own = || format!("LUMO{}", mark(certificate).to_uppercase());
        Self {
            serial: serial.map_or_else(own, told),
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

/// The number that the maker gave this TV, if there is one in the record. It only has letters
/// and digits, one byte each.
pub fn serial(record: &Path) -> Result<Option<String>> {
    let mut field = [0; NUMBER.end - NUMBER.start];
    File::open(record)?.read_exact_at(&mut field, NUMBER.start as u64)?;
    let length = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    let (number, rest) = field.split_at(length);
    let is_number = length >= SHORTEST && number.iter().all(u8::is_ascii_alphanumeric);
    let is_filled = rest.iter().all(|b| *b == 0);
    let number = String::from_utf8_lossy(number);
    Ok((is_number && is_filled).then(|| number.into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Scratch;

    /// A record with this field in the place of the serial number.
    fn record(scratch: &Scratch, field: &[u8]) -> std::path::PathBuf {
        let _ = scratch.folder();
        let path = scratch.path().join("record");
        let file = File::create(&path).unwrap();
        file.set_len(160).unwrap();
        file.write_all_at(field, NUMBER.start as u64).unwrap();
        path
    }

    #[test]
    fn phones_know_the_number_of_the_maker_again() {
        let scratch = Scratch::new("device");
        for (field, told) in [
            ("LABCDEFG1234567", "12LABCDEFG34567"),
            // Nobody knows what the first system makes of these.
            ("LABCDEFG123456", "LABCDEFG123456"),
            ("LABCDEFG12345678", "LABCDEFG12345678"),
            ("LABCDEFG", "LABCDEFG"),
        ] {
            let path = record(&scratch, field.as_bytes());
            let device = Device::new(serial(&path), b"", |note| panic!("{note}"));
            assert_eq!(device.serial, told);
        }
    }

    #[test]
    fn anything_else_is_no_number() {
        let scratch = Scratch::new("device-odd");
        for field in [
            &b""[..],
            b"\0LAB0123456789",
            b"LAB0123",
            b"LAB 0123456789",
            b"LAB0123456789\0A",
            &[0xff; 32],
        ] {
            let path = record(&scratch, field);
            assert_eq!(serial(&path).unwrap(), None);
            let own = |certificate| Device::new(Ok(None), certificate, |note| panic!("{note}"));
            assert_eq!(own(b"one"), own(b"one"));
            assert_ne!(own(b"one"), own(b"two"));
            let number = own(b"one").serial;
            assert!(number.len() == 14 && number.starts_with("LUMO"), "{number}");
        }
    }

    #[test]
    fn the_name_in_the_network_goes_with_the_certificate() {
        // The start of the known sum of nothing.
        assert_eq!(host(b""), "lumo-tv-e3b0c4");
    }

    #[test]
    fn a_missing_record_is_noted() {
        let notes = std::cell::RefCell::new(Vec::new());
        let note = |note: &str| notes.borrow_mut().push(note.to_owned());
        let device = Device::new(serial(Path::new("/nowhere")), b"", note);
        assert!(device.serial.starts_with("LUMO"));
        assert_eq!(notes.into_inner().len(), 1);
    }
}
