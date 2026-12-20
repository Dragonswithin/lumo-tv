// SPDX-License-Identifier: GPL-2.0-or-later
//! One optional pairing in the virtual TV's control page. The lab
//! supplies a fresh wrapping key per disposable session. Only an explicit
//! restart with the same phone carries the sealed record into a new boot.
use crate::{
    Result, https,
    tv::Link,
    uio::{Device, Region},
};
use ring::{aead, digest};
use std::sync::{
    Arc,
    atomic::{Ordering, fence},
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const KEY: usize = 64;
const SLOT: usize = 256;
const VALID: u32 = u32::from_le_bytes(*b"LP01");
const SIZE: usize = 1024;
const NONCE: usize = aead::NONCE_LEN;
const TAG: usize = 16;
const AAD: &[u8] = b"Lumo TV virtual pairing v1";
const _: () = assert!(KEY + 32 <= SLOT && SLOT + 4 + SIZE <= 4096);
type Record = [u8; SIZE];

#[derive(Clone, Copy)]
pub struct Grant {
    pub link: Link,
    verifier: [u8; 32],
}

impl Grant {
    pub fn new(link: Link, token: &str) -> Self {
        let hash = digest::digest(&digest::SHA256, token.as_bytes());
        Self {
            link,
            verifier: hash.as_ref().try_into().unwrap(),
        }
    }

    pub fn accepts(&self, link: Link, token: &str) -> bool {
        self.link == link
            && token.len() == 64
            && bool::from(self.verifier.ct_eq(&Self::new(link, token).verifier))
    }
}

struct Identity {
    cert: Vec<u8>,
    private: Zeroizing<Vec<u8>>,
}

impl Identity {
    fn fresh() -> Result<Self> {
        let pair = rcgen::generate_simple_self_signed(vec!["lumo.local".into()])
            .map_err(|_| "TLS identity unavailable")?;
        Ok(Self {
            cert: pair.cert.der().to_vec(),
            private: Zeroizing::new(pair.signing_key.serialize_der()),
        })
    }

    fn config(&self) -> Result<Arc<rustls::ServerConfig>> {
        https::identity(&self.cert, &self.private)
    }
}

// A fixed-length envelope contains the transport, a digest of the random
// token, then the two length-prefixed DER values. No pending challenge,
// PIN, bearer token, Jellyfin account or player data enters the record.
fn seal(key: &aead::LessSafeKey, id: &Identity, grant: Grant) -> Option<Zeroizing<Record>> {
    let mut record = Zeroizing::new([0; SIZE]);
    let (nonce, body) = record.split_at_mut(NONCE);
    getrandom::fill(nonce).ok()?;
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).ok()?;
    let (plain, tag) = body.split_at_mut(body.len() - TAG);
    plain[0] = match grant.link {
        Link::Wifi => 1,
        Link::Bluetooth => 2,
    };
    plain[1..33].copy_from_slice(&grant.verifier);
    let mut rest = &mut plain[33..];
    for bytes in [id.cert.as_slice(), id.private.as_slice()] {
        if bytes.is_empty() || bytes.len() > rest.len().saturating_sub(2) {
            return None;
        }
        rest[..2].copy_from_slice(&(bytes.len() as u16).to_le_bytes());
        rest[2..2 + bytes.len()].copy_from_slice(bytes);
        rest = &mut rest[2 + bytes.len()..];
    }
    tag.copy_from_slice(
        key.seal_in_place_separate_tag(nonce, aead::Aad::from(AAD), plain)
            .ok()?
            .as_ref(),
    );
    Some(record)
}

fn unseal(key: &aead::LessSafeKey, mut record: Zeroizing<Record>) -> Option<(Identity, Grant)> {
    let (nonce, body) = record.split_at_mut(NONCE);
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).ok()?;
    let plain = key.open_in_place(nonce, aead::Aad::from(AAD), body).ok()?;
    let link = match plain[0] {
        1 => Link::Wifi,
        2 => Link::Bluetooth,
        _ => return None,
    };
    let verifier = plain[1..33].try_into().ok()?;
    let mut rest = &plain[33..];
    let mut field = || {
        let len = u16::from_le_bytes(rest.get(..2)?.try_into().ok()?) as usize;
        let value = rest.get(2..2 + len)?;
        rest = &rest[2 + len..];
        (!value.is_empty()).then_some(value)
    };
    let cert = field()?.to_vec();
    let private = Zeroizing::new(field()?.to_vec());
    Some((Identity { cert, private }, Grant { link, verifier }))
}

pub struct Store {
    page: Region,
    key: aead::LessSafeKey,
    id: Identity,
}

impl Store {
    fn open() -> Option<(Region, aead::LessSafeKey)> {
        let page = Device::open("virtual-media").ok()?.map(0, 4096).ok()?;
        let mut bytes = Zeroizing::new([0; 32]);
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = page.byte(KEY + i);
            page.put_byte(KEY + i, 0);
        }
        if bytes.iter().all(|b| *b == 0) {
            return None;
        }
        let key = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, bytes.as_slice()).ok()?;
        Some((page, aead::LessSafeKey::new(key)))
    }

    pub fn save(&self, grant: Grant) {
        // Invalidate the previous grant even if the replacement cannot
        // be saved. A torn write always goes back to the first screen.
        self.page.put_word(SLOT, 0);
        fence(Ordering::SeqCst);
        let Some(record) = seal(&self.key, &self.id, grant) else {
            println!("LUMO pairing retention unavailable");
            return;
        };
        for (i, b) in record.iter().enumerate() {
            self.page.put_byte(SLOT + 4 + i, *b);
        }
        fence(Ordering::Release);
        self.page.put_word(SLOT, VALID);
    }
}

pub struct Service {
    pub tls: Arc<rustls::ServerConfig>,
    pub store: Option<Store>,
    pub paired: Option<Grant>,
}

pub fn start() -> Result<Service> {
    let storage = Store::open();
    if let Some((page, key)) = storage.as_ref()
        && page.word(SLOT) == VALID
    {
        let record = Zeroizing::new(std::array::from_fn(|i| page.byte(SLOT + 4 + i)));
        if let Some((id, grant)) = unseal(key, record)
            && let Ok(tls) = id.config()
        {
            return Ok(Service {
                tls,
                store: storage.map(|(page, key)| Store { page, key, id }),
                paired: Some(grant),
            });
        }
        page.put_word(SLOT, 0);
    }
    let id = Identity::fresh()?;
    Ok(Service {
        tls: id.config()?,
        store: storage.map(|(page, key)| Store { page, key, id }),
        paired: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> aead::LessSafeKey {
        let mut raw = Zeroizing::new([0; 32]);
        getrandom::fill(raw.as_mut()).unwrap();
        aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::CHACHA20_POLY1305, raw.as_slice()).unwrap(),
        )
    }

    #[test]
    fn retain_one_link_and_the_same_tls_identity_without_the_bearer() {
        let secret = key();
        let id = Identity::fresh().unwrap();
        let token = "a".repeat(64);
        for link in [Link::Wifi, Link::Bluetooth] {
            let phone = Grant::new(link, &token);
            let sealed = seal(&secret, &id, phone).unwrap();
            assert!(!sealed.windows(token.len()).any(|s| s == token.as_bytes()));
            assert!(
                !sealed
                    .windows(id.private.len())
                    .any(|s| s == id.private.as_slice())
            );
            let (loaded, restored) = unseal(&secret, sealed).unwrap();
            assert!(loaded.cert == id.cert && loaded.config().is_ok());
            assert!(restored.accepts(link, &token));
            assert!(!restored.accepts(link, ""));
            assert!(!restored.accepts(link, &"b".repeat(64)));
            let other = if link == Link::Wifi {
                Link::Bluetooth
            } else {
                Link::Wifi
            };
            assert!(!restored.accepts(other, &token));
        }
    }

    #[test]
    fn incomplete_erased_or_different_window_has_no_pairing() {
        let secret = key();
        let id = Identity::fresh().unwrap();
        let phone = Grant::new(Link::Wifi, &"a".repeat(64));
        let record = seal(&secret, &id, phone).unwrap();
        assert!(unseal(&key(), record.clone()).is_none());
        assert!(unseal(&secret, Zeroizing::new([0; SIZE])).is_none());
        for at in [0, NONCE, NONCE + 33, SIZE / 2, SIZE - TAG, SIZE - 1] {
            let mut torn = record.clone();
            torn[at] ^= 1;
            assert!(unseal(&secret, torn).is_none());
        }
        let huge = Identity {
            cert: vec![0; SIZE],
            private: Zeroizing::new(vec![1]),
        };
        assert!(seal(&secret, &huge, phone).is_none());
    }
}
