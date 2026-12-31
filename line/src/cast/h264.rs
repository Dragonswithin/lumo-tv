// SPDX-License-Identifier: GPL-2.0-or-later
//! What a player looks for inside a compressed picture of an H.264 movie: whether a decoder can do
//! without it, or begin with it. The base asks this for the TV's decoder and `lumo-cast` for its own.
//!
//! The receiver sends each picture as a whole: some units, each behind a start code, whose first byte
//! says what it is and whether anything else is made from it. The sequence header also
//! tells the decoder how much storage a stream needs.

mod sequence;
pub use sequence::{Colors, Sequence, headers, presentations, sequences};

/// The units that carry a part of a picture of the usual kind, and of one that needs no other.
const SLICE: u8 = 1;
const KEY: u8 = 5;
/// Those that only say something about the picture that they come with: extra information, its
/// begin, and filling.
const REMARKS: [u8; 3] = [6, 9, 12];
/// Sets of numbers for this picture and all later ones.
const SETS: [u8; 2] = [7, 8];

/// The first byte of each unit.
fn units(picture: &[u8]) -> impl Iterator<Item = u8> {
    let units = picture.windows(4);
    let units = units.filter(|bytes| bytes.starts_with(&[0, 0, 1]));
    units.map(|bytes| bytes[3])
}

/// What comes before the picture itself, and the first part of that.
fn begin(picture: &[u8]) -> impl Iterator<Item = u8> {
    let mut is_over = false;
    units(picture)
        .map(|unit| unit & 31)
        .take_while(move |kind| {
            let was_over = is_over;
            is_over |= (SLICE..=KEY).contains(kind);
            !was_over
        })
}

/// Whether a decoder can begin with this picture, or go on with it without those before.
pub fn is_key(picture: &[u8]) -> bool {
    begin(picture).last() == Some(KEY)
}

/// Whether this one brings new numbers. The receiver sends them only when they change, so a decoder
/// must never miss them.
pub fn has_sets(picture: &[u8]) -> bool {
    begin(picture).any(|kind| SETS.contains(&kind))
}

/// Whether another picture can need this one. After a seek nobody sees the pictures before the
/// chosen place. The decoder gets there sooner without those that were only made to be seen, in
/// many streams every second one.
pub fn is_needed(picture: &[u8]) -> bool {
    let mut has_slice = false;
    for unit in units(picture) {
        let (importance, kind) = (unit >> 5 & 3, unit & 31);
        match kind {
            SLICE if importance == 0 => has_slice = true,
            _ if REMARKS.contains(&kind) => {}
            _ => return true,
        }
    }
    !has_slice
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One picture from the first bytes of its units.
    fn picture(units: &[u8]) -> Vec<u8> {
        let mut data = vec![0];
        for unit in units {
            data.extend([0, 0, 1, *unit, 0x9a, 0, 0, 3, 1, 0x7f]);
        }
        data
    }

    #[test]
    fn only_a_picture_that_nothing_is_made_from_can_be_left_out() {
        // A key picture with its two sets of numbers, and one that others are made from.
        for units in [&[9, 0x67, 0x68, 0x65][..], &[0x41], &[9, 6, 0x21, 0x21]] {
            assert!(is_needed(&picture(units)), "{units:x?}");
        }
        for units in [&[1][..], &[9, 1, 1, 1], &[9, 6, 1, 12]] {
            assert!(!is_needed(&picture(units)), "{units:x?}");
        }
        // New numbers for later pictures, or the second half of one that others are made from.
        for units in [&[0x68, 1][..], &[1, 0x68], &[1, 0x41]] {
            assert!(is_needed(&picture(units)), "{units:x?}");
        }
        // Nothing that anybody could know.
        assert!(is_needed(&[]) && is_needed(&[0, 0, 1]) && is_needed(&picture(&[9])));
    }

    #[test]
    fn a_decoder_can_begin_with_a_key_picture_and_must_not_miss_its_numbers() {
        for (units, key, sets) in [
            (&[9, 0x67, 0x68, 0x65, 0x65][..], true, true),
            (&[0x65], true, false),
            (&[9, 6, 0x65], true, false),
            // A picture that others are made from, one with new numbers, and one for the eye only.
            (&[0x41, 0x41], false, false),
            (&[0x68, 0x41], false, true),
            (&[1], false, false),
            // What follows the first part of a picture says nothing about how it begins.
            (&[0x41, 0x65, 0x67], false, false),
            (&[], false, false),
        ] {
            let picture = picture(units);
            assert_eq!(
                (is_key(&picture), has_sets(&picture)),
                (key, sets),
                "{units:x?}"
            );
        }
    }
}
