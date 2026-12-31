// SPDX-License-Identifier: GPL-2.0-or-later
//! Songs or chapters that follow each other, driven by the clock of the TV like a film in
//! `controller`. What is said about songs here also counts for the chapters of a book.
//!
//! The songs of a list are one stream for the TV, so its outputs stay open between two of them. The
//! place in the first one is the time of the stream, and each later one begins where the one before
//! has ended. `parts` knows those borders, because the TV plays a song about a second after its
//! data has gone there: what somebody hears, and what the server is told, follows the clock alone.
//! Several chapters can be in one file, see `library::books`. Their borders are known from the
//! beginning, and nothing has to be opened there. The screen and the orders count from the beginning
//! of a chapter, and the server from the beginning of its file.
//!
//! The next song is opened `SOON` before the end, while this one plays. The transport keeps it until
//! the reader has come to the border. A file that does not open is left out. Only if the server has
//! refused `MISSES` in a row, the music ends with the last song that plays.
//!
//! Any other song and any other place are a new stream. Nothing here waits on the server or the TV.
#[cfg(test)]
mod tests;

use crate::library::{Item, Kind as Entry, Moment, books};
use crate::pages::Queue;
use crate::playback::{Event, Playback, instant};
use crate::words;
use lumo_line::cast::media::{Kind, Message};
use lumo_line::player::{self, Film, News, Order, SKIP, State};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The clock has to come so far before a song counts as heard.
const REVEAL: Duration = Duration::from_millis(50);
/// As far as a film is ahead of the clock.
const AHEAD: Duration = Duration::from_secs(1);
/// A server that has to wake its disks still has the next song in time.
const SOON: Duration = Duration::from_secs(20);
const MISSES: usize = 3;
/// After so much of a song, "previous" means its beginning.
const BEGUN: Duration = Duration::from_secs(4);
/// What is still on its way to the loudspeakers when the clock is at the end.
const TAIL: Duration = Duration::from_millis(200);
/// How long the clock may stand at the end before it counts as over anyway.
const PATIENCE: Duration = Duration::from_secs(2);
const REPORT: Duration = Duration::from_secs(10);
const STUCK: Duration = Duration::from_secs(30);
const FAILED: &str = "The sound stopped. Try playing it again.";
const TIMEOUT: &str = "The sound stopped responding. Check the server and try again.";

/// One song in the stream.
struct Part {
    song: usize,
    /// When its place zero is, on the time of the stream.
    zero: i64,
}

/// What comes after the last part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// Nobody has asked for it yet.
    Unknown,
    Asked(usize),
    Ready(usize),
    Nothing,
}

struct Stream {
    number: u32,
    /// Where it begins, on its own time. That is the one of the first file.
    from: Duration,
    sent: bool,
    /// Somebody hears it.
    is_heard: bool,
    /// The one that somebody hears is the first of them. All of one file are there.
    parts: VecDeque<Part>,
    after: After,
    /// Where the data of the last part has ended, until it is known what comes then.
    border: Option<i64>,
    /// Where all of it ends. The TV knows that.
    end: Option<i64>,
}

/// Where this song begins in its file.
fn start(item: &Item) -> Duration {
    books::read(&item.id).1.unwrap_or_default()
}

/// This song and all after it that are in the same file, which begins at `zero`.
fn parts(songs: &[Item], song: usize, zero: i64) -> impl Iterator<Item = Part> {
    let place = |item: &'_ Item| {
        let (file, start) = books::read(&item.id);
        start.map(|start| (file.to_owned(), start))
    };
    let mut before = place(&songs[song]);
    let first = Part {
        song,
        zero: zero + micros(start(&songs[song])),
    };
    // A playlist can have the same song twice in a row. Only the next chapter begins later.
    let rest = (song + 1..songs.len()).map_while(move |song| {
        let (now, last) = (place(&songs[song])?, before.take()?);
        let is_next = now.0 == last.0 && now.1 > last.1;
        let zero = zero + micros(now.1);
        before = Some(now);
        is_next.then_some(Part { song, zero })
    });
    std::iter::once(first).chain(rest)
}

impl Stream {
    /// From this place in the song on.
    fn new(number: u32, songs: &[Item], song: usize, from: Duration) -> Self {
        Self {
            number,
            from: start(&songs[song]) + from,
            sent: false,
            is_heard: false,
            parts: parts(songs, song, 0).collect(),
            after: After::Unknown,
            border: None,
            end: None,
        }
    }
}

pub struct Music {
    queue: Queue,
    film: Film,
    stream: Stream,
    events: VecDeque<Event>,
    paused: bool,
    done: bool,
    last_sent: Option<u32>,
    /// Every order of this visit, as in `controller`.
    taken: u64,
    /// What the clock of the TV has said last, on the time of the stream, and the place in the song
    /// that this means. A tag can be shorter than its song, so only the first one always goes on.
    heard: i64,
    position: Duration,
    /// The server knows that this file plays.
    reported: bool,
    /// The last place that somebody has heard, as the server knows it.
    last: Option<(usize, Duration)>,
    /// The first clock after a jump also tells the server.
    after_jump: bool,
    /// The place that was last told as the one of a pause.
    paused_at: Option<Duration>,
    /// Where the stream was opened again after its data had stopped.
    repaired: Option<(usize, Duration)>,
    /// So many songs in a row could not be opened.
    misses: usize,
    progress: Instant,
    report: Instant,
    reads: u64,
    held: bool,
}

fn micros(time: Duration) -> i64 {
    i64::try_from(time.as_micros()).unwrap_or(i64::MAX)
}

impl Music {
    pub fn new(queue: Queue, number: u32, taken: u64, now: Instant) -> Self {
        let (song, from) = (queue.at, queue.from);
        let mut this = Self {
            film: Film {
                state: State::Opening,
                title: String::new(),
                about: String::new(),
                position: from,
                length: None,
                taken,
                captions: None,
                kind: player::Content::Song,
                item: 0,
                video: false,
                seekable: false,
                next: None,
                art: String::new(),
                skips: Vec::new(),
                format: None,
            },
            stream: Stream::new(number, &queue.songs, song, from),
            queue,
            events: VecDeque::new(),
            paused: false,
            done: false,
            last_sent: None,
            taken,
            heard: 0,
            position: from,
            reported: false,
            last: None,
            after_jump: false,
            paused_at: None,
            repaired: None,
            misses: 0,
            progress: now,
            report: now + REPORT,
            reads: 0,
            held: false,
        };
        this.heard = micros(this.stream.from);
        this.name();
        this.tell();
        this.open(false);
        this
    }

    fn item(&self) -> &Item {
        &self.queue.songs[self.queue.at]
    }

    // Identical titles can follow one another. A seek within the same song
    // keeps the current controls valid, even when it reopens the stream.
    fn select(&mut self, song: usize) {
        if song != self.queue.at {
            self.film.item = self.film.item.wrapping_add(1);
            self.queue.at = song;
        }
        self.name();
    }

    /// Say what plays now.
    fn name(&mut self) {
        let item = self.item();
        let title = words::cut(&item.name, 64);
        let about = words::cut(&words::list([item.artist.clone(), item.album.clone()]), 64);
        let length = (!item.length.is_zero()).then_some(item.length);
        let art = item.art.clone().unwrap_or_default();
        let kind = match item.kind {
            Entry::Chapter => player::Content::Chapter,
            _ => player::Content::Song,
        };
        let next = self.queue.songs.get(self.queue.at + 1);
        self.film.next = next.map(|item| words::cut(&item.name, 64));
        self.film.kind = kind;
        self.film.art = art;
        self.film.title = title;
        self.film.about = about;
        self.film.length = length;
        self.film.seekable = length.is_some();
    }

    fn tell(&mut self) {
        let news = News::Film(self.film.clone());
        self.events.push_back(Event::Tell(news));
    }

    fn save(&mut self, moment: Moment, position: Duration) {
        self.paused_at = (moment == Moment::Paused).then_some(position);
        self.last = Some((self.queue.at, position));
        let in_file = start(self.item()) + position;
        self.events.push_back(Event::Save(moment, in_file));
    }

    fn progress(&mut self, now: Instant) {
        if self.reported {
            let moment = if self.paused {
                Moment::Paused
            } else {
                Moment::Plays
            };
            self.save(moment, self.position);
        }
        self.report = now + REPORT;
    }

    fn control(&mut self, kind: Kind) {
        if self.stream.sent {
            let message = Message::new(self.stream.number, kind, 0);
            self.events.push_back(Event::Wire(message));
        }
    }

    /// Ask the library for the song of the stream, or with `ahead` for the one after it.
    fn open(&mut self, ahead: bool) {
        let (song, from) = match self.stream.after {
            After::Asked(song) if ahead => (song, start(&self.queue.songs[song])),
            _ => (self.queue.at, self.stream.from),
        };
        self.events.push_back(Event::Song {
            number: self.stream.number,
            id: self.queue.songs[song].id.clone(),
            from,
            ahead,
        });
    }

    /// Look for the next song from this one on.
    fn look_ahead(&mut self, song: usize) {
        if song < self.queue.songs.len() && self.misses < MISSES {
            self.stream.after = After::Asked(song);
            self.open(true);
        } else {
            self.stream.after = After::Nothing;
        }
    }

    /// At the end of the data: go on with the next song, or tell the TV that there is none.
    fn settle(&mut self) {
        let Some(at) = self.stream.border else {
            return;
        };
        let number = self.stream.number;
        match self.stream.after {
            After::Unknown | After::Asked(_) => return,
            After::Ready(song) => {
                self.events.push_back(Event::Follow { number, at });
                let parts = parts(&self.queue.songs, song, at);
                self.stream.parts.extend(parts);
                self.stream.after = After::Unknown;
            }
            After::Nothing => {
                let end = Message::new(number, Kind::SoundEnd, at);
                self.events.push_back(Event::Wire(end));
                self.stream.end = Some(at);
            }
        }
        self.stream.border = None;
    }

    fn finish(&mut self, finished: bool, why: Option<&str>) {
        if self.done {
            return;
        }
        self.done = true;
        if let Some(number) = self.last_sent {
            let stop = Message::new(number, Kind::Stop, 0);
            self.events.push_back(Event::Wire(stop));
        }
        if self.reported {
            self.save(Moment::Ends, self.position);
        }
        let news = News::Nothing(why.map(String::from));
        self.events.push_back(Event::Tell(news));
        let songs = &self.queue.songs;
        let last = self.last.map(|(song, at)| (songs[song].id.clone(), at));
        let (id, position) = last.unwrap_or_default();
        self.events.push_back(Event::Over {
            id,
            position,
            finished,
        });
    }

    /// Another song or another place, as a new stream. The old one falls silent at once.
    fn jump(&mut self, song: usize, to: Duration, now: Instant) {
        let Some(number) = self.stream.number.checked_add(1) else {
            self.fail(FAILED);
            return;
        };
        self.control(Kind::Pause);
        if self.reported {
            self.save(Moment::Ends, self.position);
        }
        self.reported = false;
        self.select(song);
        let length = self.film.length;
        let to = length.map_or(to, |length| to.min(length.saturating_sub(REVEAL)));
        self.stream = Stream::new(number, &self.queue.songs, song, to);
        self.heard = micros(self.stream.from);
        self.position = to;
        self.film.position = to;
        self.film.state = State::Opening;
        self.progress = now;
        self.after_jump = true;
        self.misses = 0;
        self.tell();
        self.open(false);
    }

    /// The clock has come to the next song.
    fn turn_to_next(&mut self) {
        let end = self.film.length.unwrap_or(self.position);
        self.stream.parts.pop_front();
        if let Some(song) = self.stream.parts.front().map(|part| part.song) {
            let file = |song: usize| books::read(&self.queue.songs[song].id).0;
            // The server has no idea of chapters in a file.
            if start(&self.queue.songs[song]).is_zero() || file(song) != file(self.queue.at) {
                if self.reported {
                    self.save(Moment::Ends, end);
                }
                self.reported = false;
            }
            self.select(song);
        }
        self.misses = 0;
        self.position = Duration::ZERO;
    }

    fn clock(&mut self, at: i64, held: bool, now: Instant) {
        let from = self.stream.from;
        if !self.stream.is_heard {
            let is_there = if held {
                self.paused
            } else {
                instant(at) >= from + REVEAL
            };
            if !is_there || instant(at) < from {
                return;
            }
        }
        self.reads = self.reads.saturating_add(1);
        self.held = held;
        let first = !std::mem::replace(&mut self.stream.is_heard, true);
        let mut turned = false;
        while self.stream.parts.get(1).is_some_and(|next| next.zero <= at) {
            self.turn_to_next();
            turned = true;
        }
        let zero = self.stream.parts.front().map_or(0, |part| part.zero);
        let position = instant(at - zero);
        let length = self.film.length;
        let position = length.map_or(position, |length| position.min(length));
        if first || at > self.heard {
            self.progress = now;
            self.heard = at;
            self.position = position;
        }
        self.film.position = self.position;
        let before = self.film.state;
        self.film.state = if self.paused {
            State::Paused
        } else if held {
            State::Waits
        } else {
            State::Plays
        };
        self.film.taken = self.taken;
        let due = now >= self.report;
        let settled = self.paused && held && self.paused_at != Some(self.position);
        if first || turned || due || settled || before != self.film.state {
            self.tell();
        }
        let begins = !std::mem::replace(&mut self.reported, true);
        if begins {
            let start = if turned {
                Duration::ZERO
            } else {
                self.position
            };
            self.save(Moment::Begins, start);
            self.report = now + REPORT;
        }
        if settled || self.after_jump || first && self.paused || due && !self.paused && !begins {
            self.progress(now);
        } else if due {
            self.report = now + REPORT;
        }
        self.after_jump = false;
        self.prepare();
        if let Some(end) = self.stream.end
            && at >= end + micros(TAIL)
        {
            self.finish(true, None);
        }
    }

    /// Ask for the next song in time. The server hears of one song after the other, so that is
    /// never before the last one of the stream plays.
    fn prepare(&mut self) {
        if self.stream.after != After::Unknown || self.stream.parts.len() != 1 || self.paused {
            return;
        }
        let left = self.film.length.map(|end| end - self.position);
        if self.stream.border.is_some() || left.is_some_and(|left| left <= SOON) {
            self.look_ahead(self.queue.at + 1);
            self.settle();
        }
    }
}

impl Playback for Music {
    fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    fn number(&self) -> u32 {
        self.stream.number
    }

    fn taken(&self) -> u64 {
        self.taken
    }

    fn film(&self) -> &Film {
        &self.film
    }

    fn id(&self) -> &str {
        &self.item().id
    }

    fn song(&self) -> Option<usize> {
        Some(self.queue.at)
    }

    fn feedback(&self) -> (u64, bool, bool) {
        (self.reads, self.held, true)
    }

    fn is_ahead(&self) -> bool {
        matches!(self.stream.after, After::Asked(_))
    }

    fn ready(&mut self) {
        if let After::Asked(song) = self.stream.after
            && !self.done
        {
            self.stream.after = After::Ready(song);
            self.settle();
        }
    }

    fn refused(&mut self, why: &'static str) {
        match self.stream.after {
            After::Asked(song) => {
                self.misses += 1;
                self.look_ahead(song + 1);
                self.settle();
            }
            _ => self.fail(why),
        }
    }

    /// A server ends a connection on which nothing moves, as in a long pause. The same place opens
    /// again, but not twice.
    fn broken(&mut self, why: &'static str, now: Instant) {
        let place = (self.queue.at, self.position);
        if self.stream.is_heard && self.repaired.replace(place) != Some(place) {
            self.jump(place.0, place.1, now);
        } else {
            self.fail(why);
        }
    }

    fn unsupported_jump(&mut self, _number: u32, _now: Instant) {
        self.fail(FAILED);
    }

    fn fail(&mut self, why: &'static str) {
        self.finish(false, Some(why));
    }

    fn choose(&mut self, song: usize, now: Instant) {
        if !self.done && song < self.queue.songs.len() {
            self.paused = false;
            self.jump(song, Duration::ZERO, now);
        }
    }

    fn order(&mut self, order: Order, now: Instant) {
        if !self.done && !matches!(order, Order::Visit(..) | Order::Local(_)) {
            self.taken = self.taken.saturating_add(1);
            self.control_order(order, now);
        }
    }

    fn control_order(&mut self, order: Order, now: Instant) {
        if self.done {
            return;
        }
        match order {
            Order::Stop => self.finish(false, None),
            Order::Seek(to) | Order::SeekHere(to) => {
                let is_back = matches!(order, Order::Seek(_))
                    && to.is_zero()
                    && self.queue.at > 0
                    && self.position < SKIP;
                if is_back && self.film.kind == player::Content::Chapter {
                    // Ten seconds back can be in the chapter before.
                    let before = self.queue.at - 1;
                    let end = self.queue.songs[before].length;
                    self.film.taken = self.taken;
                    self.jump(before, end.saturating_sub(SKIP - self.position), now);
                } else {
                    self.jump(self.queue.at, to, now);
                }
            }
            Order::Next | Order::Previous => {
                let is_first = self.queue.at == 0;
                let song = match order {
                    Order::Next => self.queue.at + 1,
                    _ if is_first || self.position >= BEGUN => self.queue.at,
                    _ => self.queue.at - 1,
                };
                // Another title is an answer by itself. It does not have to wait for its sound.
                self.film.taken = self.taken;
                if song < self.queue.songs.len() {
                    self.choose(song, now);
                } else {
                    self.finish(true, None);
                }
            }
            Order::Pause | Order::Play => {
                let hold = order == Order::Pause;
                if hold != self.paused {
                    self.paused = hold;
                    self.progress = now;
                    self.control(if hold { Kind::Pause } else { Kind::Resume });
                    if self.stream.is_heard {
                        self.film.state = if hold { State::Paused } else { State::Waits };
                        self.progress(now);
                    }
                }
                if !self.after_jump {
                    self.film.taken = self.taken;
                }
                self.tell();
            }
            Order::Captions(_) | Order::Visit(..) | Order::Local(_) => {}
        }
    }

    fn accepts(&self, message: &Message) -> bool {
        if self.done
            || message.number != self.stream.number
            || !matches!(message.kind, Kind::Frame | Kind::Sound)
        {
            return true;
        }
        message.pts <= self.heard + micros(AHEAD)
    }

    fn packet(&mut self, message: Message) {
        if self.done || message.number != self.stream.number {
            return;
        }
        if message.kind == Kind::SoundEnd {
            self.stream.border = Some(message.pts);
            if self.stream.is_heard {
                self.prepare();
            }
            self.settle();
            return;
        }
        let start = message.kind == Kind::Start;
        if start {
            self.stream.sent = true;
            self.last_sent = Some(message.number);
        }
        self.events.push_back(Event::Wire(message));
        if start && self.paused {
            self.control(Kind::Pause);
        }
    }

    fn hear(&mut self, message: &Message, now: Instant) {
        if self.done || message.number != self.stream.number || !self.stream.sent {
            return;
        }
        match message.kind {
            Kind::Failed => self.fail(FAILED),
            Kind::Held | Kind::Clock if message.pts != i64::MIN => {
                self.clock(message.pts, message.kind == Kind::Held, now);
            }
            _ => {}
        }
    }

    fn tick(&mut self, now: Instant) {
        let waits = now.saturating_duration_since(self.progress);
        if self.done || self.paused && self.stream.is_heard {
            return;
        }
        if self.stream.end.is_some() && self.stream.is_heard && waits >= PATIENCE {
            self.finish(true, None);
        } else if waits >= STUCK {
            self.fail(TIMEOUT);
        }
    }
}
