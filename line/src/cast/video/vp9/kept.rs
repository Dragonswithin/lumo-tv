// SPDX-License-Identifier: GPL-2.0-or-later
//! What the decoder keeps of a VP9 movie for later pictures, and how each picture asks for it.
//!
//! By the format there are eight places for finished pictures, and four sets of probabilities that a
//! decoder learns from them. Each picture names the places and the set that it needs. One that needs
//! nothing fills all places and makes all sets the usual ones again. The TV's decoder does less, and
//! it checks nothing:
//!
//! - After a picture that needs nothing, only the first three places have it. The others are empty.
//!   Whoever needs one of them gets some other memory.
//! - It has room for three sets. The fourth number leads to the one with which it works, and that
//!   belongs to the picture before. It then gives up a picture after 200 ms, and if the movie ends
//!   there, it never answers again. Only a new start of the TV helps then.
//! - The filter at the edges of the blocks has corrections. The usual ones are not all 0, but after
//!   a picture that needs nothing the decoder has only zeros. After others that make them the usual
//!   ones again, it still has the old ones. Whatever a picture names, it uses.
//!
//! So `Kept` follows a movie and writes other numbers into its pictures: a place that has the same
//! picture, or a set that is still free. This changes nothing on the screen. If there is no such
//! place or set, the movie ends with an error before the decoder gets the picture. The same goes for
//! sizes that the format does not allow.
//!
//! It also names all corrections in a picture that relies on those the decoder does not have. What
//! YouTube sends needs only this. Without it, each picture of such a movie is a little further from
//! the right one than the last, until one needs nothing: 0.8 steps of 255 on average after six
//! seconds. A picture that names only some of them stays as it is, and the next one names the rest.
use super::super::Code;
use super::{CORRECTIONS, Field, Head, Needs, Picture, Resets, Size};
use std::borrow::Cow;
use std::io::{Error, ErrorKind, Result};

/// The places that the decoder fills with a picture that needs nothing, one bit for each.
const FILLED: u8 = 0b111;
/// How many sets it has.
const SETS: u8 = 3;
/// Each side of a picture can be so many times longer or shorter than the one of a picture that it
/// needs.
const LONGER: u32 = 16;
const SHORTER: u32 = 2;
/// The corrections of the filter that the format has until a picture names others: for a block that
/// is made from no other picture, for one from each of the three that it can name, and for its
/// movement.
const USUAL: [i8; CORRECTIONS] = [1, 0, -1, -1, 0, 0];

/// A picture in one of the places.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Place {
    /// Its number in the movie.
    picture: u32,
    size: [u16; 2],
}

/// Everything here is as it will be when the decoder has read all it was given.
#[derive(Clone, Default)]
pub struct Kept {
    /// What the movie has in its places, and which of them the decoder has filled as well.
    places: [Option<Place>; 8],
    filled: u8,
    /// The decoder's set for each one of the movie, as soon as a picture has used it.
    sets: [Option<u8>; 4],
    /// The corrections of the filter that the movie means, and those that the decoder has.
    corrections: [[i8; CORRECTIONS]; 2],
    /// How many pictures there were, and the size of the last one.
    pictures: u32,
    size: Option<[u16; 2]>,
    /// Whether the last one is hidden.
    is_hidden: bool,
}

fn refused(why: impl Into<String>) -> Error {
    Error::new(ErrorKind::Unsupported, why.into())
}

fn is_missing() -> Error {
    Error::new(
        ErrorKind::InvalidData,
        "a picture needs one that never came",
    )
}

impl Kept {
    /// The bytes with which the decoder can show the next picture. There are none for one that only
    /// shows an earlier one again, see `stream`.
    pub fn fit<'a>(&mut self, picture: Picture<'a>) -> Result<Option<Cow<'a, [u8]>>> {
        self.follow::<true>(picture)
    }

    /// A Matroska timestamp must give one new visible picture. Check
    /// every hidden dependency too. Only Base may rewrite the bytes.
    /// On failure the state still corresponds to the preceding block.
    pub fn check_block(&mut self, message: &[u8]) -> Result<[u16; 2]> {
        let frames = super::split::<true>(message)?;
        let last = frames.len().checked_sub(1).ok_or(ErrorKind::InvalidData)?;
        if self.size.is_none() && !frames[0].is_key()? {
            return Err(ErrorKind::Unsupported.into());
        }
        let mut next = self.clone();
        for (i, frame) in frames.into_iter().enumerate() {
            if frame.is_shown() != (i == last) || frame.repeats().is_some() {
                return Err(ErrorKind::Unsupported.into());
            }
            next.follow::<false>(frame)?;
        }
        let size = next.size.ok_or(ErrorKind::InvalidData)?;
        *self = next;
        Ok(size)
    }

    fn follow<'a, const WRITE: bool>(
        &mut self,
        picture: Picture<'a>,
    ) -> Result<Option<Cow<'a, [u8]>>> {
        if let Some(place) = picture.repeats() {
            self.places[place].ok_or_else(is_missing)?;
            // The decoder uses the movements in a picture for the next one only if it was shown. So
            // one that is hidden and then shown by the next picture must not lose that one, or
            // everything after it would look wrong.
            return match self.is_hidden {
                true => Err(refused("the decoder cannot show a hidden picture later")),
                false => Ok(None),
            };
        }
        let head = picture.head()?;
        let size = self.size_of(&head)?;
        if Code::Vp9.rate(size).is_none() {
            return Err(refused(format!("{size:?} dots")));
        }
        let mut bytes = Cow::Borrowed(picture.bytes());
        let mut write = |field: Field, number: u8| {
            if WRITE && field.number != number {
                field.write(bytes.to_mut(), number);
            }
        };
        if let Needs::Pictures(needed) = head.needs {
            for field in needed {
                write(field, self.place(field.number, size)?);
            }
        }
        match head.resets {
            Resets::All => {
                self.sets = [Some(0), None, None, None];
                write(head.set, 0);
            }
            Resets::Nothing => write(head.set, self.set(head.set.number)?),
            // The decoder resets all of them.
            Resets::Partly => {
                return Err(refused("the decoder forgets what the movie still needs"));
            }
        }
        let [meant, known] = &mut self.corrections;
        if head.resets == Resets::All {
            *meant = USUAL;
        }
        if head.needs == Needs::Nothing {
            *known = [0; CORRECTIONS];
        }
        if let Some(corrections) = &head.corrections {
            (*meant, *known) = (corrections.after(*meant), corrections.after(*known));
            if meant != known && !corrections.are_named() {
                if WRITE {
                    corrections.name(bytes.to_mut(), *meant);
                }
                *known = *meant;
            }
        }
        let place = Place {
            picture: self.pictures,
            size,
        };
        for (i, kept) in self.places.iter_mut().enumerate() {
            if head.stays >> i & 1 != 0 {
                *kept = Some(place);
            }
        }
        self.filled = match head.needs {
            Needs::Nothing => FILLED,
            _ => self.filled | head.stays,
        };
        self.pictures = self.pictures.wrapping_add(1);
        self.size = Some(size);
        self.is_hidden = !picture.is_shown();
        Ok(Some(bytes))
    }

    /// The size of the last picture.
    pub fn size(&self) -> Option<[u16; 2]> {
        self.size
    }

    fn size_of(&self, head: &Head) -> Result<[u16; 2]> {
        match (&head.size, &head.needs) {
            (Size::Own(size), _) => Ok(*size),
            (Size::Same(i), Needs::Pictures(needed)) => {
                let place = self.places[usize::from(needed[*i].number)];
                Ok(place.ok_or_else(is_missing)?.size)
            }
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    /// Where the decoder has the picture that is in this place of the movie. A picture of `size`
    /// needs it.
    fn place(&self, number: u8, size: [u16; 2]) -> Result<u8> {
        let wanted = self.places[usize::from(number)].ok_or_else(is_missing)?;
        let is_allowed = |(new, old): (u16, u16)| {
            let [new, old] = [new, old].map(u32::from);
            new * SHORTER >= old && new <= old * LONGER
        };
        if !size.into_iter().zip(wanted.size).all(is_allowed) {
            let sizes = format!("{size:?} dots after {:?}", wanted.size);
            return Err(refused(sizes));
        }
        let has = |place: &u8| {
            self.filled >> place & 1 != 0 && self.places[usize::from(*place)] == Some(wanted)
        };
        let place = [number].into_iter().chain(0..8).find(has);
        place.ok_or_else(|| refused("the decoder has not kept a picture that is needed"))
    }

    /// The decoder's set for this one of the movie.
    fn set(&mut self, number: u8) -> Result<u8> {
        let own = usize::from(number);
        if let Some(set) = self.sets[own] {
            return Ok(set);
        }
        let is_free = |set: &u8| *set < SETS && !self.sets.contains(&Some(*set));
        let set = [number].into_iter().chain((0..SETS).rev()).find(is_free);
        let set = set
            .ok_or_else(|| refused("the movie needs more probabilities than there is room for"))?;
        self.sets[own] = Some(set);
        Ok(set)
    }
}

#[cfg(test)]
mod tests {
    use super::super::pictures;
    use super::super::samples::{Later, filter, key, key_with};
    use super::*;

    const SIZE: [u16; 2] = [1920, 1080];

    #[test]
    fn a_file_and_the_decoder_follow_the_same_references() {
        use super::super::samples::message;
        let mut file = Kept::default();
        let mut decoder = Kept::default();
        let start = key(SIZE);
        let hidden = Later {
            is_shown: false,
            ..later([7; 3], 2, 2)
        }
        .bytes();
        let pair = message(&[&hidden, &later([1; 3], 4, 3).bytes()]);
        for bytes in [start, pair, later([2; 3], 1, 3).bytes()] {
            let original = bytes.clone();
            assert_eq!(file.check_block(&bytes).unwrap(), SIZE);
            assert_eq!(bytes, original);
            for frame in pictures(&bytes).unwrap() {
                decoder.fit(frame).unwrap().unwrap();
            }
            assert_eq!(file.size, decoder.size);
            assert_eq!(file.filled, decoder.filled);
            assert_eq!(file.sets, decoder.sets);
            assert_eq!(file.corrections, decoder.corrections);
            assert!(file.places == decoder.places);
        }
    }

    #[test]
    fn a_file_separates_bad_data_from_a_needed_conversion() {
        use super::super::samples::message;
        let mut file = Kept::default();
        let first = key(SIZE);
        let wrong = key([3842, 2160]);
        for block in [
            message(&[&first, &first]),
            later([0; 3], 1, 0).bytes(),
            wrong.clone(),
            vec![0x92],
        ] {
            assert_eq!(
                file.check_block(&block).unwrap_err().kind(),
                ErrorKind::Unsupported
            );
            assert_eq!(file.size(), None);
        }
        for broken in [vec![], vec![0x82], message(&[&[]])] {
            assert_eq!(
                file.check_block(&broken).unwrap_err().kind(),
                ErrorKind::InvalidData
            );
        }
        file.check_block(&first).unwrap();
        let mut hidden = key([320, 180]);
        hidden[0] &= !2;
        assert!(file.check_block(&message(&[&hidden, &wrong])).is_err());
        assert_eq!(file.size(), Some(SIZE));
        assert_eq!(
            file.check_block(&[0x8b]).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
    }

    /// A movie that has just begun.
    fn begun() -> Kept {
        let mut kept = Kept::default();
        assert_eq!(put(&mut kept, &key(SIZE)).unwrap(), None);
        kept
    }

    /// What the decoder gets instead of a picture, if anything.
    fn put(kept: &mut Kept, picture: &[u8]) -> Result<Option<Vec<u8>>> {
        let bytes = kept.fit(pictures(picture)?[0])?.expect("it is no repeat");
        Ok(match bytes {
            Cow::Borrowed(bytes) => {
                assert_eq!(bytes, picture);
                None
            }
            Cow::Owned(bytes) => Some(bytes),
        })
    }

    fn later(needs: [u32; 3], stays: u32, set: u32) -> Later {
        Later {
            needs,
            stays,
            set,
            ..Default::default()
        }
    }

    #[test]
    fn a_movie_that_uses_what_the_decoder_has_stays_as_it_is() {
        let mut kept = begun();
        for (needs, stays, set) in [
            ([0, 1, 2], 0b100, 1),
            ([0, 1, 2], 0b001, 2),
            ([2, 2, 1], 0b1000_0010, 0),
            ([7, 0, 1], 0, 1),
        ] {
            let bytes = later(needs, stays, set).bytes();
            assert_eq!(put(&mut kept, &bytes).unwrap(), None);
        }
        assert_eq!(put(&mut kept, &key([640, 360])).unwrap(), None);
        assert_eq!(kept.size(), Some([640, 360]));
    }

    #[test]
    fn a_place_that_the_decoder_left_empty_becomes_one_with_the_same_picture() {
        let mut kept = begun();
        let mut goes_as = |needs, stays, instead: [u32; 3]| {
            let bytes = put(&mut kept, &later(needs, stays, 0).bytes()).unwrap();
            let expected = (needs != instead).then(|| later(instead, stays, 0).bytes());
            assert_eq!(bytes, expected, "{needs:?}");
        };
        goes_as([0, 5, 7], 0b1, [0, 0, 0]);
        // The first place has another picture now, but the movie still means the old one.
        goes_as([0, 5, 7], 0b10_0000, [0, 1, 1]);
        // The sixth has got one of its own. It is not the one in the eighth.
        goes_as([5, 7, 1], 0b10, [5, 1, 1]);
        goes_as([7, 1, 5], 0b100, [2, 1, 5]);
        // Nothing of the first picture is left in the decoder.
        let error = put(&mut kept, &later([0, 1, 7], 1, 0).bytes()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        // The next one that needs nothing fills them all again.
        assert_eq!(put(&mut kept, &key(SIZE)).unwrap(), None);
        let bytes = put(&mut kept, &later([0, 1, 7], 1, 0).bytes()).unwrap();
        assert_eq!(bytes, Some(later([0, 1, 0], 1, 0).bytes()));
    }

    #[test]
    fn the_fourth_set_becomes_one_that_nobody_uses() {
        let mut kept = begun();
        let goes_as = |kept: &mut Kept, set, instead| {
            let bytes = put(kept, &later([0; 3], 1, set).bytes()).unwrap();
            let expected = (set != instead).then(|| later([0; 3], 1, instead).bytes());
            assert_eq!(bytes, expected, "{set}");
        };
        for (set, instead) in [(3, 2), (0, 0), (1, 1), (3, 2)] {
            goes_as(&mut kept, set, instead);
        }
        // All of them are in use now.
        let mut full = kept.clone();
        let error = put(&mut full, &later([0; 3], 1, 2).bytes()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        // One that needs nothing, or that does not trust the net, makes them the usual ones.
        let careful = |set| {
            let is_careful = true;
            let picture = later([0; 3], 1, set);
            Later {
                is_careful,
                ..picture
            }
            .bytes()
        };
        for (picture, bytes) in [
            (key(SIZE), None),
            (careful(0), None),
            (careful(3), Some(careful(0))),
        ] {
            let mut kept = kept.clone();
            assert_eq!(put(&mut kept, &picture).unwrap(), bytes);
            for (set, instead) in [(2, 2), (3, 1), (0, 0), (2, 2), (3, 1)] {
                goes_as(&mut kept, set, instead);
            }
        }
    }

    /// A picture that names these corrections, or none at all.
    fn first(named: Option<[Option<i8>; CORRECTIONS]>) -> Vec<u8> {
        key_with(SIZE, &filter(named))
    }

    fn next(is_careful: bool, named: Option<[Option<i8>; CORRECTIONS]>) -> Vec<u8> {
        Later {
            is_careful,
            next: filter(named),
            ..Default::default()
        }
        .bytes()
    }

    #[test]
    fn a_picture_that_relies_on_the_usual_corrections_names_them() {
        let usual = Some(USUAL.map(Some));
        let mut kept = Kept::default();
        for _ in 0..2 {
            // As YouTube has it. It is six bytes longer then, and the later ones stay.
            let bytes = put(&mut kept, &first(None)).unwrap().unwrap();
            assert_eq!(bytes, first(usual));
            assert_eq!(bytes.len(), first(None).len() + 6);
            for _ in 0..3 {
                assert_eq!(put(&mut kept, &next(false, None)).unwrap(), None);
            }
        }
        // As libvpx has it: a zero stays unnamed.
        let mut kept = Kept::default();
        let named = [Some(1), None, Some(-1), Some(-1), None, None];
        assert_eq!(put(&mut kept, &first(Some(named))).unwrap(), None);
        assert_eq!(put(&mut kept, &next(false, None)).unwrap(), None);
        // This one has others, and all after it.
        let named = [Some(9), None, None, None, None, Some(-9)];
        assert_eq!(put(&mut kept, &next(false, Some(named))).unwrap(), None);
        assert_eq!(put(&mut kept, &next(false, None)).unwrap(), None);
        // One that does not trust the net goes back to the usual ones, but not in the decoder.
        let bytes = put(&mut kept, &next(true, None)).unwrap();
        assert_eq!(bytes, Some(next(true, usual)));
        assert_eq!(put(&mut kept, &next(true, None)).unwrap(), None);
    }

    #[test]
    fn corrections_that_were_not_named_in_time_are_named_in_the_next_picture() {
        // The first one has none at all, or it names only one.
        let one = [None, None, None, Some(5), None, None];
        let rest = [1, 0, -1, 5, 0, 0].map(Some);
        for (first, all) in [(key(SIZE), USUAL.map(Some)), (first(Some(one)), rest)] {
            let mut kept = Kept::default();
            assert_eq!(put(&mut kept, &first).unwrap(), None);
            // Still none, so nothing is wrong.
            assert_eq!(put(&mut kept, &later([0; 3], 1, 0).bytes()).unwrap(), None);
            let bytes = put(&mut kept, &next(false, None)).unwrap();
            assert_eq!(bytes, Some(next(false, Some(all))));
            assert_eq!(put(&mut kept, &next(false, None)).unwrap(), None);
        }
    }

    #[test]
    fn a_picture_only_needs_what_has_come_and_sizes_that_fit() {
        let mut kept = Kept::default();
        for picture in [later([0; 3], 1, 0).bytes(), vec![0x88]] {
            let error = kept.fit(pictures(&picture).unwrap()[0]).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidData);
        }
        for (size, is_allowed) in [
            ([960, 540], true),
            ([959, 540], false),
            ([960, 539], false),
            ([3840, 2160], true),
            // More than the decoder has room for.
            ([3842, 2160], false),
        ] {
            let mut kept = begun();
            let bytes = Later {
                size: Some(size),
                ..later([0, 1, 2], 1, 0)
            }
            .bytes();
            assert_eq!(put(&mut kept, &bytes).is_ok(), is_allowed, "{size:?}");
            let kept = kept.size();
            assert_eq!(kept, Some(if is_allowed { size } else { SIZE }));
        }
        let mut kept = Kept::default();
        put(&mut kept, &key([140, 140])).unwrap();
        for (size, is_allowed) in [([2241, 140], false), ([2240, 2160], true)] {
            let bytes = Later {
                size: Some(size),
                ..later([0, 1, 2], 1, 0)
            }
            .bytes();
            assert_eq!(put(&mut kept, &bytes).is_ok(), is_allowed, "{size:?}");
        }
        for size in [[4096, 2160], [1440, 2560], [256, 106]] {
            assert!(put(&mut kept, &key(size)).is_err());
        }
    }

    #[test]
    fn one_that_shows_an_earlier_one_never_follows_a_hidden_one() {
        let mut kept = begun();
        let repeat = [0x8b];
        let repeat = pictures(&repeat).unwrap()[0];
        assert_eq!(kept.fit(repeat).unwrap(), None);
        let hidden = Later {
            is_shown: false,
            ..later([0; 3], 1, 0)
        };
        put(&mut kept, &hidden.bytes()).unwrap();
        let error = kept.fit(repeat).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        put(&mut kept, &later([0; 3], 1, 0).bytes()).unwrap();
        assert_eq!(kept.fit(repeat).unwrap(), None);
    }
}
