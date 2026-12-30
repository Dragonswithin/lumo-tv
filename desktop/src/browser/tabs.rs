// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules for the browser's tabs: which of them has a running engine, which one sleeps,
//! and what the window hears about it. `broker` feeds in requests and sends out the replies.
//! `Start` and `Run` stand for the real engine, so the tests need no TV.
//!
//! - At most `LIVE` engines exist, and one that is still ending counts. If one of them has
//!   grown beyond its first memory, no second one starts beside it.
//! - A new page goes first. The tab in the background sleeps for it, and so does any tab if
//!   there is too little memory otherwise.
//! - A page that lost its network process before its first picture may load once more. That
//!   never costs another tab its engine.
//!
//! No function here waits. An engine that has to end goes to `ending`, and each `step` looks
//! whether it is gone. A page that needs the room waits in `wishes` until then. An error of
//! one engine ends that tab only.
use super::toolbar::{Act, Notice, Reply, Request, SLOTS};
use std::collections::VecDeque;
use std::io::{ErrorKind, Result};
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

const LIVE: usize = 2;
/// Exit codes of the launcher and the page view, see `web/runtime`.
const NET_LOST: i32 = 82;
const BAD_CERTIFICATE: i32 = 30;
/// How often to look while engines run, and while one ends or a page waits.
const WATCH: Duration = Duration::from_millis(50);
const HURRY: Duration = Duration::from_millis(10);
/// The window's own picture may take this long, counted only while the desktop is on screen.
const FRAME: Duration = Duration::from_secs(2);
/// A page that has waited this long for another engine to end could not start.
const PATIENCE: Duration = Duration::from_secs(5);

/// How an engine ended, once nothing of it is left.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Gone {
    pub code: Option<i32>,
    /// It was ended because of its memory. That counts more than the code.
    pub pressure: bool,
}

pub(super) trait Run {
    /// It has more memory than a new engine gets.
    fn expanded(&self) -> bool;
    fn needs_memory(&self) -> bool;
    /// Gives the visible tab more memory if there is some. True asks the page to free its
    /// caches instead.
    fn balance(&mut self) -> Result<bool>;
    /// Whether its launcher has ended by itself or because of its memory.
    fn ended(&mut self) -> Result<bool>;
    fn begin_stop(&mut self);
    /// None as long as something of it is left.
    fn finish(&mut self) -> Result<Option<Gone>>;
}

pub(super) trait Start {
    type Engine: Run;
    /// `OutOfMemory` if there is no room, `WouldBlock` while the desktop is paused.
    fn start(&mut self, page: &'static str) -> Result<(Self::Engine, OwnedFd)>;
    /// Since when the desktop has been on screen without a break.
    fn visible_since(&self) -> Option<Instant>;
}

struct Tab<E> {
    open: bool,
    turn: u8,
    live: Option<E>,
    /// The page that may load once more if its network process is lost.
    fresh: Option<&'static str>,
    /// The same page after `Notice::NetLost`, until the window answers.
    offered: Option<&'static str>,
}

struct Wish {
    id: usize,
    page: &'static str,
    /// The tab that was on screen before.
    before: usize,
    since: Instant,
    /// Another tab went to sleep already because there was too little memory.
    made_room: bool,
    /// The second try after a lost network. It takes no room from others.
    again: bool,
}

enum Why {
    /// The window asked for it and needs no answer.
    Asked,
    Sleep,
    Memory,
    /// It ended by itself. The page is there if it may load once more.
    Itself(Option<&'static str>),
}

struct Ending<E> {
    engine: E,
    id: usize,
    turn: u8,
    why: Why,
}

pub(super) struct Tabs<S: Start> {
    start: S,
    tabs: [Tab<S::Engine>; SLOTS],
    active: usize,
    ending: Vec<Ending<S::Engine>>,
    wishes: VecDeque<Wish>,
    frame: Option<(u8, Instant)>,
    replies: Vec<Reply>,
}

impl<S: Start> Tabs<S> {
    pub fn new(start: S) -> Self {
        Self {
            start,
            tabs: std::array::from_fn(|_| Tab {
                open: false,
                turn: 0,
                live: None,
                fresh: None,
                offered: None,
            }),
            active: 0,
            ending: Vec::new(),
            wishes: VecDeque::new(),
            frame: None,
            replies: Vec::new(),
        }
    }

    pub fn replies(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.replies)
    }

    fn say(&mut self, id: usize, notice: Notice) {
        self.replies.push(Reply {
            slot: id as u8,
            turn: self.tabs[id].turn,
            notice,
        });
    }

    fn end(&mut self, id: usize, why: Why) {
        let tab = &mut self.tabs[id];
        (tab.fresh, tab.offered) = (None, None);
        if let Some(mut engine) = tab.live.take() {
            engine.begin_stop();
            self.ending.push(Ending {
                engine,
                id,
                turn: tab.turn,
                why,
            });
        }
    }

    /// The browser's window has ended, or the desktop is about to.
    pub fn end_all(&mut self) {
        self.wishes.clear();
        self.frame = None;
        for id in 0..SLOTS {
            self.end(id, Why::Asked);
            self.tabs[id].open = false;
        }
    }

    /// Nothing runs and nothing waits.
    pub fn is_empty(&self) -> bool {
        self.ending.is_empty()
            && self.wishes.is_empty()
            && self.tabs.iter().all(|tab| tab.live.is_none())
    }

    pub fn request(&mut self, request: Request, now: Instant) {
        let (id, turn, act) = match request {
            Request::Frame(turn, true) => {
                self.frame = Some((turn, now));
                return;
            }
            Request::Frame(turn, false) => {
                self.frame.take_if(|(armed, _)| *armed == turn);
                return;
            }
            Request::Tab(id, turn, act) => (id, turn, act),
        };
        // An older turn crossed with one of our replies.
        let next = self.tabs[id].turn.wrapping_add(1);
        match act {
            Act::Open(_) if turn != next => return,
            Act::Open(_) => {}
            _ if !self.tabs[id].open || turn != self.tabs[id].turn => return,
            _ => {}
        }
        let wish = |page, before, again| Wish {
            id,
            page,
            before,
            since: now,
            made_room: false,
            again,
        };
        match act {
            Act::Open(page) => {
                self.end(id, Why::Asked);
                self.wishes.retain(|wish| wish.id != id);
                self.wishes.push_back(wish(page, self.active, false));
                (self.tabs[id].open, self.tabs[id].turn) = (true, turn);
                self.active = id;
            }
            Act::Show => self.active = id,
            Act::Stop | Act::Close => {
                self.end(id, Why::Asked);
                self.wishes.retain(|wish| wish.id != id);
                self.tabs[id].open = act == Act::Stop;
            }
            Act::Again(yes) => {
                if let Some(page) = self.tabs[id].offered.take() {
                    if yes {
                        self.wishes.push_back(wish(page, self.active, true));
                    } else {
                        self.say(id, Notice::Dead);
                    }
                }
            }
        }
    }

    pub fn step(&mut self, now: Instant) {
        self.finish();
        let visible = self.start.visible_since();
        if visible.is_some() {
            self.balance();
        }
        for id in 0..SLOTS {
            let tab = &mut self.tabs[id];
            let Some(engine) = &mut tab.live else {
                continue;
            };
            match engine.ended() {
                Ok(false) => {}
                Ok(true) => {
                    let page = tab.fresh;
                    self.end(id, Why::Itself(page));
                }
                Err(error) => {
                    eprintln!("tab: {error}");
                    self.end(id, Why::Itself(None));
                }
            }
        }
        while self.grant(now) {}
        if let Some((turn, armed)) = self.frame
            && visible.is_some_and(|since| now.duration_since(since.max(armed)) >= FRAME)
        {
            self.frame = None;
            self.replies
                .push(Reply::to_window(turn, Notice::FrameTimeout));
        }
    }

    /// When `step` has something to do without a request.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let look = if !self.ending.is_empty() || !self.wishes.is_empty() {
            Some(now + HURRY)
        } else if self.tabs.iter().any(|tab| tab.live.is_some()) {
            Some(now + WATCH)
        } else {
            None
        };
        let frame = self
            .frame
            .zip(self.start.visible_since())
            .map(|((_, armed), since)| since.max(armed) + FRAME);
        look.into_iter().chain(frame).min()
    }

    fn finish(&mut self) {
        let mut i = 0;
        while i < self.ending.len() {
            let gone = match self.ending[i].engine.finish() {
                Ok(None) => {
                    i += 1;
                    continue;
                }
                Ok(Some(gone)) => gone,
                Err(error) => {
                    eprintln!("tab: it did not end cleanly: {error}");
                    Gone::default()
                }
            };
            let Ending { id, turn, why, .. } = self.ending.remove(i);
            // Closed, stopped or already on its next page.
            if !self.tabs[id].open || self.tabs[id].turn != turn {
                continue;
            }
            let notice = match (why, gone.code) {
                (Why::Asked, _) => continue,
                (Why::Memory, _) => Notice::Full,
                _ if gone.pressure => Notice::Full,
                (Why::Sleep, _) => Notice::Sleep,
                (Why::Itself(_), Some(BAD_CERTIFICATE)) => Notice::Certificate,
                (Why::Itself(Some(page)), Some(NET_LOST)) => {
                    self.tabs[id].offered = Some(page);
                    Notice::NetLost
                }
                (Why::Itself(_), _) => Notice::Dead,
            };
            self.say(id, notice);
        }
    }

    /// Memory for the tab on screen: first from the others, then from the TV.
    fn balance(&mut self) {
        let active = self.active;
        let needs = |tab: &Tab<S::Engine>| tab.live.as_ref().is_some_and(Run::needs_memory);
        let pressing = needs(&self.tabs[active]);
        for id in 0..SLOTS {
            let tab = &self.tabs[id];
            if id != active && tab.live.is_some() && (pressing || needs(tab)) {
                self.end(id, Why::Sleep);
            }
        }
        // It can only grow when the others have given theirs back.
        if !self.ending.is_empty() {
            return;
        }
        match self.tabs[active].live.as_mut().map(Run::balance) {
            Some(Ok(true)) => self.say(active, Notice::Trim),
            Some(Err(error)) => {
                eprintln!("tab: {error}");
                self.end(active, Why::Memory);
            }
            Some(Ok(false)) | None => {}
        }
    }

    fn live(&self) -> Vec<usize> {
        let is_live = |id: &usize| self.tabs[*id].live.is_some();
        (0..SLOTS).filter(is_live).collect()
    }

    fn settle(&mut self, notice: Notice) -> bool {
        if let Some(wish) = self.wishes.pop_front() {
            self.say(wish.id, notice);
        }
        true
    }

    /// Goes on with the oldest wish. True if it is settled and the next one may follow.
    fn grant(&mut self, now: Instant) -> bool {
        let Some(wish) = self.wishes.front() else {
            return false;
        };
        let (id, page, again) = (wish.id, wish.page, wish.again);
        // A paused desktop doesn't use up the page's time.
        let waited = |since: Instant| now.saturating_duration_since(since.max(wish.since));
        if self.start.visible_since().map(waited) >= Some(PATIENCE) {
            return self.settle(Notice::Dead);
        }
        let live = self.live();
        let has_grown = |id: &&usize| self.tabs[**id].live.as_ref().is_some_and(Run::expanded);
        let is_full = live.len() >= LIVE;
        let in_background = live.iter().find(|&&other| other != wish.before);
        let sleeper = live
            .iter()
            .find(has_grown)
            .or(in_background.or(live.first()).filter(|_| is_full));
        if let Some(&other) = sleeper {
            if again {
                return self.settle(Notice::Dead);
            }
            self.end(other, Why::Sleep);
            return false;
        }
        let is_held = |ending: &Ending<S::Engine>| ending.id == id || ending.engine.expanded();
        if live.len() + self.ending.len() >= LIVE || self.ending.iter().any(is_held) {
            return false;
        }
        match self.start.start(page) {
            Ok((engine, socket)) => {
                self.tabs[id].live = Some(engine);
                self.tabs[id].fresh = (!again).then_some(page);
                self.settle(Notice::Live(socket))
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => false,
            // What an engine that is ending gives back can be enough.
            Err(e) if e.kind() == ErrorKind::OutOfMemory && !self.ending.is_empty() => false,
            Err(e) if e.kind() == ErrorKind::OutOfMemory => match live.first() {
                Some(&other) if !again && !self.wishes[0].made_room => {
                    self.wishes[0].made_room = true;
                    self.end(other, Why::Sleep);
                    false
                }
                _ => self.settle(Notice::Full),
            },
            Err(error) => {
                eprintln!("tab: it could not start: {error}");
                self.settle(Notice::Dead)
            }
        }
    }
}

#[cfg(test)]
mod tests;
