// SPDX-License-Identifier: GPL-2.0-or-later
//! One fixed role and one base per isolated test. No extraction paths,
//! compression, interpreter, network, certificate store or device access.
#![forbid(unsafe_code)]

use ring::{digest, signature};

pub mod backup;
pub mod login;
pub mod owner;
pub mod preferences;
pub mod start;
pub mod trial;

const TARGET: &[u8] = b"LUMO-LAB\0v1\0M60-D1\0SmartCast-11.0.120.1-1\0group-215\0Home\0";
const CONTROL: &[u8] = b"LUMO-LAB\0v1\0M60-D1\0SmartCast-11.0.120.1-1\0group-215\0Control\0";
pub const MAX_APP: usize = 4 * 1024 * 1024;
const SIGNATURE: usize = 64;
const HASH: usize = 32;
const LENGTH: usize = 4;

/// Selected by the verifier independently of the package. Each trial
/// replaces only one executable. No file name comes from the transfer.
#[derive(Clone, Copy)]
pub enum Role {
    Home,
    Control,
}

impl Role {
    fn prefix(self) -> &'static [u8] {
        match self {
            Self::Home => TARGET,
            Self::Control => CONTROL,
        }
    }

    pub fn max_file(self) -> usize {
        self.prefix().len() + HASH + LENGTH + MAX_APP + SIGNATURE
    }

    pub fn max_previous(self) -> usize {
        match self {
            Self::Home => MAX_APP,
            Self::Control => 24 * 1024 * 1024,
        }
    }

    /// Create a disposable identity in the host lab. The private key
    /// never leaves this call. Supply the public part to the lab separately.
    pub fn issue_test(self, previous: &[u8], candidate: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        use signature::{Ed25519KeyPair, KeyPair};
        if !(1..=self.max_previous()).contains(&previous.len())
            || !(1..=MAX_APP).contains(&candidate.len())
            || previous == candidate
        {
            return None;
        }
        let key = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).ok()?;
        let key = Ed25519KeyPair::from_pkcs8(key.as_ref()).ok()?;
        let base = digest::digest(&digest::SHA256, previous);
        let size = u32::try_from(candidate.len()).ok()?.to_be_bytes();
        let mut package = [self.prefix(), base.as_ref(), &size, candidate].concat();
        package.extend_from_slice(key.sign(&package).as_ref());
        let public = key.public_key().as_ref().to_vec();
        self.verify(&package, &public, previous)?;
        Some((public, package))
    }

    /// The expected key is supplied separately by the lab. It must never come
    /// from the transferred file. A caller must also check the local target.
    pub fn verify<'a>(self, file: &'a [u8], trusted: &[u8], previous: &[u8]) -> Option<&'a [u8]> {
        if file.len() > self.max_file()
            || trusted.len() != 32
            || !(1..=self.max_previous()).contains(&previous.len())
        {
            return None;
        }
        let (signed, signature) = file.split_at_checked(file.len().checked_sub(SIGNATURE)?)?;
        signature::UnparsedPublicKey::new(&signature::ED25519, trusted)
            .verify(signed, signature)
            .ok()?;
        let body = signed.strip_prefix(self.prefix())?;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn verify<'a>(file: &'a [u8], trusted: &[u8], previous: &[u8]) -> Option<&'a [u8]> {
        Role::Home.verify(file, trusted, previous)
    }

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
            vec![0; Role::Home.max_file() + 1],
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

    #[test]
    fn a_valid_package_is_only_for_the_requested_role() {
        for (one, other) in [(Role::Control, Role::Home), (Role::Home, Role::Control)] {
            let (trust, package) = one.issue_test(b"previous", b"candidate").unwrap();
            assert_eq!(
                one.verify(&package, &trust, b"previous"),
                Some(b"candidate".as_slice())
            );
            assert!(one.verify(&package, &trust, b"different").is_none());
            assert!(other.verify(&package, &trust, b"previous").is_none());
            assert!(one.issue_test(b"previous", b"previous").is_none());
            assert!(one.issue_test(b"", b"candidate").is_none());
        }
    }

    #[test]
    fn only_the_existing_control_program_may_exceed_the_payload_limit() {
        let old = vec![7; MAX_APP + 1];
        let (trust, package) = Role::Control.issue_test(&old, b"small").unwrap();
        assert_eq!(
            Role::Control.verify(&package, &trust, &old),
            Some(b"small".as_slice())
        );
        assert!(Role::Home.issue_test(&old, b"small").is_none());
        assert!(Role::Control.issue_test(b"small", &old).is_none());
    }
}
