// SPDX-License-Identifier: GPL-2.0-or-later
//! The power controller: a small processor that stays awake while the TV is off.
//!
//! It holds the power of everything else. After it has switched the main processor on,
//! it wants a sign of life again and again, and it restarts the TV when none comes. It
//! also reads the infrared receiver and the buttons on the back.
//!
//! Every message in both directions is a frame of 8, 16 or 32 bytes: `ff`, a command,
//! 4, 12 or 28 bytes of data, a checksum and `fe`. The command, the data and the
//! checksum add up to 0. The controller answers a command (`f1`, `f3`) and sends
//! events by itself. It wants each event confirmed.
//!
//! It has a clock that goes on during standby. After a power cut that begins at 0 again.
//!
//! It also drives the wire on which the devices on the HDMI sockets talk to each other
//! (HDMI-CEC). It passes messages on in both directions, without their meaning, which is
//! the matter of `cec`. If it may, it switches the TV on when a device there wants that.
//! It tells which one it was, see `Reason`.
//!
//! Any thread may send. One thread should `wait` for messages, so that they stay in
//! order.
use crate::cec::Place;
use crate::clock::is_possible;
use crate::driver::{Driver, Request};
use crate::edid;
use crate::input::{Input, Path};
use crate::note;
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const DEVICE: &str = "/dev/mcu_comm";
const BEGIN: u8 = 0xff;
const END: u8 = 0xfe;
/// How many bytes of data a frame can hold.
const LONGEST: usize = 28;
const SIZES: [usize; 3] = [4, 12, LONGEST];

const SWITCH_OFF: u8 = 0x01;
const REPORT_IN: u8 = 0x04;
/// Sets one of the controller's pins. The number of the pin comes first.
const PIN: u8 = 0x19;
/// Asks how a pin is. The answer has its number and then its state.
const PIN_STATE: u8 = 0x21;
/// Holds the frame converter in its reset, and for how long Lumo does that. A few milliseconds
/// are enough for a chip, but its next start takes five seconds anyway.
const CONVERTER_HELD: u8 = 0x92;
const RESET: Duration = Duration::from_millis(100);
/// The first of four pins, one for each socket of the picture processor.
const PRESENT: u8 = 0x82;
/// Several things that came later than the other commands. The first byte says which one.
const MORE: u8 = 0x7c;
/// Show nothing, and report only the keys that switch the TV on.
const SILENT: u8 = 0x10;
/// Leave the main processor its power.
const ACTIVE: u8 = 0x1f;
/// Switch the TV on when an HDMI device wants it.
const WAKEABLE: u8 = 0x24;
/// The light on the front. The second byte is what it shows: 0 nothing, 1 that the TV is
/// on, and `GOING_OFF`.
const LIGHT: u8 = 0x12;
const GOING_OFF: u8 = 4;
const SIGN_OF_LIFE: [u8; 2] = [0x15, 0x05];
/// It counts the seconds down and acts when it gets from 2 to 1. Told to begin with less, it
/// never gets there and watches no more.
const SHORTEST_PATIENCE: u8 = 2;
/// A piece of what the HDMI sockets tell their devices, and its size in bytes.
const CARD: u8 = 0x68;
const CARD_PIECE: usize = 16;
/// How often to try to give it new cards. After that, the devices keep the old ones, because the
/// keys have to wait for this.
const CARD_TRIES: u8 = 3;
/// Chooses the second card for the sockets whose bits are set, HDMI-1 in the lowest one.
const SECOND_CARD: u8 = 0x1a;
/// Why the main processor was started, and what is left from before. The answer has the
/// command itself in the place `NAME_AT`. The bytes in the places `SILENT_AT` and
/// `POWER_AT` say whether the controller is silent, and whether somebody has pressed Power
/// since the main processor stopped. If an HDMI device has switched the TV on, the answer
/// also has its address in `ADDRESS_AT` and the two bytes of its place from `PLACE_AT` on.
/// The controller forgets the device when the TV goes off the next time.
///
/// After a restart by the controller itself, `RESTART_AT` has the value `RESTARTED`, and
/// `RESTARTS_AT` counts since the TV has had power. An order to restart and a missing sign of
/// life give the same answer. The value stays through a later standby. But then one of the bytes
/// before `WOKEN_BY` is not 0, as after each start by power, a key, the clock or a device.
const REASON: u8 = 0x53;
const NAME_AT: usize = 14;
const SILENT_AT: usize = 10;
const POWER_AT: usize = 12;
const ADDRESS_AT: usize = 9;
const PLACE_AT: usize = 4;
const WOKEN_BY: usize = 10;
const RESTART_AT: usize = 18;
const RESTARTED: u8 = 0x10;
const RESTARTS_AT: usize = 21;
/// Set the controller's clock, and ask for it: the seconds since the beginning of 1970 in
/// four bytes, the highest one first.
const SET_CLOCK: u8 = 0x22;
const CLOCK: u8 = 0x36;
/// An order about the wire between the HDMI devices. Its data begin with `WIRE_BEGIN`, a
/// length and one of the orders below, and end with `WIRE_END`.
const WIRE: u8 = 0x25;
const WIRE_BEGIN: u8 = 0xf0;
const WIRE_END: u8 = 0xaf;
/// Take part in the talk.
const WIRE_ON: u8 = 0x60;
/// Take only messages of a sound bar, apart from a few general ones.
const WIRE_SOUND_BAR: u8 = 0x6c;
const WIRE_SAY: u8 = 0x6f;
/// Look which addresses answer: how often, in milliseconds, and whether at all.
const WIRE_FIND: u8 = 0x70;
/// Asking all 14 addresses keeps the wire busy for most of a second. A device that comes
/// says so by itself, so this is only for one that has gone without a word.
const FIND_EVERY: u16 = 5000;
const CONFIRM: u8 = 0x71;
const DONE: u8 = 0xf1;
const ANSWER: u8 = 0xf3;
const KEY: u8 = 0xe1;
const FOUND: u8 = 0xf0;
const HEARD: u8 = 0xfa;
/// The same as `HEARD`, for the messages with which a device wants to be shown.
const HEARD_CALL: u8 = 0xfb;
/// How long the controller may take for a command. Usually it needs four milliseconds, so after
/// this it has lost it.
const LONGEST_WORK: Duration = Duration::from_millis(500);

/// What the driver copies in and out: the length of the frame and room for it.
#[repr(C)]
#[derive(Clone, Copy)]
struct Packet {
    length: u32,
    bytes: [u8; 212],
}

// SAFETY: The driver copies exactly 216 bytes in both directions, and all of their
// values are valid.
const SEND: Request<Packet> = unsafe { Request::new(0xc0d8_5f01) };
// SAFETY: As above.
const RECEIVE: Request<Packet> = unsafe { Request::new(0xc0d8_5f02) };

/// What happened to a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down,
    /// It is still down. The controller says so about five times per second.
    Held,
    Up,
}

/// What the controller tells the main processor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A key of the remote control or a button on the back of the TV.
    Key { code: u8, press: Press },
    /// The answer to a command. It is already complete and needs no confirmation.
    Answer(Vec<u8>),
    /// A message from the wire between the HDMI devices, see `cec`.
    Wire(Vec<u8>),
    /// The addresses on that wire that answer, address 1 in the lowest bit. It comes again
    /// and again.
    Devices(u16),
    /// Any other event, for example from a device on an HDMI input.
    Event { kind: u8, data: Vec<u8> },
}

/// Put a command and its data into a frame. Data beyond 28 bytes does not exist in this
/// protocol.
fn frame(command: u8, data: &[u8]) -> Result<Vec<u8>> {
    let size = SIZES.into_iter().find(|size| data.len() <= *size);
    let size = size.ok_or_else(|| Error::new(ErrorKind::InvalidInput, "too much data"))?;
    let mut frame = vec![0; size + 4];
    frame[0] = BEGIN;
    frame[1] = command;
    frame[2..2 + data.len()].copy_from_slice(data);
    frame[size + 2] = sum(&frame[1..]).wrapping_neg();
    frame[size + 3] = END;
    Ok(frame)
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

/// Read a frame. `None` stands for bytes that are not a whole, undamaged frame.
fn read(frame: &[u8]) -> Option<Message> {
    let [BEGIN, body @ .., END] = frame else {
        return None;
    };
    if sum(body) != 0 || !SIZES.contains(&body.len().checked_sub(2)?) {
        return None;
    }
    let (kind, data) = (body[0], &body[1..body.len() - 1]);
    Some(match (kind, data) {
        (DONE | ANSWER, _) => Message::Answer(data.to_vec()),
        (KEY, [code, state, ..]) => Message::Key {
            code: *code,
            press: match state {
                0x40 => Press::Down,
                0x80 => Press::Up,
                _ => Press::Held,
            },
        },
        (HEARD | HEARD_CALL, [WIRE_BEGIN, length, rest @ ..])
            if usize::from(*length) <= rest.len() =>
        {
            Message::Wire(rest[..usize::from(*length)].to_vec())
        }
        (FOUND, [WIRE_BEGIN, 2, high, low, ..]) => {
            Message::Devices(u16::from_be_bytes([*high, *low]))
        }
        _ => Message::Event {
            kind,
            data: data.to_vec(),
        },
    })
}

/// What the controller knows about the last start of the TV.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reason {
    /// Whether the TV has to look switched off because of an earlier `Controller::sleep`.
    /// The controller remembers this when this program or the main processor starts again.
    pub asleep: bool,
    /// The place of the HDMI device that has switched the TV on, if it was one. It stays
    /// here until the TV goes off again.
    pub device: Option<Place>,
    /// If the controller has restarted the TV: how often it did since the TV has had power. It
    /// does not say whether that was an order or a missing sign of life, see `restart`.
    pub restarts: Option<u8>,
}

impl Reason {
    /// Read the answer to `REASON`.
    fn read(answer: &[u8]) -> Self {
        let byte = |place: usize| answer.get(place).copied().unwrap_or(0);
        let set = |place| byte(place) != 0;
        let restarted = byte(RESTART_AT) == RESTARTED && !(0..WOKEN_BY).any(set);
        Self {
            // A person who has pressed Power since then wants it on.
            asleep: set(SILENT_AT) && !set(POWER_AT),
            device: set(ADDRESS_AT).then(|| [byte(PLACE_AT), byte(PLACE_AT + 1)].into()),
            restarts: restarted.then(|| byte(RESTARTS_AT)),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who may talk to the TV on the wire between the HDMI devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Talk {
    Nobody,
    SoundBar,
    Everybody,
}

/// What the controller tells the devices on HDMI-1 to HDMI-4. It has four places: two
/// versions for HDMI-1, and two that the other three sockets share. The controller itself
/// writes the number of the socket into those.
pub type Cards = [[u8; edid::LENGTH]; 4];

/// The connection to the power controller.
pub struct Controller {
    driver: Driver,
    /// What arrived while `ask` waited for something else.
    early: Mutex<VecDeque<Message>>,
    /// What `wait` has to give to the controller, see `renew_cards`, and how often it may try.
    cards: Mutex<Option<(Cards, u8)>>,
    // Only the thread that reads answers can check the reset line.
    hold: Mutex<Option<std::sync::mpsc::Sender<Result<()>>>>,
}

impl Controller {
    pub fn open() -> Result<Self> {
        Ok(Self {
            driver: Driver::open_without_waiting(DEVICE)?,
            early: Mutex::default(),
            cards: Mutex::default(),
            hold: Mutex::default(),
        })
    }

    /// Say that the main processor has started. Before this, the controller ignores most
    /// commands without a word.
    pub fn report_in(&self) -> Result<()> {
        self.command(REPORT_IN, &[])
    }

    /// Say that the main processor is alive, and that the controller must restart the
    /// TV if it hears nothing more for `seconds`. It never waits for less than
    /// `SHORTEST_PATIENCE`.
    pub fn sign_of_life(&self, seconds: u8) -> Result<()> {
        let [command, kind] = SIGN_OF_LIFE;
        self.command(command, &[kind, seconds.max(SHORTEST_PATIENCE)])
    }

    /// Have the whole TV start again, as after a long silence of the main processor. That takes a
    /// second, and another `sign_of_life` in this time would call it off.
    pub fn restart(&self) -> Result<()> {
        self.sign_of_life(SHORTEST_PATIENCE)
    }

    /// The panel is already off in the required sequence. Leave the
    /// converter held through the update *and* a failed trial's restart.
    /// The standby controller stops instead of restarting with SILENT set.
    /// Clearing ACTIVE as on a normal wake would also release the converter.
    pub fn hold_for_update(&self) -> Result<()> {
        let (done, wait) = std::sync::mpsc::channel();
        // Publish the work only once the nudge has gone to the
        // controller. Never leave a delayed reset after a failed send.
        {
            let mut pending = lock(&self.hold);
            self.command(REASON, &[])?;
            *pending = Some(done);
        }
        wait.recv_timeout(Duration::from_secs(4))
            .map_err(|_| Error::other("controller did not confirm standby"))?
    }

    fn prepare_update(&self) -> Result<()> {
        self.command(PIN, &[CONVERTER_HELD, 1])?;
        self.command(MORE, &[ACTIVE, 1])?;
        self.command(MORE, &[SILENT, 0])?;
        // The nudge wakes wait() *before* it has read the old reason.
        // A different answer must come first. Read the pin to drain
        // that earlier reply, then check the new SILENT bit itself.
        if !self.holds_converter()? {
            return Err(Error::other("converter reset was not confirmed"));
        }
        let state = self.ask(REASON, &[], |answer| answer.get(NAME_AT) == Some(&REASON))?;
        if state.get(SILENT_AT) != Some(&0) {
            return Err(Error::other("controller cannot restart from standby"));
        }
        Ok(())
    }

    /// Whether the frame converter is in its reset and cannot start. After a fault, the
    /// controller can switch the TV off while that only looks switched off. It then leaves
    /// the converter in its reset at the next start, for whoever wants a picture.
    pub fn holds_converter(&self) -> Result<bool> {
        let named = |answer: &[u8]| answer.first() == Some(&CONVERTER_HELD);
        self.ask(PIN_STATE, &[CONVERTER_HELD], named)
            .map(|answer| answer.get(1) == Some(&1))
    }

    /// Start the frame converter again. It forgets everything that it was told, and the
    /// panel loses its power without the usual order. So this is only for a converter that
    /// does not answer any more or that is still in its reset.
    pub fn restart_converter(&self) -> Result<()> {
        self.command(PIN, &[CONVERTER_HELD, 1])?;
        std::thread::sleep(RESET);
        self.command(PIN, &[CONVERTER_HELD, 0])
    }

    /// Let the device on a socket believe that a TV is there or not. The controller takes it away
    /// at once and shows it again after half a second. The picture processor has the same line in
    /// its hands: it shows the TV to each device that is plugged in, and hides it for a moment
    /// when somebody chooses the socket. HDMI-5 is not connected to the controller.
    pub fn present(&self, input: Input, on: bool) -> Result<()> {
        match input.path() {
            Path::Chip(source) => {
                let pin = PRESENT + (source - Input::FIRST_SOURCE) as u8;
                self.command(PIN, &[pin, on.into()])
            }
            Path::Converter | Path::Inside => Ok(()),
        }
    }

    /// Whether the light on the front is on while the TV is on. Before the first call, it
    /// shows that the TV is off or starting.
    pub fn light(&self, on: bool) -> Result<()> {
        self.command(LIGHT, &[0, on.into()])
    }

    /// Give the controller its cards. All devices start again with them: with the last piece the
    /// controller hides the TV on its sockets, and shows it again after half a second. This needs
    /// the answers of the controller, so once a thread waits for messages, use `renew_cards`.
    pub fn give_cards(&self, cards: &Cards) -> Result<()> {
        for (number, piece) in (0u8..).zip(cards.as_flattened().chunks(CARD_PIECE)) {
            let mut data = [0; LONGEST];
            data[0] = number;
            data[1..=CARD_PIECE].copy_from_slice(piece);
            // It loses a piece that arrives before it has stored the last one, or another
            // command. It uses all of them once it has the last piece of the last place.
            self.confirmed(CARD, &data)
                .or_else(|_| self.confirmed(CARD, &data))?;
        }
        Ok(())
    }

    /// Have other cards given by the thread that waits for messages, because all answers go to
    /// that one. It says what went wrong.
    pub fn renew_cards(&self, cards: Cards) -> Result<()> {
        *lock(&self.cards) = Some((cards, CARD_TRIES));
        // The thread sleeps until something arrives. The answer to this question does.
        self.command(REASON, &[])
    }

    /// Let the TV look switched off while the main processor goes on, or end that. If the
    /// signs of life stay away in the meantime, the controller switches the TV off.
    pub fn sleep(&self, asleep: bool) -> Result<()> {
        if asleep {
            self.show_going_off();
        }
        self.command(MORE, &[SILENT, asleep.into()])?;
        self.command(MORE, &[ACTIVE, asleep.into()])
    }

    /// Whether an HDMI device may switch the TV on. Say it each time before the TV goes off
    /// or only looks so.
    pub fn devices_may_wake(&self, on: bool) -> Result<()> {
        self.command(MORE, &[WAKEABLE, on.into()])
    }

    /// Ask why the TV is on, or looks switched off.
    pub fn reason(&self) -> Result<Reason> {
        let named = |answer: &[u8]| answer.get(NAME_AT) == Some(&REASON);
        self.ask(REASON, &[], named)
            .map(|answer| Reason::read(&answer))
    }

    /// The time since the beginning of 1970, if the controller has kept it. The answer does
    /// not say what it is about. So ask right after `reason`, when all earlier answers
    /// have come.
    pub fn clock(&self) -> Result<Option<Duration>> {
        let answer = self.ask(CLOCK, &[], |answer| answer.len() == 4)?;
        let seconds = answer
            .iter()
            .fold(0, |sum, byte| sum << 8 | u64::from(*byte));
        Ok(Some(Duration::from_secs(seconds)).filter(|time| is_possible(*time)))
    }

    /// Tell the controller the time, so that it is there after standby. It counts whole
    /// seconds.
    pub fn set_clock(&self, time: Duration) -> Result<()> {
        let seconds = (time + Duration::from_millis(500)).as_secs() as u32;
        self.command(SET_CLOCK, &seconds.to_be_bytes())
    }

    /// Choose for each of HDMI-1 to HDMI-4 which of its two cards it shows. If one of them changes,
    /// the devices on all four start again: the controller hides the TV from them, and shows it
    /// after half a second. It does that also on a socket that `present` has hidden.
    pub fn full_color(&self, sockets: [bool; Input::ALL.len()]) -> Result<()> {
        self.command(MORE, &[SECOND_CARD, second_cards(sockets)])
    }

    /// Choose who may talk to the TV on the wire between the HDMI devices. After the start,
    /// nobody may.
    pub fn talk(&self, who: Talk) -> Result<()> {
        let on = who != Talk::Nobody;
        self.wire(WIRE_ON, &[on.into()])?;
        self.wire(WIRE_SOUND_BAR, &[(who == Talk::SoundBar).into()])?;
        let [high, low] = FIND_EVERY.to_be_bytes();
        self.wire(WIRE_FIND, &[high, low, on.into()])
    }

    /// Send a message to one or all of the HDMI devices. The controller waits for its turn
    /// on the wire, and it does not tell whether anybody took the message.
    pub fn say(&self, message: &[u8]) -> Result<()> {
        self.wire(WIRE_SAY, message)
    }

    fn wire(&self, order: u8, data: &[u8]) -> Result<()> {
        let length = 1 + data.len() as u8;
        let begin = [WIRE_BEGIN, length, order];
        self.command(WIRE, &[&begin, data, &[WIRE_END]].concat())
    }

    /// Ask for standby. The controller takes the main processor's power away, so a
    /// caller must have finished everything that it wants to keep.
    pub fn switch_off(&self) -> Result<()> {
        self.show_going_off();
        self.command(SWITCH_OFF, &[])
    }

    /// Show it with the light on the front. That is not worth a TV that stays on, so an error
    /// has no other effect.
    fn show_going_off(&self) {
        if let Err(error) = self.command(LIGHT, &[0, GOING_OFF]) {
            note!("the light on the front: {error}");
        }
    }

    /// Send any command, as soon as the one before is on its way. The answer, if there is
    /// one, comes through `receive`.
    pub fn command(&self, command: u8, data: &[u8]) -> Result<()> {
        let frame = frame(command, data)?;
        let mut packet = Packet {
            length: frame.len() as u32,
            bytes: [0; 212],
        };
        packet.bytes[..frame.len()].copy_from_slice(&frame);
        let end = Instant::now() + LONGEST_WORK;
        loop {
            match self.driver.send(&SEND, &mut packet) {
                Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                done => return done.map(drop),
            }
        }
    }

    /// Send a command and wait until the controller repeats its data, which means that
    /// it is done.
    fn confirmed(&self, command: u8, data: &[u8]) -> Result<()> {
        let repeated = |answer: &[u8]| answer.starts_with(data);
        self.ask(command, data, repeated).map(drop)
    }

    /// Send a command and wait for the answer to it.
    fn ask(&self, command: u8, data: &[u8], fits: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>> {
        self.command(command, data)?;
        let end = Instant::now() + LONGEST_WORK;
        loop {
            match self.receive()? {
                Some(Message::Answer(answer)) if fits(&answer) => return Ok(answer),
                Some(Message::Answer(_)) => {}
                Some(event) => lock(&self.early).push_back(event),
                None => {
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        let text = format!("controller: no answer to {command:02x}");
                        return Err(Error::new(ErrorKind::TimedOut, text));
                    }
                    self.listen(left.as_millis() as i32 + 1)?;
                }
            }
        }
    }

    /// Wait until there is something to receive. -1 stands for no limit.
    fn listen(&self, milliseconds: i32) -> Result<()> {
        let mut wait = libc::pollfd {
            fd: self.driver.as_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: One entry, which lives longer than the call.
        if unsafe { libc::poll(&mut wait, 1, milliseconds) } >= 0 {
            return Ok(());
        }
        match Error::last_os_error() {
            error if error.kind() == ErrorKind::Interrupted => Ok(()),
            error => Err(error),
        }
    }

    /// Wait for the next message. The thread that does this also gives the controller the cards
    /// of `renew_cards`.
    pub fn wait(&self) -> Result<Message> {
        loop {
            let hold = lock(&self.hold).take();
            if let Some(done) = hold {
                let _ = done.send(self.prepare_update());
            }
            let cards = lock(&self.cards).take();
            if let Some((cards, tries)) = cards
                && let Err(error) = self.give_cards(&cards)
            {
                if tries > 1 {
                    // There can be newer ones by now.
                    lock(&self.cards).get_or_insert((cards, tries - 1));
                }
                return Err(error);
            }
            let early = lock(&self.early).pop_front();
            if let Some(message) = early.map_or_else(|| self.receive(), |m| Ok(Some(m)))? {
                return Ok(message);
            }
            self.listen(-1)?;
        }
    }

    /// Take the next message, and confirm it if it is an event. `None` means that
    /// there is none at the moment. Damaged frames are left out.
    pub fn receive(&self) -> Result<Option<Message>> {
        loop {
            let mut packet = Packet {
                length: 0,
                bytes: [0; 212],
            };
            match self.driver.send(&RECEIVE, &mut packet) {
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e),
            }
            let length = packet.bytes.len().min(packet.length as usize);
            if let Some(message) = read(&packet.bytes[..length]) {
                if !matches!(message, Message::Answer(_)) {
                    self.command(CONFIRM, &[])?;
                }
                return Ok(Some(message));
            }
        }
    }
}

/// One bit for each socket whose second card counts. The converter has the card of HDMI-5.
fn second_cards([chips @ .., _]: [bool; Input::ALL.len()]) -> u8 {
    let bits = (0..).zip(chips).map(|(place, on)| u8::from(on) << place);
    bits.sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_socket_of_the_controller_has_its_own_bit_for_the_second_card() {
        assert_eq!(second_cards([false, false, false, false, true]), 0);
        assert_eq!(second_cards([true, false, false, true, false]), 9);
        assert_eq!(second_cards([true; 5]), 15);
    }

    #[test]
    fn frames_have_three_sizes_and_add_up_to_nothing() {
        let life = frame(0x15, &[5, 30]).unwrap();
        assert_eq!(life, [0xff, 0x15, 5, 30, 0, 0, 0xc8, 0xfe]);
        assert_eq!(
            frame(0x71, &[]).unwrap(),
            [255, 0x71, 0, 0, 0, 0, 0x8f, 254]
        );
        for (data, size) in [(0, 8), (4, 8), (5, 16), (12, 16), (13, 32), (28, 32)] {
            let frame = frame(0x25, &vec![0xa5; data]).unwrap();
            assert_eq!(frame.len(), size);
            assert_eq!(sum(&frame[1..size - 1]), 0);
        }
        assert!(frame(1, &[0; 29]).is_err());
    }

    #[test]
    fn power_wakes_a_tv_whose_main_processor_is_not_ready_yet() {
        // First a TV that is on, then one that only looks switched off.
        let asleep = |answer: &[u8]| Reason::read(answer).asleep;
        let mut answer = [0; LONGEST];
        (answer[NAME_AT], answer[16]) = (REASON, 1);
        assert!(!asleep(&answer));
        answer[SILENT_AT] = 1;
        assert!(asleep(&answer));
        answer[POWER_AT] = 1;
        assert!(!asleep(&answer));
        assert!(!asleep(&[0; 4]));
    }

    #[test]
    fn the_controller_names_the_device_that_has_switched_the_tv_on() {
        let device = |begin: [u8; 10]| {
            let mut answer = [0; LONGEST];
            answer[..10].copy_from_slice(&begin);
            answer[NAME_AT] = REASON;
            Reason::read(&answer).device
        };
        // The first start with power, a start by the Power key, and none since.
        assert_eq!(device([0, 0, 0, 0, 0, 0, 0, 1, 0, 0]), None);
        assert_eq!(device([0, 0, 1, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(device([0; 10]), None);
        // A player at HDMI-3 that has started the main processor, and one at HDMI-1 while
        // the TV only looked switched off.
        let place = |number| Some(Place::on(Input::hdmi(number).unwrap()));
        assert_eq!(device([0, 0, 1, 0x82, 0x30, 0, 0, 0, 0, 8]), place(3));
        assert_eq!(device([0, 0, 0, 0x42, 0x10, 0, 0, 0, 0, 4]), place(1));
    }

    #[test]
    fn a_restart_by_the_controller_is_no_other_start() {
        // What the controller's program answers in the emulator, by place.
        let restarts = |bytes: &[(usize, u8)]| {
            let mut answer = [0; LONGEST];
            answer[NAME_AT] = REASON;
            for (place, byte) in bytes {
                answer[*place] = *byte;
            }
            Reason::read(&answer).restarts
        };
        // Power came, then two restarts in a row, then standby and the Power key.
        assert_eq!(restarts(&[(7, 1), (16, 1)]), None);
        assert_eq!(restarts(&[(16, 2), (18, 0x10), (21, 1)]), Some(1));
        assert_eq!(restarts(&[(16, 3), (18, 0x10), (21, 2)]), Some(2));
        assert_eq!(restarts(&[(2, 1), (16, 4), (18, 0x10), (21, 2)]), None);
        // The clock instead of the key.
        assert_eq!(restarts(&[(0, 1), (16, 5), (18, 0x10), (21, 2)]), None);
        assert_eq!(Reason::read(&[0; 4]).restarts, None);
    }

    #[test]
    fn keys_answers_and_events_are_told_apart() {
        // Input goes down and comes up again.
        for (state, sum, press) in [(0x40, 0xd3, Press::Down), (0x80, 0x93, Press::Up)] {
            let key = read(&[255, 0xe1, 0x0c, state, 0, 0, sum, 254]);
            assert_eq!(key, Some(Message::Key { code: 0x0c, press }));
        }
        let done = read(&[255, 0xf1, 0x51, 0x79, 0, 0, 0x45, 254]);
        assert_eq!(done, Some(Message::Answer(vec![0x51, 0x79, 0, 0])));
        let data = vec![0x18, 0, 0, 0];
        let event = Some(Message::Event { kind: 0xfc, data });
        assert_eq!(read(&[255, 0xfc, 0x18, 0, 0, 0, 0xec, 254]), event);
    }

    #[test]
    fn the_wire_between_the_devices_brings_messages_and_addresses() {
        let event = |kind, data: &[u8]| read(&frame(kind, data).unwrap());
        // A sound bar tells its volume. What follows the end is left from older messages.
        let volume = [0xf0, 3, 0x50, 0x7a, 0x16, 0xaf, 0xaf, 0x74, 0x20];
        let heard = Some(Message::Wire(vec![0x50, 0x7a, 0x16]));
        assert_eq!(event(HEARD, &volume), heard);
        // A player begins with its picture.
        let begins = event(HEARD_CALL, &[0xf0, 2, 0x40, 0x04, 0xaf, 0, 0xaf]);
        assert_eq!(begins, Some(Message::Wire(vec![0x40, 0x04])));
        let found = event(FOUND, &[0xf0, 2, 0, 0x10, 0xaf, 0, 5, 0xaf]);
        assert_eq!(found, Some(Message::Devices(1 << 4)));
        // A length that is not true.
        let bad = event(HEARD, &[0xf0, 200, 0x50, 0x7a]);
        assert!(matches!(bad, Some(Message::Event { kind: HEARD, .. })));
    }

    #[test]
    fn damaged_frames_are_nothing() {
        let good = [255, 0xe1, 0x0c, 0x40, 0, 0, 0xd3, 254];
        assert!(read(&good).is_some());
        for place in 0..8 {
            let mut bad = good;
            bad[place] ^= 1;
            assert_eq!(read(&bad), None, "{place}");
        }
        assert_eq!(read(&[]), None);
        assert_eq!(read(&[255, 254]), None);
        assert_eq!(read(&good[..7]), None);
        assert_eq!(read(&[255, 0xe1, 0x1f, 254]), None);
    }
}
