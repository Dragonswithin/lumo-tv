// SPDX-License-Identifier: GPL-2.0-or-later
//! The nonblocking end of the media path. No decoder in this app.
//! It carries a film or music, see `playback`, and keeps the song that
//! was opened ahead until the reader has come to the end of the last.
mod reader;
#[cfg(test)]
mod tests;
use crate::{
    controller::Controller,
    feed::{Feed, song::Song},
    library::Result as Outcome,
    music::Music,
    pages::Selection,
    playback::{Event, Playback, Program},
    subtitles::Subtitles,
};
use lumo_line::{
    cast::media::Link,
    player::{News, Order},
};
use reader::{Reader, Source};
use std::collections::VecDeque;
use std::io::{Error, Result};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

const LOST: &str = "Lost the connection to the TV.";
const DATA: &str = "Cannot read the film at this position.";

struct Playing {
    controller: Box<dyn Playback>,
    link: Link,
    /// The song that comes next, already open.
    next: Option<Song>,
}

pub struct Transport {
    reader: Reader,
    current: Option<Playing>,
    outgoing: VecDeque<Event>,
    last: u32,
    taken: u64,
}

impl Transport {
    pub fn new() -> Result<Self> {
        Ok(Self {
            reader: Reader::new()?,
            current: None,
            outgoing: VecDeque::new(),
            last: 0,
            taken: 0,
        })
    }

    pub fn files(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        std::iter::once(self.reader.as_fd()).chain(self.current.iter().map(|p| p.link.as_fd()))
    }

    pub fn timeout(&self) -> Duration {
        if self.current.as_ref().is_some_and(|p| p.link.has_pending()) {
            Duration::from_millis(4)
        } else {
            Duration::from_millis(500)
        }
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.outgoing.pop_front()
    }

    pub fn playing(&self) -> Option<&dyn Playback> {
        self.current.as_ref().map(|playing| &*playing.controller)
    }

    pub fn leave(&mut self, now: Instant) {
        if self.current.is_some() {
            self.order(Order::Stop, now);
        }
        self.taken = 0;
    }

    pub fn start(
        &mut self,
        socket: UnixStream,
        program: impl Into<Program>,
        now: Instant,
    ) -> Result<()> {
        if self.current.is_some() {
            return Err(Error::other("a film is already playing"));
        }
        let number = self
            .last
            .checked_add(1)
            .ok_or_else(|| Error::other("stream limit"))?;
        let link = Link::new(socket)?;
        let taken = self.taken;
        self.current = Some(Playing {
            controller: match program.into() {
                Program::Film(title) => Box::new(Controller::new(*title, number, taken, now)),
                Program::Music(queue) => Box::new(Music::new(queue, number, taken, now)),
            },
            link,
            next: None,
        });
        self.events();
        Ok(())
    }

    /// Called by the library worker's recipient. A reply for an abandoned
    /// movie or a previous seek is dropped here, including the open file.
    pub fn loaded(&mut self, number: u32, feed: Outcome<Feed>) {
        let Some(p) = self
            .current
            .as_mut()
            .filter(|p| p.controller.number() == number)
        else {
            return;
        };
        match feed {
            Ok(feed) => {
                p.controller
                    .opened(number, feed.can_seek(), feed.converted());
                let film = Source::Film(Box::new(feed));
                if self.reader.load(number, film).is_err() {
                    p.controller.fail(DATA);
                }
            }
            Err(why) => p.controller.refused(why),
        }
        self.events();
    }

    /// The same for a song.
    pub fn loaded_song(&mut self, number: u32, song: Outcome<Song>) {
        let Some(p) = self
            .current
            .as_mut()
            .filter(|p| p.controller.number() == number)
        else {
            return;
        };
        match song {
            Ok(song) if p.controller.is_ahead() => {
                p.next = Some(song);
                p.controller.ready();
            }
            Ok(song) => {
                let song = Source::Song(Box::new(song));
                if self.reader.load(number, song).is_err() {
                    p.controller.fail(DATA);
                }
            }
            Err(why) => p.controller.refused(why),
        }
        self.events();
    }

    pub fn captions(&mut self, id: &str, track: u32, text: Option<Subtitles>) {
        if let Some(p) = &mut self.current {
            match text {
                Some(text) => p.controller.captions(id, track, text),
                None => p.controller.missing_captions(id, track),
            }
            self.events();
        }
    }

    pub fn select(&mut self, selected: Selection, now: Instant) {
        if let Some(p) = &mut self.current {
            p.controller.select(selected, now);
            self.events();
        }
    }

    pub fn choose(&mut self, song: usize, now: Instant) {
        if let Some(p) = &mut self.current {
            p.controller.choose(song, now);
            self.events();
        }
    }

    pub(crate) fn control_order(&mut self, order: Order, now: Instant) {
        if let Some(p) = &mut self.current {
            p.controller.control_order(order, now);
            self.events();
        }
    }

    pub fn order(&mut self, order: Order, now: Instant) {
        if let Some(p) = &mut self.current {
            p.controller.order(order, now);
            self.events();
        } else if !matches!(order, Order::Visit(..) | Order::Local(_)) {
            self.taken = self.taken.saturating_add(1);
            self.outgoing.push_back(Event::Tell(News::Nothing(None)));
        }
    }

    pub fn fail(&mut self, why: &'static str) {
        if let Some(p) = &mut self.current {
            p.controller.fail(why);
            self.events();
        }
    }

    /// Drain the two local work types here. External effects, including
    /// all server operations, return to the caller in their original order.
    fn events(&mut self) {
        let Some(p) = &mut self.current else {
            return;
        };
        self.last = p.controller.number();
        self.taken = p.controller.taken();
        while let Some(event) = p.controller.next_event() {
            match event {
                Event::Wire(m) => {
                    if p.link.send(&m).is_err() {
                        p.controller.fail(LOST);
                    }
                }
                Event::Seek { number, to } => {
                    if self.reader.jump(number, to).is_err() {
                        p.controller.fail(DATA);
                    }
                }
                Event::Over { .. } => {
                    self.outgoing.push_back(event);
                    self.current = None;
                    self.reader.release();
                    return;
                }
                Event::Open { .. } | Event::Song { ahead: false, .. } => {
                    p.next = None;
                    self.reader.release();
                    self.outgoing.push_back(event);
                }
                Event::Follow { number, at } => {
                    let song = p.next.take().map(|mut song| {
                        song.follow(at);
                        Source::Song(Box::new(song))
                    });
                    if song.is_none_or(|song| self.reader.load(number, song).is_err()) {
                        p.controller.fail(DATA);
                    }
                }
                _ => self.outgoing.push_back(event),
            }
        }
    }

    pub fn run(&mut self, now: Instant) {
        match self.exchange(now) {
            Err(why) if why == DATA => {
                if let Some(p) = &mut self.current {
                    p.controller.broken(why, now);
                    self.events();
                }
            }
            Err(why) => self.fail(why),
            Ok(()) => {}
        }
    }

    fn exchange(&mut self, now: Instant) -> Outcome<()> {
        if let Some(refusal) = self
            .reader
            .arrive()
            .map_err(|e| crate::feed::reason(&e, DATA))?
            && let Some(p) = &mut self.current
        {
            match refusal {
                reader::Refusal::Jump(n) => p.controller.unsupported_jump(n, now),
                reader::Refusal::Interrupted(n) => p.controller.interrupted(n, now),
                reader::Refusal::Video(n, limit) => {
                    p.controller.unsupported_sequence(n, limit, now)
                }
            }
            self.events();
        }
        if let Some(p) = &mut self.current {
            p.controller.tick(now);
            // Keep a busy peer from holding up the next key.
            for _ in 0..32 {
                let Some(message) = p.link.take().map_err(|_| LOST)? else {
                    break;
                };
                p.controller.hear(&message, now);
            }
            self.events();
        }
        while let Some(p) = &mut self.current {
            if !p.link.flush().map_err(|_| LOST)? {
                break;
            }
            let Some(msg) = self
                .reader
                .next(|m| p.controller.accepts(m))
                .map_err(|_| DATA)?
            else {
                break;
            };
            p.controller.packet(msg);
            self.events();
        }
        Ok(())
    }
}
