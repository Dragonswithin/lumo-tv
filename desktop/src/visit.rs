// SPDX-License-Identifier: GPL-2.0-or-later
//! One visit to the desktop, for Base. `serve` answers the messages of
//! `lumo_line::desktop`, which Base sends over the program's standard input, and passes on
//! what the desktop's helper reports over `channel`. If Base goes away, the desktop ends.
//! When the memory gets short, a paused desktop moves out of it (`Away`). Only if that fails, Base
//! hears `News::Memory` and closes the desktop.
//! `browser::broker` serves the browser's window and tabs, on the same thread. What they may
//! reach is Base's word alone, which goes straight on to `network::Keeper`.
use crate::browser::{Broker, Parts};
use crate::channel::{Control, Receiver, Sender};
use crate::network::Access;
use crate::session::{Away, Decision, MIB, Moved, Session};
use crate::stages;
use crate::trouble::Trouble;
use lumo_line::desktop::{self, HEIGHT, Rect, WIDTH};
pub use lumo_line::desktop::{Ask, News};
use lumo_line::hid::Input;
use std::io::{ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The time that a Web app has for its first picture too.
const FIRST: Duration = Duration::from_secs(45);
/// The window manager draws a black picture before the wallpaper is there. Base gets the
/// first one with something on it, and after this time whatever there is.
const BARE: Duration = Duration::from_secs(10);
/// How soon to look for room again when the helper has missed a report.
const AGAIN: Duration = Duration::from_millis(50);
/// Longer than the in-desktop script waits for its programs after the helper has ended.
const LAST: Duration = Duration::from_secs(6);
/// For a desktop that has to close and is not in the memory. Base takes one that says nothing for
/// 25 seconds for one with unsaved work, and the windows need two of them.
const RETURN: Duration = Duration::from_secs(20);
enum Finish {
    /// The desktop's first process or its helper has ended.
    Gone,
    /// Base asked for it, or Base is gone.
    Asked,
    NoPicture,
}

/// The browser of this visit. Its window starts when somebody first asks for it.
struct Browser<'a> {
    session: &'a Session,
    parts: Option<Parts<'a>>,
    broker: Option<Broker<'a>>,
    question: Question,
}

/// Base's question about the Internet. Once in a visit is enough, or a page could ask for ever.
#[derive(PartialEq)]
enum Question {
    NotYet,
    /// Base has heard that a page wants the Internet.
    Asked,
    /// Base has taken the keys back, for the question.
    Shown,
    Over,
}

/// An error means that nobody knows whether a permission still counts that has just been taken
/// away. The desktop has to end then.
fn allow(parts: Option<Parts<'_>>, access: desktop::Access) -> Result<()> {
    let Some(parts) = parts else { return Ok(()) };
    parts.network.allow(match access {
        desktop::Access::Nothing => Access::Nothing,
        desktop::Access::Internet => Access::Internet,
        desktop::Access::InternetAndHome => Access::InternetAndHome,
    })
}

impl Browser<'_> {
    fn open(&mut self, owner: &UnixStream, keys: &mut Sender) -> Result<()> {
        if self.broker.is_some() {
            return keys.show_window();
        }
        let Some(parts) = self.parts else {
            return News::NoBrowser.write(owner);
        };
        let (ours, window) = UnixStream::pair()?;
        keys.open_window(&window)?;
        self.broker = Some(Broker::new(self.session, parts, ours));
        Ok(())
    }

    fn watch(&self, out: &mut Vec<libc::pollfd>) {
        if let Some(broker) = &self.broker {
            broker.watch(out);
        }
    }

    fn due(&self) -> Option<Instant> {
        self.broker.as_ref()?.due()
    }

    /// An error is one of the window. It closes the browser and not the desktop.
    fn serve(&mut self) {
        let stays = self
            .broker
            .as_mut()
            .is_none_or(|b| b.serve().unwrap_or(false));
        if !stays {
            self.broker = None;
        }
    }

    fn wants_internet(&mut self) -> bool {
        let wants = self.broker.as_ref().is_some_and(Broker::wants_internet);
        if !wants || self.question != Question::NotYet {
            return false;
        }
        self.question = Question::Asked;
        true
    }

    /// Base says nothing about a no. But when the keys come back, the question is over, and
    /// a yes has come before them.
    fn keys(&mut self, is_taken: bool) {
        match self.question {
            Question::Asked if is_taken => self.question = Question::Shown,
            Question::Shown if !is_taken => {
                self.question = Question::Over;
                if let Some(parts) = self.parts {
                    parts.network.not_now();
                }
            }
            _ => {}
        }
    }
}

/// Runs until the desktop has ended. No process of it is left then. Without `parts` there is
/// no browser, and Base says so when somebody chooses it. `shown` becomes true with the first
/// picture, whatever comes after it.
pub fn serve(
    owner: &UnixStream,
    mut session: Session,
    away: &mut Away,
    parts: Option<Parts<'_>>,
    shown: &mut bool,
) -> std::result::Result<(), Trouble> {
    // A message is complete once it starts. A Base that hangs must not keep the desktop.
    owner.set_read_timeout(Some(Duration::from_secs(2)))?;
    owner.set_write_timeout(Some(Duration::from_secs(10)))?;
    let finish = run(owner, &session, away, parts, shown);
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
        Finish::Gone if clean && *shown => Ok(()),
        Finish::Gone if *shown => Err(Trouble::Crashed),
        Finish::Gone | Finish::NoPicture => Err(Trouble::DidNotStart),
    }
}

fn run(
    owner: &UnixStream,
    session: &Session,
    away: &mut Away,
    parts: Option<Parts<'_>>,
    shown: &mut bool,
) -> Result<Finish> {
    let end = Instant::now() + FIRST;
    // Before the first picture nothing is open that could be lost, so Pause ends it too.
    let early = |ask| matches!(ask, Ask::Pause | Ask::Close(_) | Ask::Choose(_));
    let first = |channel: RawFd, end: Instant| -> Result<Option<Finish>> {
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Some(Finish::NoPicture));
            }
            let monitor = session.notification().as_fd().as_raw_fd();
            let [asked, picture, over] = ready([owner.as_raw_fd(), channel, monitor], Some(left))?;
            if asked {
                match Ask::read(owner) {
                    Ok(Ask::Network(access)) => {
                        if allow(parts, access).is_err() {
                            return Ok(Some(Finish::Gone));
                        }
                    }
                    Ok(ask) if !early(ask) => {}
                    _ => return Ok(Some(Finish::Asked)),
                }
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
    if let Some(finish) = first(channel, end)? {
        return Ok(finish);
    }
    stages::over("the helper is connected to the window manager");
    let Ok(control) = Control::for_session(session) else {
        return Ok(Finish::Gone);
    };
    let (mut keys, mut frames) = control.split();
    if let Some(finish) = first(channel, end)? {
        return Ok(finish);
    }
    stages::over("the window manager has drawn");
    let patience = end.min(Instant::now() + BARE);
    loop {
        match frames.poll(Duration::ZERO) {
            Ok(Some(update)) if update.is_bare()? => {}
            Ok(Some(_)) => break,
            Ok(None) => match first(channel, patience)? {
                // It is black and stays so. The helper may already work on its next change,
                // which then corrects what Base reads now.
                Some(Finish::NoPicture) => break,
                Some(finish) => return Ok(finish),
                None => {}
            },
            Err(_) => return Ok(Finish::Gone),
        }
    }
    stages::picture();
    News::Picture(frames.picture()?).write(owner)?;
    News::Changed(vec![Rect {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
    }])
    .write(owner)?;
    *shown = true;
    let browser = Browser {
        session,
        parts,
        broker: None,
        question: Question::NotYet,
    };
    live(owner, session, away, browser, &mut keys, &mut frames)
}

/// `held` is a change that Base hasn't taken. `due` means that it has, and that the helper
/// may go on as soon as the desktop is visible. Otherwise the helper is at work and its
/// next change makes the channel readable.
fn live(
    owner: &UnixStream,
    session: &Session,
    away: &mut Away,
    mut browser: Browser<'_>,
    keys: &mut Sender,
    frames: &mut Receiver<'_>,
) -> Result<Finish> {
    let (mut held, mut due) = (true, false);
    // Since when the memory is short for a paused desktop that is still in it.
    let mut short: Option<Instant> = None;
    loop {
        let visible = session.visible();
        short.take_if(|_| visible);
        if let Some(since) = short {
            match away.leave(session, &|| is_waiting(owner)) {
                // It goes on after the answer.
                Ok(Moved::Interrupted) => {}
                Ok(Moved::Out(bytes)) => {
                    short = None;
                    let millis = since.elapsed().as_millis() as u32;
                    News::Away((bytes / MIB) as u32, millis).write(owner)?;
                }
                Err(error) => {
                    short = None;
                    let number = error.raw_os_error().unwrap_or_default();
                    News::Memory(number as u32).write(owner)?;
                }
            }
        }
        if due && visible {
            due = false;
            match change(owner, frames)? {
                Some(more) => held = more,
                None => return Ok(Finish::Gone),
            }
        }
        // It may have been too busy for the last reports of the keyboard and the mouse.
        if keys.catch_up().is_err() {
            return Ok(Finish::Gone);
        }
        if frames.browser_asked() && browser.open(owner, keys).is_err() {
            return Ok(Finish::Gone);
        }
        let channel = if visible && !held && !due {
            session.channel().as_raw_fd()
        } else {
            -1
        };
        let monitor = session.notification().as_fd().as_raw_fd();
        let (mut tabs, mut due_at) = (Vec::new(), None);
        if visible {
            browser.watch(&mut tabs);
            due_at = browser.due();
        }
        let again = (visible && keys.is_behind()).then_some(AGAIN);
        let wait = due_at.map(|at| at.saturating_duration_since(Instant::now()));
        let wait = wait.into_iter().chain(again).min();
        let fds = [owner.as_raw_fd(), channel, monitor, away.over()];
        let [asked, picture, notified, is_back] = ready_with(fds, &mut tabs, wait)?;
        if is_back {
            away.finish();
            if visible {
                News::Resumed.write(owner)?;
            }
        }
        if tabs.iter().any(|fd| fd.revents != 0) || due_at.is_some_and(|at| at <= Instant::now()) {
            browser.serve();
            if browser.wants_internet() {
                News::WantsInternet.write(owner)?;
            }
        }
        if notified {
            match session.pressure_pending(Duration::ZERO) {
                // Closing one that is away would first bring all of it back.
                Ok(true) if !away.rests() => short = Some(Instant::now()),
                Ok(true) => {}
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
            Ask::Input(event) => {
                browser.keys(event == Input::Cancel);
                if !arrived(keys.input(event), session) {
                    return Ok(Finish::Gone);
                }
            }
            Ask::Type(typed) => {
                browser.keys(false);
                if !arrived(keys.typed(typed), session) {
                    return Ok(Finish::Gone);
                }
            }
            Ask::Taken => due |= std::mem::take(&mut held),
            Ask::Network(access) => {
                if allow(browser.parts, access).is_err() {
                    return Ok(Finish::Gone);
                }
            }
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
                away.back()?;
                if !away.is_away() {
                    News::Resumed.write(owner)?;
                }
            }
            Ask::Close(reason) => {
                // The windows have only two seconds for their answer.
                away.back()?;
                away.wait(RETURN, &|| false);
                match session.ask_end(keys, reason)? {
                    None => return Ok(Finish::Asked),
                    Some(_) => News::Unsaved(reason).write(owner)?,
                }
            }
            Ask::Choose(Decision::CloseAnyway) => {
                session.request_stop()?;
                return Ok(Finish::Asked);
            }
        }
    }
}

/// Whether Base has said something, or is gone.
fn is_waiting(owner: &UnixStream) -> bool {
    ready([owner.as_raw_fd()], Some(Duration::ZERO)).is_ok_and(|[asked]| asked)
}

/// Whether the helper is still there. A last report can cross with Pause. It is dropped, not
/// kept for later.
fn arrived(sent: Result<()>, session: &Session) -> bool {
    match sent {
        Ok(()) => true,
        Err(error) => error.kind() == ErrorKind::WouldBlock && !session.visible(),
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

fn ready<const N: usize>(fds: [RawFd; N], wait: Option<Duration>) -> Result<[bool; N]> {
    ready_with(fds, &mut Vec::new(), wait)
}

/// Which of them can be read or have ended. A negative number is left out. `more` gets its
/// answers in place.
fn ready_with<const N: usize>(
    fds: [RawFd; N],
    more: &mut Vec<libc::pollfd>,
    wait: Option<Duration>,
) -> Result<[bool; N]> {
    let fds = fds.map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    more.splice(..0, fds);
    // Rounded up, so that a last half millisecond doesn't become a busy loop.
    let millis = wait.map_or(-1, |t| t.as_millis().min(60_000) as i32 + 1);
    // SAFETY: poll writes only to this list.
    let found = unsafe { libc::poll(more.as_mut_ptr(), more.len() as _, millis) };
    if found < 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
        more.iter_mut().for_each(|fd| fd.revents = 0);
    }
    let mut first = more.drain(..N).map(|fd| fd.revents != 0);
    Ok([(); N].map(|()| first.next().unwrap_or(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_end_wakes_the_loop() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let soon = Some(Duration::from_millis(1));
        assert_eq!(ready([b.as_raw_fd(), -1], soon)?, [false, false]);
        drop(a);
        assert_eq!(ready([b.as_raw_fd(), -1], None)?, [true, false]);
        assert!(Ask::read(&b).is_err());
        let mut more = vec![libc::pollfd {
            fd: b.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        }];
        assert_eq!(
            ready_with([-1, b.as_raw_fd(), -1], &mut more, None)?,
            [false, true, false]
        );
        assert!(more.len() == 1 && more[0].revents != 0);
        Ok(())
    }
}
