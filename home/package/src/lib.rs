// SPDX-License-Identifier: GPL-2.0-or-later
//! One fixed app and one base in an isolated test. No extraction paths,
//! compression, interpreter, network, certificate store or device access.
#![forbid(unsafe_code)]

use ring::{digest, signature};

pub const TARGET: &[u8] = b"LUMO-LAB\0v1\0M60-D1\0SmartCast-11.0.120.1-1\0group-215\0Home\0";
pub const MAX_APP: usize = 4 * 1024 * 1024;
const SIGNATURE: usize = 64;
const HASH: usize = 32;
const LENGTH: usize = 4;
pub const MAX_FILE: usize = TARGET.len() + HASH + LENGTH + MAX_APP + SIGNATURE;

/// The expected key is supplied separately by the lab. It must never come
/// from the transferred file. A caller must also check the local target.
pub fn verify<'a>(file: &'a [u8], trusted: &[u8], previous: &[u8]) -> Option<&'a [u8]> {
    if file.len() > MAX_FILE || trusted.len() != 32 || !(1..=MAX_APP).contains(&previous.len()) {
        return None;
    }
    let (signed, signature) = file.split_at_checked(file.len().checked_sub(SIGNATURE)?)?;
    signature::UnparsedPublicKey::new(&signature::ED25519, trusted)
        .verify(signed, signature)
        .ok()?;
    let body = signed.strip_prefix(TARGET)?;
    let (hash, body) = body.split_at_checked(HASH)?;
    let (size, data) = body.split_at_checked(LENGTH)?;
    let length = u32::from_be_bytes(size.try_into().ok()?) as usize;
    if data.is_empty()
        || data.len() != length
        || data == previous
        || digest::digest(&digest::SHA256, previous).as_ref() != hash
    {
        return None;
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn key() -> Ed25519KeyPair {
        let random = ring::rand::SystemRandom::new();
        let key = Ed25519KeyPair::generate_pkcs8(&random).unwrap();
        Ed25519KeyPair::from_pkcs8(key.as_ref()).unwrap()
    }

    fn file(key: &Ed25519KeyPair, header: &[u8], size: u32, data: &[u8]) -> Vec<u8> {
        let hash = digest::digest(&digest::SHA256, b"previous");
        let mut bytes = [header, hash.as_ref(), &size.to_be_bytes(), data].concat();
        bytes.extend_from_slice(key.sign(&bytes).as_ref());
        bytes
    }

    #[test]
    fn requires_own_trust_and_exact_previous_app() {
        let owner = key();
        let trusted = owner.public_key().as_ref();
        let package = file(&owner, TARGET, 3, b"new");
        assert_eq!(
            verify(&package, trusted, b"previous"),
            Some(b"new".as_slice())
        );
        assert!(verify(&package, key().public_key().as_ref(), b"previous").is_none());
        assert!(verify(&package, trusted, b"changed").is_none());
        assert!(verify(&package, &[], b"previous").is_none());
    }

    #[test]
    fn even_a_signed_package_must_agree_with_the_target_and_size() {
        let owner = key();
        for data in [
            file(&owner, b"other", 3, b"new"),
            file(&owner, TARGET, u32::MAX, b"new"),
            file(&owner, TARGET, 2, b"new"),
            file(&owner, TARGET, 0, b""),
            file(&owner, TARGET, 8, b"previous"),
            vec![0; MAX_FILE + 1],
        ] {
            assert!(verify(&data, owner.public_key().as_ref(), b"previous").is_none());
        }
    }

    #[test]
    fn partial_or_appended_transfers_yield_no_executable() {
        let owner = key();
        let trusted = owner.public_key().as_ref();
        let mut package = file(&owner, TARGET, 3, b"new");
        for end in 0..package.len() {
            assert!(verify(&package[..end], trusted, b"previous").is_none());
        }
        package.push(0);
        assert!(verify(&package, trusted, b"previous").is_none());
    }
}
