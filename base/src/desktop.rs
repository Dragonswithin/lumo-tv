// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts the optional desktop, pauses it and ends it. `Tv::desktop_wish` says what should
//! run, and `Owner::follow` compares that with what it has asked for so far. It also passes
//! on the reports of the keyboard and the mouse that `Tv` has left for the desktop, and lets
//! go of all keys there when the TV takes them back. The program hears what its pages may
//! reach before anything else, and again after each change. The messages are in
//! `lumo_line::desktop`.
//!
//! The TV's main loop only sends sixteen bytes at a time and never waits. A thread of each
//! visit starts `lumo-desktop open`, reads its news, copies the changed rows out of the
//! picture file and in the end reaps the program. The program gets no signal when Base
//! dies: it notices that its socket has closed, ends the desktop and writes Home out.
//! `work` runs the same program to install, repair or delete the desktop.
//!
//! When the memory gets short, the program moves a paused desktop onto the storage by itself and
//! says so. Coming back can take a moment, so `Tv` hears when that begins and when it is over.
use lumo_base::note;
use lumo_base::tv::{DesktopLeave, DesktopWish, Tv};
use lumo_line::desktop::{
    self, AWAY, Access, Ask, Decision, End, Found, HEIGHT, News, Outcome, PROTOCOL, Rect, TIDY,
    WIDTH, Why,
};
use lumo_line::hid::Input;
use lumo_line::web::{Frame, MAGIC, Message};
use std::fs::File;
use std::io::{ErrorKind, Read, Result};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

mod work;

/// How long the program may take after its last word or ours. It gives the desktop three
/// seconds and then writes Home out.
const LAST: Duration = Duration::from_secs(10);
/// The desktop is drawn at 720p and enlarged. The keyboard has the American layout.
const LOOKS: [&str; 3] = ["1280", "us", ""];

pub enum Event {
    /// Everything but a picture and the end.
    News(u64, News),
    Picture(u64, Frame),
    /// The program is gone.
    Ended(u64, Option<Why>),
    /// How far a job is, in percent.
    Progress(u64, u8),
    /// A job is over. Without an answer it couldn't be done.
    Done(u64, Option<Outcome>),
}

/// Our end of the socket to one desktop. Without it, that desktop ends.
struct Line {
    ticket: u64,
    stream: UnixStream,
    is_visible: bool,
    has_keys: bool,
    /// What it has heard about that. None before its first word.
    access: Option<Access>,
    /// It has been asked to make room, and nobody has seen it since.
    makes_room: bool,
    /// It is on the storage and not in the memory.
    is_away: bool,
    /// Since when somebody waits for it to come back from there.
    returns: Option<Instant>,
    /// What it has last heard about closing, because the TV turns off.
    leave: Option<DesktopLeave>,
}

impl Drop for Line {
    fn drop(&mut self) {
        // The thread of the visit has a second handle, so closing this one is not enough.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

pub struct Owner {
    program: PathBuf,
    folder: PathBuf,
    events: Sender<super::Event>,
    line: Option<Line>,
    /// Whether anybody has looked yet if a desktop is installed.
    has_looked: bool,
    /// Alive until the program of the last visit has been reaped. Only then may another one
    /// start, because both would need the same files.
    running: Weak<()>,
    /// The TV can lose its power while this one works, and nothing is lost.
    may_cut: bool,
}

impl Owner {
    pub fn new(events: Sender<super::Event>) -> Self {
        Self {
            program: desktop::PROGRAM.into(),
            folder: desktop::FOLDER.into(),
            events,
            line: None,
            has_looked: false,
            running: Weak::new(),
            may_cut: false,
        }
    }

    pub fn hear(&mut self, event: Event, tv: &mut Tv, now: Instant) {
        let (ticket, done) = match event {
            Event::Picture(ticket, frame) => {
                tv.desktop_picture(ticket, frame);
                (ticket, self.tell(ticket, Ask::Taken))
            }
            Event::News(ticket, News::Memory(reason)) => {
                let reason = std::io::Error::from_raw_os_error(reason as i32);
                note!("Desktop can't leave the memory: {reason}");
                // Somebody can have opened it again in the same moment.
                let line = self.line.as_mut().filter(|line| line.ticket == ticket);
                let asks = line.is_some_and(|line| {
                    !line.is_visible && !std::mem::replace(&mut line.makes_room, true)
                });
                let ask = Ask::Close(End::Memory);
                (ticket, if asks { self.tell(ticket, ask) } else { Ok(()) })
            }
            Event::News(ticket, News::Unsaved(_)) => return tv.desktop_unsaved(ticket),
            Event::News(ticket, News::NoBrowser) => return tv.desktop_no_browser(ticket, now),
            Event::News(ticket, News::WantsInternet) => {
                return tv.desktop_wants_internet(ticket, now);
            }
            Event::News(ticket, News::Away(mib, millis)) => {
                note!("Desktop has left the memory: {mib} MiB written in {millis} ms");
                let line = self.line.as_mut().filter(|line| line.ticket == ticket);
                line.into_iter().for_each(|line| line.is_away = true);
                return tv.desktop_is_away(ticket);
            }
            Event::News(ticket, News::Resumed) => {
                let line = self.line.as_mut().filter(|line| line.ticket == ticket);
                let Some(line) = line else { return };
                line.is_away = false;
                if let Some(since) = line.returns.take() {
                    let millis = now.duration_since(since).as_millis();
                    note!("Desktop is back in the memory after {millis} ms");
                }
                return tv.desktop_is_back(ticket);
            }
            Event::News(..) => return,
            Event::Progress(ticket, percent) => return tv.desktop_progress(ticket, percent),
            Event::Done(ticket, outcome) => {
                tv.desktop_found(self.look());
                return tv.desktop_done(ticket, outcome, now);
            }
            Event::Ended(ticket, why) => {
                if let Some(why) = why {
                    note!("Desktop has ended: {why:?}");
                }
                self.line.take_if(|line| line.ticket == ticket);
                // The first visit has made Home, and a failed update has gone back.
                tv.desktop_found(self.look());
                self.tidy();
                return tv.desktop_ended(ticket, why, now);
            }
        };
        if let Err(why) = done {
            tv.desktop_ended(ticket, Some(why), now);
        }
    }

    /// Call it after everything that can have changed the state, like the other programs.
    pub fn follow(&mut self, tv: &mut Tv, now: Instant) {
        // The first time for the menu, which can open before the Hub.
        let is_new = !std::mem::replace(&mut self.has_looked, true);
        if is_new || tv.needs_web_offers() {
            tv.desktop_found(self.look());
        }
        if is_new {
            self.tidy();
        }
        let wish = tv.desktop_wish();
        let reports = tv.desktop_reports(now);
        let done = self.obey(wish, || tv.clock_for_programs());
        let line = self
            .line
            .as_mut()
            .filter(|line| line.is_away && line.is_visible);
        if let Some(line) = line
            && line.returns.is_none()
        {
            line.returns = Some(now);
            tv.desktop_comes_back(line.ticket, now);
        }
        let done = done.and_then(|()| self.allow(wish));
        let done = done.and_then(|()| self.pass_on(reports));
        let done = done.and_then(|()| self.close(wish));
        if let (Some(wish), Err(why)) = (wish, done) {
            tv.desktop_ended(wish.ticket, Some(why), now);
        }
        if self.running.strong_count() == 0
            && let Some((ticket, job)) = tv.desktop_job()
        {
            self.work(ticket, job);
        }
    }

    fn look(&self) -> Found {
        Found::look(&self.program, &self.folder)
    }

    /// Start, pause, go on or end, whatever is missing for this wish.
    fn obey(
        &mut self,
        wish: Option<DesktopWish>,
        clock: impl FnOnce() -> (&'static str, String),
    ) -> std::result::Result<(), Why> {
        self.line
            .take_if(|line| wish.is_none_or(|wish| wish.ticket != line.ticket));
        let Some(DesktopWish {
            ticket,
            is_visible,
            has_keys,
            ..
        }) = wish
        else {
            return Ok(());
        };
        if let Some(line) = &mut self.line {
            let had_keys = std::mem::replace(&mut line.has_keys, has_keys);
            if line.is_visible == is_visible {
                // A menu is over it now. A pause lets go of the keys itself.
                let is_taken = is_visible && had_keys && !has_keys;
                return match is_taken {
                    true => self.tell(ticket, Ask::Input(Input::Cancel)),
                    false => Ok(()),
                };
            }
            line.is_visible = is_visible;
            line.makes_room = false;
            return self.tell(ticket, if is_visible { Ask::Resume } else { Ask::Pause });
        }
        if self.running.strong_count() != 0 {
            // The last one is still closing. Its end wakes the main loop.
            return Ok(());
        }
        self.start(ticket, clock()).map_err(|error| {
            note!("Desktop can't start: {error}");
            Why::Other
        })
    }

    fn allow(&mut self, wish: Option<DesktopWish>) -> std::result::Result<(), Why> {
        let Some(DesktopWish { ticket, access, .. }) = wish else {
            return Ok(());
        };
        let line = self.line.as_mut().filter(|line| line.ticket == ticket);
        match line.map(|line| line.access.replace(access)) {
            Some(before) if before != Some(access) => self.tell(ticket, Ask::Network(access)),
            _ => Ok(()),
        }
    }

    /// Ask it to close, after its pause. The picture that it still shows is Base's own copy.
    fn close(&mut self, wish: Option<DesktopWish>) -> std::result::Result<(), Why> {
        let Some(DesktopWish { ticket, leave, .. }) = wish else {
            return Ok(());
        };
        let line = self.line.as_mut().filter(|line| line.ticket == ticket);
        let Some(line) = line else { return Ok(()) };
        if std::mem::replace(&mut line.leave, leave) == leave {
            return Ok(());
        }
        match leave {
            Some(DesktopLeave::Close(why)) => self.tell(ticket, Ask::Close(why)),
            Some(DesktopLeave::GiveUp) => self.tell(ticket, Ask::Choose(Decision::CloseAnyway)),
            None => Ok(()),
        }
    }

    /// What came before the TV took the keys back is dropped, not kept for later.
    fn pass_on(&mut self, reports: Vec<Ask>) -> std::result::Result<(), Why> {
        for report in reports {
            if let Some(line) = self.line.as_ref().filter(|line| line.has_keys) {
                self.tell(line.ticket, report)?;
            }
        }
        Ok(())
    }

    /// A desktop that doesn't listen any more has to go.
    fn tell(&mut self, ticket: u64, ask: Ask) -> std::result::Result<(), Why> {
        let line = self.line.as_ref().filter(|line| line.ticket == ticket);
        if let Some(line) = line
            && let Err(error) = ask.send(&line.stream)
        {
            note!("Desktop doesn't answer: {error}");
            self.line = None;
            return Err(Why::Crashed);
        }
        Ok(())
    }

    fn start(&mut self, ticket: u64, (hours, zone): (&str, String)) -> Result<()> {
        let (stream, other) = UnixStream::pair()?;
        let mut command = Command::new(&self.program);
        command
            .args(["open", PROTOCOL])
            .args(LOOKS)
            .args([hours, &zone])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::from(OwnedFd::from(other)))
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (events, news) = (self.events.clone(), stream.try_clone()?);
        let running = Arc::new(());
        self.running = Arc::downgrade(&running);
        self.may_cut = false;
        thread::Builder::new()
            .name("desktop".into())
            .spawn(move || {
                let child = command.spawn();
                // It holds the program's end of the socket.
                drop(command);
                let why = match child {
                    Ok(child) => {
                        let why = watch(&events, ticket, &news).unwrap_or(Some(Why::Crashed));
                        let _ = news.shutdown(Shutdown::Both);
                        reap(child);
                        why
                    }
                    Err(_) => Some(Why::NotInstalled),
                };
                drop(running);
                let _ = events.send(super::Event::Desktop(Event::Ended(ticket, why)));
            })?;
        self.line = Some(Line {
            ticket,
            stream,
            is_visible: true,
            has_keys: false,
            access: None,
            makes_room: false,
            is_away: false,
            returns: None,
            leave: None,
        });
        Ok(())
    }

    /// The TV loses its power or starts again.
    pub fn end(&mut self) {
        self.line = None;
    }

    /// Until Home has been written out, but not for ever. An installation doesn't count.
    pub fn wait(&self) {
        let late = Instant::now() + LAST;
        while !self.may_cut && self.running.strong_count() != 0 && Instant::now() < late {
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Pass on the news until the last one. An error means that the program is gone, that we
/// have closed the socket or that something in the messages is wrong.
fn watch(events: &Sender<super::Event>, ticket: u64, stream: &UnixStream) -> Result<Option<Why>> {
    let mut picture = None;
    let mut last = None;
    loop {
        let event = match News::read(stream)? {
            News::Ended(why) => return Ok(why),
            News::Picture(file) => {
                picture = Some(file);
                continue;
            }
            News::Changed(rects) => {
                let file = picture.as_ref().ok_or(ErrorKind::InvalidData)?;
                let frame = copy(file, &rects, last.as_ref())?;
                last = Some(frame.clone());
                Event::Picture(ticket, frame)
            }
            news => Event::News(ticket, news),
        };
        if events.send(super::Event::Desktop(event)).is_err() {
            return Ok(None);
        }
    }
}

fn reap(mut child: Child) {
    let late = Instant::now() + LAST;
    while Instant::now() < late {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    // Its monitor sees that and ends everything else.
    let _ = child.kill();
    let _ = child.wait();
}

/// The picture after a change, in the form that the screen has for the web apps. It repaints
/// one area for each change, so this reads what lies between the rectangles as well.
fn copy(file: &File, rects: &[Rect], last: Option<&Frame>) -> Result<Frame> {
    let Some(last) = last else {
        let all = Rect {
            x: 0,
            y: 0,
            width: WIDTH,
            height: HEIGHT,
        };
        return Frame::read(MAGIC.as_slice().chain(Rows::new(file, all)));
    };
    let least = |side: fn(&Rect) -> u32| rects.iter().map(side).min().unwrap_or_default();
    let most = |side: fn(&Rect) -> u32| rects.iter().map(side).max().unwrap_or_default();
    let (x, y) = (least(|r| r.x), least(|r| r.y));
    let area = Rect {
        x,
        y,
        width: most(|r| r.x + r.width) - x,
        height: most(|r| r.y + r.height) - y,
    };
    let mut head = b"LWR1".to_vec();
    for side in [area.x, area.y, area.width, area.height] {
        head.extend((side as u16).to_le_bytes());
    }
    match Message::following(head.as_slice().chain(Rows::new(file, area)), Some(last))? {
        Message::Picture(frame) => Ok(frame),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

/// An area of the picture file, one row after the other. It reads and never maps the file:
/// the desktop can still shorten its own end of it. A short read is an error here, and a
/// mapped page that has gone would end Base.
struct Rows<'a> {
    file: &'a File,
    at: u64,
    /// What is left of this piece, how long each piece is, and the gap up to the next one.
    left: usize,
    piece: usize,
    gap: u64,
}

impl<'a> Rows<'a> {
    fn new(file: &'a File, area: Rect) -> Self {
        let row = 4 * area.width as usize;
        // Whole rows are one piece.
        let (piece, gap) = match area.width {
            WIDTH => (row * area.height as usize, 0),
            width => (row, 4 * u64::from(WIDTH - width)),
        };
        Self {
            file,
            at: 4 * (u64::from(area.y) * u64::from(WIDTH) + u64::from(area.x)),
            left: piece,
            piece,
            gap,
        }
    }
}

impl Read for Rows<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let count = buffer.len().min(self.left);
        let count = self.file.read_at(&mut buffer[..count], self.at)?;
        self.at += count as u64;
        self.left -= count;
        if self.left == 0 {
            self.left = self.piece;
            self.at += self.gap;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests;
