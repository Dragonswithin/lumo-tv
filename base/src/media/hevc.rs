// SPDX-License-Identifier: GPL-2.0-or-later
//! What the player looks for inside a compressed picture of an HEVC movie.
//!
//! The receiver sends each picture as a whole: some units, each behind a start code, whose first byte
//! says what it is. That byte is enough here.
//!
//! A movie can begin at any key picture, also after a seek. In many streams some pictures come after
//! a key picture and are shown before it. They may be made from pictures on both sides of it. When
//! the movie begins with this key picture, nobody has the ones before it. The standard says that
//! such pictures are not shown, and no decoder has to be able to read them.
use std::ops::RangeInclusive;

/// The units that carry a part of a picture. The others come before it and describe it.
const SLICES: RangeInclusive<u8> = 0..=31;
/// The pictures that may lean on others from before their key picture.
const LEANING: RangeInclusive<u8> = 8..=9;
/// The key pictures. With the first kinds of them, a stream says that it was cut there.
const KEYS: RangeInclusive<u8> = 16..=23;
const CUTS: RangeInclusive<u8> = 16..=18;

/// What came before the last key picture.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Entry {
    /// Nothing that the decoder has.
    is_open: bool,
}

impl Entry {
    /// Whether this picture leans on others that the decoder never had. `is_first` says that no
    /// picture of the movie has gone into it. A picture for which there was no room yet can come here
    /// again.
    pub fn misses(&mut self, picture: &[u8], is_first: bool) -> bool {
        let Some(kind) = kind(picture) else {
            return false;
        };
        if KEYS.contains(&kind) {
            self.is_open = is_first || CUTS.contains(&kind);
        }
        self.is_open && LEANING.contains(&kind)
    }
}

/// A message containing only parameters does not establish a change
/// in the kind of image that the decoder will have to display.
pub(super) fn has_slice(picture: &[u8]) -> bool {
    kind(picture).is_some()
}

/// The kind of a picture is that of its slices, which all have the same one.
fn kind(picture: &[u8]) -> Option<u8> {
    picture
        .windows(4)
        .filter(|bytes| bytes.starts_with(&[0, 0, 1]))
        .map(|unit| unit[3] >> 1 & 63)
        .find(|kind| SLICES.contains(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture whose slices are of this kind. A key picture has its three sets of numbers with it.
    fn picture(kind: u8) -> Vec<u8> {
        let sets: &[u8] = if KEYS.contains(&kind) {
            &[32, 33, 34]
        } else {
            &[]
        };
        let mut data = Vec::new();
        for kind in [35].iter().chain(sets).chain(&[39, kind, kind]) {
            data.extend([0, 0, 0, 1, kind << 1, 1, 0xaf, 0, 0, 3, 1]);
        }
        data
    }

    /// Which of these kinds are left out when a movie begins with the first one.
    fn left_out(kinds: &[u8]) -> Vec<usize> {
        let mut entry = Entry::default();
        let mut gone_in = 0;
        let mut out = Vec::new();
        for (i, kind) in kinds.iter().enumerate() {
            let is_first = gone_in == 0;
            let misses = entry.misses(&picture(*kind), is_first);
            // There was no room for it, so it comes again.
            assert_eq!(entry.misses(&picture(*kind), is_first), misses);
            match misses {
                true => out.push(i),
                false => gone_in += 1,
            }
        }
        out
    }

    #[test]
    fn only_what_leans_over_the_first_key_picture_is_left_out() {
        // The order of x265: a key picture, four that are shown before it, and then the usual ones.
        // Before the second key picture everything is there.
        assert_eq!(
            left_out(&[21, 9, 8, 8, 8, 1, 0, 0, 21, 9, 8, 1]),
            [1, 2, 3, 4]
        );
        // Pictures before a key picture that need nothing else, and one that nothing leans over.
        assert_eq!(left_out(&[21, 7, 6, 1]), [0; 0]);
        assert_eq!(left_out(&[19, 1, 0, 1, 20, 1]), [0; 0]);
    }

    #[test]
    fn a_stream_that_was_cut_begins_again_there() {
        assert_eq!(left_out(&[19, 1, 16, 9, 8, 1, 21, 9]), [3, 4]);
    }

    #[test]
    fn what_nobody_can_know_goes_to_the_decoder() {
        // The movie does not begin with a key picture.
        assert_eq!(left_out(&[1, 9, 8]), [0; 0]);
        let mut entry = Entry::default();
        for data in [
            &[][..],
            &[0, 0, 1],
            &[0, 0, 1, 39 << 1, 1],
            &[9 << 1, 1, 0, 0],
        ] {
            assert!(!entry.misses(data, true), "{data:x?}");
        }
    }
}
