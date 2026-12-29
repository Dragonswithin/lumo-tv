// SPDX-License-Identifier: GPL-2.0-or-later
//! What a film and music have in common while they play.
//!
//! There is one at a time. `controller` is for a film and `music` for songs and books. Both follow the clock of
//! the TV, never wait for anything and say with an `Event` what has to happen. The transport and the
//! assistants need no more than `Playback`, so neither of them asks what it is that plays.
use crate::feed::DecoderLimit;
use crate::library::{Moment, Title, Wish};
use crate::pages::{Queue, Selection, Start};
use crate::subtitles::Subtitles;
use lumo_line::cast::media::Message;
use lumo_line::player::{Film, News, Order};
use std::time::{Duration, Instant};

/// What somebody can start.
#[derive(Clone, Debug)]
pub enum Program {
    Film(Box<Start>),
    Music(Queue),
}

impl From<Start> for Program {
    fn from(film: Start) -> Self {
        Self::Film(Box::new(film))
    }
}

#[derive(Debug)]
pub enum Event {
    /// A film, from the library.
    Open {
        number: u32,
        wish: Wish,
        convert: bool,
    },
    /// The file of a song or a chapter from there. With `ahead` the one before still plays.
    Song {
        number: u32,
        id: String,
        from: Duration,
        ahead: bool,
    },
    /// The song that was opened ahead goes on with the stream at this time.
    Follow {
        number: u32,
        at: i64,
    },
    Seek {
        number: u32,
        to: Duration,
    },
    Captions {
        id: String,
        track: u32,
    },
    Save(Moment, Duration),
    Wire(Message),
    Tell(News),
    Over {
        /// What has played at last. Empty if nobody has heard anything.
        id: String,
        position: Duration,
        finished: bool,
    },
}

/// The time of a message as a place in the stream.
pub(crate) fn instant(pts: i64) -> Duration {
    Duration::from_micros(pts.max(0) as u64)
}

pub trait Playback {
    fn next_event(&mut self) -> Option<Event>;
    /// The stream that the TV should play. Another place or another film has another one.
    fn number(&self) -> u32;
    /// So many orders of the visit are carried out.
    fn taken(&self) -> u64;
    fn film(&self) -> &Film;
    /// What the library calls it.
    fn id(&self) -> &str;
    /// Only a film has more than its list says.
    fn title(&self) -> Option<&Title> {
        None
    }
    /// Which one of its songs plays, counted from zero. `None` for a film.
    fn song(&self) -> Option<usize> {
        None
    }
    fn selection(&self) -> Selection {
        Selection::default()
    }
    /// How often the TV has said where it is, whether it stood there, and whether the chosen
    /// subtitles are ready.
    fn feedback(&self) -> (u64, bool, bool);
    /// Pictures that nobody has seen, if somebody has counted them.
    fn dropped(&self) -> Option<u64> {
        None
    }

    fn opened(&mut self, _number: u32, _direct: bool, _converted: bool) {}
    /// Whether the song that the library opens now is for later.
    fn is_ahead(&self) -> bool {
        false
    }
    /// It is open.
    fn ready(&mut self) {}
    /// The library could not open what was asked for last.
    fn refused(&mut self, why: &'static str) {
        self.fail(why);
    }
    /// The data has ended where it should not.
    fn broken(&mut self, why: &'static str, _now: Instant) {
        self.fail(why);
    }
    /// The server connection broke during delivery. Songs already
    /// handle a lost stream through their usual read error path.
    fn interrupted(&mut self, number: u32, now: Instant) {
        if number == self.number() {
            self.broken("Lost the stream. Check the connection and try again.", now);
        }
    }
    fn unsupported_jump(&mut self, number: u32, now: Instant);
    /// Pictures begin that the decoder of the TV cannot take. Music has none.
    fn unsupported_sequence(&mut self, _number: u32, _limit: DecoderLimit, _now: Instant) {}
    fn fail(&mut self, why: &'static str);

    fn captions(&mut self, _id: &str, _track: u32, _text: Subtitles) {}
    fn missing_captions(&mut self, _id: &str, _track: u32) {}
    fn select(&mut self, _selected: Selection, _now: Instant) {}
    /// Go to another one of its songs.
    fn choose(&mut self, _song: usize, _now: Instant) {}

    /// One of the base, which counts them.
    fn order(&mut self, order: Order, now: Instant);
    /// The same from an assistant. The base does not know of it.
    fn control_order(&mut self, order: Order, now: Instant);
    /// Whether the TV should have this message already.
    fn accepts(&self, message: &Message) -> bool;
    fn packet(&mut self, message: Message);
    fn hear(&mut self, message: &Message, now: Instant);
    fn tick(&mut self, now: Instant);
}
