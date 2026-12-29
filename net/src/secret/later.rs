// SPDX-License-Identifier: GPL-2.0-or-later
//! The later arithmetic of WPA2, for access points that prove the passphrase with SHA-256.
//!
//! `Proof::Sha256` changes two things in the exchange of keys: `expand` makes the keys with
//! `lumo_line::sum`, and `sign` is a checksum with AES (RFC 4493) in place of `secret::hmac`.
//! The key of the network and the way to unwrap keys stay those of `secret`. The tests hold
//! published examples of `sign`, and `handshake::guarded` has keys from another program.
use super::Aes;
use lumo_line::sum::{SUM, Seal};

/// Make as many bytes from a key as needed (IEEE 802.11, 12.7.1.7.2). Unlike the earlier way,
/// the length is a part of what is summed, and the number stands in front.
pub fn expand<const N: usize>(key: &[u8; 32], label: &[u8], data: &[u8]) -> [u8; N] {
    let (seal, bits) = (Seal::new(key), (N as u16 * 8).to_le_bytes());
    let mut out = [0; N];
    for (part, number) in out.chunks_mut(SUM).zip(1u16..) {
        let sum = seal.sum(&[&number.to_le_bytes(), label, data, &bits].concat());
        part.copy_from_slice(&sum[..part.len()]);
    }
    out
}

/// The checksum of `parts` with AES.
pub fn sign(key: &[u8; 16], parts: &[&[u8]]) -> [u8; 16] {
    let aes = Aes::new(key);
    let data = parts.concat();
    // The last block is changed with a key of its own, and another one if it is not whole.
    let whole = !data.is_empty() && data.len().is_multiple_of(16);
    let last = data.len().saturating_sub(1) / 16 * 16;
    let mut end = [0; 16];
    end[..data.len() - last].copy_from_slice(&data[last..]);
    let mut change = twice(aes.seal([0; 16]));
    if !whole {
        end[data.len() - last] = 0x80;
        change = twice(change);
    }
    let add = |a: [u8; 16], b: &[u8]| std::array::from_fn(|i| a[i] ^ b[i]);
    let blocks = data[..last].chunks(16);
    let state = blocks.fold([0; 16], |state, block| aes.seal(add(state, block)));
    aes.seal(add(add(state, &end), &change))
}

/// Double a block in the field that this checksum uses.
fn twice(block: [u8; 16]) -> [u8; 16] {
    let number = u128::from_be_bytes(block);
    let over = if number >> 127 == 1 { 0x87 } else { 0 };
    (number << 1 ^ over).to_be_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digit = |i: usize| u8::from_str_radix(&text[i..i + 2], 16).unwrap();
        (0..text.len()).step_by(2).map(digit).collect()
    }

    #[test]
    fn checksums_with_aes_are_those_of_rfc_4493() {
        let key = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
        let data = hex(
            "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51\
             30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710",
        );
        for (length, expected) in [
            (0, "bb1d6929e95937287fa37d129b756746"),
            (16, "070a16b46b4d4144f79bdd9dd04a287c"),
            (40, "dfa66747de9ae63030ca32611497c827"),
            (64, "51f0bebf7e3b9d92fc49741779363cfe"),
        ] {
            let (one, two) = data[..length].split_at(length / 3);
            assert_eq!(sign(&key, &[one, two]).to_vec(), hex(expected), "{length}");
        }
    }
}
