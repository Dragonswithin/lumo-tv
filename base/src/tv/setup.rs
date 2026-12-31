// SPDX-License-Identifier: GPL-2.0-or-later
//! The first pairing of a phone over Bluetooth, as far as a person in front of the TV sees
//! it: the code, the question and how it ended.
//!
//! No release has this module, see the feature `bluetooth-setup`. The contract with the app
//! is `docs/bluetooth-setup.md` of Lumo Remote. Three programs work together:
//!
//! - This one has the page `menu::setup`, draws the code and the question with `view::setup`,
//!   keeps the time, and turns Bluetooth on for as long as this takes. It does so in memory
//!   only. The switch `Control Without Wi-Fi` changes with the end of a pairing and never
//!   before.
//! - The Bluetooth worker reports the TV's address once it advertises.
//! - Phone Control has the secret, checks the proof of a phone and makes its key. It hears
//!   from here through `ask` and answers with a ticket, which is random. Its orders about
//!   that code have the ticket, see `phone-setup` in `talk`. With any other one they come
//!   too late.
//!
//! Every way off the page ends a code and a question, because `pass_setup` looks whether the
//! page is still on the screen. After Allow only standby, the switch of Phone Control and the
//! time do.
//!
//! The worker of the code before can still be closing its links, and one that fails is started
//! again by `hid::radio` after a pause. The page waits for both, and a code whose worker has
//! ended is followed by a new one. Only a radio that stays away is an error.
//!
//! Only a fresh press of a key in front of the TV or on a paired phone shows a code or allows
//! a phone. An assistant, a held key and a click cannot, and neither can a press from before
//! the question could be read.
//!
//! The content of a code is in memory only as `Symbol`, which overwrites itself. No log, no
//! `Debug` and no order of another program ever has it, the number or a ticket.
use super::{Key, Tv};
use crate::menu::Menu;
use crate::qr::Symbol;
use crate::settings::general::{BLUETOOTH, CONTROL_WITHOUT_WIFI, PHONE_CONTROL};
use crate::view::SetupPicture;
use ask::{LANE, OPEN};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the radio may take from Show Code to its address. The worker before may need 5.8 s
/// to end and its clean-up 6.7 s (`parts::bluetooth`), and the next one 5 s to begin.
const START: Duration = Duration::from_secs(20);
/// How long Phone Control may take for a code, once there is an address. It can be starting.
const PROGRAM: Duration = Duration::from_secs(8);
const CODE: Duration = Duration::from_secs(120);
const QUESTION: Duration = Duration::from_secs(60);
const FINISH: Duration = Duration::from_secs(20);
/// A question has to be on the screen for this long before anybody can answer it.
const READING: Duration = Duration::from_millis(700);
/// Phone Control asks once a second and gives up a silent phone after five. Without a word
/// for this long it is gone itself.
const SILENCE: Duration = Duration::from_secs(8);
/// The phone hears within a second how it ended. Bluetooth stays on for that.
const LINGER: Duration = Duration::from_secs(3);

const NOT_READY: &str = "Bluetooth isn’t ready. Try again.";
const NO_PROGRAM: &str = "Phone Control isn’t ready. Try again.";
const NOT_SAVED: &str = "The TV can’t save a phone right now.";
const OVER: &str = "The code has ended. Show a new one.";
const UNFINISHED: &str = "The phone didn’t finish. Show a new code.";
const FULL: &str = "Too many devices are paired. Remove one first.";
const PAIRED: &str = "Lumo Remote can control this TV now.";
const BY_HAND: &str = "Use OK in Lumo Remote or the buttons on the TV.";

#[derive(Clone, Default)]
enum Stage {
    /// Nothing is open. The page says how the last one ended.
    #[default]
    Closed,
    /// Wait for the address, then for Phone Control.
    Starting {
        /// Until when the radio has time.
        until: Instant,
        /// Until when Phone Control has time, since `pass_setup` has seen an address.
        program: Option<Instant>,
        /// When to ask Phone Control, or `None` while it has the question.
        ask: Option<Instant>,
    },
    Code {
        ticket: String,
        symbol: Arc<Symbol>,
        until: Instant,
        /// The seconds that are on the screen.
        left: u16,
        check: Option<Instant>,
    },
    Question {
        ticket: String,
        number: [u8; 4],
        /// The TV knows this phone already.
        again: bool,
        until: Instant,
        /// From when on an answer counts, once the question has been drawn.
        ready: Option<Instant>,
        heard: Instant,
    },
    /// Somebody has allowed it, and the phone gets its key.
    Allowed { ticket: String, until: Instant },
}

/// Everything about it. `Tv` forgets it with standby.
#[derive(Clone, Default)]
pub(super) struct Session {
    stage: Stage,
    message: Option<&'static str>,
    paired: bool,
    /// The last ticket that somebody has refused, and the last one that became a pairing.
    refused: Option<String>,
    kept: Option<String>,
    /// Whether there has been a code since this program began.
    is_used: bool,
    /// Whether a person has just pressed the key that is being carried out.
    is_fresh: bool,
    /// The phone that showed the code was on Bluetooth itself, and that link has ended.
    was_linked: bool,
    /// The worker has to end every link and begin to advertise again.
    cut: bool,
    linger: Option<Instant>,
    /// What Phone Control has to hear, and how many codes it still owes.
    asks: Vec<String>,
    opens: u32,
    /// The settings have to be in the file before Phone Control gets its answer.
    save: Option<bool>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bluetooth setup")
    }
}

/// Where the page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Closed,
    Paired,
    Starting,
    Code,
    Question,
    Allowed,
}

/// What Phone Control reports about a ticket.
pub(super) enum Report {
    /// Somebody has proved that they have read the code.
    Ask { number: [u8; 4], again: bool },
    /// What has become of the question?
    State,
    /// The key is saved, so the phone needs Bluetooth from now on.
    Paired,
    /// It is over, for this reason.
    End(String),
}

/// The words of the answer.
const ASKING: &str = "asking";
const ALLOWED: &str = "allowed";
const DENIED: &str = "denied";
const KEPT: &str = "kept";
const GONE: &str = "gone";

impl Session {
    /// Standby forgets everything but what Phone Control still has to hear.
    pub(super) fn after_sleep(&mut self) -> Self {
        self.close(None);
        Self {
            asks: std::mem::take(&mut self.asks),
            opens: self.opens,
            is_used: self.is_used,
            ..Self::default()
        }
    }

    fn is_open(&self) -> bool {
        !matches!(self.stage, Stage::Closed)
    }

    fn ticket(&self) -> Option<&str> {
        match &self.stage {
            Stage::Code { ticket, .. }
            | Stage::Question { ticket, .. }
            | Stage::Allowed { ticket, .. } => Some(ticket),
            Stage::Closed | Stage::Starting { .. } => None,
        }
    }

    /// End what is open, also at Phone Control.
    fn close(&mut self, message: Option<&'static str>) {
        if let Some(ticket) = self.ticket() {
            let ask = format!("{LANE}close {ticket}");
            self.asks.push(ask);
        }
        self.forget(message);
    }

    /// Wait for the radio and for a code of Phone Control.
    fn start(&mut self, now: Instant) {
        self.stage = Stage::Starting {
            until: now + START,
            program: None,
            ask: Some(now),
        };
    }

    /// The same as `close` if Phone Control knows it, or hears it with its next question.
    fn forget(&mut self, message: Option<&'static str>) {
        if self.is_open() {
            crate::note!("Bluetooth setup is over");
        }
        self.stage = Stage::Closed;
        (self.message, self.paired) = (message, false);
        self.cut = false;
    }
}

fn seconds(until: Instant, now: Instant) -> u16 {
    let left = until.saturating_duration_since(now);
    left.as_millis().div_ceil(1000) as u16
}

impl Tv {
    /// Whether the TV has what this needs, and Phone Control is on.
    pub(crate) fn setup_possible(&self) -> bool {
        self.parts.contains(&&BLUETOOTH)
            && self.parts.contains(&&PHONE_CONTROL)
            && self.value(&PHONE_CONTROL) != 0
    }

    /// Whether Bluetooth has to be on for this, whatever the switch says.
    pub fn setup_holds_radio(&self) -> bool {
        self.setup.is_open() || self.setup.linger.is_some()
    }

    /// Whether a code, a question or its end is open. This is all that others may know.
    pub(crate) fn setup_open(&self) -> bool {
        self.setup.is_open()
    }

    pub(crate) fn setup_step(&self) -> Step {
        match &self.setup.stage {
            Stage::Closed if self.setup.paired => Step::Paired,
            Stage::Closed => Step::Closed,
            Stage::Starting { .. } => Step::Starting,
            Stage::Code { .. } => Step::Code,
            Stage::Question { .. } => Step::Question,
            Stage::Allowed { .. } => Step::Allowed,
        }
    }

    /// How the last one ended.
    pub(crate) fn setup_message(&self) -> Option<&'static str> {
        self.setup.message
    }

    pub(crate) fn setup_was_linked(&self) -> bool {
        self.setup.was_linked
    }

    /// Whether the page is what a person sees.
    fn setup_shows(&self) -> bool {
        self.screen_on() && self.pin.is_none() && self.menu().is_some_and(Menu::code_open)
    }

    /// What the page has beside it, for `Screen` alone.
    pub(crate) fn setup_picture(&self) -> Option<SetupPicture> {
        if !self.setup_shows() {
            return None;
        }
        match &self.setup.stage {
            Stage::Code { symbol, left, .. } => Some(SetupPicture::Code(symbol.clone(), *left)),
            Stage::Question { number, again, .. } => Some(SetupPicture::Question(*number, *again)),
            _ => None,
        }
    }

    /// The question has been on the screen since now at the latest.
    pub(crate) fn setup_drawn(&mut self, now: Instant) {
        if let Stage::Question { ready, .. } = &mut self.setup.stage {
            ready.get_or_insert(now + READING);
        }
    }

    /// Whether the key that is carried out now is a fresh one of a person.
    pub(super) fn setup_by_hand(&mut self, fresh: bool) {
        self.setup.is_fresh = fresh;
    }

    /// Whether a key comes too early for the question. It went down `at` this time, which can
    /// be some moments ago. Keys that leave the page always work.
    pub(super) fn setup_waits(&self, key: Key, at: Instant, now: Instant) -> bool {
        let Stage::Question { ready, .. } = &self.setup.stage else {
            return false;
        };
        let moves = matches!(
            self.meaning(key),
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Ok
        );
        let is_ready = ready.is_some_and(|ready| ready <= at && ready <= now);
        moves && !is_ready && self.setup_shows()
    }

    /// Whether a person has pressed the key that is being carried out.
    fn by_hand(&mut self, now: Instant) -> bool {
        if !self.setup.is_fresh {
            self.say(BY_HAND, now);
        }
        self.setup.is_fresh
    }

    /// Show Code.
    pub(crate) fn show_setup_code(&mut self, now: Instant) {
        if self.setup.is_open() || !self.setup_possible() || !self.by_hand(now) {
            return;
        }
        // Only Off ends this, see `hid::radio::Retries`. There is nothing to wait for.
        if self.radio_unavailable() {
            self.setup.message = Some(NOT_READY);
            self.setup.paired = false;
            return;
        }
        let totals = self.radio.totals.as_ref();
        let was_linked = totals.is_some_and(|totals| totals.has_phone());
        // Only an address from now on says that the TV advertises.
        self.radio.address = None;
        let setup = &mut self.setup;
        setup.start(now);
        (setup.message, setup.paired) = (None, false);
        (setup.cut, setup.is_used, setup.linger) = (true, true, None);
        setup.was_linked = was_linked;
        crate::note!("Bluetooth setup begins");
    }

    /// Whether every link over Bluetooth has to end now, once for each code.
    pub(crate) fn setup_cuts(&mut self) -> bool {
        std::mem::take(&mut self.setup.cut)
    }

    /// Close.
    pub(crate) fn close_setup(&mut self, now: Instant) {
        self.leave_question(now);
        self.setup.close(None);
    }

    /// A phone that waits for an answer gets it before Bluetooth goes off.
    fn leave_question(&mut self, now: Instant) {
        if matches!(self.setup.stage, Stage::Question { .. }) {
            self.setup.linger = Some(now + LINGER);
        }
    }

    /// Allow, or Don’t Allow.
    pub(crate) fn answer_setup(&mut self, allow: bool, now: Instant) {
        if allow && !self.by_hand(now) {
            return;
        }
        let Stage::Question { ticket, until, .. } = &self.setup.stage else {
            return;
        };
        if !allow || *until <= now {
            return self.refuse_setup(None, now);
        }
        self.setup.stage = Stage::Allowed {
            ticket: ticket.clone(),
            until: now + FINISH,
        };
        crate::note!("Bluetooth setup: allowed");
    }

    /// Phone Control asks for the answer within a second, so it hears nothing now.
    fn refuse_setup(&mut self, message: Option<&'static str>, now: Instant) {
        self.leave_question(now);
        self.setup.refused = self.setup.ticket().map(Into::into);
        self.setup.forget(message);
    }

    /// What Phone Control says about the code with this ticket, and the word that it gets.
    pub(super) fn setup_report(
        &mut self,
        ticket: &str,
        report: Report,
        now: Instant,
    ) -> &'static str {
        // Nothing that is over may be shown or allowed for the moment until the next `pass`.
        self.pass_setup(now);
        let is_open = self.setup.ticket() == Some(ticket);
        match report {
            Report::Ask { number, again } => {
                if !is_open || !matches!(self.setup.stage, Stage::Code { .. }) {
                    return GONE;
                }
                self.setup.stage = Stage::Question {
                    ticket: ticket.into(),
                    number,
                    again,
                    until: now + QUESTION,
                    ready: None,
                    heard: now,
                };
                // Don’t Allow has the focus, and no key that is still down counts for it.
                self.release();
                self.touchpad.clear();
                self.pointer.hide();
                self.focus_setup();
                ASKING
            }
            Report::State => match &mut self.setup.stage {
                Stage::Question { heard, .. } if is_open => {
                    *heard = now;
                    ASKING
                }
                Stage::Allowed { .. } if is_open => ALLOWED,
                _ if self.setup.refused.as_deref() == Some(ticket) => DENIED,
                _ => GONE,
            },
            Report::Paired => self.keep_setup(ticket, is_open, now),
            Report::End(why) => {
                if is_open {
                    let allowed = matches!(self.setup.stage, Stage::Allowed { .. });
                    let message = match why.as_str() {
                        "full" => FULL,
                        "over" if allowed => UNFINISHED,
                        "wrong" | "over" => OVER,
                        _ => UNFINISHED,
                    };
                    // Without a link there is nobody who could hear why.
                    if !matches!(why.as_str(), "lost" | "over") {
                        self.setup.linger = Some(now + LINGER);
                    }
                    self.setup.forget(Some(message));
                    self.focus_setup();
                }
                GONE
            }
        }
    }

    /// The switch stays on from now on. `Phone Control` may ask this again.
    fn keep_setup(&mut self, ticket: &str, is_open: bool, now: Instant) -> &'static str {
        let allowed = is_open && matches!(self.setup.stage, Stage::Allowed { .. });
        let was_on = self.value(&CONTROL_WITHOUT_WIFI) != 0;
        // This program can end between the switch and its answer. Then it knows no ticket
        // any more, but the switch, and nobody has shown another code since.
        let before = !self.setup.is_used && was_on;
        if !allowed {
            let is_kept = before || self.setup.kept.as_deref() == Some(ticket);
            return if is_kept { KEPT } else { GONE };
        }
        self.settings.set(&CONTROL_WITHOUT_WIFI, self.input, 1);
        self.setup.save = Some(was_on);
        self.setup.kept = Some(ticket.into());
        self.setup.forget(Some(PAIRED));
        self.setup.paired = true;
        if !self.setup_shows() {
            self.say(PAIRED, now);
        }
        crate::note!("Bluetooth setup: paired");
        KEPT
    }

    /// Whether the settings have to be in the file before Phone Control gets its answer.
    pub fn setup_saves(&self) -> bool {
        self.setup.save.is_some()
    }

    /// They are, or not. Then the switch goes back, and this is the answer instead.
    pub fn setup_saved(&mut self, done: bool, now: Instant) -> Option<Vec<String>> {
        let was_on = self.setup.save.take()?;
        if done {
            return None;
        }
        self.settings
            .set(&CONTROL_WITHOUT_WIFI, self.input, i16::from(was_on));
        self.setup.kept = None;
        self.setup.linger = Some(now + LINGER);
        self.setup.forget(Some(NOT_SAVED));
        self.notice = None;
        Some(super::talk::setup_answer(GONE))
    }

    /// Let the time pass, and end what a person cannot see any more.
    pub(super) fn pass_setup(&mut self, now: Instant) {
        let asked = self.setup_step() == Step::Question;
        self.advance_setup(now);
        if asked && self.setup_step() != Step::Question {
            self.focus_setup();
        }
    }

    /// The first row says how it ended, or changes nothing.
    fn focus_setup(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.focus_code();
        }
    }

    fn advance_setup(&mut self, now: Instant) {
        self.setup.linger.take_if(|until| *until <= now);
        if !self.setup.is_open() {
            return;
        }
        if self.asleep || !self.setup_possible() {
            return self.setup.close(None);
        }
        let shows = self.setup_shows();
        let has_address = self.radio.address.is_some();
        match &mut self.setup.stage {
            Stage::Allowed { until, .. } => {
                if *until <= now {
                    self.setup.linger = Some(now + LINGER);
                    self.setup.close(Some(UNFINISHED));
                }
            }
            _ if !shows => self.close_setup(now),
            Stage::Starting { until, program, .. } if !has_address => {
                *program = None;
                if *until <= now {
                    self.setup.close(Some(NOT_READY));
                }
            }
            Stage::Starting { program, ask, .. } => {
                if *program.get_or_insert(now + PROGRAM) <= now {
                    self.setup.close(Some(NO_PROGRAM));
                } else if ask.is_some_and(|at| at <= now) {
                    *ask = None;
                    self.setup.opens += 1;
                    self.setup.asks.push(OPEN.into());
                }
            }
            Stage::Code {
                ticket,
                until,
                left,
                check,
                ..
            } => {
                if *until <= now {
                    return self.setup.close(Some(OVER));
                }
                *left = seconds(*until, now);
                if check.is_some_and(|at| at <= now) {
                    *check = None;
                    let ask = format!("{LANE}check {ticket}");
                    self.setup.asks.push(ask);
                }
            }
            Stage::Question { until, heard, .. } => {
                if *until <= now {
                    self.refuse_setup(Some(OVER), now);
                } else if *heard + SILENCE <= now {
                    self.setup.close(Some(UNFINISHED));
                }
            }
            Stage::Closed => {}
        }
    }

    /// When `pass_setup` has something to do again.
    pub(super) fn setup_deadline(&self) -> Option<Instant> {
        let next = match &self.setup.stage {
            Stage::Closed => None,
            Stage::Starting { until, .. } if self.radio.address.is_none() => Some(*until),
            // Without `program` the address has only just come, and `ask` is due.
            Stage::Starting { program, ask, .. } => (*program).into_iter().chain(*ask).min(),
            Stage::Code {
                until, left, check, ..
            } => {
                let second = *until - Duration::from_secs(u64::from(left.saturating_sub(1)));
                Some(check.map_or(second, |check| check.min(second)))
            }
            Stage::Question { until, heard, .. } => Some((*heard + SILENCE).min(*until)),
            Stage::Allowed { until, .. } => Some(*until),
        };
        next.into_iter().chain(self.setup.linger).min()
    }

    /// The Bluetooth worker has ended, and `unavailable` says that no other one follows. Nobody
    /// can reach the TV with this code any more, so the page gets a new one with the next
    /// worker. A phone in the question has to begin again. After Allow it may come back.
    pub(super) fn setup_lost_radio(&mut self, unavailable: bool, now: Instant) {
        match self.setup.stage {
            Stage::Starting { .. } | Stage::Code { .. } | Stage::Question { .. } if unavailable => {
                self.setup.close(Some(NOT_READY));
            }
            Stage::Code { .. } => {
                self.setup.close(None);
                self.setup.start(now);
            }
            Stage::Question { .. } => {
                self.setup.close(Some(UNFINISHED));
                self.focus_setup();
            }
            Stage::Closed | Stage::Starting { .. } | Stage::Allowed { .. } => {}
        }
    }
}

mod ask;
#[cfg(feature = "phone-lab")]
mod lab;
#[cfg(test)]
mod tests;
