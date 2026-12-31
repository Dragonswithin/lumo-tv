// SPDX-License-Identifier: GPL-2.0-or-later
//! What Base and `lumo-desktop` agree on, for one visit to the optional desktop. Base
//! starts `lumo-desktop open` with one end of a Unix stream as its standard input. Both
//! are root. `docs/desktop.md` has the whole picture.
//!
//! Each message is four u32 in local byte order: a kind and three values. `Ask` goes to
//! the desktop program and `News` comes back. After `News::Picture` follows the byte `L`
//! with the read-only picture file. After `News::Changed` follow the rectangles, four u32
//! each. Base answers every `Changed` with `Ask::Taken` once it has read those rows, also
//! while it hides the desktop. Until then the picture doesn't change, so a Base that keeps
//! its copy needs nothing more after `Resumed`.
//!
//! Nothing reaches the network until Base has sent `Ask::Network`. It does so right after the
//! start and after every change. An answer that nobody knows allows nothing.
//!
//! The visit ends with `News::Ended` and then the end of the program. If Base goes away, the
//! desktop ends with it. Only `Ask::Type` has text that somebody types, one character each.
//! No message has a window title or a file name, and neither keys nor text reach a log.
use crate::hid::Input;
#[cfg(any(test, feature = "typing"))]
use crate::typing::{Stroke, Typed};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::mem::{size_of, zeroed};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

pub const NAME: &str = "Desktop";
/// The card in the Hub. It starts with `web.` because a Hub from before the desktop keeps
/// such a card in its saved order. With a new kind of name it would refuse the whole file.
pub const CARD: &str = "web.desktop";
pub const PROGRAM: &str = "/system/bin/lumo-desktop";
/// The first word after `open`. Raise the number with every change here that the other program
/// wouldn't understand, also of a `Job`. `lumo-desktop` refuses another one, and
/// `start/release.py` finds it in both programs, so no release has two that don't fit.
pub const PROTOCOL: &str = "lumo-desktop-protocol-0002";
/// Everything of the desktop on the TV's storage.
pub const FOLDER: &str = "/data/lumo-extras/desktop";
/// The name of `FOLDER` among the extras.
pub const PLACE: &str = "desktop";
/// In `FOLDER`. The installer writes it last.
pub const STAMP: &str = "installed";
/// In `FOLDER` too: everything a person keeps, its draft while it is made, and a note about a
/// repair that has failed. A reset of the TV deletes `HOME_FILES` and leaves the desktop itself
/// installed.
pub const HOME: &str = "home.ext4";
pub const HOME_DRAFT: &str = "home.new";
pub const HOME_NOTE: &str = "home.failed";
/// How often it was opened and crashed, for an assistant. It counts what one person did, so it
/// goes with the others.
pub const HEALTH: &str = "health";
/// In `FOLDER` too, with a number behind it: a paused desktop that had to leave the memory. The
/// files are worth nothing without the running TV, and `TIDY` deletes what is left of them.
pub const AWAY: &str = "swap.";
/// The word of `lumo-desktop` for that. It changes nothing else.
pub const TIDY: &str = "tidy";
pub const HOME_FILES: [&str; 4] = [HOME, HOME_DRAFT, HOME_NOTE, HEALTH];

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
/// A8R8G8B8 in local byte order, always opaque.
pub const FRAME_BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
/// More rectangles than this are no real change. The desktop's helper has the same limit.
const MOST: usize = 4096;
type Words = [u32; 4];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Why the desktop has to close.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum End {
    Memory = 1,
    Web = 2,
    Update = 3,
    /// Somebody pressed Power in Eco Mode.
    Power = 4,
    /// The sleep timer or a quiet evening ends the day in Eco Mode, perhaps with nobody there.
    Timer = 5,
}

impl End {
    pub const ALL: [Self; 5] = [
        Self::Memory,
        Self::Web,
        Self::Update,
        Self::Power,
        Self::Timer,
    ];

    fn from_number(number: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|&end| end as u32 == number)
    }
}

/// The person's answer when a window has unsaved work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    OpenDesktop,
    CloseAnyway,
}

/// What the person allows the pages in the desktop's browser. The TV itself is never part of
/// it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Access {
    #[default]
    Nothing = 0,
    Internet = 1,
    /// Also the devices at home.
    InternetAndHome = 2,
}

impl Access {
    fn from_number(number: u32) -> Self {
        [Self::Internet, Self::InternetAndHome]
            .into_iter()
            .find(|&access| access as u32 == number)
            .unwrap_or_default()
    }
}

/// Why the desktop didn't open, or ended without being asked to. Base has the words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Why {
    NotInstalled = 1,
    /// The image, its stamp or the folder isn't what the installer left.
    WrongStamp = 2,
    /// It is still open or still closing.
    InUse = 3,
    /// Another program has a loop device that the desktop needs.
    LoopBusy = 4,
    NoSpace = 5,
    HomeDamaged = 6,
    NoMemory = 7,
    /// No picture came in time.
    DidNotStart = 8,
    Crashed = 9,
    Other = 10,
    /// The installed desktop is for another version of Lumo TV.
    OtherVersion = 11,
    /// The new image of an update didn't start. The one before is back.
    UpdateFailed = 12,
}

impl Why {
    pub const ALL: [Self; 12] = [
        Self::NotInstalled,
        Self::WrongStamp,
        Self::InUse,
        Self::LoopBusy,
        Self::NoSpace,
        Self::HomeDamaged,
        Self::NoMemory,
        Self::DidNotStart,
        Self::Crashed,
        Self::Other,
        Self::OtherVersion,
        Self::UpdateFailed,
    ];
}

/// Work on the installed desktop while none runs. Base starts the desktop program with this one
/// word. The answer is the program's exit status, see `Outcome`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Job {
    /// Look for damage in the file with everything a person keeps. Changes nothing.
    Check,
    /// Only after a question on the TV, because something can be lost.
    Repair,
    /// Take the desktop from a USB drive, also as an update. The program writes how far it is
    /// to its standard output: a line with each new percent.
    Install,
    /// Keeps what a person keeps.
    Remove,
    /// Delete only that, or all of it with the desktop. Both need a question on the TV.
    DeleteFiles,
    RemoveAll,
}

impl Job {
    pub const ALL: [Self; 6] = [
        Self::Check,
        Self::Repair,
        Self::Install,
        Self::Remove,
        Self::DeleteFiles,
        Self::RemoveAll,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Repair => "repair",
            Self::Install => "install",
            Self::Remove => "remove",
            Self::DeleteFiles => "delete-files",
            Self::RemoveAll => "remove-all",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|job| job.word() == word)
    }
}

/// How a `Job` ended, as the exit status. Any other status is a failure that says nothing
/// about the desktop or its files.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Only after a repair: a second check found nothing.
    Sound = 20,
    /// Only after a check, which changed nothing.
    Repairable = 21,
    /// The program for repairs couldn't repair all of it, or failed again after a new start.
    Hopeless = 22,
    /// That program ran and failed itself. A new start of the TV may help.
    Failing = 23,
    /// Removed or deleted.
    Gone = 24,
    /// From here on only after `Install`.
    Installed = 30,
    /// The same one is there already, whole.
    SameVersion = 31,
    NoDrive = 32,
    /// The drive has no file with this name.
    NoFile = 33,
    /// It is damaged, or the owner of this TV has not signed it.
    NotOwners = 34,
    /// It is for another version of Lumo TV.
    OtherVersion = 35,
    NoSpace = 36,
    /// The drive can't be read, or somebody has pulled it out.
    DriveFailed = 37,
}

impl Outcome {
    pub const ALL: [Self; 13] = [
        Self::Sound,
        Self::Repairable,
        Self::Hopeless,
        Self::Failing,
        Self::Gone,
        Self::Installed,
        Self::SameVersion,
        Self::NoDrive,
        Self::NoFile,
        Self::NotOwners,
        Self::OtherVersion,
        Self::NoSpace,
        Self::DriveFailed,
    ];

    pub fn from_status(code: i32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|&outcome| outcome as i32 == code)
    }
}

/// Without Debug, like `Input`: no key can end up in a message by accident.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Ask {
    Input(Input),
    /// From a phone, and independent of the desktop's keyboard layout.
    #[cfg(any(test, feature = "typing"))]
    Type(Typed),
    Taken,
    Pause,
    Resume,
    /// Close all windows and end. The answer is `Ended`, or `Unsaved` if a window stays.
    Close(End),
    /// The person's answer to `Unsaved`.
    Choose(Decision),
    /// It counts from now on, also for connections that are open.
    Network(Access),
}

impl Ask {
    fn words(self) -> Words {
        match self {
            Self::Input(Input::Key { code, value }) => [1, code.into(), value as u32, 0],
            Self::Input(Input::Motion { dx, dy }) => [2, dx as u32, dy as u32, 0],
            Self::Input(Input::Wheel { x, y }) => [3, x as u32, y as u32, 0],
            Self::Input(_) => [4, 0, 0, 0],
            Self::Taken => [5, 0, 0, 0],
            Self::Pause => [6, 0, 0, 0],
            Self::Resume => [7, 0, 0, 0],
            Self::Close(reason) => [8, reason as u32, 0, 0],
            Self::Choose(Decision::OpenDesktop) => [9, 0, 0, 0],
            Self::Choose(Decision::CloseAnyway) => [9, 1, 0, 0],
            Self::Network(access) => [10, access as u32, 0, 0],
            #[cfg(any(test, feature = "typing"))]
            Self::Type(Typed::Char(char)) => [11, char.into(), 0, 0],
            #[cfg(any(test, feature = "typing"))]
            Self::Type(Typed::Stroke(stroke)) => {
                [12, stroke.code().into(), stroke.mods().into(), 0]
            }
        }
    }

    fn from_words(words: Words) -> Option<Self> {
        Some(match words {
            [1, code @ 0..768, value @ 0..=2, 0] => Self::Input(Input::Key {
                code: code as u16,
                value: value as i32,
            }),
            [2, dx, dy, 0] => Self::Input(Input::Motion {
                dx: dx as i32,
                dy: dy as i32,
            }),
            [3, x, y, 0] => Self::Input(Input::Wheel {
                x: x as i32,
                y: y as i32,
            }),
            [4, 0, 0, 0] => Self::Input(Input::Cancel),
            [5, 0, 0, 0] => Self::Taken,
            [6, 0, 0, 0] => Self::Pause,
            [7, 0, 0, 0] => Self::Resume,
            [8, reason, 0, 0] => Self::Close(End::from_number(reason)?),
            [9, 0, 0, 0] => Self::Choose(Decision::OpenDesktop),
            [9, 1, 0, 0] => Self::Choose(Decision::CloseAnyway),
            [10, access, 0, 0] => Self::Network(Access::from_number(access)),
            #[cfg(any(test, feature = "typing"))]
            [11, number, 0, 0] => Self::Type(Typed::char(number)?),
            #[cfg(any(test, feature = "typing"))]
            [12, code, mods, 0] => {
                let stroke = Stroke::new(code.try_into().ok()?, mods.try_into().ok()?)?;
                Self::Type(Typed::Stroke(stroke))
            }
            _ => return None,
        })
    }

    /// Never waits, because the TV's main loop sends these. If there is no room for sixteen
    /// bytes, the desktop has stopped listening long ago, and that is an error.
    pub fn send(self, stream: &UnixStream) -> Result<()> {
        let raw = bytes(self.words());
        // SAFETY: the kernel reads only this array during the call.
        let sent = unsafe {
            libc::send(
                stream.as_raw_fd(),
                raw.as_ptr().cast(),
                raw.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            )
        };
        match sent {
            0.. if sent as usize == raw.len() => Ok(()),
            0.. => Err(ErrorKind::WriteZero.into()),
            _ => Err(Error::last_os_error()),
        }
    }

    pub fn read(stream: &UnixStream) -> Result<Self> {
        Self::from_words(read(stream)?).ok_or_else(|| invalid("unknown request to the desktop"))
    }
}

#[derive(Debug)]
pub enum News {
    /// Once, before the first change. The file has `FRAME_BYTES`.
    Picture(File),
    /// At least one, and each of them is inside the picture.
    Changed(Vec<Rect>),
    Paused,
    Resumed,
    /// A window stayed open. The desktop is paused until `Ask::Choose`.
    Unsaved(End),
    /// Memory is short while the desktop is paused, and it couldn't leave the memory, with the
    /// kernel's number for the reason or 0. Base decides what to ask.
    Memory(u32),
    /// Memory was short, so the paused desktop is on the storage now: how many MiB, and how many
    /// milliseconds that took. After the next `Ask::Resume`, `Resumed` says that all is back.
    Away(u32, u32),
    /// Somebody has chosen the browser in the start menu, and this desktop has none yet.
    NoBrowser,
    /// A page has tried to reach the network while `Access::Nothing` counts. It comes at most
    /// once in a visit, and it never says which page or where to.
    WantsInternet,
    /// `None` for a normal end.
    Ended(Option<Why>),
}

impl News {
    pub fn read(stream: &UnixStream) -> Result<Self> {
        Ok(match read(stream)? {
            [1, WIDTH, HEIGHT, 0] => Self::Picture(receive_file(stream, b'L', true)?),
            [2, count, 0, 0] if (1..=MOST as u32).contains(&count) => {
                let rects = (0..count).map(|_| rect(read(stream)?));
                Self::Changed(rects.collect::<Result<_>>()?)
            }
            [3, 0, 0, 0] => Self::Paused,
            [4, 0, 0, 0] => Self::Resumed,
            [5, reason, 0, 0] => Self::Unsaved(
                End::from_number(reason).ok_or_else(|| invalid("unknown reason to close"))?,
            ),
            [6, reason, 0, 0] => Self::Memory(reason),
            [10, mib, millis, 0] => Self::Away(mib, millis),
            [8, 0, 0, 0] => Self::NoBrowser,
            [9, 0, 0, 0] => Self::WantsInternet,
            [7, 0, 0, 0] => Self::Ended(None),
            [7, number, 0, 0] => Self::Ended(Some(
                Why::ALL
                    .into_iter()
                    .find(|&why| why as u32 == number)
                    .ok_or_else(|| invalid("unknown end of the desktop"))?,
            )),
            _ => return Err(invalid("unknown news from the desktop")),
        })
    }

    pub fn write(&self, mut stream: &UnixStream) -> Result<()> {
        let words = match self {
            Self::Picture(file) => {
                stream.write_all(&bytes([1, WIDTH, HEIGHT, 0]))?;
                return send_file(stream, b"L", Some(file.as_fd()));
            }
            Self::Changed(rects) => {
                let rects = rects.iter().map(|r| [r.x, r.y, r.width, r.height]);
                let all = [[2, rects.len() as u32, 0, 0]].into_iter().chain(rects);
                let raw: Vec<u8> = all.flat_map(bytes).collect();
                return stream.write_all(&raw);
            }
            Self::Paused => [3, 0, 0, 0],
            Self::Resumed => [4, 0, 0, 0],
            Self::Unsaved(reason) => [5, *reason as u32, 0, 0],
            Self::Memory(reason) => [6, *reason, 0, 0],
            Self::Away(mib, millis) => [10, *mib, *millis, 0],
            Self::NoBrowser => [8, 0, 0, 0],
            Self::WantsInternet => [9, 0, 0, 0],
            Self::Ended(why) => [7, why.map_or(0, |why| why as u32), 0, 0],
        };
        stream.write_all(&bytes(words))
    }
}

fn rect([x, y, width, height]: Words) -> Result<Rect> {
    let inside =
        |at: u32, size: u32, all| size > 0 && at.checked_add(size).is_some_and(|n| n <= all);
    if !inside(x, width, WIDTH) || !inside(y, height, HEIGHT) {
        return Err(invalid("a change outside of the desktop"));
    }
    Ok(Rect {
        x,
        y,
        width,
        height,
    })
}

fn invalid(text: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, text)
}

fn read(mut stream: &UnixStream) -> Result<Words> {
    let mut raw = [0; 16];
    stream.read_exact(&mut raw)?;
    let word = |n: usize| u32::from_ne_bytes(raw[4 * n..4 * n + 4].try_into().unwrap());
    Ok([word(0), word(1), word(2), word(3)])
}

fn bytes(words: Words) -> [u8; 16] {
    let mut raw = [0; 16];
    for (to, word) in raw.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *to = word.to_ne_bytes();
    }
    raw
}

/// What is there, for what Base offers. The desktop program itself checks much more.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Found {
    /// Without `PROGRAM` there is no word about a desktop.
    pub has_program: bool,
    pub is_installed: bool,
    /// What a person has kept. It can also be left from a desktop that was removed.
    pub has_files: bool,
}

impl Found {
    /// A desktop that somebody has used.
    pub const ALL: Self = Self {
        has_program: true,
        is_installed: true,
        has_files: true,
    };

    pub fn look(program: &Path, folder: &Path) -> Self {
        let is_file = |path: &Path| path.symlink_metadata().is_ok_and(|m| m.is_file());
        let has_program = is_file(program);
        Self {
            has_program,
            is_installed: has_program && is_file(&folder.join(STAMP)),
            has_files: is_file(&folder.join(HOME)),
        }
    }
}

/// One byte with one open file. With `image`, it has to be a whole picture that the
/// receiver can't write to.
pub fn receive_file(stream: &UnixStream, expected: u8, image: bool) -> Result<File> {
    let mut marker = 0u8;
    let mut iov = libc::iovec {
        iov_base: (&mut marker as *mut u8).cast(),
        iov_len: 1,
    };
    let mut control = [0usize; 8];
    // SAFETY: The aligned buffer is larger than one cmsghdr and one int.
    // Set msg_controllen to precisely that length so the kernel closes any
    // extra descriptors. Adopt even a truncated message's first FD for drop.
    let file = unsafe {
        let mut msg: libc::msghdr = zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        let len = libc::CMSG_LEN(size_of::<i32>() as u32);
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = len as _;
        let n = libc::recvmsg(stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC);
        if n < 0 {
            return Err(Error::last_os_error());
        }
        let hdr = libc::CMSG_FIRSTHDR(&msg);
        if hdr.is_null()
            || (*hdr).cmsg_level != libc::SOL_SOCKET
            || (*hdr).cmsg_type != libc::SCM_RIGHTS
            || (*hdr).cmsg_len != len as _
        {
            return Err(invalid("missing desktop frame descriptor"));
        }
        let fd = libc::CMSG_DATA(hdr).cast::<i32>().read_unaligned();
        let file = File::from_raw_fd(fd);
        if n != 1
            || marker != expected
            || msg.msg_flags & libc::MSG_CTRUNC != 0
            || (image && libc::fcntl(fd, libc::F_GETFL) & libc::O_ACCMODE != libc::O_RDONLY)
        {
            return Err(invalid("invalid desktop frame descriptor"));
        }
        file
    };
    let meta = file.metadata()?;
    if image && (!meta.is_file() || meta.len() != FRAME_BYTES as u64) {
        return Err(invalid("bad frame size"));
    }
    Ok(file)
}

/// The packet in one piece, with an open file if there is one.
pub fn send_file(socket: &UnixStream, packet: &[u8], fd: Option<BorrowedFd<'_>>) -> Result<()> {
    let mut iov = libc::iovec {
        iov_base: packet.as_ptr().cast_mut().cast(),
        iov_len: packet.len(),
    };
    let mut control = [0usize; 8];
    // SAFETY: CMSG_SPACE for one int fits the aligned buffer. Both it and
    // the complete message live until sendmsg returns.
    let n = unsafe {
        let mut msg: libc::msghdr = zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        if let Some(fd) = fd {
            let len = size_of::<libc::c_int>() as u32;
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(len) as _;
            let hdr = libc::CMSG_FIRSTHDR(&msg);
            (*hdr).cmsg_level = libc::SOL_SOCKET;
            (*hdr).cmsg_type = libc::SCM_RIGHTS;
            (*hdr).cmsg_len = libc::CMSG_LEN(len) as _;
            libc::CMSG_DATA(hdr)
                .cast::<libc::c_int>()
                .write_unaligned(fd.as_raw_fd());
        }
        libc::sendmsg(socket.as_raw_fd(), &msg, libc::MSG_NOSIGNAL)
    };
    if n < 0 {
        return Err(Error::last_os_error());
    }
    if n as usize != packet.len() {
        return Err(ErrorKind::WriteZero.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_the_way() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let asks = [
            Ask::Input(Input::Key {
                code: 767,
                value: 2,
            }),
            Ask::Input(Input::Motion { dx: -5, dy: 7 }),
            Ask::Input(Input::Wheel { x: 0, y: -120 }),
            Ask::Input(Input::Cancel),
            Ask::Taken,
            Ask::Pause,
            Ask::Resume,
            Ask::Choose(Decision::OpenDesktop),
            Ask::Choose(Decision::CloseAnyway),
            Ask::Network(Access::Nothing),
            Ask::Network(Access::Internet),
            Ask::Network(Access::InternetAndHome),
            Ask::Type(Typed::Char('🌍')),
            Ask::Type(Typed::Stroke(Stroke::named("PAGE_DOWN", 15).unwrap())),
        ];
        for ask in asks.into_iter().chain(End::ALL.map(Ask::Close)) {
            ask.send(&a)?;
            assert!(Ask::read(&b)? == ask);
        }
        for words in [
            [0; 4],
            [1, 768, 0, 0],
            [1, 1, 3, 0],
            [6, 1, 0, 0],
            [8, 9, 0, 0],
            [10, 1, 1, 0],
            [11, 10, 0, 0],
            [11, 0xd800, 0, 0],
            [12, 14, 3, 0],
            [12, 28, 256, 0],
            [13; 4],
        ] {
            assert!(Ask::from_words(words).is_none());
        }
        for unknown in [3, u32::MAX] {
            let ask = Ask::from_words([10, unknown, 0, 0]);
            assert!(ask == Some(Ask::Network(Access::Nothing)));
        }
        Ok(())
    }

    #[test]
    fn a_request_never_waits_for_a_desktop_that_hangs() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let stuck = (0..1_000_000).find_map(|_| Ask::Taken.send(&a).err());
        assert_eq!(stuck.unwrap().kind(), ErrorKind::WouldBlock);
        drop(b);
        assert_eq!(
            Ask::Pause.send(&a).unwrap_err().kind(),
            ErrorKind::BrokenPipe
        );
        Ok(())
    }

    #[test]
    fn news_survive_the_way() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let rect = Rect {
            x: 1,
            y: 2,
            width: 3,
            height: 4,
        };
        News::Changed(vec![rect; 3]).write(&a)?;
        assert!(matches!(News::read(&b)?, News::Changed(r) if r == [rect; 3]));
        News::Unsaved(End::Timer).write(&a)?;
        assert!(matches!(News::read(&b)?, News::Unsaved(End::Timer)));
        News::NoBrowser.write(&a)?;
        assert!(matches!(News::read(&b)?, News::NoBrowser));
        News::WantsInternet.write(&a)?;
        assert!(matches!(News::read(&b)?, News::WantsInternet));
        News::Away(90, 2100).write(&a)?;
        assert!(matches!(News::read(&b)?, News::Away(90, 2100)));
        for why in Why::ALL.map(Some).into_iter().chain([None]) {
            News::Ended(why).write(&a)?;
            assert!(matches!(News::read(&b)?, News::Ended(end) if end == why));
        }
        for words in [
            [2, 0, 0, 0],
            [2, 4097, 0, 0],
            [1, 1280, 720, 0],
            [7, 13, 0, 0],
            [8, 1, 0, 0],
            [9, 1, 0, 0],
            [11, 0, 0, 0],
        ] {
            (&a).write_all(&bytes(words))?;
            assert!(News::read(&b).is_err());
        }
        Ok(())
    }

    #[test]
    fn a_change_stays_inside_the_picture() {
        assert!(rect([0, 0, WIDTH, HEIGHT]).is_ok());
        assert!(rect([WIDTH - 1, HEIGHT - 1, 1, 1]).is_ok());
        for words in [
            [0, 0, 0, 1],
            [0, 0, 1, 0],
            [1, 0, WIDTH, 1],
            [0, HEIGHT, 1, 1],
            [u32::MAX, 0, 2, 1],
        ] {
            assert!(rect(words).is_err(), "{words:?}");
        }
    }

    #[test]
    fn base_gets_only_a_whole_read_only_picture() -> Result<()> {
        // SAFETY: a new anonymous file that belongs to `writer`.
        let writer = unsafe { File::from_raw_fd(libc::memfd_create(c"picture".as_ptr(), 0)) };
        writer.set_len(FRAME_BYTES as u64)?;
        let reader = File::open(format!("/proc/self/fd/{}", writer.as_raw_fd()))?;
        let (a, b) = UnixStream::pair()?;
        News::Picture(reader.try_clone()?).write(&a)?;
        assert!(matches!(News::read(&b)?, News::Picture(_)));
        News::Picture(writer.try_clone()?).write(&a)?;
        assert!(News::read(&b).is_err());
        writer.set_len(FRAME_BYTES as u64 - 1)?;
        let (a, b) = UnixStream::pair()?;
        News::Picture(reader).write(&a)?;
        assert!(News::read(&b).is_err());
        Ok(())
    }

    #[test]
    fn the_card_waits_for_the_program_and_its_stamp() -> Result<()> {
        let folder = std::env::temp_dir().join(format!("lumo-desktop-card-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let program = folder.join("program");
        let found = |has_program, is_installed, has_files| {
            let expected = Found {
                has_program,
                is_installed,
                has_files,
            };
            assert_eq!(Found::look(&program, &folder), expected);
        };
        found(false, false, false);
        std::fs::write(folder.join(STAMP), "")?;
        found(false, false, false);
        std::fs::write(&program, "")?;
        found(true, true, false);
        std::fs::write(folder.join(HOME), "")?;
        std::fs::remove_file(folder.join(STAMP))?;
        found(true, false, true);
        std::fs::remove_dir_all(folder)
    }
}
