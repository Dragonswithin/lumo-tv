// SPDX-License-Identifier: GPL-2.0-or-later
//! A signed first installation for an already running M60-D1.
//!
//! Trust comes from a separately authenticated copy of this starter.
//! No key, file name, digest or executable from the drive can establish it.
//! A file on mounted storage and the SSH input stream both become one
//! bounded snapshot before verification. Unpack only that snapshot.
use crate::archive::{self, Layout, Release};
use ring::signature;
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAGIC: &[u8] = b"LUMO-TV/M60-D1/11.0.120.1-1/first\0\x01";
const HEADER: usize = MAGIC.len() + 8;
const SIGNATURE: usize = 64;
const MAX: usize = HEADER + archive::LIMIT + SIGNATURE;

fn invalid() -> Error {
    Error::new(
        ErrorKind::InvalidData,
        "untrusted or incomplete first installation",
    )
}

/// The values are compiled into the separately verified starter. It
/// must not take a key or release number from its environment on the TV.
struct Policy {
    key: [u8; 32],
    number: u64,
}

impl Policy {
    fn parse(key: &str, number: &str) -> Option<Self> {
        let mut bytes = [0; 32];
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&key[i * 2..i * 2 + 2], 16).ok()?;
        }
        let n: u64 = number.parse().ok()?;
        (n != 0 && n.to_string() == number && bytes != [0; 32]).then_some(Self {
            key: bytes,
            number: n,
        })
    }

    fn built_in() -> Result<Self> {
        Self::parse(
            option_env!("LUMO_RELEASE_PUBLIC_KEY").unwrap_or(""),
            option_env!("LUMO_RELEASE_NUMBER").unwrap_or(""),
        )
        .ok_or_else(|| Error::other("this starter has no trusted release key and number"))
    }

    fn verify<'a>(&self, data: &'a [u8], starter: &[u8]) -> Result<Release<'a>> {
        if data.len() <= HEADER + SIGNATURE || data.len() > MAX {
            return Err(invalid());
        }
        let (message, proof) = data.split_at(data.len() - SIGNATURE);
        signature::UnparsedPublicKey::new(&signature::ED25519, self.key)
            .verify(message, proof)
            .map_err(|_| invalid())?;
        let (header, archive) = message.split_at(HEADER);
        if !header.starts_with(MAGIC) || header[MAGIC.len()..] != self.number.to_be_bytes() {
            return Err(invalid());
        }
        let release = Release::parse(archive, Layout::Reversible)?;
        if !release.same_starter(starter) {
            return Err(invalid());
        }
        Ok(release)
    }
}

fn snapshot(input: impl Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    input.take(MAX as u64 + 1).read_to_end(&mut data)?;
    if data.len() > MAX {
        return Err(invalid());
    }
    Ok(data)
}

/// Pin the directory entry without first opening a device or pipe.
/// /proc/self/fd is on the running system and names the checked inode
/// even if the path on the drive changes. Never reopen the original name.
fn mounted(path: &Path) -> Result<Vec<u8>> {
    let entry = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)?;
    let info = entry.metadata()?;
    if !info.is_file() || info.len() > MAX as u64 {
        return Err(invalid());
    }
    let file = File::open(format!("/proc/self/fd/{}", entry.as_raw_fd()))?;
    let data = snapshot(file)?;
    if data.len() as u64 != info.len() {
        return Err(invalid());
    }
    Ok(data)
}

/// A release built for public use must never accept an unsigned
/// reversible update. Locally built development starters retain the
/// original command when neither release setting was supplied.
pub fn requires_signature() -> bool {
    option_env!("LUMO_RELEASE_PUBLIC_KEY").is_some() || option_env!("LUMO_RELEASE_NUMBER").is_some()
}

pub struct Package {
    bytes: Vec<u8>,
    policy: Policy,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let policy = Policy::built_in()?;
        let bytes = if path == Path::new("-") {
            snapshot(std::io::stdin().lock())?
        } else {
            mounted(path)?
        };
        Ok(Self { bytes, policy })
    }

    pub fn verify(&self) -> Result<Release<'_>> {
        let starter = std::fs::read("/proc/self/exe")?;
        self.policy.verify(&self.bytes, &starter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_is_explicit_and_release_numbers_are_canonical() {
        let key = "ab".repeat(32);
        for n in ["", "0", "01", "+2", "-1", "2 ", "18446744073709551616"] {
            assert!(Policy::parse(&key, n).is_none());
        }
        for invalid in ["", &"0".repeat(64), &"a".repeat(63), &"é".repeat(32)] {
            assert!(Policy::parse(invalid, "1").is_none());
        }
        let policy = Policy::parse(&key, "42").unwrap();
        assert_eq!(policy.number, 42);
        assert_eq!(policy.key, [0xab; 32]);
        assert!(policy.verify(&[0; HEADER + SIGNATURE], b"").is_err());
    }

    #[test]
    fn a_mounted_package_has_to_be_a_regular_file() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("release-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let file = root.join("file");
        File::create_new(&file)
            .unwrap()
            .set_len(MAX as u64 + 1)
            .unwrap();
        assert!(mounted(&file).is_err());
        std::fs::write(&file, b"small").unwrap();
        symlink(&file, root.join("link")).unwrap();
        assert!(mounted(&root).is_err());
        assert!(mounted(&root.join("link")).is_err());
        assert!(mounted(Path::new("/dev/null")).is_err());
        assert_eq!(mounted(&file).unwrap(), b"small");
        std::fs::remove_dir_all(root).unwrap();
    }
}
