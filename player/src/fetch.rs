// SPDX-License-Identifier: GPL-2.0-or-later
//! One public file over HTTPS for another program of the TV: `lumo-player fetch ADDRESS BYTES`
//! writes it to its output, and `lumo-web` gets its list and its apps that way.
//!
//! The request says nothing about the TV or about Lumo. The file can be anything until its
//! reader has checked it. GitHub sends a download on to another server, so unlike the clients
//! of Player's libraries this follows such an answer, but never to an address without HTTPS.
//! A file that is larger than `BYTES`, or that ends early, is an error.
use crate::wire::{Client, Moved};
use rustls::RootCertStore;
use std::io::{ErrorKind, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// For names, connections and the first bytes.
const BEGINNING: Duration = Duration::from_secs(20);
/// Bytes a second. With less than that, somebody would have given up already.
const SLOWEST: u64 = 50_000;
/// GitHub needs one.
const MOVES: usize = 3;

pub fn fetch(address: &str, most: u64, roots: Arc<RootCertStore>) -> Result<Vec<u8>> {
    let until = Instant::now() + BEGINNING + Duration::from_secs(most / SLOWEST);
    let mut address = address.to_owned();
    for _ in 0..=MOVES {
        let (server, path) = parts(&address).ok_or(ErrorKind::InvalidInput)?;
        let answer = Client::plain(server, 443, roots.clone())?.whole(path, most, until);
        match answer.as_ref().err().and_then(Moved::of) {
            Some(next) => address = next,
            None => return answer,
        }
    }
    Err(ErrorKind::InvalidData.into())
}

fn parts(address: &str) -> Option<(&str, &str)> {
    let scheme = "https://";
    let path = address.strip_prefix(scheme)?.find('/')?;
    Some(address.split_at(scheme.len() + path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_address_with_https_is_asked() {
        let split = parts("https://a.test:444/b/c?d=/e");
        assert_eq!(split, Some(("https://a.test:444", "/b/c?d=/e")));
        for bad in ["http://a.test/b", "https://a.test", "/b", ""] {
            assert_eq!(parts(bad), None, "{bad}");
            let error = fetch(bad, 1, RootCertStore::empty().into()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidInput);
        }
    }
}
