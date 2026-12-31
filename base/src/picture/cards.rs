// SPDX-License-Identifier: GPL-2.0-or-later
//! The cards of the sockets while the TV runs, and the new starts of the devices that belong to
//! them.
//!
//! `Picture::promise` takes what the settings ask for. If that is full color, `cable` watches the
//! chosen socket, and can want something else there for a while. `Picture::follow_cards` compares
//! both with what the sockets have and gives the orders for what is missing. What fails is tried
//! again a little later. A socket whose full color somebody has turned on keeps that card.
//!
//! `silent` decides when a plugged device that sends nothing at all sees the TV plugged in anew.
//! That has nothing to do with full color, but it uses the same orders. While a device starts, it
//! also keeps `cable` from doing anything.
//!
//! The controller has the cards of HDMI-1 to HDMI-4, see `Controller::full_color`, and gives them to
//! the devices at any time. The converter has the one of HDMI-5. It hides this socket for 0.8 seconds
//! when the socket is chosen, so `Picture::plug_in_again` does just that. For the time in which
//! something else is on the screen, see `resting`.
use super::resting::Order;
use super::{HDMI_5, Picture, Sockets, Stage, chip, converter};
use crate::arrival::Arrival;
use crate::cable::{News, Sight};
use crate::edid::Promise;
use crate::format::Formats;
use crate::input::{Input, Path};
use crate::note;
use crate::setup;
use crate::silent::Device;
use std::io::Result;
use std::time::{Duration, Instant};

/// How long the converter may have an unknown signal. On a TV, that took a second after each new
/// start of a computer.
const UNKNOWN: Duration = Duration::from_secs(5);
/// How long to leave the controller alone after an order that it did not take. Each one can block for
/// half a second, and the picture has to wait for that.
const PAUSE: Duration = Duration::from_secs(5);

/// What the sockets have now.
pub(super) struct Cards {
    full_color: Sockets,
    sound: Formats,
    /// The socket that the controller hides from its device.
    hidden: Option<Input>,
    /// When the controller has failed.
    failed: Option<Instant>,
}

impl Cards {
    pub fn new(promise: Promise) -> Self {
        Self {
            full_color: promise.full_color,
            sound: promise.sound,
            hidden: None,
            failed: None,
        }
    }
}

/// The place of a socket among all.
pub(super) fn place(input: Input) -> usize {
    usize::from(input.number()) - 1
}

impl Picture {
    /// Let the sockets promise something else from the next `follow_cards` on: full color or only
    /// what every device can do, and other sound. A device whose socket changes starts again.
    pub fn promise(&mut self, promise: Promise) {
        self.promise = promise;
    }

    /// Take what `connected` has found.
    pub fn plugged(&mut self, now: Sockets) {
        let before = std::mem::replace(&mut self.plugged, now);
        for input in Input::ALL {
            if !before[place(input)] && now[place(input)] {
                self.silent.powered(input, Instant::now());
            }
        }
    }

    /// Find out whether the cable of the chosen socket carries what its card promises, and give
    /// all sockets what they need now. Call this after each `follow`.
    pub fn follow_cards(&mut self) -> Option<News> {
        let now = Instant::now();
        let chosen = self.input.filter(|input| input.is_socket());
        let seen = chosen.map_or(Sight::Nothing, |input| self.sight(input, now));
        let input = chosen.filter(|input| self.promise.full_color[place(*input)]);
        let is_starting = input.is_some_and(|input| self.silent.is_starting(input, now));
        let sight = match seen {
            // A new start would come into that of the device, and its signal can still change.
            Sight::Stuck if is_starting => Sight::Something,
            _ => seen,
        };
        let by_hand = input.is_some_and(|input| self.promise.by_hand[place(input)]);
        let news = self.cable.look(input, by_hand, sight, now);
        match news {
            Some(News::Again) if self.cable.careful().is_none() => {
                note!("no picture with full color, the device has to start again");
            }
            Some(News::Fails(input)) => note!("{input}: a picture, but not with full color"),
            Some(News::Doubt(input)) => note!("{input}: no picture, and full color has to stay"),
            _ => {}
        }
        if let Some(input) = chosen {
            self.follow_silent(input, seen, now);
        }
        self.give_cards(news == Some(News::Again), now);
        self.follow_resting(now);
        news
    }

    /// Help a device on the chosen socket that has power and sends nothing.
    fn follow_silent(&mut self, input: Input, sight: Sight, now: Instant) {
        let device = match sight {
            Sight::Nothing if self.plugged[place(input)] => Device::Silent,
            Sight::Nothing => Device::Absent,
            Sight::Something | Sight::Stuck | Sight::Picture => Device::Sends,
        };
        if !self.silent.look(device, now) {
            return;
        }
        note!("{input}: a device that sends nothing, it sees the TV plugged in again");
        match input.path() {
            Path::Converter => self.plug_in_again(),
            _ if input == Input::HDMI_1 => self.retimer.restart(),
            _ => {}
        }
    }

    /// Let the converter show the main chip's picture if it still shows its own socket.
    pub(super) fn leave_socket(&mut self) {
        if self.from_socket {
            self.take_from(false);
            self.resting.left(self.plugged[HDMI_5]);
        }
    }

    /// Give HDMI-5 the orders that it needs while something else is on the screen.
    fn follow_resting(&mut self, now: Instant) {
        if self.from_socket || self.is_busy() {
            return;
        }
        let is_calm = !self.expects_picture();
        match self.resting.look(self.plugged[HDMI_5], is_calm, now) {
            Some(Order::PlugIn) => setup::plug_in(&self.chips),
            Some(Order::KeepOn) => setup::keep_socket_on(&self.chips, true),
            None => {}
        }
    }

    /// What the chosen socket does. It is only stuck if everything that helps without a new start
    /// of its device has had its turn.
    fn sight(&self, input: Input, now: Instant) -> Sight {
        let has_clock = input == Input::HDMI_1 && self.retimer.has_clock();
        if input.path() == Path::Converter && !self.has_sent_to_converter() {
            return Sight::Nothing;
        }
        let is_stuck = match input.path() {
            _ if has_clock => self.retimer.has_failed(now),
            Path::Chip(_) => !self.arrival.is_first() && self.arrival.is_stuck(now),
            Path::Converter => self.arrival.is_unknown_for(UNKNOWN, now),
            Path::Inside => false,
        };
        match self.stage {
            Stage::Shown => Sight::Picture,
            _ if is_stuck => Sight::Stuck,
            _ if has_clock || self.arrival.has_signal() => Sight::Something,
            _ => Sight::Nothing,
        }
    }

    /// Whether anything arrives at HDMI-5. After somebody has chosen the socket, the converter can
    /// speak of an unknown signal although the device sends nothing. With a real one there is a clock.
    fn has_sent_to_converter(&self) -> bool {
        self.signal.is_some()
            || self.arrival.has_signal()
                && match self.chips.converter.ask(converter::CLOCK, &[]) {
                    Ok(clock) => clock.first().is_some_and(|clock| *clock != 0),
                    Err(_) => false,
                }
    }

    /// Give the sockets what they do not have yet. `again` says that the device on the chosen one
    /// has to start again, also with the same card.
    fn give_cards(&mut self, again: bool, now: Instant) {
        let mut full_color = self.promise.full_color;
        if let Some(input) = self.cable.careful() {
            full_color[place(input)] = false;
        }
        let sound = self.promise.sound;
        let has_new_sound = sound != std::mem::replace(&mut self.cards.sound, sound);
        if has_new_sound {
            note!("the sockets promise {sound}");
            self.renew_cards();
        }
        let [.., hdmi_5] = Input::ALL;
        let has_new_color = full_color[HDMI_5] != self.cards.full_color[HDMI_5];
        if has_new_color || has_new_sound {
            self.give_converter_card(full_color, sound);
        } else if again && self.input == Some(hdmi_5) {
            self.plug_in_again();
        }
        if (self.cards.failed).is_some_and(|failed| now - failed < PAUSE) {
            return;
        }
        let done = self.give_controller_cards(full_color);
        self.cards.failed = done.is_err().then_some(now);
        if let Err(error) = done {
            note!("HDMI-1 to HDMI-4: {error}");
        }
    }

    /// Give HDMI-5 its card. The device starts again with it.
    fn give_converter_card(&mut self, full_color: Sockets, sound: Formats) {
        let [.., input] = Input::ALL;
        if self.input == Some(input) {
            self.start_over();
        }
        if full_color[HDMI_5] != self.cards.full_color[HDMI_5] {
            note_color(input, full_color);
        }
        setup::give_card(&self.chips, full_color[HDMI_5], sound);
        // This only wakes the socket for a moment, even if its picture is on the screen.
        self.resting.plugged_in(Instant::now());
        if self.from_socket {
            self.plug_in_again();
        }
        self.cards.full_color[HDMI_5] = full_color[HDMI_5];
    }

    /// Let the device on HDMI-5, which is on the screen, see a TV that has just been plugged in. That
    /// takes the same orders as if somebody chose another input and came back. The converter does
    /// nothing for a source that it has already.
    fn plug_in_again(&mut self) {
        self.start_over();
        self.take_from(false);
        self.take_from(true);
        self.resting.chosen();
    }

    /// Let HDMI-1 to HDMI-4 show the right one of their two cards, and hide the one that `cable`
    /// or `silent` wants to be hidden.
    fn give_controller_cards(&mut self, full_color: Sockets) -> Result<()> {
        let [chips @ .., _] = Input::ALL;
        let had = self.cards.full_color;
        let is_new = |input: &Input| full_color[place(*input)] != had[place(*input)];
        if chips.iter().any(is_new) {
            if self
                .input
                .is_some_and(|input| chips.contains(&input) && is_new(&input))
            {
                self.start_over();
            }
            for input in chips.into_iter().filter(is_new) {
                note_color(input, full_color);
            }
            self.controller.full_color(full_color)?;
            if is_new(&Input::HDMI_1) && !full_color[place(Input::HDMI_1)] {
                self.retimer.forget();
            }
            self.chips.call(chip::NEW_RECEIVER, &[1]);
            self.cards.full_color = full_color;
            // The controller has shown that one again, too.
            self.cards.hidden = None;
        }
        let silent = self.input.filter(|_| self.silent.hides());
        let hidden = self.cable.hidden().or(silent);
        if hidden != self.cards.hidden {
            if let Some(input) = self.cards.hidden {
                self.controller.present(input, true)?;
            }
            if let Some(input) = hidden {
                self.controller.present(input, false)?;
            }
            self.cards.hidden = hidden;
            self.arrival.interrupt(Instant::now());
        }
        Ok(())
    }

    /// The device on the chosen socket starts again with another card, so its next signal has
    /// nothing to do with the last one.
    fn start_over(&mut self) {
        self.cover();
        self.search();
        self.arrival = Arrival::new(Instant::now());
    }
}

fn note_color(input: Input, full_color: Sockets) {
    let kind = if full_color[place(input)] {
        "full"
    } else {
        "simple"
    };
    note!("{input}: {kind} color");
}
