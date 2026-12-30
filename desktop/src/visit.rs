// SPDX-License-Identifier: GPL-2.0-or-later
//! One visit to the desktop, for Base. `serve` answers the messages of
//! `lumo_line::desktop`, which Base sends over the program's standard input, and passes on
//! what the desktop's helper reports over `channel`. If Base goes away, the desktop ends.
use crate::channel::{Control, Receiver, Sender};
use crate::session::{Decision, Session};
use crate::stages;
use crate::trouble::Trouble;
pub use lumo_line::desktop::{Ask, News};
use lumo_line::desktop::{HEIGHT, Rect, WIDTH};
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
/// Longer than the in-desktop script waits for its programs after the helper has ended.
const LAST: Duration = Duration::from_secs(6);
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
    let first = |channel: RawFd, end: Instant| -> Result<Option<Finish>> {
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
    stages::over("there is a wallpaper, Base gets the picture");
    News::Picture(frames.picture()?).write(owner)?;
    News::Changed(vec![Rect {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
    }])
    .write(owner)?;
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
        Ok(None) => {
            if frames.browser_asked() {
                News::NoBrowser.write(owner)?;
            }
            Ok(Some(false))
        }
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
