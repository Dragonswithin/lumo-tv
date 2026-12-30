// SPDX-License-Identifier: GPL-2.0-or-later
//! The browser of one desktop session, as `visit` sees it: it connects the browser's window
//! with the engines of its tabs. `toolbar` has the messages, `tabs` the rules and `engine`
//! the processes.
//!
//! `visit` starts the window in the desktop with one end of a socket pair as its standard
//! input and gives the other end to `Broker::new`. Then it calls `serve` whenever something
//! in `watch` is ready or `due` has passed, on the thread that lives as long as the session
//! and never while the desktop is paused. `serve` doesn't wait for a program. Pictures and
//! input of a page don't pass through here, they have a socket of their own.
//!
//! Dropping the broker ends all tabs and waits for that, up to `LAST`. It has to happen
//! before the session ends.
use super::Parts;
use super::engine::Engine;
use super::tabs::{Start, Tabs};
use super::toolbar::{Heard, Toolbar};
use crate::network::Keeper;
use crate::session::Session;
use std::io::Result;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::thread::sleep;
use std::time::{Duration, Instant};

const LAST: Duration = Duration::from_secs(3);
/// The window writes Close before it drops a page's socket. All that waits is read first,
/// so that a tab's end is not taken for a crash. A window that never stops asking still
/// lets the tabs go on.
const AT_ONCE: usize = 32;

struct Engines<'a> {
    session: &'a Session,
    parts: Parts<'a>,
}

impl<'a> Start for Engines<'a> {
    type Engine = Engine<'a>;

    fn start(&mut self, page: &'static str) -> Result<(Engine<'a>, OwnedFd)> {
        Engine::start(self.session, self.parts, page)
    }

    fn visible_since(&self) -> Option<Instant> {
        self.session.visible_since()
    }
}

pub struct Broker<'a> {
    /// None once the window has ended.
    toolbar: Option<Toolbar>,
    tabs: Tabs<Engines<'a>>,
    /// Kept from the last `serve`. Worked out anew each time, a desktop that draws all the
    /// time would push it back for ever.
    due: Option<Instant>,
    network: &'a Keeper,
}

impl<'a> Broker<'a> {
    /// `toolbar` is our end of the window's standard input.
    pub fn new(session: &'a Session, parts: Parts<'a>, toolbar: UnixStream) -> Self {
        Self {
            toolbar: Some(Toolbar::new(toolbar)),
            network: parts.network,
            tabs: Tabs::new(Engines { session, parts }),
            due: None,
        }
    }

    /// Adds what `serve` waits for. It can change with each call of `serve`.
    pub fn watch(&self, out: &mut Vec<libc::pollfd>) {
        out.extend(self.toolbar.iter().map(|toolbar| libc::pollfd {
            fd: toolbar.fd(),
            events: libc::POLLIN,
            revents: 0,
        }));
    }

    /// When to call `serve` although nothing is ready.
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Whether a page has tried to reach the Internet since the last call although the person
    /// has not allowed it. Ask after each `serve`.
    pub fn wants_internet(&self) -> bool {
        self.network.was_asked()
    }

    /// False once the window has ended and nothing of any tab is left. An error is one of
    /// the window: it asked for something that doesn't exist, or it has stopped reading.
    pub fn serve(&mut self) -> Result<bool> {
        let now = Instant::now();
        for _ in 0..AT_ONCE {
            let Some(toolbar) = &mut self.toolbar else {
                break;
            };
            match toolbar.hear()? {
                Heard::Request(request) => self.tabs.request(request, now),
                Heard::Nothing => break,
                Heard::Gone => self.lost(),
            }
        }
        self.tabs.step(now);
        for reply in self.tabs.replies() {
            if let Some(toolbar) = &self.toolbar
                && !toolbar.tell(reply)?
            {
                self.lost();
            }
        }
        self.due = self.tabs.due(now);
        Ok(self.toolbar.is_some() || !self.tabs.is_empty())
    }

    fn lost(&mut self) {
        self.toolbar = None;
        self.tabs.end_all();
    }
}

impl Drop for Broker<'_> {
    fn drop(&mut self) {
        // All at once. One after the other would take as long as all of them together.
        self.lost();
        let until = Instant::now() + LAST;
        while !self.tabs.is_empty() && Instant::now() < until {
            self.tabs.step(Instant::now());
            sleep(Duration::from_millis(10));
        }
    }
}
