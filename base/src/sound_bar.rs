// SPDX-License-Identifier: GPL-2.0-or-later
//! A sound bar on HDMI-1 that takes the place of the TV's own speakers.
//!
//! The TV can send its sound back through the cable of HDMI-1, over the return channel
//! (ARC). It is the same sound that the optical socket has. The sound bar has to open the
//! channel, and then it has to say that it amplifies. Only with both does `Order::Plays`
//! tell the TV to silence its own speakers, so that no answer, half an answer or a pulled
//! cable never ends in a quiet room.
//!
//! The TV switches a sound bar on only when it comes on itself, or when the settings change
//! in favor of the sound bar. After that it takes only one that is on. If the sound bar
//! closes the channel by itself, a person may want to hear something else from it. Then
//! the TV waits until the sound bar opens the channel, or has been off and is on again.
//!
//! The sound bar hears that the channel is open or closed only after the chips have said so.
//! They can be busy for longer than the second that the standard gives for an answer. Then
//! the word comes late, because before that it would be wrong. If they never answer, the
//! speakers stay in use until the TV starts again, see `worker`.
//!
//! Once it amplifies, the TV asks it which compressed formats it can play. Without an answer
//! that stays unknown, and `format::Digital` says what it gets then.
//!
//! `SoundBar` talks to no chip. The main loop hands it what the wire and the chips bring and
//! what the person wants, calls `pass` at the time that `next` names, and carries out the
//! orders that each of these methods returns. `cec` has the words of the talk. In here,
//! `channel` knows what the chips were told about the channel, and `volume` presses the keys
//! for the volume, because the standard knows no other way.
use crate::cec::{Button, Heard, Level, Place, SOUND_BAR, Say};
use crate::controller::Talk;
use crate::format::Formats;
use crate::input::Input;
use channel::Channel;
use std::time::{Duration, Instant};
use volume::Presses;

mod channel;
#[cfg(test)]
mod tests;
mod volume;

/// The standard gives a device one second for an answer.
const ANSWER: Duration = Duration::from_secs(1);
/// A sound bar that comes out of standby needs some seconds before it answers at all. The
/// TV asks this often and waits for twice the time of an answer in between.
const TRIES: u8 = 5;
const AGAIN: Duration = Duration::from_secs(2);
/// It is gone when the controller has not found it this many times in a row. A single time
/// can fail because of other messages on the wire.
const MISSED: u8 = 2;
/// Up to three seconds after each message of the TV, the controller asks the sound bar for
/// its place, without a word to anybody. An answer within this time is no news.
const ECHO: Duration = Duration::from_secs(4);

/// Something for others to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// For `Controller::talk`.
    Talk(Talk),
    /// For `Controller::say`.
    Say(Say),
    /// For `Picture::return_channel`. `SoundBar::channel` has to hear when it is done, and
    /// there is no other order of this kind before.
    Channel(bool),
    /// For `Sound::sound_bar`, with what it can play, once it has said so. While it is true,
    /// the keys for the volume belong to `SoundBar::wish`, and `Level` has the volume to show.
    Plays(bool, Option<Formats>),
    Level(Level),
}

/// What a person wants from the volume of the sound bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// One step for each press.
    Step(Direction),
    /// Go on for as long as the key is held.
    Hold(Direction),
    Volume(u8),
    Mute(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Louder,
    Quieter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Nobody has its address.
    Away,
    /// Somebody has it and was asked for the place.
    Somewhere,
    /// Not on HDMI-1 itself, so there is no return channel.
    Elsewhere,
    /// On HDMI-1, and not in use. The TV may ask it to open the channel if `was_off`, as
    /// soon as it is on.
    Closed { was_off: bool },
    /// Asked to open the channel, and to be asked again later.
    Opening { tries: u8, again: Instant },
    /// It wants to open the channel, and waits until the chips have done it.
    Joining,
    /// The channel is open. The TV asks the sound bar to amplify until it has answered.
    Open { tries: u8, again: Instant },
    /// Asked to close the channel.
    Closing { until: Instant },
}

impl State {
    /// It can be used once it is on.
    const READY: Self = Self::Closed { was_off: true };
    /// It is on and does not want to be used.
    const BUSY: Self = Self::Closed { was_off: false };

    /// Whether the channel has to be open.
    fn needs_channel(self) -> bool {
        matches!(
            self,
            Self::Joining | Self::Open { .. } | Self::Closing { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub struct SoundBar {
    talk: Talk,
    /// Whether it may play the sound of the TV.
    wanted: bool,
    /// Whether the TV switches it on.
    wake: bool,
    /// What the TV shows.
    shown: Place,
    state: State,
    channel: Channel,
    /// Whether it waits for the word that the channel is closed.
    asked_closed: bool,
    /// Whether HDMI-1 has a device.
    plugged: bool,
    missed: u8,
    /// When the TV said something for the last time.
    said: Option<Instant>,
    /// Whether it says that it amplifies.
    amplifies: bool,
    level: Option<Level>,
    /// What it can play, and whether it was asked for that a second time.
    known: Option<Formats>,
    asked_again: bool,
    presses: Presses,
    /// What the others were told last.
    told: (Talk, (bool, Option<Formats>), Option<Level>),
}

impl Default for SoundBar {
    fn default() -> Self {
        Self {
            talk: Talk::Nobody,
            wanted: false,
            wake: false,
            shown: Place::TV,
            state: State::Away,
            channel: Channel::default(),
            asked_closed: false,
            plugged: false,
            missed: 0,
            said: None,
            amplifies: false,
            level: None,
            known: None,
            asked_again: false,
            presses: Presses::default(),
            told: (Talk::Nobody, (false, None), None),
        }
    }
}

impl SoundBar {
    /// The compressed formats that it has said it can play.
    pub fn known(&self) -> Option<Formats> {
        self.known
    }

    /// Whether the sound of the TV comes from the sound bar.
    pub fn plays(&self) -> bool {
        self.amplifies && matches!(self.state, State::Open { .. })
    }

    /// How loud it is while it plays, once it has said so.
    pub fn level(&self) -> Option<Level> {
        self.level.filter(|_| self.plays())
    }

    /// Say who may talk to the TV, and whether a sound bar may play its sound. Both depend
    /// on the settings. Use this at the start, after a change and when the TV wakes up.
    pub fn set(&mut self, talk: Talk, wanted: bool, now: Instant) -> Vec<Order> {
        let began = self.talk == Talk::Nobody && talk != Talk::Nobody;
        self.talk = talk;
        let before = std::mem::replace(&mut self.wanted, wanted && talk != Talk::Nobody);
        let mut orders = Vec::new();
        if before != self.wanted {
            self.wake = self.wanted;
            orders = match self.wanted {
                true => self.open(now),
                false => self.close(now),
            };
        }
        if began && self.state == State::Away {
            // One that was there before the TV says nothing without a question.
            orders.push(Order::Say(Say::AskPlace));
        }
        self.finish(orders, now)
    }

    /// Say what the TV shows, because a sound bar can have sockets of its own and has to
    /// know whether to play one of them. `None` stands for the TV itself. If the TV talks to
    /// everybody, `player` spreads this news.
    pub fn show(&mut self, input: Option<Input>, now: Instant) -> Vec<Order> {
        let before = std::mem::replace(&mut self.shown, input.into());
        let open = matches!(self.state, State::Open { .. });
        let is_news = open && self.talk == Talk::SoundBar && self.shown != before;
        let news = is_news.then_some(Say::Route(before, self.shown));
        self.finish(news.map(Order::Say).into_iter().collect(), now)
    }

    /// Take the addresses that the controller has found, `controller::Message::Devices`.
    pub fn devices(&mut self, found: u16, now: Instant) -> Vec<Order> {
        if found >> (SOUND_BAR - 1) & 1 == 0 {
            self.missed += 1;
            if self.missed < MISSED {
                return Vec::new();
            }
            self.missed = 0;
            self.level = None;
            self.lose();
            self.end(State::Away);
            return self.finish(Vec::new(), now);
        }
        self.missed = 0;
        // An answer may be on its way. The controller also repeats itself when the TV says
        // something at this moment.
        if self.said.is_some_and(|said| now < said + ANSWER) {
            return Vec::new();
        }
        let question = match self.state {
            State::Away | State::Somewhere => {
                self.state = State::Somewhere;
                Say::AskPlace
            }
            State::Closed { .. } if self.wanted => Say::AskPower,
            _ => return Vec::new(),
        };
        self.finish(vec![Order::Say(question)], now)
    }

    /// Say whether HDMI-1 has a device, `Picture::connected`. If it goes, the cable was
    /// pulled or the sound bar is off, and `devices` finds out which of both. `devices` alone
    /// would take some seconds, in which nothing plays.
    pub fn plugged(&mut self, device: bool, now: Instant) -> Vec<Order> {
        let before = std::mem::replace(&mut self.plugged, device);
        // One that never gives power to the socket can still be a sound bar.
        if !before || device {
            return Vec::new();
        }
        // Nobody is left who could answer, so the next word is news.
        self.said = None;
        self.lose();
        self.finish(Vec::new(), now)
    }

    /// The chips have opened or closed the channel, or refused to open it,
    /// `worker::News::Channel`. After a refusal the TV does not try again by itself.
    pub fn channel(&mut self, open: bool, now: Instant) -> Vec<Order> {
        if self.channel.done(open) && self.state == State::Joining {
            self.end(State::BUSY);
            self.asked_closed = true;
        }
        self.finish(Vec::new(), now)
    }

    /// Take a message from the wire, `controller::Message::Wire`.
    pub fn hear(&mut self, message: &[u8], now: Instant) -> Vec<Order> {
        let Some((SOUND_BAR, heard)) = Heard::read(message) else {
            return Vec::new();
        };
        self.missed = 0;
        let mut orders = Vec::new();
        match (heard, self.state) {
            (Heard::Place(place), _) if place != Place::on(Input::HDMI_1) => {
                self.end(State::Elsewhere);
            }
            (Heard::Place(_), State::Away | State::Somewhere | State::Elsewhere) => {
                self.state = State::READY;
                orders = self.open(now);
            }
            (Heard::Place(_), _) if self.said.is_some_and(|said| now < said + ECHO) => {}
            (Heard::Place(_), State::READY) if self.wanted => {
                orders.push(Order::Say(Say::AskPower));
            }
            // Perhaps it was unplugged for a moment and has forgotten everything.
            (Heard::Place(_), State::Open { .. }) => orders.push(Order::Say(Say::AskAmplifies)),
            (Heard::StillAmplifies(false), State::Open { .. }) => {
                self.stop();
                orders.push(Order::Say(Say::AskPower));
            }
            (Heard::Power(false), State::BUSY) => self.state = State::READY,
            (Heard::Power(true), State::READY) if self.wanted => orders = self.ask(1, now),
            (Heard::Open, State::Away | State::Somewhere) => {
                self.state = State::Somewhere;
                orders.push(Order::Say(Say::AskPlace));
            }
            (Heard::Open, State::Open { .. }) => orders.push(Order::Say(Say::IsOpen)),
            (Heard::Open, State::Closed { .. } | State::Opening { .. }) if self.wanted => {
                self.wake = false;
                // Only its last word needs an answer.
                self.asked_closed = false;
                self.state = State::Joining;
            }
            // The answer comes when the channel is open or closed.
            (Heard::Open, State::Joining | State::Closing { .. }) => {}
            (Heard::Open, _) => self.asked_closed = true,
            (Heard::Close, state) => {
                self.end(match state {
                    State::Open { .. } | State::Opening { .. } | State::Joining => State::BUSY,
                    State::Closing { .. } => State::READY,
                    _ => state,
                });
                self.asked_closed = true;
            }
            (Heard::Amplifies(on), state) => {
                self.amplifies = on;
                if let State::Open { again, .. } = state {
                    // It has decided. Do not ask again if it stops one day.
                    let tries = TRIES;
                    self.state = State::Open { tries, again };
                }
                let says = match (on, self.wanted) {
                    (true, true) if self.known.is_none() => &[Say::AskFormats, Say::AskLevel][..],
                    (true, true) => &[Say::AskLevel],
                    (true, false) => &[Say::Amplify(None)],
                    (false, _) => &[],
                };
                orders.extend(says.iter().copied().map(Order::Say));
            }
            (Heard::Level(level), _) => {
                self.level = Some(level);
                self.presses.answered(level);
                // The other question was the first of the two, so its answer got lost.
                if self.plays() && self.known.is_none() && !self.asked_again {
                    self.asked_again = true;
                    orders.push(Order::Say(Say::AskFormats));
                }
            }
            (Heard::Formats(formats), _) => self.known = Some(formats),
            (Heard::Off, _) => self.lose(),
            (Heard::Place(_) | Heard::Power(_) | Heard::StillAmplifies(_), _) => {}
            // It can also send pictures and take keys, like a player.
            (Heard::Name(_) | Heard::Begins | Heard::Shows(_) | Heard::RefusesKey, _) => {}
        }
        self.finish(orders, now)
    }

    /// Change the volume of the sound bar. This does nothing unless it plays.
    pub fn wish(&mut self, wish: Wish, now: Instant) -> Vec<Order> {
        self.presses.wish(wish);
        self.finish(Vec::new(), now)
    }

    /// The TV goes to standby, and a sound bar that plays for it goes with it. `Plays(false)`
    /// comes with the next call. The TV has to be silent before, or its speakers would play.
    pub fn leave(&mut self) -> Vec<Order> {
        let off = self.plays().then_some(Order::Say(Say::Off));
        self.wanted = false;
        self.stop();
        let close = self.channel.order(false);
        off.into_iter().chain(close).collect()
    }

    /// When `pass` has something to do, if nothing else happens before.
    pub fn next(&self) -> Option<Instant> {
        let state = match self.state {
            State::Opening { again, .. } => Some(again),
            State::Open { tries, again } if tries < TRIES => Some(again),
            State::Closing { until } => Some(until),
            _ => None,
        };
        let waits = self.talk != self.told.0 && !self.asked_closed;
        let silence = self.last_words().filter(|_| waits);
        let next = [state, self.presses.next(), silence];
        next.into_iter().flatten().min()
    }

    /// Do what has to be done by now.
    pub fn pass(&mut self, now: Instant) -> Vec<Order> {
        let mut orders = Vec::new();
        match self.state {
            State::Opening {
                tries: TRIES..,
                again,
            } if now >= again => {
                // One that was on does not want to. One that the TV has switched on may just
                // need longer, so ask again when it is on.
                self.state = State::Closed { was_off: self.wake };
                self.wake = false;
            }
            State::Opening { tries, again } if now >= again => orders = self.ask(tries + 1, now),
            State::Open { tries, again } if now >= again && tries < TRIES => {
                orders.push(self.amplify(tries + 1, now));
            }
            State::Closing { until } if now >= until => {
                self.stop();
                self.asked_closed = true;
            }
            _ => {}
        }
        self.finish(orders, now)
    }

    /// Begin to use it, if it is where it can be used.
    fn open(&mut self, now: Instant) -> Vec<Order> {
        match self.state {
            State::Closed { .. } if self.wanted && self.wake => self.ask(1, now),
            State::Closed { .. } if self.wanted => vec![Order::Say(Say::AskPower)],
            // The settings have changed back before the channel was closed.
            State::Closing { .. } if self.wanted => {
                self.stop();
                self.ask(1, now)
            }
            _ => Vec::new(),
        }
    }

    /// Ask it to open the channel.
    fn ask(&mut self, tries: u8, now: Instant) -> Vec<Order> {
        let again = now + AGAIN;
        self.state = State::Opening { tries, again };
        let on = [Say::Press(Button::On), Say::Release];
        let says = on.into_iter().filter(|_| self.wake).chain([Say::AskOpen]);
        says.map(Order::Say).collect()
    }

    /// The channel is open. Ask it to amplify.
    fn amplify(&mut self, tries: u8, now: Instant) -> Order {
        let again = now + AGAIN;
        self.state = State::Open { tries, again };
        Order::Say(Say::Amplify(Some(self.shown)))
    }

    /// Stop using it, and let it close the channel.
    fn close(&mut self, now: Instant) -> Vec<Order> {
        match self.state {
            State::Open { .. } => {
                let until = now + ANSWER;
                self.state = State::Closing { until };
                [Say::Amplify(None), Say::AskClose].map(Order::Say).to_vec()
            }
            _ => {
                self.stop();
                Vec::new()
            }
        }
    }

    /// Stop using it. If it waits for the channel, it hears that there is none.
    fn stop(&mut self) {
        match self.state {
            State::Away | State::Somewhere | State::Elsewhere => {}
            state => {
                self.asked_closed |= state == State::Joining;
                self.end(State::READY);
            }
        }
    }

    /// It is gone or off, so nobody waits for a word any more.
    fn lose(&mut self) {
        self.stop();
        self.asked_closed = false;
    }

    /// The channel is not in use any more, whoever ended it.
    fn end(&mut self, state: State) {
        self.amplifies = false;
        (self.known, self.asked_again) = (None, false);
        self.state = state;
    }

    /// Until when the wire is still needed after the settings have ended the talk. Nobody
    /// says when a message is out, and the controller drops it if the wire goes off before.
    fn last_words(&self) -> Option<Instant> {
        match self.state {
            State::Closing { until } => Some(until),
            _ if self.talk == Talk::Nobody => self.said.map(|said| said + ANSWER),
            _ => None,
        }
    }

    /// Say whether the channel is open if the sound bar waits for that, press the next key for
    /// the volume if it is time, and add what the others do not know yet.
    fn finish(&mut self, mut orders: Vec<Order>, now: Instant) -> Vec<Order> {
        if let Some(order) = self.channel.order(self.state.needs_channel()) {
            orders.insert(0, order);
        }
        if self.state == State::Joining && self.channel.is(true) {
            orders.push(Order::Say(Say::IsOpen));
            orders.push(self.amplify(1, now));
        }
        if self.asked_closed && self.channel.is(false) {
            self.asked_closed = false;
            orders.push(Order::Say(Say::IsClosed));
        }
        let plays = self.plays();
        if plays {
            orders.extend(self.presses.pass(self.level, now).map(Order::Say));
        } else {
            self.presses = Presses::default();
        }
        if orders.iter().any(|order| matches!(order, Order::Say(_))) {
            self.said = Some(now);
        }
        let (told_talk, told_plays, told_level) = self.told;
        let plays = (plays, self.known.filter(|_| plays));
        if plays != told_plays {
            orders.push(Order::Plays(plays.0, plays.1));
        }
        let level = self.level();
        orders.extend(level.filter(|_| level != told_level).map(Order::Level));
        let talk = match self.last_words() {
            Some(until) if now < until => told_talk,
            _ if self.asked_closed => told_talk,
            _ => self.talk,
        };
        if talk != told_talk {
            let first = if talk == Talk::Nobody {
                orders.len()
            } else {
                0
            };
            orders.insert(first, Order::Talk(talk));
        }
        self.told = (talk, plays, level);
        orders
    }
}
