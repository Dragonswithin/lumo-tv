// SPDX-License-Identifier: GPL-2.0-or-later
//! One visit to the desktop, for Base. Base starts `lumo-desktop open` with one end of a
//! Unix stream as its standard input. Both are root.
//!
//! Each message is four u32 in local byte order: a kind and three values. `Ask` goes to
//! the desktop program and `News` comes back. After `News::Picture` follows the byte `L`
//! with the read-only picture file. After `News::Changed` follow the rectangles, four u32
//! each. Base answers every `Changed` with `Ask::Taken` once it has read those rows, also
//! while it hides the desktop. Until then the picture doesn't change. After `Resumed` it
//! draws the whole file again.
//!
//! The visit ends with `News::Ended` and then the end of the program. If Base goes away, the
//! desktop ends with it. No message has typed text, a window title or a file name, and keys
//! never reach a log.
use crate::channel::{Control, Receiver, Sender, send_raw};
use crate::session::{Decision, End, Session};
use crate::trouble::Trouble;
use crate::{HEIGHT, Input, Rect, WIDTH, invalid};
use std::fs::File;
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The time that a Web app has for its first picture too.
const FIRST: Duration = Duration::from_secs(45);
/// Longer than the in-desktop script waits for its programs after the helper has ended.
const LAST: Duration = Duration::from_secs(6);
/// More rectangles than this are no real change. The helper has the same limit.
const MOST: usize = 4096;
type Words = [u32; 4];

/// Without Debug, like `Input`: no key can end up in a message by accident.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Ask {
    Input(Input),
    Taken,
    Pause,
    Resume,
    /// Close all windows and end. The answer is `Ended`, or `Unsaved` if a window stays.
    Close(End),
    /// The person's answer to `Unsaved`.
    Choose(Decision),
}

impl Ask {
    pub fn words(self) -> Words {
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
        }
    }

    pub fn from_words(words: Words) -> Option<Self> {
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
            _ => return None,
        })
    }

    pub fn write(self, stream: &UnixStream) -> Result<()> {
        write(stream, self.words(), &[])
    }

    fn read(stream: &UnixStream) -> Result<Self> {
        Self::from_words(read(stream)?).ok_or_else(|| invalid("unknown request to the desktop"))
    }
}

#[derive(Debug)]
pub enum News {
    /// Once, before the first change. The file has `FRAME_BYTES`.
    Picture(File),
    Changed(Vec<Rect>),
    Paused,
    Resumed,
    /// A window stayed open. The desktop is paused until `Ask::Choose`.
    Unsaved(End),
    /// Memory is short while the desktop is paused. Base decides what to ask.
    Memory,
    /// Zero for a normal end, otherwise the number of a `Trouble`.
    Ended(u32),
}

impl News {
    pub fn read(stream: &UnixStream) -> Result<Self> {
        Ok(match read(stream)? {
            [1, WIDTH, HEIGHT, 0] => Self::Picture(crate::channel::descriptor(stream, b'L', true)?),
            [2, count, 0, 0] if (1..=MOST as u32).contains(&count) => {
                let rects = (0..count).map(|_| {
                    let [x, y, width, height] = read(stream)?;
                    Ok(Rect {
                        x,
                        y,
                        width,
                        height,
                    })
                });
                Self::Changed(rects.collect::<Result<_>>()?)
            }
            [3, 0, 0, 0] => Self::Paused,
            [4, 0, 0, 0] => Self::Resumed,
            [5, reason, 0, 0] => Self::Unsaved(
                End::from_number(reason).ok_or_else(|| invalid("unknown reason to close"))?,
            ),
            [6, 0, 0, 0] => Self::Memory,
            [7, code, 0, 0] => Self::Ended(code),
            _ => return Err(invalid("unknown news from the desktop")),
        })
    }

    pub fn write(&self, stream: &UnixStream) -> Result<()> {
        let words = match self {
            Self::Picture(file) => {
                write(stream, [1, WIDTH, HEIGHT, 0], &[])?;
                return send_raw(stream, b"L", Some(file.as_fd()));
            }
            Self::Changed(rects) => return write(stream, [2, rects.len() as u32, 0, 0], rects),
            Self::Paused => [3, 0, 0, 0],
            Self::Resumed => [4, 0, 0, 0],
            Self::Unsaved(reason) => [5, *reason as u32, 0, 0],
            Self::Memory => [6, 0, 0, 0],
            Self::Ended(code) => [7, *code, 0, 0],
        };
        write(stream, words, &[])
    }
}

fn read(mut stream: &UnixStream) -> Result<Words> {
    let mut raw = [0; 16];
    stream.read_exact(&mut raw)?;
    let word = |n: usize| u32::from_ne_bytes(raw[4 * n..4 * n + 4].try_into().unwrap());
    Ok([word(0), word(1), word(2), word(3)])
}

fn write(mut stream: &UnixStream, words: Words, rects: &[Rect]) -> Result<()> {
    let mut raw = Vec::with_capacity(16 + 16 * rects.len());
    let rects = rects.iter().map(|r| [r.x, r.y, r.width, r.height]);
    for word in std::iter::once(words).chain(rects).flatten() {
        raw.extend(word.to_ne_bytes());
    }
    stream.write_all(&raw)
}

enum Finish {
    /// The desktop's first process or its helper has ended.
    Gone,
    /// Base asked for it, or Base is gone.
    Asked,
    NoPicture,
}

/// Runs until the desktop has ended. No process of it is left then.
pub fn serve(owner: &UnixStream, mut session: Session) -> std::result::Result<(), Trouble> {
    // A message is complete once it starts. A Base that hangs must not keep the desktop.
    owner.set_read_timeout(Some(Duration::from_secs(2)))?;
    owner.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut shown = false;
    let finish = run(owner, &session, &mut shown);
    let end = Instant::now() + LAST;
    let mut code = None;
    while matches!(finish, Ok(Finish::Gone)) && code.is_none() && Instant::now() < end {
        code = session.try_wait()?.map(|status| status.code());
        sleep(Duration::from_millis(25));
    }
    let clean = code == Some(Some(0));
    session.stop()?;
    match finish? {
        Finish::Asked => Ok(()),
        Finish::Gone if clean && shown => Ok(()),
        Finish::Gone if shown => Err(Trouble::Crashed),
        Finish::Gone | Finish::NoPicture => Err(Trouble::DidNotStart),
    }
}

fn run(owner: &UnixStream, session: &Session, shown: &mut bool) -> Result<Finish> {
    let end = Instant::now() + FIRST;
    // Before the first picture nothing is open that could be lost, so Pause ends it too.
    let early = |ask| matches!(ask, Ask::Pause | Ask::Close(_) | Ask::Choose(_));
    let first = |channel: RawFd| -> Result<Option<Finish>> {
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Some(Finish::NoPicture));
            }
            let monitor = session.notification().as_fd().as_raw_fd();
            let [asked, picture, over] = ready([owner.as_raw_fd(), channel, monitor], Some(left))?;
            if asked && !matches!(Ask::read(owner), Ok(ask) if !early(ask)) {
                return Ok(Some(Finish::Asked));
            }
            if over {
                return Ok(Some(Finish::Gone));
            }
            if picture {
                return Ok(None);
            }
        }
    };
    let channel = session.channel().as_raw_fd();
    if let Some(finish) = first(channel)? {
        return Ok(finish);
    }
    let Ok(control) = Control::for_session(session) else {
        return Ok(Finish::Gone);
    };
    let (mut keys, mut frames) = control.split();
    if let Some(finish) = first(channel)? {
        return Ok(finish);
    }
    let Ok(Some(update)) = frames.poll(Duration::ZERO) else {
        return Ok(Finish::Gone);
    };
    let damage = update.damage;
    News::Picture(frames.picture()?).write(owner)?;
    News::Changed(damage).write(owner)?;
    *shown = true;
    live(owner, session, &mut keys, &mut frames)
}

/// `held` is a change that Base hasn't taken. `due` means that it has, and that the helper
/// may go on as soon as the desktop is visible. Otherwise the helper is at work and its
/// next change makes the channel readable.
fn live(
    owner: &UnixStream,
    session: &Session,
    keys: &mut Sender,
    frames: &mut Receiver<'_>,
) -> Result<Finish> {
    let (mut held, mut due) = (true, false);
    loop {
        let visible = session.visible();
        if due && visible {
            due = false;
            match change(owner, frames)? {
                Some(more) => held = more,
                None => return Ok(Finish::Gone),
            }
        }
        let channel = if visible && !held && !due {
            session.channel().as_raw_fd()
        } else {
            -1
        };
        let monitor = session.notification().as_fd().as_raw_fd();
        let [asked, picture, notified] = ready([owner.as_raw_fd(), channel, monitor], None)?;
        if notified {
            match session.pressure_pending(Duration::ZERO) {
                Ok(true) => News::Memory.write(owner)?,
                Ok(false) => {}
                Err(_) => return Ok(Finish::Gone),
            }
        }
        if picture {
            match change(owner, frames)? {
                Some(more) => held = more,
                None => return Ok(Finish::Gone),
            }
        }
        if !asked {
            continue;
        }
        let Ok(ask) = Ask::read(owner) else {
            return Ok(Finish::Asked);
        };
        match ask {
            Ask::Input(event) => match keys.input(event) {
                // A last report can cross with Pause. It is dropped, not kept for later.
                Err(e) if e.kind() == ErrorKind::WouldBlock && !session.visible() => {}
                Err(_) => return Ok(Finish::Gone),
                Ok(()) => {}
            },
            Ask::Taken => due |= std::mem::take(&mut held),
            Ask::Pause => {
                // The helper may be too slow to let go of the keys. The pause still counts.
                let parked = session.park(keys);
                if !session.frozen()? {
                    return parked.map(|()| Finish::Gone);
                }
                News::Paused.write(owner)?;
            }
            Ask::Resume | Ask::Choose(Decision::OpenDesktop) => {
                session.resume()?;
                News::Resumed.write(owner)?;
            }
            Ask::Close(reason) => match session.ask_end(keys, reason)? {
                None => return Ok(Finish::Asked),
                Some(_) => News::Unsaved(reason).write(owner)?,
            },
            Ask::Choose(Decision::CloseAnyway) => {
                session.request_stop()?;
                return Ok(Finish::Asked);
            }
        }
    }
}

/// Lets the helper go on and passes a change to Base if there is one. None if it is gone.
fn change(owner: &UnixStream, frames: &mut Receiver<'_>) -> Result<Option<bool>> {
    match frames.poll(Duration::ZERO) {
        Ok(None) => Ok(Some(false)),
        Ok(Some(update)) => {
            News::Changed(update.damage).write(owner)?;
            Ok(Some(true))
        }
        Err(_) => Ok(None),
    }
}

/// Which of them can be read or have ended. A negative number is left out.
fn ready<const N: usize>(fds: [RawFd; N], wait: Option<Duration>) -> Result<[bool; N]> {
    let mut list = fds.map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    // Rounded up, so that a last half millisecond doesn't become a busy loop.
    let millis = wait.map_or(-1, |t| t.as_millis().min(60_000) as i32 + 1);
    // SAFETY: poll writes only to this array.
    if unsafe { libc::poll(list.as_mut_ptr(), N as _, millis) } < 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
        return Ok([false; N]);
    }
    Ok(list.map(|fd| fd.revents != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAME_BYTES;
    use std::os::fd::FromRawFd;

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
        ];
        for ask in asks.into_iter().chain(End::ALL.map(Ask::Close)) {
            ask.write(&a)?;
            assert!(Ask::read(&b)? == ask);
        }
        for words in [
            [0; 4],
            [1, 768, 0, 0],
            [1, 1, 3, 0],
            [6, 1, 0, 0],
            [8, 9, 0, 0],
            [10; 4],
        ] {
            assert!(Ask::from_words(words).is_none());
        }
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
        News::Ended(9).write(&a)?;
        assert!(matches!(News::read(&b)?, News::Ended(9)));
        for words in [
            [2, 0, 0, 0],
            [2, 4097, 0, 0],
            [1, 1280, 720, 0],
            [8, 0, 0, 0],
        ] {
            write(&a, words, &[])?;
            assert!(News::read(&b).is_err());
        }
        Ok(())
    }

    #[test]
    fn base_gets_only_a_whole_read_only_picture() -> Result<()> {
        // SAFETY: a new anonymous file that belongs to `writer`.
        let writer = unsafe { File::from_raw_fd(libc::memfd_create(c"picture".as_ptr(), 0)) };
        writer.set_len(FRAME_BYTES as u64)?;
        let reader = File::open(format!("/proc/self/fd/{}", writer.as_raw_fd()))?;
        let (a, b) = UnixStream::pair()?;
        News::Picture(reader).write(&a)?;
        assert!(matches!(News::read(&b)?, News::Picture(_)));
        News::Picture(writer).write(&a)?;
        assert!(News::read(&b).is_err());
        Ok(())
    }

    #[test]
    fn a_closed_end_wakes_the_loop() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let soon = Some(Duration::from_millis(1));
        assert_eq!(ready([b.as_raw_fd(), -1], soon)?, [false, false]);
        drop(a);
        assert_eq!(ready([b.as_raw_fd(), -1], None)?, [true, false]);
        assert!(Ask::read(&b).is_err());
        Ok(())
    }
}
