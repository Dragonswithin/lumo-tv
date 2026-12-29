// SPDX-License-Identifier: GPL-2.0-or-later
//! The arithmetic behind the key of a radio network (WPA2 with a passphrase).
//!
//! The standard fixes old methods here: SHA-1 (FIPS 180-4) in HMAC (RFC 2104), a slow
//! repetition of it that turns a passphrase into a key (RFC 8018), and AES (FIPS 197)
//! only to unwrap keys that the access point sends (RFC 3394). The tests hold the
//! published examples of all of them. No other secret may depend on SHA-1. Some access points
//! want newer methods for two of the steps, and those are in `later`.
use std::sync::OnceLock;

pub mod later;

const BLOCK: usize = 64;
/// The length of a SHA-1 sum.
pub const SUM: usize = 20;
/// The key of a network.
pub type Master = [u8; 32];

/// How often the standard repeats the sum for a passphrase.
const ROUNDS: u32 = 4096;

/// A sum that is being worked out.
#[derive(Clone)]
struct Sha1 {
    state: [u32; 5],
    length: usize,
    rest: Vec<u8>,
}

impl Sha1 {
    fn new() -> Self {
        Self {
            state: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0],
            length: 0,
            rest: Vec::new(),
        }
    }

    fn add(&mut self, data: &[u8]) {
        self.length += data.len();
        self.rest.extend(data);
        let whole = self.rest.len() / BLOCK * BLOCK;
        let rest = self.rest.split_off(whole);
        for block in self.rest.as_chunks::<BLOCK>().0 {
            mix(&mut self.state, block);
        }
        self.rest = rest;
    }

    fn finish(mut self) -> [u8; SUM] {
        let bits = self.length as u64 * 8;
        let mut end = vec![0x80];
        let used = (self.length + 1 + 8) % BLOCK;
        end.resize(1 + (BLOCK - used) % BLOCK, 0);
        end.extend(bits.to_be_bytes());
        self.add(&end);
        let mut sum = [0; SUM];
        for (bytes, word) in sum.chunks_mut(4).zip(self.state) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        sum
    }
}

/// Mix one block into the state of a sum.
fn mix(state: &mut [u32; 5], block: &[u8; BLOCK]) {
    let mut words = [0u32; 80];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    for i in 16..80 {
        words[i] = (words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *state;
    for (i, word) in words.into_iter().enumerate() {
        let (f, k) = match i / 20 {
            0 => ((b & c) | (!b & d), 0x5a827999),
            1 => (b ^ c ^ d, 0x6ed9eba1),
            2 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
            _ => (b ^ c ^ d, 0xca62c1d6),
        };
        let sum = [f, e, k, word].into_iter();
        let next = sum.fold(a.rotate_left(5), u32::wrapping_add);
        (a, b, c, d, e) = (next, a, b.rotate_left(30), c, d);
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d, e]) {
        *old = old.wrapping_add(new);
    }
}

/// A checksum that only somebody with the key can make. The key is already mixed in, so
/// that many sums with the same key are quick.
#[derive(Clone)]
struct Hmac {
    inner: Sha1,
    outer: Sha1,
}

impl Hmac {
    fn new(key: &[u8]) -> Self {
        let mut block = [0; BLOCK];
        if key.len() > BLOCK {
            let mut sum = Sha1::new();
            sum.add(key);
            block[..SUM].copy_from_slice(&sum.finish());
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let start = |value: u8| {
            let mut sum = Sha1::new();
            sum.add(&block.map(|b| b ^ value));
            sum
        };
        Self {
            inner: start(0x36),
            outer: start(0x5c),
        }
    }

    fn sum(&self, parts: &[&[u8]]) -> [u8; SUM] {
        let (mut inner, mut outer) = (self.inner.clone(), self.outer.clone());
        parts.iter().for_each(|part| inner.add(part));
        outer.add(&inner.finish());
        outer.finish()
    }
}

/// The checksum of `parts` with a key.
pub fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; SUM] {
    Hmac::new(key).sum(parts)
}

/// Turn the passphrase of a network into its key. It takes a noticeable part of a second
/// on a TV, so the program keeps the key and not the passphrase.
pub fn master(passphrase: &[u8], name: &[u8]) -> Master {
    let hmac = Hmac::new(passphrase);
    let mut key = [0; 32];
    for (part, number) in key.chunks_mut(SUM).zip(1u32..) {
        let mut sum = hmac.sum(&[name, &number.to_be_bytes()]);
        let mut all = sum;
        for _ in 1..ROUNDS {
            sum = hmac.sum(&[&sum]);
            all.iter_mut().zip(sum).for_each(|(a, b)| *a ^= b);
        }
        part.copy_from_slice(&all[..part.len()]);
    }
    key
}

/// Make as many bytes from a key as needed (IEEE 802.11, 12.7.1.2).
pub fn expand<const N: usize>(key: &[u8], label: &[u8], data: &[u8]) -> [u8; N] {
    let hmac = Hmac::new(key);
    let mut out = [0; N];
    for (part, number) in out.chunks_mut(SUM).zip(0u8..) {
        let sum = hmac.sum(&[label, &[0], data, &[number]]);
        part.copy_from_slice(&sum[..part.len()]);
    }
    out
}

/// Double a number in the field that AES uses.
fn double(a: u8) -> u8 {
    a << 1 ^ if a & 0x80 != 0 { 0x1b } else { 0 }
}

fn times(mut a: u8, mut b: u8) -> u8 {
    let mut product = 0;
    while b != 0 {
        if b & 1 != 0 {
            product ^= a;
        }
        (a, b) = (double(a), b >> 1);
    }
    product
}

/// The substitution of AES and its reverse.
fn boxes() -> &'static ([u8; 256], [u8; 256]) {
    static BOXES: OnceLock<([u8; 256], [u8; 256])> = OnceLock::new();
    BOXES.get_or_init(|| {
        let (mut forth, mut back) = ([0; 256], [0; 256]);
        for value in 0..=255u8 {
            let inverse = (1..=255).find(|x| times(value, *x) == 1).unwrap_or(0);
            let turned = (1..5).fold(inverse, |sum, n| sum ^ inverse.rotate_left(n));
            forth[usize::from(value)] = turned ^ 0x63;
            back[usize::from(turned ^ 0x63)] = value;
        }
        (forth, back)
    })
}

/// AES with a key of 128 bits.
struct Aes([[u8; 16]; 11]);

impl Aes {
    fn new(key: &[u8; 16]) -> Self {
        let (forth, _) = boxes();
        let mut keys = [*key; 11];
        let mut constant = 1;
        for round in 1..11 {
            let last = keys[round - 1];
            for i in 0..16 {
                let turned = match i {
                    0..4 => forth[usize::from(last[12 + (i + 1) % 4])],
                    _ => keys[round][i - 4],
                };
                keys[round][i] = last[i] ^ turned;
            }
            keys[round][0] ^= constant;
            for i in 4..16 {
                keys[round][i] = last[i] ^ keys[round][i - 4];
            }
            constant = double(constant);
        }
        Self(keys)
    }

    /// The direction that encrypts. Only `later` needs it, for a checksum.
    fn seal(&self, block: [u8; 16]) -> [u8; 16] {
        let (forth, _) = boxes();
        let add = |a: [u8; 16], b: [u8; 16]| std::array::from_fn(|i| a[i] ^ b[i]);
        let mut state = add(block, self.0[0]);
        for round in 1..11 {
            // The substitution, and each row turned a little further than the one above.
            let moved: [u8; 16] =
                std::array::from_fn(|i| forth[usize::from(state[(i + 4 * (i % 4)) % 16])]);
            state = moved;
            if round < 10 {
                state = std::array::from_fn(|i| {
                    let column = i / 4 * 4;
                    let part = |n: usize, by: u8| times(moved[column + (i + n) % 4], by);
                    part(0, 2) ^ part(1, 3) ^ part(2, 1) ^ part(3, 1)
                });
            }
            state = add(state, self.0[round]);
        }
        state
    }

    fn open(&self, block: [u8; 16]) -> [u8; 16] {
        let (_, back) = boxes();
        let add = |a: [u8; 16], b: [u8; 16]| std::array::from_fn(|i| a[i] ^ b[i]);
        let mut state = add(block, self.0[10]);
        for round in (0..10).rev() {
            // Turn the rows back and undo the substitution.
            let moved: [u8; 16] =
                std::array::from_fn(|i| back[usize::from(state[(i + 16 - 4 * (i % 4)) % 16])]);
            state = add(moved, self.0[round]);
            if round > 0 {
                let mixed = state;
                state = std::array::from_fn(|i| {
                    let column = i / 4 * 4;
                    let part = |n: usize, by: u8| times(mixed[column + (i + n) % 4], by);
                    part(0, 14) ^ part(1, 11) ^ part(2, 13) ^ part(3, 9)
                });
            }
        }
        state
    }
}

/// Open wrapped keys. `None` if the key does not fit or the data was changed.
pub fn unwrap(key: &[u8; 16], wrapped: &[u8]) -> Option<Vec<u8>> {
    if wrapped.len() < 24 || !wrapped.len().is_multiple_of(8) {
        return None;
    }
    let aes = Aes::new(key);
    let mut check: [u8; 8] = wrapped[..8].try_into().ok()?;
    let mut data = wrapped[8..].to_vec();
    let count = data.len() / 8;
    for step in (1..=6 * count as u64).rev() {
        let place = (step as usize - 1) % count * 8;
        let mut block = [0; 16];
        block[..8].copy_from_slice(&(u64::from_be_bytes(check) ^ step).to_be_bytes());
        block[8..].copy_from_slice(&data[place..place + 8]);
        let block = aes.open(block);
        check.copy_from_slice(&block[..8]);
        data[place..place + 8].copy_from_slice(&block[8..]);
    }
    (check == [0xa6; 8]).then_some(data)
}

/// Compare two checksums without telling by the time where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    let different = a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b));
    a.len() == b.len() && different == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digit = |i: usize| u8::from_str_radix(&text[i..i + 2], 16).unwrap();
        (0..text.len()).step_by(2).map(digit).collect()
    }

    fn sha1(data: &[u8]) -> Vec<u8> {
        let mut sum = Sha1::new();
        sum.add(data);
        sum.finish().to_vec()
    }

    #[test]
    fn sums_are_those_of_the_standard() {
        let long = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            sha1(b"abc"),
            hex("a9993e364706816aba3e25717850c26c9cd0d89d")
        );
        assert_eq!(sha1(b""), hex("da39a3ee5e6b4b0d3255bfef95601890afd80709"));
        assert_eq!(
            sha1(long.as_bytes()),
            hex("84983e441c3bd26ebaae4aa1f95129e5e54670f1")
        );
        let million = vec![b'a'; 1_000_000];
        assert_eq!(
            sha1(&million),
            hex("34aa973cd4c4daa4f61eeb2bdbad27316534016f")
        );
    }

    #[test]
    fn sums_with_a_key_are_those_of_rfc_2202() {
        let sum = |key: &[u8], data: &[u8]| hmac(key, &[data]).to_vec();
        assert_eq!(
            sum(&[0x0b; 20], b"Hi There"),
            hex("b617318655057264e28bc0b6fb378c8ef146be00")
        );
        assert_eq!(
            sum(b"Jefe", b"what do ya want for nothing?"),
            hex("effcdf6ae5eb2fa2d27416d5f184df9c259a7c79")
        );
        let data = b"Test Using Larger Than Block-Size Key - Hash Key First";
        assert_eq!(
            sum(&[0xaa; 80], data),
            hex("aa4ae5e15272d00e95705637ce8a3b55ed402112")
        );
    }

    #[test]
    fn passphrases_give_the_keys_of_the_standard() {
        // IEEE 802.11, annex J.4.
        assert_eq!(
            master(b"password", b"IEEE").to_vec(),
            hex("f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e")
        );
        assert_eq!(
            master(b"ThisIsAPassword", b"ThisIsASSID").to_vec(),
            hex("0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af")
        );
    }

    #[test]
    fn keys_expand_as_in_the_standard() {
        // IEEE 802.11, annex J.3.
        let expected = "bcd4c650b30b9684951829e0d75f9d54b862175ed9f00606e17d8da35402ffee\
            75df78c3d31e0f889f012120c0862beb67753e7439ae242edb8373698356cf5a";
        let keys: [u8; 64] = expand(&[0x0b; 20], b"prefix", b"Hi There");
        assert_eq!(keys.to_vec(), hex(expected));
    }

    #[test]
    fn aes_opens_and_seals_the_example_of_the_standard() {
        let key: [u8; 16] = std::array::from_fn(|i| i as u8);
        let block = hex("69c4e0d86a7b0430d8cdb78070b4c55a").try_into().unwrap();
        let open = Aes::new(&key).open(block);
        assert_eq!(open.to_vec(), hex("00112233445566778899aabbccddeeff"));
        assert_eq!(Aes::new(&key).seal(open), block);
    }

    #[test]
    fn wrapped_keys_open_as_in_rfc_3394() {
        let key: [u8; 16] = std::array::from_fn(|i| i as u8);
        let wrapped = hex("1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5");
        let open = unwrap(&key, &wrapped);
        assert_eq!(open, Some(hex("00112233445566778899aabbccddeeff")));
        for i in 0..wrapped.len() {
            let mut bad = wrapped.clone();
            bad[i] ^= 1;
            assert_eq!(unwrap(&key, &bad), None);
            assert_eq!(unwrap(&key, &wrapped[..i]), None);
        }
    }

    #[test]
    fn comparing_needs_all_bytes() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"ab"));
    }
}
