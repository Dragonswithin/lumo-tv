// SPDX-License-Identifier: GPL-2.0-or-later
//! What a protected picture or frame of sound brings along, and the question to open them.
//!
//! The movies of most paid services are encrypted. The receiver does not open their pictures. It hands
//! them on as they came, each with the name of its key, the start of the cipher and which bytes are
//! encrypted. That is a `Seal`, and nothing in it is a secret. The keys themselves are only in the
//! sealed part of the chip, which opens a picture in the memory of the TV's decoder, where no program
//! can read it. So no program of Lumo ever has a key or an open picture.
//!
//! What this says about pictures goes for the frames of the sound, too. They have keys of their own.
//!
//! The seal goes behind its picture in the same message, see `Message::is_sealed` in `media`. Only the
//! Cast library makes one. The player passes it on and cannot decode such a picture. The base writes the
//! picture into the queue of the decoder and its seal into a list for the sealed part. Then it asks
//! `lumo-cast-seal` with an `Opener` to have everything in that list opened, and only what is open
//! goes on to the decoder.
mod named;

use super::memory::MEMORY;
use std::fmt;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

pub use named::{Keys, LONGEST_NAME, OpenNamed};

/// The number of the receiver's connection to `lumo-cast-seal`, after the memory for the pictures.
pub const SOCKET: i32 = MEMORY + 1;
/// In the environment of `lumo-cast`: the number of the file from `Opener::pair` that is for
/// `lumo-cast-seal`. The standard input and output of `lumo-cast` have other uses.
pub const OPENER: &str = "LUMO_CAST_OPENER";
/// The most bytes in the name of a key. The sealed part takes no longer one with a licence.
pub const NAME: usize = 16;
/// The cipher counts on from one block of AES, whatever the movie itself has stored of it.
const BLOCK: usize = 16;
/// Each unit of a picture has one or two parts, and 4K at the highest level may have 200 of them.
const PARTS: usize = 512;
/// Behind the parts: the name with its empty rest, the start, the number of parts and the length of
/// the name, both with two bytes.
const REST: usize = NAME + BLOCK + 4;

/// The name of a key. It says which movie somebody watches, so no log ever gets it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct KeyName {
    bytes: [u8; NAME],
    length: u8,
}

impl KeyName {
    /// Nothing if it is empty or too long.
    pub fn new(name: &[u8]) -> Option<Self> {
        let mut bytes = [0; NAME];
        bytes.get_mut(..name.len())?.copy_from_slice(name);
        let length = name.len() as u8;
        (length != 0).then_some(Self { bytes, length })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length.into()]
    }
}

impl fmt::Debug for KeyName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("KeyName")
    }
}

/// So many bytes that anybody can read, and behind them so many encrypted ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub clear: u32,
    pub sealed: u32,
}

impl Part {
    fn length(self) -> u64 {
        u64::from(self.clear) + u64::from(self.sealed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seal {
    name: KeyName,
    start: [u8; BLOCK],
    parts: Vec<Part>,
}

impl Seal {
    /// The seal of a picture with so many bytes. Without any parts, all of it is encrypted. Nothing if
    /// the sealed part could not use it, or if it belongs to another picture.
    pub fn new(name: &[u8], start: &[u8], mut parts: Vec<Part>, length: usize) -> Option<Self> {
        if parts.is_empty() {
            let sealed = u32::try_from(length).ok()?;
            parts.push(Part { clear: 0, sealed });
        }
        let all: u64 = parts.iter().map(|part| part.length()).sum();
        let fits = parts.len() <= PARTS && all == length as u64 && length != 0;
        fits.then_some(Self {
            name: KeyName::new(name)?,
            start: start.try_into().ok()?,
            parts,
        })
    }

    pub fn name(&self) -> KeyName {
        self.name
    }

    /// Where the cipher starts in this picture.
    pub fn start(&self) -> &[u8; BLOCK] {
        &self.start
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The pieces of the picture that anybody can read. Encrypted bytes can look like the begin of a
    /// unit, so whoever searches for one has to stay in these. A movie counts such bytes with 16 bits, so
    /// a long piece can have several parts.
    pub fn clear<'a>(&'a self, picture: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
        let mut rest = picture;
        let pieces = self.parts.chunk_by(|part, _| part.sealed == 0);
        let pieces = pieces.map(move |parts| {
            let length = parts.iter().map(|part| part.clear as usize).sum();
            let sealed = parts.last().map_or(0, |part| part.sealed as usize);
            let (clear, after) = rest.split_at(rest.len().min(length));
            rest = after.get(sealed..).unwrap_or_default();
            clear
        });
        pieces.filter(|clear| !clear.is_empty())
    }

    /// How many bytes are in front of the first encrypted one. The headers of a picture and the kind of
    /// its first unit are there.
    pub fn head(&self) -> usize {
        let mut length = 0;
        for part in &self.parts {
            length += part.clear as usize;
            if part.sealed != 0 {
                break;
            }
        }
        length
    }

    /// Somebody has put so many readable bytes in front of the picture.
    pub fn add_before(&mut self, bytes: usize) {
        self.parts[0].clear += bytes as u32;
    }

    /// The same behind the picture.
    pub fn add_behind(&mut self, bytes: usize) {
        let clear = bytes as u32;
        match self.parts.last_mut() {
            Some(last) if last.sealed == 0 => last.clear += clear,
            _ if clear != 0 => self.parts.push(Part { clear, sealed: 0 }),
            _ => {}
        }
    }

    /// The bytes that go behind the picture.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(8 * self.parts.len() + REST);
        for part in &self.parts {
            bytes.extend(part.clear.to_le_bytes());
            bytes.extend(part.sealed.to_le_bytes());
        }
        bytes.extend(self.name.bytes);
        bytes.extend(self.start);
        bytes.extend((self.parts.len() as u16).to_le_bytes());
        bytes.extend(u16::from(self.name.length).to_le_bytes());
        bytes
    }

    /// Take the seal off the end of a message. The picture stays.
    pub fn take(message: &mut Vec<u8>) -> Result<Self> {
        let seal = Self::at_end(message).ok_or(ErrorKind::InvalidData)?;
        message.truncate(message.len() - 8 * seal.parts.len() - REST);
        Ok(seal)
    }

    fn at_end(message: &[u8]) -> Option<Self> {
        let (rest, end) = message.split_last_chunk::<REST>()?;
        let (name, end) = end.split_first_chunk::<NAME>()?;
        let (start, end) = end.split_first_chunk::<BLOCK>()?;
        let &[low, high, length, 0] = end else {
            return None;
        };
        let bytes = 8 * usize::from(u16::from_le_bytes([low, high]));
        if bytes == 0 {
            return None;
        }
        let (picture, parts) = rest.split_at_checked(rest.len().checked_sub(bytes)?)?;
        let words = parts.as_chunks::<4>().0.as_chunks::<2>().0;
        let parts = words.iter().map(|&[clear, sealed]| Part {
            clear: u32::from_le_bytes(clear),
            sealed: u32::from_le_bytes(sealed),
        });
        let name = name.get(..length.into())?;
        Self::new(name, start, parts.collect(), picture.len())
    }
}

/// From the base to `lumo-cast-seal`: have the pictures of a list opened. The base makes that list in
/// the memory that it shares with the chip, and nobody else has a say in its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open {
    /// Where the list is, as the chip counts.
    pub list: u32,
    /// Up to this place in it, on the same scale.
    pub end: u32,
}

impl Open {
    pub const BYTES: usize = 8;

    fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut bytes = [0; Self::BYTES];
        bytes[..4].copy_from_slice(&self.list.to_le_bytes());
        bytes[4..].copy_from_slice(&self.end.to_le_bytes());
        bytes
    }

    /// The question in a message, if it is one.
    pub fn read(message: &[u8]) -> Option<Self> {
        let words = message.as_chunks::<4>().0;
        let &[list, end] = words else { return None };
        (message.len() == Self::BYTES).then_some(Self {
            list: u32::from_le_bytes(list),
            end: u32::from_le_bytes(end),
        })
    }
}

/// What came of an `Open`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// Everything up to there is open.
    All,
    /// The time of this key is over. The receiver has to hear of it, because it can ask the service for
    /// more. Until then, the list stands still at the first picture with this key.
    Expired(KeyName),
    /// The sealed part has stopped before the end, with this number for the reason.
    Failed(u32),
}

impl Opened {
    /// The sealed part's number for a key whose time is over.
    pub const EXPIRED: u32 = 36;

    /// Make the answer from the sealed part's number and, for `EXPIRED`, the name of the key.
    pub fn new(result: u32, name: &[u8]) -> Self {
        match (result, KeyName::new(name)) {
            (0, _) => Self::All,
            (Self::EXPIRED, Some(name)) => Self::Expired(name),
            _ => Self::Failed(result),
        }
    }

    /// For `lumo-cast-seal`.
    pub fn to_bytes(self) -> Vec<u8> {
        let (result, name) = match &self {
            Self::All => (0, &[][..]),
            Self::Expired(name) => (Self::EXPIRED, name.as_bytes()),
            Self::Failed(result) => (*result, &[][..]),
        };
        [&result.to_le_bytes(), name].concat()
    }

    fn read(message: &[u8]) -> Option<Self> {
        let (result, name) = message.split_first_chunk()?;
        Some(Self::new(u32::from_le_bytes(*result), name))
    }
}

/// Whether the file with this number is a connection like those to `lumo-cast-seal`.
pub fn is_connection(number: i32) -> bool {
    let mut kind: libc::c_int = 0;
    let mut length = size_of_val(&kind) as libc::socklen_t;
    // SAFETY: the kernel writes one number, and it refuses a number without a file.
    let is_socket = unsafe {
        let kind = (&raw mut kind).cast();
        libc::getsockopt(number, libc::SOL_SOCKET, libc::SO_TYPE, kind, &mut length) == 0
    };
    is_socket && kind == libc::SOCK_SEQPACKET
}

/// The file with this number, if the base has left one end of an `Opener` there. It does not go on by
/// itself to any program that this one starts.
pub fn adopt(number: i32) -> Option<OwnedFd> {
    if !is_connection(number) {
        return None;
    }
    // SAFETY: the file is open, and only the base's word leads to it.
    unsafe {
        libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC);
        Some(OwnedFd::from_raw_fd(number))
    }
}

/// The base's end of its own connection to `lumo-cast-seal`, or to `lumo-playready` by `with`. It asks one question at a time and never
/// waits for the answer. An error means that the other end is gone for good.
#[derive(Debug)]
pub struct Opener {
    file: OwnedFd,
    is_asking: bool,
    keys: Keys,
}

impl AsFd for Opener {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Opener {
    /// The base's end, and the file for `lumo-cast-seal`.
    pub fn pair() -> Result<(Self, OwnedFd)> {
        let mut ends = [0; 2];
        // Each message arrives as a whole or not at all, and the end of one side shows at the other.
        let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
        // SAFETY: the kernel writes two numbers.
        if unsafe { libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()) } != 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: both files are new, and nobody else has them.
        let [file, other] = ends.map(|end| unsafe { OwnedFd::from_raw_fd(end) });
        let opener = Self {
            file,
            is_asking: false,
            keys: Keys::Widevine,
        };
        Ok((opener, other))
    }

    /// Whether the sealed part can still be at work on a list. Until its answer is here, the list and
    /// the pictures in it have to stay as they are.
    pub fn is_asking(&self) -> bool {
        self.is_asking
    }

    /// Only when no other question is on its way.
    pub fn ask(&mut self, question: Open) -> Result<()> {
        self.send(&question.to_bytes())
    }

    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        if self.is_asking {
            return Err(ErrorKind::WouldBlock.into());
        }
        let flags = libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT;
        // SAFETY: the kernel only reads the bytes.
        let sent = unsafe {
            let file = self.file.as_raw_fd();
            libc::send(file, bytes.as_ptr().cast(), bytes.len(), flags)
        };
        if sent < 0 {
            return Err(Error::last_os_error());
        }
        self.is_asking = true;
        Ok(())
    }

    /// The answer to the last question, once it is here.
    pub fn answer(&mut self) -> Result<Option<Opened>> {
        // One byte more than the longest answer shows a message that is too long.
        let mut bytes = [0; 4 + NAME + 1];
        // SAFETY: the kernel writes only within the length that it gets.
        let got = unsafe {
            let file = self.file.as_raw_fd();
            libc::recv(
                file,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
                libc::MSG_DONTWAIT,
            )
        };
        let length = match usize::try_from(got) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(length) => length,
            Err(_) => {
                let error = Error::last_os_error();
                return match error.kind() {
                    ErrorKind::WouldBlock | ErrorKind::Interrupted => Ok(None),
                    _ => Err(error),
                };
            }
        };
        let answer = Opened::read(&bytes[..length]).filter(|_| self.is_asking);
        self.is_asking = false;
        answer.map(Some).ok_or(ErrorKind::InvalidData.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: [u8; BLOCK] = [9; BLOCK];

    fn part(clear: u32, sealed: u32) -> Part {
        Part { clear, sealed }
    }

    #[test]
    fn a_picture_keeps_its_bytes_when_the_seal_comes_off() {
        let picture: Vec<u8> = (0..100).collect();
        for (name, parts) in [
            (&b"k"[..], vec![part(100, 0)]),
            (&[7; 16], vec![part(10, 32), part(0, 48), part(10, 0)]),
            // Without parts, everything is encrypted.
            (&[0; 16], vec![]),
        ] {
            let seal = Seal::new(name, &START, parts, 100).unwrap();
            let mut message = [&picture[..], &seal.to_bytes()].concat();
            assert_eq!(Seal::take(&mut message).unwrap(), seal);
            assert_eq!(message, picture);
            assert_eq!((seal.name().as_bytes(), seal.start()), (name, &START));
        }
        let all = Seal::new(b"k", &START, vec![], 100).unwrap();
        assert_eq!(all.parts(), [part(0, 100)]);
    }

    #[test]
    fn a_seal_that_does_not_fit_its_picture_is_none() {
        let new = |name: &[u8], start: &[u8], parts, length| Seal::new(name, start, parts, length);
        assert!(new(b"", &START, vec![], 4).is_none());
        assert!(new(&[1; 17], &START, vec![], 4).is_none());
        assert!(new(b"k", &START[..8], vec![], 4).is_none());
        assert!(new(b"k", &START, vec![], 0).is_none());
        assert!(new(b"k", &START, vec![part(1, 2)], 4).is_none());
        // Together they would be 4 again if the sum went around at 2^32.
        assert!(new(b"k", &START, vec![part(u32::MAX, 5)], 4).is_none());
        assert!(new(b"k", &START, vec![part(1, 0); PARTS], PARTS).is_some());
        assert!(new(b"k", &START, vec![part(1, 0); PARTS + 1], PARTS + 1).is_none());

        let seal = new(b"k", &START, vec![part(1, 3)], 4).unwrap();
        let whole = [&[1, 2, 3, 4], &seal.to_bytes()[..]].concat();
        for length in 0..whole.len() {
            assert!(
                Seal::take(&mut whole[..length].to_vec()).is_err(),
                "{length}"
            );
            assert!(Seal::take(&mut whole[length + 1..].to_vec()).is_err());
        }
        // The number of parts, and the length of the name.
        for (place, wrong) in [(4, 0), (4, 2), (3, 255), (2, 0), (2, 17), (1, 1)] {
            let mut message = whole.clone();
            let end = message.len();
            message[end - place] = wrong;
            assert!(Seal::take(&mut message).is_err(), "{place} {wrong}");
        }
    }

    #[test]
    fn whoever_reads_a_picture_sees_only_its_clear_pieces() {
        let picture: Vec<u8> = (0..20).collect();
        let parts = vec![part(0, 4), part(3, 5), part(2, 0), part(1, 5)];
        let mut seal = Seal::new(b"k", &START, parts, 20).unwrap();
        let clear: Vec<_> = seal.clear(&picture).collect();
        assert_eq!(clear, [&[4, 5, 6][..], &[12, 13, 14]]);
        assert_eq!(seal.head(), 0);
        // Something of our own in front, and zeros behind it up to a whole word.
        seal.add_before(6);
        seal.add_behind(2);
        seal.add_behind(0);
        seal.add_behind(1);
        assert_eq!(seal.parts()[0], part(6, 4));
        assert_eq!(seal.parts()[4..], [part(3, 0)]);
        let all = [&[50; 6][..], &picture, &[0; 3]].concat();
        let clear: Vec<_> = seal.clear(&all).map(<[u8]>::len).collect();
        assert_eq!((clear, seal.head()), (vec![6, 3, 3, 3], 6));
        let long = vec![part(9, 0), part(4, 3), part(1, 0)];
        assert_eq!(Seal::new(b"k", &START, long, 17).unwrap().head(), 13);
        // Of a picture that is too short, no byte comes twice.
        let clear: Vec<_> = seal.clear(&all[..12]).map(<[u8]>::len).collect();
        assert_eq!(clear, [6, 2]);
    }

    /// What `lumo-cast-seal` does with its end.
    fn read(file: &OwnedFd) -> Option<Open> {
        let mut bytes = [0; Open::BYTES + 1];
        // SAFETY: the kernel writes only within the length that it gets.
        let got =
            unsafe { libc::recv(file.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len(), 0) };
        Open::read(&bytes[..got as usize])
    }

    fn write(file: &OwnedFd, bytes: &[u8]) {
        // SAFETY: the kernel only reads the bytes.
        let sent = unsafe { libc::send(file.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), 0) };
        assert_eq!(sent, bytes.len() as isize);
    }

    #[test]
    fn one_question_at_a_time_gets_its_answer() {
        let (mut base, other) = Opener::pair().unwrap();
        let name = KeyName::new(&[5; 16]).unwrap();
        for (result, about, answer) in [
            (0, &[][..], Opened::All),
            (0, &[5; 16], Opened::All),
            (36, &[5; 16], Opened::Expired(name)),
            (36, &[], Opened::Failed(36)),
            (13, &[], Opened::Failed(13)),
        ] {
            let question = Open { list: 1, end: 2 };
            base.ask(question).unwrap();
            assert_eq!(base.answer().unwrap(), None);
            let again = base.ask(question).unwrap_err();
            assert_eq!(again.kind(), ErrorKind::WouldBlock);
            assert_eq!(read(&other), Some(question));
            assert!(base.is_asking());
            write(&other, &Opened::new(result, about).to_bytes());
            assert_eq!(base.answer().unwrap(), Some(answer));
            assert!(!base.is_asking());
        }
        // Nobody has asked for this one, and it is too long.
        write(&other, &[0; 4]);
        assert!(base.answer().is_err());
        base.ask(Open { list: 1, end: 2 }).unwrap();
        assert!(read(&other).is_some());
        write(&other, &[36; 40]);
        assert_eq!(base.answer().unwrap(), Some(Opened::Failed(0x2424_2424)));
        drop(other);
        assert_eq!(base.answer().unwrap_err().kind(), ErrorKind::UnexpectedEof);
        assert!(base.ask(Open { list: 1, end: 2 }).is_err());
    }

    #[test]
    fn only_a_connection_of_this_kind_is_taken_over() {
        let (mut base, other) = Opener::pair().unwrap();
        // SAFETY: a second number for the same file, which nobody else has.
        let number = unsafe { libc::dup(other.as_raw_fd()) };
        let taken = adopt(number).unwrap();
        // SAFETY: this only asks.
        assert_eq!(
            unsafe { libc::fcntl(number, libc::F_GETFD) },
            libc::FD_CLOEXEC
        );
        base.ask(Open { list: 1, end: 2 }).unwrap();
        assert!(read(&taken).is_some());
        let file = std::fs::File::open("/dev/null").unwrap();
        assert!(adopt(file.as_raw_fd()).is_none() && adopt(-1).is_none());
        let (stream, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        assert!(adopt(stream.as_raw_fd()).is_none());
    }

    #[test]
    fn no_log_gets_the_name_of_a_key() {
        let seal = Seal::new(&[77; 16], &START, vec![], 4).unwrap();
        let text = format!("{seal:?} {:?}", Opened::Expired(seal.name()));
        assert!(
            text.contains("name: KeyName") && !text.contains("77"),
            "{text}"
        );
    }
}
