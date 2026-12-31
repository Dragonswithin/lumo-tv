// SPDX-License-Identifier: GPL-2.0-or-later
//! How a call with all that its words point to gets into another process, and its answer back.
//!
//! The words of a call are numbers and addresses, and an address means nothing in another process. So
//! the kinds of its words, see `Word`, say what is behind each of them. `question` reads that from the
//! memory of the caller into one message. `Call::read` makes the same call from the message, with
//! memory of its own, and `Call::answer` puts what came of it into a second message. `give` writes that
//! back to where the caller wants it.
//!
//! Nothing here knows what the calls are for, or keeps anything of them. `Call::read` trusts no message:
//! every address that it makes is in the message or in new memory, with as many bytes as it says.

/// What a word of a call is, together with the next one for some of them.
#[derive(Clone, Copy, Debug)]
pub enum Word {
    /// It only means itself.
    Number,
    /// The address of bytes to read. The next word is their length.
    Bytes,
    /// The same, and words behind it can point into these bytes.
    Message,
    /// The address of so many bytes in the message, or nothing.
    Inside(usize),
    /// The address of bytes in the message, or nothing. The next word is their length.
    Piece,
    /// The address for one number.
    Answer,
    /// The address for one byte, which the older of the two HDCP questions has.
    Byte,
    /// The address for bytes, or nothing. The next word is the address of their number: before the call
    /// how many fit, and after it how many there are or how many would be.
    Room,
    /// The address for exactly as many bytes as the next word says.
    Fill,
    /// How many keys, and the next word is the address of a list of them. Each one has these words.
    Keys(&'static [Word]),
}

/// A question has at most so many bytes. A licence with many keys has a few thousand.
pub const LONGEST: usize = 64 * 1024;
/// The maker's library copies as many bytes into a `Room` as the sealed part of the chip has sent,
/// before anybody looks at the length. That is never more than this.
const SPARE: usize = 12_000;
/// In a message instead of an address, or of a length without an address.
const NOTHING: u32 = u32::MAX;

/// The words that a list of kinds stands for.
fn width(kinds: &[Word]) -> usize {
    let one = |kind: &Word| match kind {
        Word::Number | Word::Inside(_) | Word::Answer | Word::Byte => 1,
        _ => 2,
    };
    kinds.iter().map(one).sum()
}

/// Everything in a message begins at a multiple of four bytes, as the addresses of a caller do.
struct Writer(Vec<u8>);

impl Writer {
    fn word(&mut self, word: u32) {
        self.0.extend(word.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend(bytes);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn word(&mut self) -> Option<u32> {
        let (word, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*word))
    }

    fn bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(length)?;
        self.0 = rest.get(length.next_multiple_of(4) - length..)?;
        Some(bytes)
    }
}

/// A call as a message, or nothing if one of its addresses is not where it has to be.
///
/// # Safety
///
/// These are the words of a call with these kinds. Each address is 0 or has behind it what its kind
/// says, for as long as this takes.
pub unsafe fn question(number: u32, kinds: &[Word], words: &[usize]) -> Option<Vec<u8>> {
    let mut out = Writer(Vec::with_capacity(1024));
    out.word(number);
    // SAFETY: the caller has promised the same.
    unsafe { write(&mut out, kinds, words, &mut None) }?;
    (out.0.len() <= LONGEST).then_some(out.0)
}

/// `message` is where the one of this call begins, and its length.
unsafe fn write(
    out: &mut Writer,
    kinds: &[Word],
    words: &[usize],
    message: &mut Option<[usize; 2]>,
) -> Option<()> {
    let mut words = words.iter().copied();
    for kind in kinds {
        let word = words.next()?;
        match *kind {
            Word::Number => out.word(word as u32),
            Word::Bytes | Word::Message => {
                let length = words.next()?;
                if word == 0 {
                    out.word(NOTHING);
                    continue;
                }
                if length > LONGEST {
                    return None;
                }
                if matches!(kind, Word::Message) {
                    *message = Some([word, length]);
                }
                out.word(length as u32);
                // SAFETY: so many bytes are there.
                out.bytes(unsafe { std::slice::from_raw_parts(word as *const u8, length) });
            }
            Word::Inside(length) => out.word(place(word, length, *message)?),
            Word::Piece => {
                let length = words.next()?;
                out.word(place(word, length, *message)?);
                out.word(length as u32);
            }
            Word::Answer | Word::Byte => out.word(if word == 0 { NOTHING } else { 0 }),
            Word::Room => {
                let length = words.next()? as *const u32;
                out.word(if word == 0 { NOTHING } else { 0 });
                // SAFETY: there is a number at this address.
                let length = (!length.is_null()).then(|| unsafe { length.read() });
                out.word(length.map_or(NOTHING, |length| length.min(LONGEST as u32)));
            }
            Word::Fill => {
                let length = words.next()?;
                if length > LONGEST {
                    return None;
                }
                out.word(if word == 0 { NOTHING } else { length as u32 });
            }
            Word::Keys(kinds) => {
                let list = words.next()? as *const usize;
                let count = if list.is_null() { 0 } else { word };
                if count > LONGEST / 4 {
                    return None;
                }
                out.word(count as u32);
                let width = width(kinds);
                for i in 0..count {
                    // SAFETY: the list has so many keys with so many words each.
                    unsafe {
                        let key = std::slice::from_raw_parts(list.add(i * width), width);
                        write(out, kinds, key, message)?;
                    }
                }
            }
        }
    }
    Some(())
}

/// Where these bytes are in the message. Nothing if they are not in there.
fn place(word: usize, length: usize, message: Option<[usize; 2]>) -> Option<u32> {
    if word == 0 {
        return Some(NOTHING);
    }
    let [start, all] = message?;
    let at = word.checked_sub(start)?;
    (at.checked_add(length)? <= all).then_some(at as u32)
}

/// What a call writes to, in memory that nobody else has. These have fixed addresses.
enum Output {
    Answer(Box<u32>),
    Byte(Box<u8>),
    Room {
        bytes: Option<Box<[u8]>>,
        /// How many fit. The function finds this number in `length` and changes it.
        room: u32,
        length: Option<Box<u32>>,
    },
    Fill(Box<[u8]>),
}

/// A call as it was in the other process, with all that its words point to.
pub struct Call<'a> {
    pub words: Vec<usize>,
    outputs: Vec<Output>,
    /// The lists of keys, which have addresses in them, too.
    lists: Vec<Box<[usize]>>,
    /// Many of the addresses are in this message.
    rest: Reader<'a>,
}

/// The number of the call in a message.
pub fn number(question: &[u8]) -> Option<u32> {
    Reader(question).word()
}

impl<'a> Call<'a> {
    /// The call in a message. Its words have these kinds. Nothing if it is not a whole one.
    pub fn read(question: &'a [u8], kinds: &[Word]) -> Option<Self> {
        let mut call = Self {
            words: Vec::with_capacity(12),
            outputs: Vec::new(),
            lists: Vec::new(),
            rest: Reader(question.get(4..)?),
        };
        call.words = call.follow(kinds, &mut None)?;
        call.rest.0.is_empty().then_some(call)
    }

    fn follow(&mut self, kinds: &[Word], message: &mut Option<&'a [u8]>) -> Option<Vec<usize>> {
        let mut words = Vec::with_capacity(width(kinds));
        for kind in kinds {
            let word = self.rest.word()?;
            match *kind {
                Word::Number => words.push(word as usize),
                Word::Bytes | Word::Message if word == NOTHING => words.extend([0, 0]),
                Word::Bytes | Word::Message => {
                    let bytes = self.rest.bytes(word as usize)?;
                    if matches!(kind, Word::Message) {
                        *message = Some(bytes);
                    }
                    words.extend([bytes.as_ptr() as usize, bytes.len()]);
                }
                Word::Inside(length) => words.push(find(word, length, *message)?),
                Word::Piece => {
                    let length = self.rest.word()? as usize;
                    words.extend([find(word, length, *message)?, length]);
                }
                Word::Answer | Word::Byte if word == NOTHING => words.push(0),
                Word::Byte => {
                    let mut byte = Box::new(0);
                    words.push(&raw mut *byte as usize);
                    self.outputs.push(Output::Byte(byte));
                }
                Word::Answer => {
                    let mut answer = Box::new(0);
                    words.push(&raw mut *answer as usize);
                    self.outputs.push(Output::Answer(answer));
                }
                Word::Room => {
                    let length = Some(self.rest.word()?).filter(|length| *length != NOTHING);
                    let room = length.unwrap_or(0).min(LONGEST as u32);
                    let mut length = length.map(|_| Box::new(room));
                    let mut bytes = (word != NOTHING)
                        .then(|| vec![0; room as usize + SPARE].into_boxed_slice());
                    words.push(
                        bytes
                            .as_mut()
                            .map_or(0, |bytes| bytes.as_mut_ptr() as usize),
                    );
                    words.push((length.as_mut()).map_or(0, |length| &raw mut **length as usize));
                    self.outputs.push(Output::Room {
                        bytes,
                        room,
                        length,
                    });
                }
                Word::Fill if word == NOTHING => words.extend([0, 0]),
                Word::Fill => {
                    let length = Some(word as usize).filter(|length| *length <= LONGEST)?;
                    let mut bytes = vec![0; length].into_boxed_slice();
                    words.extend([bytes.as_mut_ptr() as usize, length]);
                    self.outputs.push(Output::Fill(bytes));
                }
                Word::Keys(kinds) => {
                    // Each one has at least one word in the message, so no number makes a long list.
                    let count =
                        Some(word as usize).filter(|count| *count <= self.rest.0.len() / 4)?;
                    let mut list = Vec::with_capacity(count * width(kinds));
                    for _ in 0..count {
                        list.extend(self.follow(kinds, message)?);
                    }
                    let list = list.into_boxed_slice();
                    words.extend([count, list.as_ptr() as usize]);
                    self.lists.push(list);
                }
            }
        }
        Some(words)
    }

    /// The message for the way back, after the function has ended with this result. 0 is success.
    pub fn answer(self, result: u32) -> Vec<u8> {
        let mut out = Writer(Vec::with_capacity(256));
        out.word(result);
        for output in self.outputs {
            match output {
                Output::Answer(answer) => out.word(*answer),
                Output::Byte(byte) => out.word((*byte).into()),
                Output::Room {
                    bytes,
                    room,
                    length,
                } => {
                    let length = length.map_or(0, |length| *length);
                    out.word(length);
                    if let (0, Some(bytes)) = (result, bytes) {
                        out.bytes(&bytes[..length.min(room) as usize]);
                    }
                }
                Output::Fill(bytes) if result == 0 => out.bytes(&bytes),
                Output::Fill(_) => {}
            }
        }
        out.0
    }
}

/// The address of these bytes of the message, or 0 for nothing.
fn find(place: u32, length: usize, message: Option<&[u8]>) -> Option<usize> {
    if place == NOTHING {
        return Some(0);
    }
    let start = place as usize;
    let bytes = message?.get(start..start.checked_add(length)?)?;
    Some(bytes.as_ptr() as usize)
}

/// Write an answer to where the words of the call point. Returns the result of the function, or
/// nothing if this is no answer to this call. Then something of it can have been written already.
///
/// # Safety
///
/// As for `question`, and the places for the answer belong to this call alone.
pub unsafe fn give(answer: &[u8], kinds: &[Word], words: &[usize]) -> Option<u32> {
    let mut answer = Reader(answer);
    let mut words = words.iter().copied();
    let result = answer.word()?;
    for kind in kinds {
        let word = words.next()?;
        match kind {
            Word::Number | Word::Inside(_) => {}
            Word::Bytes | Word::Message | Word::Piece | Word::Keys(_) => drop(words.next()?),
            Word::Answer | Word::Byte if word == 0 => {}
            Word::Byte => {
                let value = answer.word()?;
                if result == 0 {
                    // SAFETY: there is room for one byte.
                    unsafe { (word as *mut u8).write(value as u8) };
                }
            }
            Word::Answer => {
                let value = answer.word()?;
                if result == 0 {
                    // SAFETY: there is room for one number.
                    unsafe { (word as *mut u32).write(value) };
                }
            }
            Word::Room => {
                let place = words.next()? as *mut u32;
                let length = answer.word()?;
                // SAFETY: a number is there, and room for as many bytes as it says.
                unsafe {
                    let room = if place.is_null() { 0 } else { place.read() };
                    if result == 0 && word != 0 {
                        let bytes = answer.bytes(length.min(room) as usize)?;
                        (word as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
                    }
                    if !place.is_null() {
                        place.write(length);
                    }
                }
            }
            Word::Fill => {
                let length = words.next()?;
                if result == 0 && word != 0 {
                    let bytes = answer.bytes(length)?;
                    // SAFETY: there is room for so many bytes.
                    unsafe {
                        (word as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), length);
                    }
                }
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null;

    /// Take a call to the other side, let `there` do the work and bring the answer back.
    fn pass(kinds: &[Word], words: &[usize], there: impl FnOnce(&[usize]) -> u32) -> Option<u32> {
        // SAFETY: every test here has what its words say.
        unsafe {
            let question = question(35, kinds, words)?;
            assert_eq!(number(&question), Some(35));
            let call = Call::read(&question, kinds)?;
            assert_eq!(call.words.len(), width(kinds));
            // No address of the caller gets there.
            let is_kept = |word: &usize| *word > 1 << 20 && words.contains(word);
            assert!(!call.words.iter().any(is_kept));
            let result = there(&call.words);
            give(&call.answer(result), kinds, words)
        }
    }

    /// SAFETY: only for addresses that `Call::read` has made.
    unsafe fn bytes<'a>(at: usize, length: usize) -> &'a [u8] {
        unsafe { std::slice::from_raw_parts(at as *const u8, length) }
    }

    fn at<T>(place: &T) -> usize {
        std::ptr::from_ref(place) as usize
    }

    #[test]
    fn numbers_and_bytes_get_there_and_an_answer_back() {
        const KINDS: &[Word] = &[Word::Number, Word::Bytes, Word::Bytes, Word::Answer];
        let (text, mut answer) = (*b"seven b", 5u32);
        let words = [
            9,
            text.as_ptr() as usize,
            text.len(),
            0,
            0,
            &raw mut answer as usize,
        ];
        for result in [0, 28] {
            let there = |words: &[usize]| {
                // SAFETY: as in the call.
                unsafe {
                    assert_eq!(bytes(words[1], words[2]), text);
                    (words[5] as *mut u32).write(77);
                }
                assert_eq!((words[0], &words[3..5]), (9, &[0, 0][..]));
                result
            };
            answer = 5;
            assert_eq!(pass(KINDS, &words, there), Some(result));
            assert_eq!(answer, if result == 0 { 77 } else { 5 });
        }
    }

    #[test]
    fn a_room_that_is_too_small_tells_only_its_length() {
        const KINDS: &[Word] = &[Word::Room];
        // What the maker's library does: it copies first and looks at the length then.
        let there = |words: &[usize]| {
            // SAFETY: `Call::read` leaves so much room.
            unsafe {
                let length = words[1] as *mut u32;
                if words[0] != 0 {
                    (words[0] as *mut u8).write_bytes(3, 200);
                }
                let fits = length.read() >= 200;
                length.write(200);
                if fits { 0 } else { 7 }
            }
        };
        let mut room = [0u8; 256];
        for (is_there, size, result) in [
            (false, 0, 7),
            (true, 100, 7),
            (true, 200, 0),
            (true, 256, 0),
        ] {
            room.fill(0);
            let mut length = size;
            let to = if is_there {
                room.as_mut_ptr() as usize
            } else {
                0
            };
            let words = [to, &raw mut length as usize];
            assert_eq!(pass(KINDS, &words, there), Some(result));
            assert_eq!(length, 200);
            let written = if result == 0 { 200 } else { 0 };
            assert!(room[..written].iter().all(|byte| *byte == 3));
            assert!(room[written..].iter().all(|byte| *byte == 0));
        }
        // Some functions leave the length as it is when all went well.
        let mut length = 8;
        let words = [room.as_mut_ptr() as usize, &raw mut length as usize];
        assert_eq!(pass(KINDS, &words, |_| 0), Some(0));
        assert_eq!(length, 8);
    }

    #[test]
    fn a_place_is_filled_to_its_end_or_not_at_all() {
        const KINDS: &[Word] = &[Word::Fill];
        for result in [0, 19] {
            let mut place = [1u8; 9];
            let words = [place.as_mut_ptr() as usize, 7];
            let there = |words: &[usize]| {
                // SAFETY: as in the call.
                unsafe { (words[0] as *mut u8).write_bytes(4, words[1]) };
                result
            };
            assert_eq!(pass(KINDS, &words, there), Some(result));
            let expected = if result == 0 { 4 } else { 1 };
            assert_eq!(place[..7], [expected; 7]);
            assert_eq!(place[7..], [1, 1]);
        }
    }

    const KEY: &[Word] = &[Word::Piece, Word::Inside(4)];
    const LICENCE: &[Word] = &[
        Word::Message,
        Word::Inside(16),
        Word::Keys(KEY),
        Word::Piece,
    ];

    #[test]
    fn addresses_in_a_message_point_to_the_same_bytes_on_the_other_side() {
        let message: Vec<u8> = (0..64).collect();
        let start = message.as_ptr() as usize;
        let keys = [[start + 8, 5, start + 20], [0, 0, start + 60]];
        let words = [start, 64, start + 48, 2, at(&keys), start + 64, 0];
        let there = |words: &[usize]| {
            // SAFETY: as in the call.
            unsafe {
                assert_eq!(bytes(words[0], words[1]), message);
                assert_eq!((words[2], words[3]), (words[0] + 48, 2));
                let keys = std::slice::from_raw_parts(words[4] as *const [usize; 3], 2);
                assert_eq!(bytes(keys[0][0], keys[0][1]), [8, 9, 10, 11, 12]);
                assert_eq!(bytes(keys[1][2], 4), [60, 61, 62, 63]);
                assert_eq!((keys[1][0], keys[1][1]), (0, 0));
            }
            assert_eq!((words[5], words[6]), (words[0] + 64, 0));
            0
        };
        assert_eq!(pass(LICENCE, &words, there), Some(0));
        // Without any key, and without the bytes in the message.
        let words = [start, 64, 0, 0, null::<u8>() as usize, 0, 0];
        let there = |words: &[usize]| {
            assert_eq!((words[2], words[3], words[5]), (0, 0, 0));
            0
        };
        assert_eq!(pass(LICENCE, &words, there), Some(0));
    }

    #[test]
    fn no_address_outside_of_the_message_gets_through() {
        let message = [7u8; 64];
        let start = message.as_ptr() as usize;
        let key = [[start + 8, 5, start + 20]];
        let right = [start, 64, start + 48, 1, at(&key), 0, 0];
        let is_taken = |words: &[usize]| pass(LICENCE, words, |_| 0).is_some();
        assert!(is_taken(&right));
        for (at, wrong) in [
            (2, start + 49),
            (2, start - 1),
            (5, start + 65),
            (0, 0),
            (1, LONGEST + 1),
            (3, LONGEST),
        ] {
            let mut words = right;
            words[at] = wrong;
            assert!(!is_taken(&words), "{at}");
        }
        for wrong in [
            [start + 60, 5, start],
            [start, 5, start + 61],
            [start, usize::MAX, start],
        ] {
            let mut words = right;
            words[4] = at(&wrong);
            assert!(!is_taken(&words));
        }
    }

    #[test]
    fn a_message_of_somebody_else_makes_no_call() {
        let message = [7u8; 64];
        let start = message.as_ptr() as usize;
        let key = [[start + 8, 5, start + 20]];
        let words = [start, 64, start + 48, 1, at(&key), start, 3];
        // SAFETY: the words are right.
        let question = unsafe { question(35, LICENCE, &words) }.unwrap();
        assert!(Call::read(&question, LICENCE).is_some());
        for length in 0..question.len() {
            assert!(Call::read(&question[..length], LICENCE).is_none());
        }
        let longer = [&question[..], &[0; 4]].concat();
        assert!(Call::read(&longer, LICENCE).is_none());
        // Its words behind the number and the bytes: the place of 16 bytes, how many keys, the
        // place and the length in the first one, its other place, and the last piece.
        let first = 2 + 64 / 4;
        for (word, wrong) in [
            (1, 65),
            (1, u32::MAX - 1),
            (first, 49),
            (first + 1, u32::MAX),
            (first + 1, 2),
            (first + 2, 60),
            (first + 3, u32::MAX - 8),
            (first + 4, 61),
            (first + 5, 62),
        ] {
            let mut question = question.clone();
            question[4 * word..][..4].copy_from_slice(&u32::to_le_bytes(wrong));
            assert!(Call::read(&question, LICENCE).is_none(), "{word} {wrong}");
        }
        // And answers that are too short.
        let mut answer = 0u32;
        let words = [&raw mut answer as usize];
        for bytes in [&[][..], &[0; 4], &[0; 7]] {
            // SAFETY: there is room for the number.
            assert_eq!(unsafe { give(bytes, &[Word::Answer], &words) }, None);
        }
    }

    #[test]
    fn a_byte_comes_back_as_one_byte() {
        let mut bytes = [7u8; 4];
        let words = [&raw mut bytes[0] as usize, &raw mut bytes[2] as usize];
        let there = |words: &[usize]| {
            // SAFETY: each word is the address of one byte of this call's own.
            unsafe {
                (words[0] as *mut u8).write(255);
                (words[1] as *mut u8).write(1);
            }
            0
        };
        assert_eq!(pass(&[Word::Byte, Word::Byte], &words, there), Some(0));
        assert_eq!(bytes, [255, 7, 1, 7]);
        // Nothing is written for a failure.
        assert_eq!(pass(&[Word::Byte, Word::Byte], &words, |_| 28), Some(28));
        assert_eq!(bytes, [255, 7, 1, 7]);
    }
}
