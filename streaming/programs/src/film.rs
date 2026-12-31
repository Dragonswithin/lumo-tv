// SPDX-License-Identifier: GPL-2.0-or-later
//! A film of the program on its way to the base: up to two tracks and the one thread that feeds them.
//!
//! `decoder` has the functions that the program calls. They only change the one `Film` here, under its
//! lock, and wake the thread. The thread owns `Player`, the end of the connection to the base, and
//! takes one step after the other under the same lock. So a jump in the film never meets a packet that
//! is halfway out. The program hears of everything later, from the same thread and without the lock.
//!
//! A packet stays in its ring until it has played, because the program judges by the ring how much
//! waits. Its number goes back to the program at once. The numbers are few, and Cobalt brings both
//! tracks in one row, so the first picture can be behind more sound than there are numbers.
//!
//! Netflix's program has the packets of its sound in memory of its own, and only their numbers tell it
//! how much waits. So such a number goes back when the base has taken the packet, and the base takes
//! no more than it needs.
//!
//! A packet can be encrypted. Its `Order` comes before it and waits with its track. Both go to the base
//! together, and the pictures of such a film only in the codes that the chip opens. The base has to hear
//! before the first packet that a film is a protected one.
//!
//! All times are those of the program, in microseconds. The base starts at `origin`, which the program
//! sets, and shows nothing of the packets before that.
use crate::fade::Fade;
use crate::memory::{Place, Ring};
use crate::orders::Order;
use crate::shared::media::direct::{self, Direct, News, Track};
use crate::sound::Sound;
use crate::{licence, memory, say};
use lumo_line::cast::seal::KeyName;
use lumo_line::cast::video::Code;
use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex, Once};
use std::time::{Duration, Instant};

/// What the program can hear about a track, by the bits that it knows for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Ended,
    Runs,
    Stopped,
    Paused,
    /// Nobody needs the memory of this packet anymore, and its number can be used again.
    Taken(u32),
    /// Nothing from before a jump is there anymore.
    Emptied,
}

/// The numbers are the program's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    New = 0,
    Runs = 1,
    Stopped = 2,
    Paused = 3,
}

/// What a track is made of.
#[derive(Clone, Copy)]
pub enum Form {
    Sound(Sound),
    Pictures(Code),
}

impl Form {
    fn track(self) -> Track {
        match self {
            Self::Sound(_) => Track::Sound,
            Self::Pictures(_) => Track::Picture,
        }
    }
}

/// Where the program has left a packet.
pub enum Source<'a> {
    /// Nowhere: the track ends here.
    End,
    /// Next in the ring, with this length.
    Ring(u32),
    Memory(&'a [u8]),
}

enum Packet {
    End,
    /// With its order if it is encrypted.
    InRing(Place, Option<Order>),
    /// A copy, and the number that goes back with it.
    Copy(Vec<u8>, u32),
}

/// The codes of pictures that the chip can open. It would need changes inside the packets of others.
const PROTECTED: [Code; 2] = [Code::H264, Code::Hevc];

pub struct Side {
    pub id: u32,
    pub state: State,
    pub ring: Ring,
    form: Form,
    /// Each packet with its time.
    waiting: VecDeque<(i64, Packet)>,
    /// The base has these out of the ring, but they have not played yet.
    given: VecDeque<(i64, Place)>,
    /// The orders for packets that are still to come, by their places.
    orders: HashMap<u32, Order>,
    /// The base takes no other packet before it is done with the last one.
    is_held: bool,
}

impl Side {
    fn forget(&mut self) {
        self.waiting.clear();
        self.given.clear();
        self.orders.clear();
        self.is_held = false;
        self.ring.clear();
    }

    /// Whether these are pictures of a protected film, by what is there so far. Those of Netflix's can all
    /// become one, and a clear picture may pass as one of such a film.
    fn is_protected(&self) -> bool {
        let is_encrypted =
            |(_, packet): &(i64, Packet)| matches!(packet, Packet::InRing(_, Some(_)));
        let can_be = matches!(self.form, Form::Pictures(code) if PROTECTED.contains(&code));
        let is_known = licence::has_session() || memory::is_netflix();
        can_be && (is_known || self.waiting.iter().any(is_encrypted))
    }
}

#[derive(Default)]
pub struct Film {
    /// The sound and the pictures, by the number of their `Track`.
    sides: [Option<Side>; 2],
    /// Where the next stream begins.
    origin: i64,
    clock: Option<i64>,
    /// The base's stream has to end, because the program jumps or ends.
    is_cut: bool,
    has_failed: bool,
    /// The program lets everything run or nothing, whatever the state of its tracks is.
    pub stands_still: bool,
    area: Option<[i16; 4]>,
    /// How loud the sound track is.
    pub fade: Fade,
    /// The key whose time is over, until the program has heard of it.
    pub expired: Option<KeyName>,
    news: Vec<(u32, Event)>,
    last: u32,
}

/// At most so many packets of a track are on their way at once. Cobalt takes no more than 52.
pub const PACKETS: u32 = 52;

impl Film {
    /// A new track and its number, or nothing if there is one of its kind.
    pub fn open(&mut self, form: Form, ring: Ring) -> Option<u32> {
        let side = &mut self.sides[form.track() as usize];
        if side.is_some() {
            return None;
        }
        self.last += 1;
        *side = Some(Side {
            id: self.last,
            state: State::New,
            ring,
            form,
            waiting: VecDeque::new(),
            given: VecDeque::new(),
            orders: HashMap::new(),
            is_held: false,
        });
        Some(self.last)
    }

    pub fn side(&mut self, id: u32) -> Option<&mut Side> {
        self.sides.iter_mut().flatten().find(|side| side.id == id)
    }

    pub fn close(&mut self, id: u32) {
        self.cut(id);
        for side in &mut self.sides {
            side.take_if(|side| side.id == id);
        }
        if self.sides[Track::Sound as usize].is_none() {
            self.fade = Fade::default();
        }
        self.stands_still = false;
        self.expired = None;
    }

    /// Nothing that a track has got so far counts anymore.
    pub fn cut(&mut self, id: u32) {
        if let Some(side) = self.side(id) {
            side.forget();
            self.is_cut = true;
            self.clock = None;
            self.news.retain(|&(of, _)| of != id);
        }
    }

    pub fn change(&mut self, id: u32, state: State) -> bool {
        let Some(side) = self.side(id) else {
            return false;
        };
        side.state = state;
        let event = match state {
            State::New => return true,
            State::Runs => Event::Runs,
            State::Stopped => Event::Stopped,
            State::Paused => Event::Paused,
        };
        self.news.push((id, event));
        true
    }

    /// The packet that will begin at this address in one of the rings is encrypted.
    pub fn expect(&mut self, address: u32, order: Order) {
        let mut sides = self.sides.iter_mut().flatten();
        // Without the track there will be no packet.
        if let Some(side) = sides.find(|side| side.ring.has(address)) {
            side.orders.insert(address, order);
        }
    }

    /// Nothing plays before the next jump.
    pub fn fail(&mut self) {
        self.has_failed = true;
    }
    /// Whether that is so for what the program brings now. A jump or another film starts anew.
    pub fn has_failed(&self) -> bool {
        self.has_failed && !self.is_cut
    }

    /// The program has another packet, or there is none anymore.
    pub fn push(&mut self, id: u32, number: u32, time: i64, source: Source) -> bool {
        let Some(side) = self.side(id) else {
            return false;
        };
        let packet = match source {
            Source::End => Some(Packet::End),
            Source::Ring(length) => side.ring.next(length).map(|place| {
                let order = side.orders.remove(&place.from);
                Packet::InRing(place, order)
            }),
            Source::Memory(bytes) => Some(Packet::Copy(bytes.to_vec(), number)),
        };
        let Some(packet) = packet else {
            return false;
        };
        let is_done = !matches!(packet, Packet::Copy(..));
        side.waiting.push_back((time, packet));
        if is_done {
            self.news.push((id, Event::Taken(number)));
        }
        true
    }

    pub fn has_emptied(&mut self, id: u32) {
        self.news.push((id, Event::Emptied));
    }

    pub fn begin_at(&mut self, time: i64) {
        self.origin = time;
    }

    pub fn now(&self) -> i64 {
        self.clock.unwrap_or(self.origin)
    }

    pub fn move_to(&mut self, area: [i16; 4]) {
        self.area = Some(area);
    }

    fn is_paused(&self) -> bool {
        let mut sides = self.sides.iter().flatten();
        self.stands_still || sides.any(|side| side.state == State::Paused)
    }

    /// Whether a stream can begin. For a jump the program empties one track after the other, so what one
    /// of them still has says nothing before the other one has something too.
    fn is_ready(&self) -> bool {
        let is_open = |side: &Side| matches!(side.state, State::Runs | State::Paused);
        let mut sides = self.sides.iter().flatten();
        !self.has_failed && sides.all(|side| is_open(side) && !side.waiting.is_empty())
    }
}

static FILM: Mutex<Option<Film>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();
/// Held while the program hears something.
static TELLING: Mutex<()> = Mutex::new(());

/// Change the film, and let the thread look at it.
pub fn with<T>(change: impl FnOnce(&mut Film) -> T) -> T {
    let mut film = FILM.lock().unwrap();
    let answer = change(film.get_or_insert_default());
    CHANGED.notify_all();
    answer
}

/// Wait until the program has heard everything that it would no longer expect after this. It must
/// not call this from a function that it is called with.
pub fn settle() {
    drop(TELLING.lock().unwrap());
}

/// Start the thread. `tell` brings the program an event of one of its tracks.
pub fn run(tell: fn(u32, Event)) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(move || work(tell));
    });
}

fn work(tell: fn(u32, Event)) {
    let mut player = Player::default();
    let mut film = FILM.lock().unwrap();
    loop {
        let now = film.get_or_insert_default();
        let wait = player.step(now);
        let news = std::mem::take(&mut now.news);
        if !news.is_empty() {
            drop(film);
            for (id, event) in news {
                let _telling = TELLING.lock().unwrap();
                tell(id, event);
            }
            film = FILM.lock().unwrap();
            continue;
        }
        film = match wait {
            Some(wait) => CHANGED.wait_timeout(film, wait).unwrap().0,
            None => CHANGED.wait(film).unwrap(),
        };
    }
}

/// The base's side of the film.
#[derive(Default)]
struct Player {
    way: Option<Direct>,
    plays: bool,
    is_paused: bool,
    /// The base knows this stream as one with encrypted pictures.
    is_protected: bool,
    /// The bytes of one packet. It keeps its room for the next one.
    packet: Vec<u8>,
}

impl Player {
    /// Do all that can be done now. The answer is when to look again even if the program is silent.
    fn step(&mut self, film: &mut Film) -> Option<Duration> {
        if std::mem::take(&mut film.is_cut) {
            if let Some(way) = &mut self.way {
                way.stop();
            }
            self.plays = false;
            film.has_failed = false;
        }
        if film.sides.iter().all(Option::is_none) {
            // The next film is another one for the base.
            self.way = None;
            return None;
        }
        if let Some(area) = film.area.take() {
            direct::move_to(area);
        }
        if !self.plays {
            if !film.is_ready() {
                return None;
            }
            self.start(film);
        }
        let way = self.way.as_mut().filter(|_| self.plays)?;
        way.volume(film.fade.level(Instant::now()));
        if film.is_paused() != self.is_paused {
            self.is_paused = !self.is_paused;
            way.pause(self.is_paused);
        }
        loop {
            let mut can_follow = false;
            for side in film.sides.iter_mut().flatten() {
                let track = side.form.track();
                while !side.is_held
                    && let Some((time, packet)) = side.waiting.pop_front()
                {
                    self.packet.clear();
                    let is_end = matches!(packet, Packet::End);
                    let mut order = None;
                    match packet {
                        Packet::End => {}
                        Packet::InRing(place, its) => {
                            side.ring.read(place, &mut self.packet);
                            side.given.push_back((time, place));
                            order = its;
                        }
                        Packet::Copy(bytes, number) => {
                            self.packet.extend_from_slice(&bytes);
                            film.news.push((side.id, Event::Taken(number)));
                        }
                    }
                    let is_encrypted = order.is_some();
                    let mut seal = order.and_then(|order| order.seal(self.packet.len()));
                    let is_good = match (side.form, &mut seal) {
                        // Encrypted bytes must never pass for clear ones.
                        (_, None) if is_encrypted => false,
                        (_, None) if is_end => true,
                        (Form::Sound(sound), None) => sound.complete(&mut self.packet),
                        (Form::Sound(sound), Some(seal)) => {
                            sound.complete_sealed(&mut self.packet, seal)
                        }
                        (Form::Pictures(_), None) => true,
                        (Form::Pictures(_), Some(_)) => self.is_protected,
                    };
                    if is_encrypted && !is_good {
                        say("nobody can open this film for the decoder");
                    }
                    let content = (!is_end).then_some((time, &self.packet[..]));
                    match is_good.then(|| way.push(track, content, seal)).flatten() {
                        Some(can_follow) => side.is_held = !can_follow,
                        None => {
                            film.has_failed = true;
                            break;
                        }
                    }
                }
            }
            for news in way.news() {
                match news {
                    News::Taken(track) => {
                        if let Some(side) = &mut film.sides[track as usize] {
                            side.is_held = false;
                            can_follow |= !side.waiting.is_empty();
                        }
                    }
                    News::Ended(track) => {
                        if let Some(side) = &film.sides[track as usize] {
                            film.news.push((side.id, Event::Ended));
                        }
                    }
                    News::Expired(key) => film.expired = Some(key),
                    News::Failed => film.has_failed = true,
                }
            }
            if film.has_failed {
                say("the film cannot go on");
                way.stop();
                self.plays = false;
                return None;
            }
            if !can_follow {
                break;
            }
        }
        if let Some(now) = way.now() {
            film.clock = Some(now);
            for side in film.sides.iter_mut().flatten() {
                while let Some(&(time, place)) = side.given.front()
                    && time <= now
                {
                    side.ring.free(place);
                    side.given.pop_front();
                }
            }
        }
        Some(way.wait())
    }

    fn start(&mut self, film: &mut Film) {
        let forms = || film.sides.iter().flatten().map(|side| side.form);
        let sound = forms().find_map(|form| match form {
            Form::Sound(sound) => Some(sound.code()),
            Form::Pictures(_) => None,
        });
        let pictures = forms().find_map(|form| match form {
            Form::Pictures(code) => Some(code),
            Form::Sound(_) => None,
        });
        let way = self.way.get_or_insert_with(Direct::new);
        self.is_protected = film.sides.iter().flatten().any(Side::is_protected);
        self.plays = way.start(film.origin, sound, pictures, self.is_protected);
        self.is_paused = false;
        film.has_failed = !self.plays;
        if film.has_failed {
            say("the base takes no film");
        }
    }
}

#[cfg(test)]
mod tests;
