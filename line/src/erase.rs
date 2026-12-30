// SPDX-License-Identifier: GPL-2.0-or-later
//! Overwrites what was secret, as soon as nobody needs it any more.
//!
//! Memory that a program gives back keeps its old content until somebody else writes there.
//! This reaches only the copy that a caller hands in, neither one that a buffer of the
//! system or an earlier move of the same bytes has left.
use std::sync::atomic::{Ordering, compiler_fence};

/// Write zeros over these bytes. The compiler may not leave that out, although nobody reads
/// them again.
pub fn erase(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: It is an exclusive reference to one initialized byte.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// The same for a text, which is empty after that.
pub fn erase_text(text: &mut String) {
    let mut bytes = std::mem::take(text).into_bytes();
    erase(&mut bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_stays() {
        let mut bytes = *b"secret";
        erase(&mut bytes);
        assert_eq!(bytes, [0; 6]);
        let mut text = String::from("secret");
        erase_text(&mut text);
        assert_eq!(text, "");
    }
}
