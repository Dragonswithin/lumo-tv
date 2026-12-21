// SPDX-License-Identifier: GPL-2.0-or-later
//! Private virtual-phone restart store. The lab supervisor owns the
//! wrapping key and the expected generation and hands both to each start
//! over the monitor stream. phone_lab.py keeps them in memory across service
//! restarts; tv_restart.py writes them to separate storage that survives a
//! complete virtual TV restart. Only an authenticated, encrypted record
//! enters the service's temporary directory.
//!
//! Every save writes the next generation before the supervisor can store it.
//! A power cut in that window leaves a record exactly one ahead, so a start
//! accepts the expected generation or the next one and reports which it
//! reached. Older records, records further ahead, other links and other
//! keys are refused before setup opens.
use crate::{handset::Grant, https, tv::Link};
use ring::aead;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zeroize::Zeroizing;

const MAX: usize = 4096;
const STATE: &str = "virtual-owner.state";
const STAGE: &str = "virtual-owner.stage";
const INVALID: io::ErrorKind = io::ErrorKind::InvalidData;

pub struct Identity {
    certificate: Vec<u8>,
    private: Zeroizing<Vec<u8>>,
}

impl Identity {
    pub fn fresh() -> io::Result<Self> {
        let pair =
            rcgen::generate_simple_self_signed(vec!["lumo.local".into()]).map_err(|_| INVALID)?;
        Ok(Self {
            certificate: pair.cert.der().to_vec(),
            private: Zeroizing::new(pair.signing_key.serialize_der()),
        })
    }

    pub fn tls(&self) -> io::Result<Arc<rustls::ServerConfig>> {
        https::identity(&self.certificate, &self.private).map_err(io::Error::other)
    }
}

pub struct Store {
    root: PathBuf,
    key: aead::LessSafeKey,
    link: Link,
    generation: u16,
    identity: Identity,
    previous: Option<Vec<u8>>,
}

fn binding(link: Link, generation: u16) -> Vec<u8> {
    let mut label = b"Lumo Home virtual owner v1".to_vec();
    label.push(match link {
        Link::Wifi => 1,
        Link::Bluetooth => 2,
    });
    label.extend_from_slice(&generation.to_be_bytes());
    label
}

fn encode(
    key: &aead::LessSafeKey,
    identity: &Identity,
    link: Link,
    generation: u16,
    owner: Option<Grant>,
) -> io::Result<Vec<u8>> {
    let mut data = Zeroizing::new(Vec::with_capacity(MAX));
    for bytes in [&identity.certificate, &*identity.private] {
        let n = u16::try_from(bytes.len()).map_err(|_| INVALID)?;
        data.extend_from_slice(&n.to_be_bytes());
        data.extend_from_slice(bytes);
    }
    if let Some(grant) = owner {
        if grant.link != link {
            return Err(INVALID.into());
        }
        data.extend_from_slice(&grant.verifier);
    }
    if data.len() + aead::NONCE_LEN + key.algorithm().tag_len() > MAX {
        return Err(INVALID.into());
    }
    let mut nonce = [0; aead::NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| INVALID)?;
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::from(binding(link, generation)),
        &mut *data,
    )
    .map_err(|_| INVALID)?;
    let mut result = nonce.to_vec();
    result.extend_from_slice(&data);
    Ok(result)
}

fn take<'a>(cursor: &mut &'a [u8]) -> io::Result<&'a [u8]> {
    let mut n = [0; 2];
    cursor.read_exact(&mut n)?;
    let (value, remaining) = cursor
        .split_at_checked(usize::from(u16::from_be_bytes(n)))
        .ok_or(INVALID)?;
    *cursor = remaining;
    Ok(value)
}

fn decode(
    key: &aead::LessSafeKey,
    link: Link,
    generation: u16,
    bytes: &[u8],
) -> io::Result<(Identity, Option<Grant>)> {
    let (nonce, body) = bytes.split_at_checked(aead::NONCE_LEN).ok_or(INVALID)?;
    let mut data = Zeroizing::new(body.to_vec());
    let mut cursor: &[u8] = key
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| INVALID)?,
            aead::Aad::from(binding(link, generation)),
            &mut data,
        )
        .map_err(|_| INVALID)?;
    let identity = Identity {
        certificate: take(&mut cursor)?.to_vec(),
        private: Zeroizing::new(take(&mut cursor)?.to_vec()),
    };
    let grant = if cursor.is_empty() {
        None
    } else {
        Some(Grant {
            link,
            verifier: cursor.try_into().map_err(|_| INVALID)?,
        })
    };
    Ok((identity, grant))
}

/// The supervisor's generation, or one save it did not record before a
/// power cut. Returns the generation the record was written for.
fn recover(
    key: &aead::LessSafeKey,
    link: Link,
    expected: u16,
    bytes: &[u8],
) -> io::Result<(Identity, Option<Grant>, u16)> {
    let mut last = INVALID.into();
    for generation in [Some(expected), expected.checked_add(1)]
        .into_iter()
        .flatten()
    {
        match decode(key, link, generation, bytes) {
            Ok((identity, owner)) => return Ok((identity, owner, generation)),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn load(root: &Path) -> io::Result<Option<Vec<u8>>> {
    let path = root.join(STATE);
    let meta = match fs::symlink_metadata(&path) {
        Ok(info) => info,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.mode() & 0o7777 != 0o600
        || meta.uid() != fs::metadata(root)?.uid()
        || meta.len() > MAX as u64
    {
        return Err(INVALID.into());
    }
    let bytes = fs::read(path)?;
    if bytes.len() as u64 != meta.len() {
        return Err(INVALID.into());
    }
    Ok(Some(bytes))
}

impl Store {
    /// The monitor is an anonymous stream to the simulator, separate from
    /// the TLS phone channel. Missing or stale state never starts new setup.
    pub fn start(
        socket: &Path,
        link: Link,
        monitor: &mut impl Read,
    ) -> io::Result<(Self, Option<Grant>, Arc<rustls::ServerConfig>)> {
        let root = socket.parent().ok_or(INVALID)?;
        let meta = fs::symlink_metadata(root)?;
        if root.parent() != Some(Path::new("/var/tmp"))
            || !root
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with("lumo-home."))
            || !meta.is_dir()
            || meta.mode() & 0o7777 != 0o700
            || meta.uid() != fs::symlink_metadata(socket)?.uid()
        {
            return Err(INVALID.into());
        }
        let mut raw = Zeroizing::new([0u8; 32]);
        let mut number = [0; 2];
        monitor.read_exact(&mut *raw)?;
        monitor.read_exact(&mut number)?;
        let key = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_256_GCM, &*raw).map_err(|_| INVALID)?,
        );
        let generation = u16::from_be_bytes(number);
        let previous = load(root)?;
        let (identity, owner, generation) = match (generation, &previous) {
            (0, None) => (Identity::fresh()?, None, 0),
            (0, Some(_)) | (_, None) => return Err(INVALID.into()),
            (_, Some(bytes)) => recover(&key, link, generation, bytes)?,
        };
        let tls = identity.tls()?;
        let mut store = Self {
            root: root.to_owned(),
            link,
            key,
            identity,
            generation,
            previous,
        };
        // Reserve a new input version range before accepting a phone.
        store.save(owner)?;
        Ok((store, owner, tls))
    }

    pub fn generation(&self) -> u16 {
        self.generation
    }

    pub fn save(&mut self, owner: Option<Grant>) -> io::Result<()> {
        let next = self
            .generation
            .checked_add(1)
            .filter(|n| *n <= i16::MAX as u16)
            .ok_or(INVALID)?;
        let record = encode(&self.key, &self.identity, self.link, next, owner)?;
        let path = self.root.join(STATE);
        let temp = self.root.join(STAGE);
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let stage = (|| -> io::Result<()> {
            out.write_all(&record)?;
            out.sync_all()?;
            if load(&self.root)? != self.previous {
                return Err(INVALID.into());
            }
            fs::rename(&temp, &path)
        })();
        drop(out);
        if let Err(error) = stage {
            fs::remove_file(temp)?;
            return Err(error);
        }
        File::open(&self.root)?.sync_all()?;
        if load(&self.root)?.as_ref() != Some(&record) {
            return Err(INVALID.into());
        }
        self.previous = Some(record);
        self.generation = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> aead::LessSafeKey {
        let mut bytes = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *bytes).unwrap();
        aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &*bytes).unwrap())
    }

    #[test]
    fn enrollment_and_removal_preserve_only_the_intended_access() {
        let link = Link::Bluetooth;
        let secret = key();
        let id = Identity::fresh().unwrap();
        let token = "a".repeat(64);
        let owner = Grant::new(link, &token);
        assert!(encode(&secret, &id, Link::Wifi, 1, Some(owner)).is_err());
        let saved = encode(&secret, &id, link, 1, Some(owner)).unwrap();
        let (restored, grant) = decode(&secret, link, 1, &saved).unwrap();
        assert!(id.certificate == restored.certificate);
        restored.tls().unwrap();
        let grant = grant.unwrap();
        assert!(grant.accepts(link, &token));
        assert!(!grant.accepts(Link::Wifi, &token));
        let removed = encode(&secret, &restored, link, 2, None).unwrap();
        let (after, grant) = decode(&secret, link, 2, &removed).unwrap();
        assert!(id.certificate == after.certificate && grant.is_none());
        assert!(decode(&secret, link, 2, &saved).is_err());
    }

    #[test]
    fn invalid_records_cannot_start_the_lab() {
        let link = Link::Wifi;
        let secret = key();
        let id = Identity::fresh().unwrap();
        let mut bytes = encode(&secret, &id, link, 9, None).unwrap();
        assert!(decode(&key(), link, 9, &bytes).is_err());
        assert!(decode(&secret, Link::Bluetooth, 9, &bytes).is_err());
        assert!(decode(&secret, link, 8, &bytes).is_err());
        for size in [0, aead::NONCE_LEN, bytes.len() - 1] {
            assert!(decode(&secret, link, 9, &bytes[..size]).is_err());
        }
        bytes[aead::NONCE_LEN] ^= 1;
        assert!(decode(&secret, link, 9, &bytes).is_err());
    }

    #[test]
    fn a_start_recovers_only_the_one_unrecorded_save() {
        let link = Link::Bluetooth;
        let secret = key();
        let id = Identity::fresh().unwrap();
        let ahead = encode(&secret, &id, link, 6, None).unwrap();
        assert_eq!(recover(&secret, link, 5, &ahead).unwrap().2, 6);
        assert_eq!(recover(&secret, link, 6, &ahead).unwrap().2, 6);
        for expected in [4, 7] {
            assert!(recover(&secret, link, expected, &ahead).is_err());
        }
        assert!(recover(&key(), link, 5, &ahead).is_err());
        assert!(recover(&secret, Link::Wifi, 5, &ahead).is_err());
        let last = encode(&secret, &id, link, u16::MAX, None).unwrap();
        assert_eq!(recover(&secret, link, u16::MAX, &last).unwrap().2, u16::MAX);
    }
}
