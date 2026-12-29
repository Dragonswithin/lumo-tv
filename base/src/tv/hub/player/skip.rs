// SPDX-License-Identifier: GPL-2.0-or-later
//! The offer to jump over the intro of an episode.
//!
//! `movie` asks on every step where the display is. An offer stands on the screen for a moment when
//! the film gets to such a part, and after that together with the controls. Only then does OK jump.
//! At all other times it pauses, as somebody expects who watches the intro. `deadline` is the next moment at
//! which something changes, so nobody has to look in between.
use lumo_line::player::{Film, State, skip::Skip};
use std::time::{Duration, Instant};

/// Long enough to find OK in the dark, and most of an intro is left without words over it.
const INVITES: Duration = Duration::from_secs(10);
/// For less, a jump takes longer than the rest.
const REST: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default)]
pub(super) struct Offer {
    /// The part in which the film is.
    here: Option<Skip>,
    until: Option<Instant>,
    /// When the film gets into the next part or out of this one.
    turn: Option<Instant>,
}

impl Offer {
    /// `position` is what the display shows now. A film that does not play is in no part.
    pub fn step(&mut self, film: &Film, position: Duration, now: Instant) {
        let plays = film.state == State::Plays;
        let ahead = film.skips.iter().filter(|_| plays);
        let ahead = ahead.filter(|skip| position + REST < skip.to);
        let here = ahead.clone().find(|skip| skip.from <= position).copied();
        if here != self.here {
            self.here = here;
            self.until = here.map(|_| now + INVITES);
        }
        self.until.take_if(|until| *until <= now);
        let turn = |skip: &Skip| match skip.from <= position {
            true => skip.to - REST,
            false => skip.from,
        };
        self.turn = ahead.map(|skip| now + (turn(skip) - position)).min();
    }

    /// What stands on the screen, so that OK does it.
    pub fn shown(&self, controls: bool) -> Option<Skip> {
        self.here.filter(|_| controls || self.until.is_some())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.until.into_iter().chain(self.turn).min()
    }
}
