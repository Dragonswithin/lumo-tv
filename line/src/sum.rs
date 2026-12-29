// SPDX-License-Identifier: GPL-2.0-or-later
//! Sums of a few bytes with a secret: HMAC (RFC 2104) with SHA-256 (FIPS 180-4), and
//! PBKDF2 (RFC 8018), which makes that slow on purpose.
//!
//! The base keeps the slow sum instead of the PIN. `lumo-net` makes keys with `Seal` for
//! access points that want SHA-256. The tests hold published examples of all three.
//! It is for a few bytes at a time, so everything is worked out at once.

/// The length of a sum, in bytes.
pub const SUM: usize = 32;
const BLOCK: usize = 64;

const START: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];
const STEPS: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 after some whole blocks.
#[derive(Clone, Copy)]
struct State([u32; 8]);

impl State {
    fn mix(&mut self, block: &[u8; BLOCK]) {
        let mut words = [0; 64];
        for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for i in 16..64 {
            let (near, far) = (words[i - 2], words[i - 15]);
            let near = near.rotate_right(17) ^ near.rotate_right(19) ^ (near >> 10);
            let far = far.rotate_right(7) ^ far.rotate_right(18) ^ (far >> 3);
            words[i] = far
                .wrapping_add(near)
                .wrapping_add(words[i - 7])
                .wrapping_add(words[i - 16]);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.0;
        for (word, step) in words.into_iter().zip(STEPS) {
            let first = h
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add(e & f ^ !e & g)
                .wrapping_add(step)
                .wrapping_add(word);
            let second = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add(a & b ^ a & c ^ b & c);
            (h, g, f, e) = (g, f, e, d.wrapping_add(first));
            (d, c, b, a) = (c, b, a, first.wrapping_add(second));
        }
        for (old, new) in self.0.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *old = old.wrapping_add(new);
        }
    }

    /// Add the last bytes. `before` of them, whole blocks, are in it already.
    fn finish(mut self, before: usize, rest: &[u8]) -> [u8; SUM] {
        let mut last = rest.to_vec();
        last.push(0x80);
        while last.len() % BLOCK != BLOCK - 8 {
            last.push(0);
        }
        last.extend((8 * (before + rest.len()) as u64).to_be_bytes());
        last.as_chunks().0.iter().for_each(|block| self.mix(block));
        let mut sum = [0; SUM];
        for (bytes, word) in sum.as_chunks_mut().0.iter_mut().zip(self.0) {
            *bytes = word.to_be_bytes();
        }
        sum
    }
}

/// HMAC with a key that is no longer than a block.
#[derive(Clone, Copy)]
pub struct Seal {
    inner: State,
    outer: State,
}

impl Seal {
    /// Take a key of at most 64 bytes. A longer one ends the program.
    pub fn new(key: &[u8]) -> Self {
        assert!(key.len() <= BLOCK, "a longer key needs a sum of its own");
        let with = |mask: u8| {
            let mut block = [mask; BLOCK];
            block
                .iter_mut()
                .zip(key)
                .for_each(|(byte, key)| *byte ^= key);
            let mut state = State(START);
            state.mix(&block);
            state
        };
        Self {
            inner: with(0x36),
            outer: with(0x5c),
        }
    }

    pub fn sum(self, data: &[u8]) -> [u8; SUM] {
        self.outer.finish(BLOCK, &self.inner.finish(BLOCK, data))
    }
}

/// The first `SUM` bytes of PBKDF2 for a secret of at most 64 bytes.
pub fn slow(secret: &[u8], salt: &[u8], rounds: u32) -> [u8; SUM] {
    let seal = Seal::new(secret);
    let mut last = seal.sum(&[salt, &1_u32.to_be_bytes()].concat());
    let mut all = last;
    for _ in 1..rounds {
        last = seal.sum(&last);
        all.iter_mut()
            .zip(last)
            .for_each(|(all, last)| *all ^= last);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn sha_256_is_the_one_of_the_standard() {
        for (text, sum) in [
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ] {
            assert_eq!(hex(&State(START).finish(0, text.as_bytes())), sum, "{text}");
        }
    }

    #[test]
    fn hmac_is_the_one_of_rfc_4231() {
        let sum = Seal::new(b"Jefe").sum(b"what do ya want for nothing?");
        let known = "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843";
        assert_eq!(hex(&sum), known);
    }

    #[test]
    fn the_slow_sum_is_the_one_of_rfc_7914() {
        // Section 11 has 64 bytes. These are the first half of them.
        let sum = slow(b"passwd", b"salt", 1);
        let known = "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc";
        assert_eq!(hex(&sum), known);
        let sum = slow(b"Password", b"NaCl", 80_000);
        let known = "4ddcd8f60b98be21830cee5ef22701f9641a4418d04c0414aeff08876b34ab56";
        assert_eq!(hex(&sum), known);
    }
}
