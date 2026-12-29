// SPDX-License-Identifier: GPL-2.0-or-later
//! The hash of RFC 1321, because the Subsonic protocol wants the password in it.
//!
//! Nobody should trust it with a secret anymore. It keeps a password out of the file on the TV and out of
//! the addresses of the requests, no more than that.

/// How far each step turns, by the round and the place in it.
const TURNS: [[u32; 4]; 4] = [
    [7, 12, 17, 22],
    [5, 9, 14, 20],
    [4, 11, 16, 23],
    [6, 10, 15, 21],
];
const BLOCK: usize = 64;

fn block(state: &mut [u32; 4], data: &[u8]) {
    let mut words = [0; BLOCK / 4];
    let (parts, _) = data.as_chunks::<4>();
    for (word, part) in words.iter_mut().zip(parts) {
        *word = u32::from_le_bytes(*part);
    }
    let [mut a, mut b, mut c, mut d] = *state;
    for step in 0..BLOCK {
        let (mix, word) = match step / 16 {
            0 => (b & c | !b & d, step),
            1 => (d & b | !d & c, 5 * step + 1),
            2 => (b ^ c ^ d, 3 * step + 5),
            _ => (c ^ (b | !d), 7 * step),
        };
        // The whole part of 2^32 times the sine of the number of the step.
        let sine = ((step + 1) as f64).sin().abs() * 4_294_967_296.0;
        let sum = a
            .wrapping_add(mix)
            .wrapping_add(words[word % words.len()])
            .wrapping_add(sine as u32);
        let turned = sum.rotate_left(TURNS[step / 16][step % 4]);
        (a, b, c, d) = (d, b.wrapping_add(turned), b, c);
    }
    for (sum, part) in state.iter_mut().zip([a, b, c, d]) {
        *sum = sum.wrapping_add(part);
    }
}

/// The hash as 32 hexadecimal digits in small letters.
pub(super) fn md5(text: &str) -> String {
    let mut data = text.as_bytes().to_vec();
    let bits = data.len() as u64 * 8;
    data.push(0x80);
    // The number of bits is at the end of the last block.
    data.resize((data.len() + 8).next_multiple_of(BLOCK) - 8, 0);
    data.extend(bits.to_le_bytes());
    let mut state = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for part in data.chunks(BLOCK) {
        block(&mut state, part);
    }
    let bytes = state.iter().flat_map(|word| word.to_le_bytes());
    bytes.map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn these_are_the_examples_of_the_specification() {
    for (text, expected) in [
        ("", "d41d8cd98f00b204e9800998ecf8427e"),
        ("abc", "900150983cd24fb0d6963f7d28e17f72"),
        ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
        (
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
            "d174ab98d277d9f5a5611c2c9f419d9f",
        ),
        (
            "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
            "57edf4a22be3c955ac49da2e2107b67a",
        ),
    ] {
        assert_eq!(md5(text), expected, "{text}");
    }
    // The example of the Subsonic protocol for a password and its salt.
    assert_eq!(md5("sesamec19b2d"), "26719a1196d2a940705a59634eb18eab");
}
