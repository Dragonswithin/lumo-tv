// SPDX-License-Identifier: GPL-2.0-or-later
//! The file on a USB drive that `install` accepts. `desktop/package.sh` makes it on the owner's
//! computer.
//!
//! | Bytes | What |
//! | --- | --- |
//! | 16 | `MAGIC` |
//! | 64 | Ed25519 signature over `MAGIC` and the next 176 bytes |
//! | 176 | The text of the `Stamp`, then zeros |
//! | the rest | The image |
//!
//! The stamp has the size and the SHA-256 of the image, so the signature covers that too. Its
//! key is the one that signs releases of Lumo for this TV. `MAGIC` keeps the two kinds of
//! files apart: a signed release is no desktop and the other way round.
use crate::store::Stamp;
use lumo_start::clean::KEY;
use ring::signature::{ED25519, UnparsedPublicKey};
use std::io::{ErrorKind, Read, Result};

pub(super) const FILE: &str = "lumo-desktop.bin";
pub(super) const MAGIC: &[u8; 16] = b"Lumo desktop 1\n\0";
pub(super) const SIGNATURE: usize = 64;
pub(super) const STAMP: usize = 176;

/// The signed stamp. None if somebody else has made the file or it is cut or damaged here. The
/// image comes next. An error is one of the drive.
pub(super) fn head(file: &mut impl Read, key: &[u8; KEY]) -> Result<Option<Stamp>> {
    let mut head = [0; MAGIC.len() + SIGNATURE + STAMP];
    match file.read_exact(&mut head) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        done => done?,
    }
    let (magic, rest) = head.split_at(MAGIC.len());
    let (signature, stamp) = rest.split_at(SIGNATURE);
    let is_owners = magic == MAGIC
        && UnparsedPublicKey::new(&ED25519, key)
            .verify(&[magic, stamp].concat(), signature)
            .is_ok();
    if !is_owners {
        return Ok(None);
    }
    let end = stamp.iter().position(|&byte| byte == 0).unwrap_or(STAMP);
    let (text, zeros) = stamp.split_at(end);
    let text = std::str::from_utf8(text).ok();
    let is_plain = zeros.iter().all(|&byte| byte == 0);
    Ok(text.filter(|_| is_plain).and_then(Stamp::read))
}
