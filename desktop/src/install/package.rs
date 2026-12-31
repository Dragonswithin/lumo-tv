// SPDX-License-Identifier: GPL-2.0-or-later
//! The file on a USB drive that `install` accepts. `desktop/package.sh` makes it on the owner's
//! computer. `lumo_start::usb` has its form and checks the signature.
//!
//! The signed text is that of the `Stamp`, and the image follows. The stamp has the size and
//! the SHA-256 of the image, so the signature covers that too.
use crate::store::Stamp;
use lumo_start::clean::KEY;
use lumo_start::usb;
use std::io::{Read, Result};

pub(crate) const FILE: &str = "lumo-desktop.bin";
pub(super) const MAGIC: &[u8; usb::KIND] = b"Lumo desktop 1\n\0";

/// The signed stamp. None if somebody else has made the file or it is cut or damaged here. The
/// image comes next. An error is one of the drive.
pub(super) fn head(file: &mut impl Read, key: &[u8; KEY]) -> Result<Option<Stamp>> {
    let text = usb::signed(file, MAGIC, key)?;
    Ok(text.and_then(|text| Stamp::read(&text)))
}

/// What the file says about its image, for `mcp` on a computer, which has no key to check the
/// signature with. Never install by it. The image comes next.
pub(crate) fn claimed(file: &mut impl Read) -> Result<Option<Stamp>> {
    let text = usb::claimed(file, MAGIC)?;
    Ok(text.and_then(|text| Stamp::read(&text)))
}
