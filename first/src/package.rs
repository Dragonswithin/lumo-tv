// SPDX-License-Identifier: GPL-2.0-or-later
//! The file on a USB drive that restore mode and `lumo-update` accept.
//!
//! It is `MAGIC`, a signature of 64 bytes (Ed25519) and the archive of a release
//! (`lumo_start::archive`). The signature covers `MAGIC` and the archive. Only the owner of the
//! TV can make it, with a key that never comes to the TV.
//!
//! The public half is at the end of the installed `lumo-first`, behind `MARK`. So restore mode
//! depends on no second file, and a drive cannot bring a key of its own. `lumo-update` reads the
//! key from there, too.
use lumo_start::clean::{KEY, MARK};
use ring::signature::{ED25519, UnparsedPublicKey};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::path::Path;

pub const FILE: &str = "lumo-restore.bin";
pub const MAGIC: &[u8; 16] = b"Lumo restore 1\n\0";
const SIGNATURE: usize = 64;
/// A release has about 5 MB. The memory of the TV holds many times this.
pub const LARGEST: u64 = 64 << 20;

fn bad(what: &str) -> Error {
    Error::new(ErrorKind::InvalidData, what)
}

/// The archive in a package, if the owner of `key` has signed it.
pub fn open<'a>(file: &'a [u8], key: &[u8; KEY]) -> Result<&'a [u8]> {
    let rest = file
        .strip_prefix(MAGIC)
        .ok_or_else(|| bad("the package is none of Lumo's"))?;
    let (signature, archive) = rest
        .split_at_checked(SIGNATURE)
        .ok_or_else(|| bad("the package ends too early"))?;
    let signed = [MAGIC, archive].concat();
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&signed, signature)
        .map_err(|_| bad("the package is damaged, or somebody else has signed it"))?;
    Ok(archive)
}

/// The owner's key at the end of the running program.
pub fn key() -> Result<[u8; KEY]> {
    key_of(Path::new("/proc/self/exe"))
}

/// The owner's key at the end of this file.
pub fn key_of(program: &Path) -> Result<[u8; KEY]> {
    let mut program = File::open(program)?;
    let mut end = [0; MARK.len() + KEY];
    program.seek(SeekFrom::End(-(end.len() as i64)))?;
    program.read_exact(&mut end)?;
    let key = end.strip_prefix(MARK).and_then(|key| key.try_into().ok());
    key.ok_or_else(|| bad("this program has no key of an owner"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn owner(seed: u8) -> (Ed25519KeyPair, [u8; KEY]) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let key = pair.public_key().as_ref().try_into().unwrap();
        (pair, key)
    }

    #[test]
    fn only_a_whole_package_of_the_owner_is_good() {
        let ((pair, key), (_, other)) = (owner(1), owner(2));
        let signature = pair.sign(&[MAGIC, &b"release"[..]].concat());
        let good = [MAGIC, signature.as_ref(), b"release"].concat();
        assert_eq!(open(&good, &key).unwrap(), b"release");
        assert!(open(&good, &other).is_err());
        for length in 0..good.len() {
            assert!(open(&good[..length], &key).is_err(), "{length}");
        }
        for at in 0..good.len() {
            let mut damaged = good.clone();
            damaged[at] ^= 1;
            assert!(open(&damaged, &key).is_err(), "{at}");
        }
        assert!(open(&[&good[..], b"x"].concat(), &key).is_err());
    }
}
