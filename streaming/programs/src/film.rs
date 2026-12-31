// SPDX-License-Identifier: GPL-2.0-or-later
//! A film of the program on its way to the base: up to two tracks and the one thread that feeds them.
//!
//! `decoder` has the functions that the program calls. They only change the one `Film` here, under its
//! lock, and wake the thread. The thread owns `Player`, the end of the connection to the base, and
//! takes one step after the other under the same lock. So a jump in the film never meets a packet that
//! is halfway out. The program hears of everything later, from the same thread and without the lock.
//!
//! A packet stays in its ring until it has played, because the program judges by the ring how much
//! waits. Its number goes back to the program at once. The numbers are few, and the program brings both
//! tracks in one row, so the first picture can be behind more sound than there are numbers.
//!
//! All times are those of the program, in microseconds. The base starts at `origin`, which the program
//! sets, and shows nothing of the packets before that.
use crate::memory::{Place, Ring};
use crate::say;
use crate::shared::media::direct::{self, Direct, News, Track};
use crate::sound::Aac;
use lumo_line::cast::{sound, video::Code};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, Once};
use std::time::Duration;

/// What the program can hear about a track, by the bits that it knows for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Ended,
    Runs,
    Stopped,
    Paused,
    /// The packet of this number is in its ring, and the number can be used again.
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
    Sound(Aac),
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

pub struct Side {
    pub id: u32,
    pub state: State,
    pub ring: Ring,
    form: Form,
    /// The time and the place of each packet. Without a place there is none behind it.
    waiting: VecDeque<(i64, Option<Place>)>,
    /// The base has these, but they have not played yet.
    given: VecDeque<(i64, Place)>,
    /// The base takes no other packet before it is done with the last one.
    is_held: bool,
}

impl Side {
    fn forget(&mut self) {
        self.waiting.clear();
        self.given.clear();
        self.is_held = false;
        self.ring.clear();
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
        self.stands_still = false;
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

    /// The program has written another packet of this length, or there is none anymore.
    pub fn push(&mut self, id: u32, number: u32, time: i64, length: Option<u32>) -> bool {
        let Some(side) = self.side(id) else {
            return false;
        };
        let place = length.map(|length| side.ring.next(length));
        if place == Some(None) {
            return false;
        }
        side.waiting.push_back((time, place.flatten()));
        self.news.push((id, Event::Taken(number)));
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
        if film.is_paused() != self.is_paused {
            self.is_paused = !self.is_paused;
            way.pause(self.is_paused);
        }
        loop {
            let mut can_follow = false;
            for side in film.sides.iter_mut().flatten() {
                let track = side.form.track();
                while !side.is_held
                    && let Some((time, place)) = side.waiting.pop_front()
                {
                    self.packet.clear();
                    let mut is_good = true;
                    if let Some(place) = place {
                        side.ring.read(place, &mut self.packet);
                        if let Form::Sound(aac) = side.form {
                            is_good = aac.complete(&mut self.packet);
                        }
                        side.given.push_back((time, place));
                    }
                    let content = place.map(|_| (time, &self.packet[..]));
                    match is_good.then(|| way.push(track, content)).flatten() {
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
        let sound = forms().any(|form| matches!(form, Form::Sound(_)));
        let pictures = forms().find_map(|form| match form {
            Form::Pictures(code) => Some(code),
            Form::Sound(_) => None,
        });
        let way = self.way.get_or_insert_with(Direct::new);
        let sound = sound.then_some(sound::Code::Aac);
        self.plays = way.start(film.origin, sound, pictures);
        self.is_paused = false;
        film.has_failed = !self.plays;
        if film.has_failed {
            say("the base takes no film");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::tests::{alone, map};
    use lumo_line::cast::media::{Kind, Link, Message};
    use std::os::unix::net::UnixStream;

    const START: i64 = 10_000_000;

    fn received(base: &mut Link) -> Vec<Message> {
        std::iter::from_fn(|| base.take().unwrap()).collect()
    }
    fn kinds(messages: &[Message]) -> Vec<Kind> {
        messages.iter().map(|message| message.kind).collect()
    }

    /// Two tracks as Cobalt opens them, and the base at the other end.
    fn film() -> (Player, Film, Link, [u32; 2]) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let player = Player {
            way: Some(Direct::over(Link::new(ours).unwrap())),
            ..Player::default()
        };
        let mut film = Film::default();
        let aac = Aac::read(&[0x11, 0x90]).unwrap();
        let pictures = Form::Pictures(Code::H264);
        let ids = [
            film.open(Form::Sound(aac), Ring::of_sound(20).unwrap()),
            film.open(pictures, Ring::of_pictures().unwrap()),
        ]
        .map(Option::unwrap);
        assert!(film.open(pictures, Ring::of_pictures().unwrap()).is_none());
        film.begin_at(START);
        for id in ids {
            assert!(film.change(id, State::Runs) && film.change(id, State::Paused));
        }
        film.news.clear();
        (player, film, Link::new(theirs).unwrap(), ids)
    }

    /// The program writes a packet into its ring and says so.
    fn put(film: &mut Film, id: u32, bytes: &[u8], time: i64, number: u32) {
        let side = film.side(id).unwrap();
        let (gap, size) = match side.form {
            Form::Sound(_) => (20, 0x4_0000),
            Form::Pictures(_) => (0, 0x80_0000),
        };
        // SAFETY: the words and the ring are mapped with their size, and `next` goes on from here.
        unsafe {
            let words = map(side.ring.address() & !4095, 4096);
            let words = words.add(side.ring.address() as usize & 4095).cast::<u32>();
            let (first, begin) = (*words, *words.add(2));
            let to = map(first, size).add((begin - first) as usize + gap);
            to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
        assert!(film.push(id, number, time, Some(bytes.len() as u32)));
    }
    /// How much the program thinks still waits.
    fn waits(film: &mut Film, id: u32) -> u32 {
        let address = film.side(id).unwrap().ring.address();
        // SAFETY: the five words are inside of this page.
        let words = unsafe {
            let page = map(address & !4095, 4096);
            page.add(address as usize & 4095)
                .cast::<[u32; 5]>()
                .read_volatile()
        };
        words[2] - words[3]
    }

    const PICTURE: &[u8] = &[0, 0, 0, 1, 0x65, 0x88, 0x84, 1, 2, 3];

    #[test]
    fn a_film_waits_for_the_program_then_plays_and_jumps() {
        let _alone = alone();
        let (mut player, mut film, mut base, [sound, picture]) = film();
        assert!(player.step(&mut film).is_none(), "nothing to do yet");
        assert_eq!(film.now(), START);
        put(&mut film, sound, &[0x21; 200], START, 7);
        assert!(player.step(&mut film).is_none(), "no picture yet");
        put(&mut film, picture, PICTURE, START, 3);
        let taken = [(sound, Event::Taken(7)), (picture, Event::Taken(3))];
        assert_eq!(film.news, taken);
        assert!(player.step(&mut film).is_some());
        let messages = received(&mut base);
        assert_eq!(messages[0].kind, Kind::Start);
        assert_eq!(messages[0].pts, START);
        let kinds = kinds(&messages);
        for kind in [Kind::Pause, Kind::Frame, Kind::Picture] {
            assert_eq!(kinds.iter().filter(|&&one| one == kind).count(), 1);
        }
        let frame = messages.iter().find(|m| m.kind == Kind::Frame).unwrap();
        assert_eq!((frame.pts, frame.data.len()), (START, 207));
        // It is with the base, but it has not played.
        assert_eq!(waits(&mut film, sound), 220);
        assert_eq!(waits(&mut film, picture), PICTURE.len() as u32);

        film.news.clear();
        for id in [sound, picture] {
            film.change(id, State::Runs);
        }
        player.step(&mut film);
        assert_eq!(received(&mut base).last().unwrap().kind, Kind::Resume);
        let number = messages[0].number;
        base.send(&Message::new(number, Kind::Clock, START + 5))
            .unwrap();
        player.step(&mut film);
        assert_eq!(film.now(), START + 5);
        assert_eq!([sound, picture].map(|id| waits(&mut film, id)), [0; 2]);

        // A jump: nothing from before counts, and the base gets a stream of its own.
        put(&mut film, picture, PICTURE, START + 40_000, 4);
        for id in [sound, picture] {
            film.cut(id);
        }
        film.begin_at(START * 2);
        assert_eq!(film.now(), START * 2);
        assert!(player.step(&mut film).is_none());
        put(&mut film, picture, PICTURE, START * 2, 5);
        assert!(player.step(&mut film).is_none(), "a jump needs both tracks");
        put(&mut film, sound, &[0x21; 200], START * 2, 6);
        player.step(&mut film);
        let messages = received(&mut base);
        let start = messages.iter().find(|m| m.kind == Kind::Start).unwrap();
        assert!(start.number != number && start.pts == START * 2);
        let pictures = messages.iter().filter(|m| m.kind == Kind::Picture);
        assert_eq!(pictures.map(|m| m.pts).collect::<Vec<_>>(), [START * 2]);

        for id in [sound, picture] {
            film.close(id);
        }
        assert!(player.step(&mut film).is_none() && player.way.is_none());
    }

    #[test]
    fn both_tracks_end_and_a_broken_one_stops_the_film_until_the_next_jump() {
        let _alone = alone();
        let (mut player, mut film, mut base, [sound, picture]) = film();
        for (id, number) in [(sound, 0), (picture, 1)] {
            film.change(id, State::Runs);
            assert!(film.push(id, number, 0, None));
        }
        film.news.clear();
        player.step(&mut film);
        for id in [sound, picture] {
            assert!(film.news.contains(&(id, Event::Ended)));
        }
        film.cut(picture);
        film.cut(sound);
        player.step(&mut film);
        received(&mut base);
        film.close(sound);
        // A length that is none, without a start code.
        put(&mut film, picture, &[0xff; 12], START, 2);
        assert!(player.step(&mut film).is_none() && film.has_failed);
        put(&mut film, picture, PICTURE, START, 3);
        assert!(player.step(&mut film).is_none());
        film.cut(picture);
        put(&mut film, picture, PICTURE, START, 4);
        assert!(player.step(&mut film).is_some() && !film.has_failed);
    }
}
