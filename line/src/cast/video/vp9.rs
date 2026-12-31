// SPDX-License-Identifier: GPL-2.0-or-later
//! VP9 uncompressed headers and the decoder limits shared by Player and Base.
//!
//! One message can hold several pictures: hidden ones that later pictures need, and at the end one
//! that is shown. Their lengths are in an index behind the last one. A picture of a single byte
//! can also say "show an earlier one again". Every other picture begins with a head that says what
//! it needs from before it and what it leaves for later ones. The public "VP9 Bitstream & Decoding
//! Process Specification" describes all of this, in its parts about the uncompressed header and, in
//! annex B, about superframes. The TV's decoder knows profile 0 only, so everything else is an
//! error.
//!
//! Nothing here decodes anything, and nothing trusts a number from the net. `stream` takes messages
//! apart with this, and `kept` compares the heads with what the decoder has.
mod kept;
pub use kept::Kept;
use std::io::{ErrorKind, Result};

/// The bits of the first byte: what every picture of profile 0 begins with, whether it shows an
/// earlier one, needs others, or is shown. For one that shows an earlier one, the last three are
/// the place of that.
const FORM: u8 = 0b1111_0000;
const PROFILE_0: u8 = 0b1000_0000;
const REPEAT: u8 = 0b1000;
const PLACE: u8 = 0b111;
const SHOWN: u8 = 0b10;
/// As many bits of the first byte come before the ones about others.
const BEFORE: usize = 5;
/// These bytes follow in a picture that needs no other one.
const ALONE: u32 = 0x49_83_42;
/// Red, green and blue, which only other profiles have.
const RGB: u32 = 7;
/// A later picture names up to three earlier ones, by their places.
const NEEDED: usize = 3;
/// The filter at the edges of the blocks has four corrections by what a block is made from, and two
/// by how it moves.
const CORRECTIONS: usize = 6;

/// One picture, without the others of its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture<'a>(&'a [u8]);

/// A number in a head, and its first bit there. The decoder may need another one instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Field {
    pub number: u8,
    at: usize,
    bits: usize,
}

/// What a picture says about itself, about earlier ones and for later ones.
#[derive(Debug, PartialEq, Eq)]
struct Head {
    pub needs: Needs,
    pub size: Size,
    /// One bit for each of the eight places in which it stays for later pictures.
    pub stays: u8,
    /// Which of the four sets of probabilities it begins with, if they are not reset.
    pub set: Field,
    pub resets: Resets,
    /// None if its filter uses no corrections.
    pub corrections: Option<Corrections>,
}

/// The corrections that a picture names. Any other one is as it was before.
#[derive(Debug, PartialEq, Eq)]
struct Corrections {
    /// Whether it names any at all.
    are_named: Field,
    values: [Option<i8>; CORRECTIONS],
}

/// The earlier pictures that a picture needs.
#[derive(Debug, PartialEq, Eq)]
enum Needs {
    /// None, and no later picture needs one from before this. A movie begins like that.
    Nothing,
    /// None, but later ones may.
    NoPicture,
    Pictures([Field; NEEDED]),
}

#[derive(Debug, PartialEq, Eq)]
enum Size {
    Own([u16; 2]),
    /// That of one of the pictures that it needs.
    Same(usize),
}

/// Which sets of probabilities are the usual ones again before a picture. It then begins with the
/// first of them, whatever it says. The corrections are the usual ones again as well, unless it is
/// `Nothing`.
#[derive(Debug, PartialEq, Eq)]
enum Resets {
    All,
    Nothing,
    /// Not all of them, though it needs no other picture.
    Partly,
}

/// Reads one number after the other from the first bytes of a picture.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, bits: usize) -> Result<u32> {
        let mut number = 0;
        for at in self.at..self.at + bits {
            let byte = self.bytes.get(at / 8).ok_or(ErrorKind::InvalidData)?;
            number = number << 1 | u32::from(byte >> (7 - at % 8) & 1);
        }
        self.at += bits;
        Ok(number)
    }

    fn flag(&mut self) -> Result<bool> {
        Ok(self.take(1)? != 0)
    }

    /// Up to eight bits.
    fn field(&mut self, bits: usize) -> Result<Field> {
        let at = self.at;
        let number = self.take(bits)? as u8;
        Ok(Field { number, at, bits })
    }

    fn corrections(&mut self) -> Result<Corrections> {
        let are_named = self.field(1)?;
        let mut values = [None; CORRECTIONS];
        for value in values.iter_mut().filter(|_| are_named.number != 0) {
            if self.flag()? {
                let size = self.take(6)? as i8;
                *value = Some(if self.flag()? { -size } else { size });
            }
        }
        Ok(Corrections { are_named, values })
    }

    fn alone(&mut self) -> Result<()> {
        match self.take(24)? {
            ALONE => Ok(()),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    /// The width and the height. They are written less one.
    fn size(&mut self) -> Result<[u16; 2]> {
        let [width, height] = [self.take(16)?, self.take(16)?].map(|side| u16::try_from(side + 1));
        match (width, height) {
            (Ok(width), Ok(height)) => Ok([width, height]),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    /// How large it is meant to be on a screen says nothing to the decoder.
    fn skip_wish(&mut self) -> Result<()> {
        if self.flag()? {
            self.take(32)?;
        }
        Ok(())
    }
}

impl Field {
    /// Put another number there. These have to be the bytes of the same picture.
    pub fn write(&self, picture: &mut [u8], number: u8) {
        for i in 0..self.bits {
            let at = self.at + i;
            let bit = number >> (self.bits - 1 - i) & 1;
            let byte = &mut picture[at / 8];
            *byte = *byte & !(0x80 >> (at % 8)) | bit << (7 - at % 8);
        }
    }
}

impl Corrections {
    pub fn are_named(&self) -> bool {
        self.are_named.number != 0
    }

    /// Those that count from this picture on.
    pub fn after(&self, before: [i8; CORRECTIONS]) -> [i8; CORRECTIONS] {
        std::array::from_fn(|i| self.values[i].unwrap_or(before[i]))
    }

    /// Name all of them in a picture that names none. Each one takes eight bits, so what follows
    /// moves by whole bytes, and nobody has to understand it.
    pub fn name(&self, picture: &mut Vec<u8>, values: [i8; CORRECTIONS]) {
        let first = self.are_named.at + 1;
        // The bits around the new ones can share a byte with them. So that byte is now in front of
        // them and behind them.
        let shared = picture[first / 8];
        picture.splice(first / 8..first / 8, [shared; CORRECTIONS]);
        self.are_named.write(picture, 1);
        for (i, value) in values.into_iter().enumerate() {
            let (number, at) = (0, first + 8 * i);
            let field = Field {
                number,
                at,
                bits: 8,
            };
            field.write(
                picture,
                0x80 | value.unsigned_abs() << 1 | u8::from(value < 0),
            );
        }
    }
}

impl<'a> Picture<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self> {
        match bytes.first() {
            Some(first) if first & FORM == PROFILE_0 => Ok(Self(bytes)),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    pub fn bytes(self) -> &'a [u8] {
        self.0
    }

    /// The place of an earlier picture, if this only shows that one again.
    pub fn repeats(self) -> Option<usize> {
        let first = self.0[0];
        (first & REPEAT != 0).then_some(usize::from(first & PLACE))
    }

    pub fn is_shown(self) -> bool {
        self.0[0] & (REPEAT | SHOWN) != 0
    }

    /// Can this picture begin a fresh decode?
    pub fn is_key(self) -> Result<bool> {
        Ok(self.head()?.needs == Needs::Nothing)
    }

    /// Its width and height in the decoder, unless they are those of an earlier picture.
    pub fn size(self) -> Option<[u16; 2]> {
        match self.head().ok()?.size {
            Size::Own(size) => Some(size),
            Size::Same(_) => None,
        }
    }

    /// What it says before its compressed bytes. One that only shows an earlier picture has no head.
    fn head(self) -> Result<Head> {
        if self.repeats().is_some() {
            return Err(ErrorKind::InvalidData.into());
        }
        let bits = &mut Bits {
            bytes: self.0,
            at: BEFORE,
        };
        let [needs_others, is_shown] = [bits.flag()?, bits.flag()?];
        // Made for a net that loses pictures, so this one does not trust anything learned before.
        let is_careful = bits.flag()?;
        let (needs, size, stays, resets);
        if !needs_others {
            bits.alone()?;
            if bits.take(3)? == RGB {
                return Err(ErrorKind::InvalidData.into());
            }
            // Whether the colors use all numbers of a byte.
            bits.flag()?;
            size = Size::Own(bits.size()?);
            bits.skip_wish()?;
            (needs, stays, resets) = (Needs::Nothing, 0xff, Resets::All);
        } else {
            let is_alone = !is_shown && bits.flag()?;
            let kind = if is_careful { 0 } else { bits.take(2)? };
            resets = match kind {
                _ if is_careful => Resets::All,
                3 if is_alone => Resets::All,
                _ if is_alone => Resets::Partly,
                _ => Resets::Nothing,
            };
            if is_alone {
                bits.alone()?;
                stays = bits.take(8)? as u8;
                size = Size::Own(bits.size()?);
                bits.skip_wish()?;
                needs = Needs::NoPicture;
            } else {
                stays = bits.take(8)? as u8;
                let mut place = || {
                    let place = bits.field(3)?;
                    // Whether that one is later on the screen.
                    bits.flag()?;
                    Result::Ok(place)
                };
                needs = Needs::Pictures([place()?, place()?, place()?]);
                let mut same = None;
                for i in 0..NEEDED {
                    if same.is_none() && bits.flag()? {
                        same = Some(i);
                    }
                }
                size = match same {
                    Some(i) => Size::Same(i),
                    None => Size::Own(bits.size()?),
                };
                bits.skip_wish()?;
                // How exact its movements are, and with which filter, unless each block says so.
                bits.flag()?;
                if !bits.flag()? {
                    bits.take(2)?;
                }
            }
        }
        if !is_careful {
            // Whether it leaves what it has learned, and when.
            bits.take(2)?;
        }
        let set = bits.field(2)?;
        // How strong the filter is, and how sharp an edge can be before it leaves it alone.
        bits.take(9)?;
        let corrections = bits.flag()?.then(|| bits.corrections()).transpose()?;
        // How coarse the picture is. It is always there, and `Corrections::name` counts on that.
        bits.take(8)?;
        Ok(Head {
            needs,
            size,
            stays,
            set,
            resets,
            corrections,
        })
    }
}

/// The pictures in a message, in their order.
pub fn pictures(message: &[u8]) -> Result<Vec<Picture<'_>>> {
    split::<false>(message)
}

// The file reader can request conversion of another profile. Base
// still treats any unexpected profile at the decoder as invalid data.
fn split<const FILE: bool>(message: &[u8]) -> Result<Vec<Picture<'_>>> {
    fn read<const FILE: bool>(bytes: &[u8]) -> Result<Picture<'_>> {
        if FILE
            && bytes
                .first()
                .is_some_and(|b| b >> 6 == 2 && b & FORM != PROFILE_0)
        {
            return Err(ErrorKind::Unsupported.into());
        }
        Picture::new(bytes)
    }
    let Some((pictures, index)) = index(message) else {
        return Ok(vec![read::<FILE>(message)?]);
    };
    let mut rest = pictures;
    let mut all = Vec::with_capacity(index.len());
    for length in index {
        let one = rest.split_off(..length).ok_or(ErrorKind::InvalidData)?;
        // An encoder can leave a picture out this way.
        if !one.is_empty() {
            all.push(read::<FILE>(one)?);
        }
    }
    if FILE && !rest.is_empty() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(all)
}

/// Whether the index of a message also names pictures without bytes.
pub fn has_gaps(message: &[u8]) -> bool {
    index(message).is_some_and(|(_, lengths)| lengths.contains(&0))
}

/// The bytes before the index of a message, and the lengths in it. It begins and ends with the
/// same byte, which says how many there are and how many bytes each one has.
fn index(message: &[u8]) -> Option<(&[u8], Vec<usize>)> {
    let &mark = message.last()?;
    let [count, width] = [mark & 7, mark >> 3 & 3].map(|less| usize::from(less) + 1);
    let start = message.len().checked_sub(count * width + 2)?;
    if mark >> 5 != 0b110 || message[start] != mark {
        return None;
    }
    let lengths = message[start + 1..message.len() - 1].chunks_exact(width);
    let whole = |bytes: &[u8]| bytes.iter().rev().fold(0, |n, &b| n << 8 | usize::from(b));
    Some((&message[..start], lengths.map(whole).collect()))
}

#[cfg(any(test, feature = "dice"))]
pub mod samples {
    use super::*;

    /// Numbers one after the other, each with so many bits, and some bytes behind them.
    pub(super) fn packed(numbers: &[(u32, usize)]) -> Vec<u8> {
        let bits = |&(number, bits): &(u32, usize)| (0..bits).rev().map(move |i| number >> i & 1);
        let bits: Vec<_> = numbers.iter().flat_map(bits).collect();
        let byte = |bits: &[u32]| (0..8).fold(0, |n, i| n << 1 | *bits.get(i).unwrap_or(&0) as u8);
        bits.chunks(8).map(byte).chain([1, 2, 3]).collect()
    }

    fn size([width, height]: [u16; 2]) -> [(u32, usize); 2] {
        [width, height].map(|side| (u32::from(side) - 1, 16))
    }

    /// A picture that needs no other one.
    pub fn key(size: [u16; 2]) -> Vec<u8> {
        key_with(size, &[])
    }

    /// The same with what its head says next.
    pub fn key_with(size: [u16; 2], next: &[(u32, usize)]) -> Vec<u8> {
        let first = [(0b1000_0010, 8), (ALONE, 24), (2, 3), (0, 1)];
        let last = [(0, 1), (0b10, 2), (0, 2)];
        packed(&[&first[..], &self::size(size), &last, next].concat())
    }

    /// The part of a head about the filter, with corrections, and what comes behind it.
    pub fn filter(named: Option<[Option<i8>; CORRECTIONS]>) -> Vec<(u32, usize)> {
        let mut all = vec![(35, 6), (5, 3), (1, 1), (named.is_some().into(), 1)];
        for value in named.into_iter().flatten() {
            all.push((value.is_some().into(), 1));
            all.extend(value.map(|value| (value.unsigned_abs().into(), 6)));
            all.extend(value.map(|value| ((value < 0).into(), 1)));
        }
        all.extend([(116, 8), (0, 4), (0x2d_35, 16)]);
        all
    }

    /// One that needs others, all with their places, their size and the set that it begins with.
    pub struct Later {
        pub is_shown: bool,
        pub is_careful: bool,
        pub needs: [u32; NEEDED],
        pub size: Option<[u16; 2]>,
        pub stays: u32,
        pub set: u32,
        /// What its head says after that.
        pub next: Vec<(u32, usize)>,
    }

    impl Default for Later {
        /// As most of them are.
        fn default() -> Self {
            Self {
                is_shown: true,
                is_careful: false,
                needs: [0, 1, 2],
                size: None,
                stays: 1,
                set: 0,
                next: Vec::new(),
            }
        }
    }

    impl Later {
        pub fn bytes(&self) -> Vec<u8> {
            let flag = |is_set: bool| (u32::from(is_set), 1);
            let mut all = vec![(0b10_0001, 6), flag(self.is_shown), flag(self.is_careful)];
            all.extend((!self.is_shown).then_some((0, 1)));
            all.extend((!self.is_careful).then_some((0, 2)));
            all.push((self.stays, 8));
            all.extend(self.needs.iter().flat_map(|place| [(*place, 3), (0, 1)]));
            match self.size {
                // As large as the second one.
                None => all.push((0b01, 2)),
                Some(size) => all.extend([(0, 3)].into_iter().chain(self::size(size))),
            }
            // Another size on the screen, and one filter for all blocks.
            all.extend([(1, 1), (0x0123_4567, 32), (1, 1), (0, 1), (2, 2)]);
            all.extend((!self.is_careful).then_some((0b10, 2)));
            all.push((self.set, 2));
            all.extend(&self.next);
            packed(&all)
        }
    }

    /// One that needs others, shown or hidden, with any length from 11 bytes on.
    pub fn later(is_shown: bool, length: usize) -> Vec<u8> {
        let mut bytes = Later {
            is_shown,
            ..Default::default()
        }
        .bytes();
        bytes.resize(length, 7);
        bytes
    }

    /// Several pictures in one message.
    pub fn message(pictures: &[&[u8]]) -> Vec<u8> {
        let mark = 0b1100_1000 | (pictures.len() - 1) as u8;
        let mut bytes = pictures.concat();
        bytes.push(mark);
        for picture in pictures {
            bytes.extend((picture.len() as u16).to_le_bytes());
        }
        bytes.push(mark);
        bytes
    }
}
#[cfg(test)]
mod tests {
    use super::samples::*;
    use super::*;

    fn head(bytes: &[u8]) -> Result<Head> {
        Picture::new(bytes)?.head()
    }

    #[test]
    fn a_picture_that_needs_nothing_says_its_size_and_stays_everywhere() {
        for size in [[3840, 2160], [1920, 1080], [1, 1], [854, 480]] {
            let bytes = key(size);
            let [picture] = pictures(&bytes).unwrap()[..] else {
                panic!("one picture")
            };
            assert!(picture.is_shown() && picture.repeats().is_none());
            assert_eq!(picture.bytes(), bytes);
            let head = picture.head().unwrap();
            assert_eq!((head.needs, head.size), (Needs::Nothing, Size::Own(size)));
            assert_eq!((head.stays, head.resets), (0xff, Resets::All));
        }
        // Too short, a side of 65536, other colors, and no picture of this code.
        let bytes = key([1920, 1080]);
        assert!(head(&bytes[..8]).is_err());
        for (at, byte) in [(1, 0x48), (4, 0b1110_0000)] {
            let mut other = bytes.clone();
            other[at] = byte;
            assert!(head(&other).is_err());
        }
        let long = [(0b1000_0010, 8), (ALONE, 24), (0, 4), (0xffff, 16)];
        assert!(head(&packed(&[&long[..], &[(0, 32)]].concat())).is_err());
    }

    #[test]
    fn a_later_picture_names_others_and_a_set_and_both_can_be_replaced() {
        let numbers = |head: &Head| match &head.needs {
            Needs::Pictures(needed) => needed.map(|field| field.number),
            _ => panic!("it needs three"),
        };
        for (is_shown, is_careful, size) in [
            (true, false, None),
            (false, false, Some([640, 360])),
            (true, true, Some([1, 2160])),
            (false, true, None),
        ] {
            let later = |needs, set| Later {
                is_shown,
                is_careful,
                needs,
                size,
                stays: 0b1010_0001,
                set,
                next: Vec::new(),
            };
            let mut bytes = later([7, 2, 5], 3).bytes();
            assert_eq!(Picture::new(&bytes).unwrap().is_shown(), is_shown);
            let head = self::head(&bytes).unwrap();
            assert_eq!((numbers(&head), head.set.number), ([7, 2, 5], 3));
            assert_eq!(head.stays, 0b1010_0001);
            assert_eq!(head.size, size.map_or(Size::Same(1), Size::Own));
            let resets = if is_careful {
                Resets::All
            } else {
                Resets::Nothing
            };
            assert_eq!(head.resets, resets);
            // Only the numbers change.
            let Needs::Pictures(needed) = head.needs else {
                unreachable!()
            };
            for (field, number) in needed.into_iter().chain([head.set]).zip([0, 6, 1, 2]) {
                field.write(&mut bytes, number);
            }
            assert_eq!(bytes, later([0, 6, 1], 2).bytes());
        }
    }

    #[test]
    fn a_hidden_picture_can_need_no_other_one_and_leave_the_rest_alone() {
        for (careful, reset, resets) in [
            (0, 0, Resets::Partly),
            (0, 1, Resets::Partly),
            (0, 2, Resets::Partly),
            (0, 3, Resets::All),
            (1, 0, Resets::All),
        ] {
            let mut all = vec![(0b10_0001, 6), (0, 1), (careful, 1), (1, 1)];
            all.extend((careful == 0).then_some((reset, 2)));
            all.extend([(ALONE, 24), (0b110, 8), (639, 16), (359, 16), (0, 1)]);
            all.extend((careful == 0).then_some((0, 2)));
            all.push((1, 2));
            let head = head(&packed(&all)).unwrap();
            assert_eq!((head.needs, head.stays), (Needs::NoPicture, 0b110));
            assert_eq!(head.size, Size::Own([640, 360]));
            assert_eq!((head.set.number, head.resets), (1, resets));
        }
    }

    #[test]
    fn a_picture_names_corrections_or_gets_them_without_a_change_to_the_rest() {
        let corrections = |bytes: &[u8]| head(bytes).unwrap().corrections;
        assert_eq!(corrections(&key([640, 360])), None);
        let some = [Some(-63), None, Some(0), None, Some(1), None];
        let named = corrections(&key_with([640, 360], &filter(Some(some)))).unwrap();
        assert!(named.are_named());
        assert_eq!(named.after([1, 2, 3, 4, 5, 6]), [-63, 2, 0, 4, 1, 6]);
        // These begin at different places in a byte.
        for (is_shown, is_careful, size) in [
            (true, false, None),
            (false, false, None),
            (true, true, None),
            (false, true, None),
            (true, false, Some([640, 360])),
            (false, true, Some([640, 360])),
        ] {
            let picture = |named| Later {
                is_shown,
                is_careful,
                size,
                next: filter(named),
                ..Default::default()
            };
            let mut bytes = picture(None).bytes();
            let silent = corrections(&bytes).unwrap();
            assert!(!silent.are_named());
            assert_eq!(silent.after([1, 2, 3, 4, 5, 6]), [1, 2, 3, 4, 5, 6]);
            let all = [1, 0, -1, 63, -63, 0];
            silent.name(&mut bytes, all);
            assert_eq!(bytes, picture(Some(all.map(Some))).bytes());
            assert_eq!(corrections(&bytes).unwrap().after([9; CORRECTIONS]), all);
        }
    }

    #[test]
    fn hidden_pictures_come_with_a_shown_one() {
        let (hidden, shown) = ([0x84; 300], [0x86; 5]);
        let bytes = message(&[&hidden, &shown]);
        let all = pictures(&bytes).unwrap();
        let bytes: Vec<_> = all.iter().map(|picture| picture.bytes()).collect();
        assert_eq!(bytes, [&hidden[..], &shown]);
        let shown: Vec<_> = all.iter().map(|picture| picture.is_shown()).collect();
        assert_eq!(shown, [false, true]);
    }

    #[test]
    fn a_picture_of_one_byte_shows_an_earlier_one() {
        // The byte also names one of eight. With some of them, it could end an index.
        for place in 0..8 {
            let one = [0x88 | place as u8];
            let all = pictures(&one).unwrap();
            assert!(all.len() == 1 && all[0].is_shown() && all[0].head().is_err());
            assert_eq!(all[0].repeats(), Some(place));
        }
        let bytes = message(&[&[0x86; 9], &[0x89]]);
        let all = pictures(&bytes).unwrap();
        assert_eq!([all[0].repeats(), all[1].repeats()], [None, Some(1)]);
    }

    #[test]
    fn a_broken_message_is_an_error_and_never_more_than_its_bytes() {
        assert!(pictures(&[]).is_err());
        // Profiles 1 to 3, and something else.
        for first in [0xa0, 0x90, 0xb0, 0, 0xff] {
            assert!(pictures(&[first, 1, 2, 3]).is_err());
        }
        // A length beyond the end, then one picture left out.
        let mut long = message(&[&[0x86; 9], &[0x86; 9]]);
        let at = long.len() - 5;
        long[at] = 200;
        assert!(pictures(&long).is_err());
        let one = message(&[&[], &[0x86; 9]]);
        assert!(pictures(&one).unwrap().len() == 1 && has_gaps(&one));
        assert!(!has_gaps(&message(&[&[0x86; 9], &[0x86; 9]])) && !has_gaps(&[0x86; 9]));
        // A last byte like that of an index, without one.
        for bytes in [vec![0x86, 0xc9], vec![0x86, 1, 2, 3, 4, 5, 6, 7, 0xc9]] {
            assert_eq!(pictures(&bytes).unwrap()[0].bytes(), bytes);
        }
        // A head that ends too early, wherever that is.
        let whole = Later::default().bytes();
        for length in 0..whole.len() - 3 {
            assert!(head(&whole[..length]).is_err(), "{length}");
        }
    }
}
