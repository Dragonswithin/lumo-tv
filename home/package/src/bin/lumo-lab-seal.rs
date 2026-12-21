// SPDX-License-Identifier: GPL-2.0-or-later
//! Issue two test artifacts. Private keys live only in this process.
#![forbid(unsafe_code)]

use lumo_package_lab::{MAX_APP, TARGET, verify};
use ring::{
    digest,
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{
    fs,
    io::{self, Write},
};

fn seal(previous: &[u8], candidate: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("lab key generation");
    let key = Ed25519KeyPair::from_pkcs8(key.as_ref()).expect("lab identity");
    let base = digest::digest(&digest::SHA256, previous);
    let size = u32::try_from(candidate.len()).unwrap().to_be_bytes();
    let mut package = [TARGET, base.as_ref(), &size, candidate].concat();
    package.extend_from_slice(key.sign(&package).as_ref());
    let public = key.public_key().as_ref().to_vec();
    assert_eq!(verify(&package, &public, previous), Some(candidate));
    (public, package)
}

fn main() -> io::Result<()> {
    let dir = std::env::current_dir()?;
    if std::env::args_os().len() != 1
        || !dir.starts_with("/var/tmp")
        || !dir.ends_with("checks")
        || !dir
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"lumo-home."))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let previous = fs::read("lumo-manager")?;
    let candidate = fs::read("lumo-home")?;
    if ![previous.len(), candidate.len()]
        .iter()
        .all(|n| (1..=MAX_APP).contains(n))
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let (key, good) = seal(&previous, &candidate);
    let (_, alternative) = seal(&previous, &candidate);
    if verify(&alternative, &key, &previous).is_some() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for (name, data) in [
        ("trusted.pub", key),
        ("home.test", good),
        ("other.test", alternative),
    ] {
        fs::File::create_new(name)?.write_all(&data)?;
    }
    Ok(())
}
