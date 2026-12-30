// SPDX-License-Identifier: GPL-2.0-or-later
//! The players and other devices at the HDMI sockets: they get the keys that mean nothing to
//! the TV itself, such as Play, and they hear what the TV shows. In return, a device that
//! begins to play brings its picture to the screen, and one that goes off takes the TV with
//! it, unless Lumo Hub covers its picture.
//!
//! `cec` has the words of the wire between the TV and these devices. Everybody on it has an
//! address, which says nothing about the socket. So the TV asks each one for its place. A
//! key goes to the device behind the socket that the TV shows. If there are several, for
//! example on a sound bar, it goes to the one that has said last that it sends the picture,
//! and before anybody has said so to the nearest one.
//!
//! When the TV shows another socket, everybody hears it at once. The device there is called
//! a little later, which also brings it out of its standby. Somebody who only passes by on
//! the way to another input does not switch on anything.
//!
//! A device answers that call with the same words with which it wants to be shown, and some
//! need seconds for it. A person can be somewhere else by then and has to stay there. So the
//! TV only follows a device that has begun by itself.
//!
//! Most devices also have a name for people, such as "Chromecast". The TV asks for it once it
//! knows the place, and shows it next to the socket.
//!
//! `Players` talks to no chip and has no thread. `Tv` hands it what the wire brings, calls
//! `pass` at the time that `next` names, and takes the words for the wire out of `words`.
//! The sound bar has rules of its own, see `sound_bar`.
use crate::cec::{Button, EVERYBODY, Heard, Place, SOUND_BAR, Say};
use crate::input::Input;
use crate::keys::Key;
use std::time::{Duration, Instant};

/// All addresses that a single device can have, with that of the TV itself.
const ADDRESSES: usize = 15;
/// It is gone when the controller has not found it this many times in a row, as for a sound
/// bar.
const MISSED: u8 = 2;
/// How often a device is asked for its place, and then for its name. Some never answer.
const TRIES: u8 = 3;
/// Whoever goes through the inputs one by one looks at each for less than this.
const SETTLED: Duration = Duration::from_millis(1500);
/// The controller looks for devices every few seconds. One that has no known place this long
/// after the change stays as it is.
const TOO_LATE: Duration = Duration::from_secs(15);
/// How often a held key is said again. The standard wants 200 to 500 milliseconds, and a
/// device takes a key for released soon after that.
const AGAIN: Duration = Duration::from_millis(400);
/// A device that begins says within this time where its picture comes from. The standard wants
/// it at once, but the wire can be busy and the device may still be starting.
const SOON: Duration = Duration::from_secs(10);
/// Whatever a device says about its picture for this long after a call is the answer to it.
const ANSWERS: Duration = Duration::from_secs(15);

/// What a device wants from the TV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// To be shown. It is at this input, which the TV does not show yet, or which is covered.
    Show(Input),
    /// That the TV goes off. It is the one that the TV shows, and nothing covers its picture.
    Off,
    /// No key, at least not the last one.
    NoKey,
}

#[derive(Clone, Debug, Default)]
struct Device {
    place: Option<Place>,
    name: Option<String>,
    /// Whether that is the answer to the last question for the name.
    is_named: bool,
    /// How often it has heard the question for what is missing first.
    asked: u8,
    missed: u8,
}

impl Device {
    /// Remember where it is. The question for its name comes next.
    fn is_at(&mut self, place: Place) {
        if self.place.replace(place).is_none() {
            self.asked = 0;
        }
    }

    /// What the TV wants to know, and does not yet.
    fn question(&self) -> Option<Say> {
        match self.place {
            None => Some(Say::AskPlace),
            Some(_) if !self.is_named => Some(Say::AskName),
            Some(_) => None,
        }
    }
}

/// A key that is down on a device.
#[derive(Clone, Copy, Debug)]
struct Down {
    address: u8,
    button: Button,
    said: Instant,
}

/// The time for the call of a device.
#[derive(Clone, Copy, Debug)]
struct Call {
    from: Instant,
    until: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct Players {
    /// Whether the TV talks to them at all.
    talks: bool,
    /// What the TV shows, unless it looks switched off.
    shown: Option<Input>,
    /// Whether something of the TV itself is there instead of that picture, such as Lumo Hub.
    covered: bool,
    /// By their addresses.
    devices: [Device; ADDRESSES],
    /// Who has said last that it sends the picture.
    active: Option<u8>,
    /// Who has said last that it begins, and when.
    begins: Option<(u8, Instant)>,
    call: Option<Call>,
    /// The last place that was called, and when.
    called: Option<(Place, Instant)>,
    down: Option<Down>,
    /// Whether the last key for the present device was one that stops it. Nobody says when it
    /// goes on by itself, so this can be wrong.
    paused: bool,
    words: Vec<(u8, Say)>,
}

impl Players {
    /// Say whether the TV talks to these devices, and what it shows.
    pub fn show(&mut self, talks: bool, input: Input, now: Instant) {
        if !talks {
            if self.talks {
                *self = Self::default();
            }
            return;
        }
        self.talks = true;
        let before = self.shown.replace(input);
        if before == Some(input) {
            return;
        }
        self.release();
        self.paused = false;
        if let Some(before) = before {
            let route = Say::Route(Place::on(before), Place::on(input));
            self.words.push((EVERYBODY, route));
        }
        self.call = input.is_socket().then_some(Call {
            from: now + SETTLED,
            until: now + TOO_LATE,
        });
    }

    /// Say whether something of the TV itself is there instead of the picture of the input. The
    /// devices do not hear about it.
    pub fn cover(&mut self, covered: bool) {
        self.covered = covered;
    }

    /// The TV goes off, or only looks so. What is known about the devices stays.
    pub fn leave(&mut self) {
        self.release();
        (self.shown, self.call) = (None, None);
    }

    /// Somebody has plugged a device in at this socket. That can be another one with the same
    /// address, so ask for its name again.
    pub fn plugged(&mut self, input: Input) {
        for device in &mut self.devices {
            if device
                .place
                .is_some_and(|place| place.input() == Some(input))
            {
                (device.is_named, device.asked) = (false, 0);
            }
        }
    }

    /// Take the addresses that the controller has found, `controller::Message::Devices`.
    pub fn found(&mut self, found: u16) {
        if !self.talks {
            return;
        }
        for (address, device) in (0..).zip(&mut self.devices) {
            if !is_player(address) {
                continue;
            }
            if found >> (address - 1) & 1 == 0 {
                device.missed += 1;
                if device.missed >= MISSED {
                    *device = Device::default();
                    self.active = self.active.filter(|active| *active != address);
                }
                continue;
            }
            device.missed = 0;
            match device.question() {
                Some(question) if device.asked < TRIES => {
                    device.asked += 1;
                    self.words.push((address, question));
                }
                // The name was that of another device.
                Some(Say::AskName) => device.name = None,
                _ => {}
            }
        }
    }

    /// Take a message from the wire, `controller::Message::Wire`. The answer is what the TV
    /// has to do for the device.
    pub fn hear(&mut self, message: &[u8], now: Instant) -> Option<Want> {
        let (from, heard) = Heard::read(message)?;
        if !self.talks || !is_player(from) {
            return None;
        }
        let device = &mut self.devices[usize::from(from)];
        match heard {
            Heard::Place(place) => device.is_at(place),
            Heard::Name(name) => (device.name, device.is_named) = (Some(name), true),
            Heard::Begins => self.begins = Some((from, now)),
            Heard::Shows(place) => {
                device.is_at(place);
                self.paused &= self.active == Some(from);
                self.active = Some(from);
                return self.follow(from, place, now).map(Want::Show);
            }
            Heard::Off if self.target() == Some(from) && !self.covered => {
                return Some(Want::Off);
            }
            Heard::RefusesKey => return Some(Want::NoKey),
            _ => {}
        }
        None
    }

    /// Go to the device in this place if it has begun by itself. The answer is its input,
    /// unless the TV shows its picture already or looks switched off.
    fn follow(&mut self, from: u8, place: Place, now: Instant) -> Option<Input> {
        let begins = |(who, at): &mut (u8, Instant)| *who == from && now < *at + SOON;
        self.begins.take_if(begins)?;
        let answers = |(called, at)| called == place && now < at + ANSWERS;
        if self.called.is_some_and(answers) {
            return None;
        }
        let input = place.input().filter(|_| self.shown.is_some())?;
        if self.covered || self.shown == Some(input) {
            return None;
        }
        // Everybody has heard it from the device, so nobody has to be told or called.
        self.release();
        (self.shown, self.call, self.paused) = (Some(input), None, false);
        Some(input)
    }

    /// Press the key of the device that the TV shows, or go on with it if it is down
    /// already. The answer is whether there is a device for this key.
    pub fn press(&mut self, key: Key, now: Instant) -> bool {
        let button = self.button(key);
        let Some((address, button)) = self.target().zip(button) else {
            return false;
        };
        let same = |down: &Down| (down.address, down.button) == (address, button);
        match self.down.filter(same) {
            Some(down) if now < down.said + AGAIN => return true,
            Some(_) => {}
            None => {
                self.release();
                self.paused = match button {
                    Button::Pause | Button::Stop => true,
                    Button::Play => false,
                    _ => self.paused,
                };
            }
        }
        self.down = Some(Down {
            address,
            button,
            said: now,
        });
        self.words.push((address, Say::Press(button)));
        true
    }

    /// The key came up.
    pub fn release(&mut self) {
        if let Some(down) = self.down.take() {
            self.words.push((down.address, Say::Release));
        }
    }

    /// Everybody whose place and name the TV knows: the address, the socket and the name.
    pub fn names(&self) -> impl Iterator<Item = (u8, Input, &str)> {
        let devices = (0..).zip(&self.devices);
        devices.filter_map(|(address, device)| {
            Some((address, device.place?.input()?, device.name.as_deref()?))
        })
    }

    /// The name of the device that is on this socket itself. One that is only on a switch or
    /// an amplifier there does not name the socket.
    pub fn name_at(&self, input: Input) -> Option<&str> {
        let mut there = self.devices.iter();
        let device = there.find(|device| device.place == Some(Place::on(input)))?;
        device.name.as_deref()
    }

    /// Whether the device that the TV shows has channels.
    pub fn has_channels(&self) -> bool {
        // The standard has these addresses for tuners.
        matches!(self.target(), Some(3 | 6 | 7 | 10))
    }

    /// Do what has to be done by now.
    pub fn pass(&mut self, now: Instant) {
        let Some(call) = self.call else { return };
        let target = self.target().filter(|_| now >= call.from);
        let place = target.and_then(|address| self.devices[usize::from(address)].place);
        if let Some(place) = place {
            self.words.push((EVERYBODY, Say::Call(place)));
            self.called = Some((place, now));
        }
        if place.is_some() || now >= call.until {
            self.call = None;
        }
    }

    /// When `pass` has something to do, if nothing else happens before.
    pub fn next(&self) -> Option<Instant> {
        let call = self.call?;
        let known = self.target().is_some();
        Some(if known { call.from } else { call.until })
    }

    /// What the TV has to say, each with the address for it.
    pub fn words(&mut self) -> Vec<(u8, Say)> {
        std::mem::take(&mut self.words)
    }

    /// The address of the device that belongs to the picture on the TV.
    fn target(&self) -> Option<u8> {
        let input = self.shown?;
        let place = |device: &Device| device.place.filter(|place| place.input() == Some(input));
        let devices = (0..).zip(&self.devices);
        let there = devices.filter_map(|(address, device)| Some((address, place(device)?)));
        let order = |(address, place): &(u8, Place)| {
            let is_active = self.active == Some(*address);
            (!is_active, place.depth(), *address)
        };
        there.min_by_key(order).map(|(address, _)| address)
    }

    /// What the device has to hear for a key of the TV.
    fn button(&self, key: Key) -> Option<Button> {
        Some(match key {
            Key::Ok => Button::Ok,
            Key::Up => Button::Up,
            Key::Down => Button::Down,
            Key::Left => Button::Left,
            Key::Right => Button::Right,
            Key::Back => Button::Back,
            Key::Digit(digit) => Button::Digit(digit),
            Key::ChannelUp => Button::ChannelUp,
            Key::ChannelDown => Button::ChannelDown,
            Key::Last => Button::LastChannel,
            Key::Play => Button::Play,
            Key::Pause => Button::Pause,
            Key::Stop => Button::Stop,
            Key::Rewind => Button::Rewind,
            Key::Forward => Button::Forward,
            // Many players know only the two single keys, so the TV has to remember which
            // one is next.
            Key::PlayPause if self.paused => Button::Play,
            Key::PlayPause => Button::Pause,
            _ => return None,
        })
    }
}

/// Whether a device with this address belongs here.
fn is_player(address: u8) -> bool {
    (1..ADDRESSES as u8).contains(&address) && address != SOUND_BAR
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: u8 = 4;
    const TUNER: u8 = 3;
    /// The player begins with its picture.
    const BEGINS: [u8; 2] = [0x40, 0x04];

    fn hdmi(number: u8) -> Input {
        Input::hdmi(number).unwrap()
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// What a device says about its place.
    fn place(address: u8, high: u8) -> [u8; 5] {
        [address << 4 | 15, 0x84, high, 0, address]
    }

    /// The same if it begins to send a picture.
    fn shows(address: u8, high: u8) -> [u8; 4] {
        [address << 4 | 15, 0x82, high, 0]
    }

    /// A TV that shows an input, with a player at HDMI-1 that it has called already.
    fn players(input: u8) -> (Players, Instant) {
        let (mut players, now) = (Players::default(), Instant::now());
        players.show(true, hdmi(input), now);
        players.hear(&place(PLAYER, 0x10), now);
        let later = now + TOO_LATE;
        players.pass(later);
        players.words();
        (players, later)
    }

    /// The buttons that a device hears for a key.
    fn pressed(players: &mut Players, key: Key, now: Instant) -> Vec<(u8, Button)> {
        players.press(key, now);
        players.release();
        let press = |(address, say)| match say {
            Say::Press(button) => Some((address, button)),
            _ => None,
        };
        players.words().into_iter().filter_map(press).collect()
    }

    #[test]
    fn a_key_goes_to_the_device_that_the_tv_shows() {
        let (mut players, now) = players(1);
        assert!(players.press(Key::Play, now));
        players.release();
        let words = [(PLAYER, Say::Press(Button::Play)), (PLAYER, Say::Release)];
        assert_eq!(players.words(), words);
        // Nobody is at HDMI-5.
        players.show(true, hdmi(5), now);
        players.words();
        assert!(!players.press(Key::Play, now));
        assert_eq!(players.words(), []);
        // The TV has no idea what this one would mean there.
        players.show(true, hdmi(1), now);
        assert!(!players.press(Key::Home, now));
    }

    #[test]
    fn the_middle_key_pauses_and_goes_on() {
        let (mut players, now) = players(1);
        let middle = |players: &mut Players| pressed(players, Key::PlayPause, now);
        assert_eq!(middle(&mut players), [(PLAYER, Button::Pause)]);
        assert_eq!(middle(&mut players), [(PLAYER, Button::Play)]);
        assert_eq!(middle(&mut players), [(PLAYER, Button::Pause)]);
        // It follows the single keys, which always mean what they say.
        for _ in 0..2 {
            assert_eq!(
                pressed(&mut players, Key::Play, now),
                [(PLAYER, Button::Play)]
            );
        }
        assert_eq!(middle(&mut players), [(PLAYER, Button::Pause)]);
        // Another device begins with its picture, and nobody has paused that one.
        players.hear(&shows(8, 0x12), now);
        assert_eq!(middle(&mut players), [(8, Button::Pause)]);
    }

    #[test]
    fn a_held_key_is_said_again_until_it_comes_up() {
        let (mut players, now) = players(1);
        for at in (0..=1000).step_by(90) {
            assert!(players.press(Key::Down, now + ms(at)));
        }
        players.release();
        players.release();
        let down = (PLAYER, Say::Press(Button::Down));
        let words = [down, down, down, (PLAYER, Say::Release)];
        assert_eq!(players.words(), words);
        // Without a word that it came up, the next key ends it.
        players.press(Key::Up, now);
        players.press(Key::Ok, now);
        let words = [
            (PLAYER, Say::Press(Button::Up)),
            (PLAYER, Say::Release),
            (PLAYER, Say::Press(Button::Ok)),
        ];
        assert_eq!(players.words(), words);
    }

    #[test]
    fn behind_one_socket_the_key_goes_to_the_one_with_the_picture() {
        let (mut players, now) = players(1);
        let target = |players: &mut Players| pressed(players, Key::Ok, now)[0].0;
        // Two more on a switch there. The nearest one counts until somebody sends a picture.
        players.hear(&place(8, 0x11), now);
        players.hear(&place(11, 0x12), now);
        assert_eq!(target(&mut players), PLAYER);
        players.hear(&shows(11, 0x12), now);
        assert_eq!(target(&mut players), 11);
        // One at another socket does not change that.
        players.hear(&shows(9, 0x30), now);
        assert_eq!(target(&mut players), PLAYER);
        players.show(true, hdmi(3), now);
        assert_eq!(target(&mut players), 9);
    }

    #[test]
    fn everybody_hears_what_the_tv_shows_and_the_device_there_is_called_later() {
        let (mut players, now) = players(5);
        players.show(true, hdmi(1), now);
        let route = Say::Route(Place::on(hdmi(5)), Place::on(hdmi(1)));
        assert_eq!(players.words(), [(EVERYBODY, route)]);
        assert_eq!(players.next(), Some(now + SETTLED));
        players.pass(now + SETTLED - ms(1));
        assert_eq!(players.words(), []);
        players.pass(now + SETTLED);
        let call = Say::Call(Place::on(hdmi(1)));
        assert_eq!(players.words(), [(EVERYBODY, call)]);
        // Once is enough.
        players.show(true, hdmi(1), now + SETTLED);
        players.pass(now + TOO_LATE);
        assert_eq!((players.words(), players.next()), (vec![], None));
    }

    #[test]
    fn who_only_passes_by_switches_nothing_on() {
        let (mut players, now) = players(5);
        players.show(true, hdmi(1), now);
        players.show(true, hdmi(2), now + ms(1000));
        players.words();
        players.pass(now + ms(2600));
        assert_eq!(players.words(), []);
        // Nobody is there, and that is no reason to look again and again.
        assert_eq!(players.next(), Some(now + ms(1000) + TOO_LATE));
        players.pass(now + ms(1000) + TOO_LATE);
        assert_eq!((players.words(), players.next()), (vec![], None));
    }

    #[test]
    fn a_device_is_called_as_soon_as_its_place_is_known() {
        let (mut players, now) = (Players::default(), Instant::now());
        players.show(true, hdmi(1), now);
        // The TV has just started, so there was nothing before that somebody could know.
        assert_eq!(players.words(), []);
        players.found(1 << (PLAYER - 1) | 1 << (SOUND_BAR - 1));
        assert_eq!(players.words(), [(PLAYER, Say::AskPlace)]);
        let late = now + ms(4000);
        players.pass(late);
        assert_eq!(players.words(), []);
        players.hear(&place(PLAYER, 0x10), late);
        players.pass(late);
        let call = Say::Call(Place::on(hdmi(1)));
        assert_eq!(players.words(), [(EVERYBODY, call)]);
    }

    #[test]
    fn a_device_that_is_gone_gets_no_keys() {
        let (mut players, now) = players(1);
        players.hear(&shows(PLAYER, 0x10), now);
        players.found(0);
        assert!(players.press(Key::Ok, now), "one time can fail");
        players.found(0);
        assert!(!players.press(Key::Ok, now));
        // One that never says where it is does not hear the question forever.
        players.words();
        for _ in 0..10 {
            players.found(1 << (PLAYER - 1));
        }
        let asked = players.words();
        assert_eq!(asked, [(PLAYER, Say::AskPlace); TRIES as usize]);
    }

    #[test]
    fn a_device_is_asked_for_its_name_after_its_place() {
        let (mut players, now) = (Players::default(), Instant::now());
        players.show(true, hdmi(1), now);
        let ask = |players: &mut Players| {
            players.found(1 << (PLAYER - 1));
            players.words()
        };
        assert_eq!(ask(&mut players), [(PLAYER, Say::AskPlace)]);
        players.hear(&place(PLAYER, 0x10), now);
        assert_eq!(players.name_at(hdmi(1)), None);
        // The name can get lost on the wire once or twice.
        for _ in 0..2 {
            assert_eq!(ask(&mut players), [(PLAYER, Say::AskName)]);
        }
        players.hear(&[b"\x40\x47".as_slice(), b"Chromecast"].concat(), now);
        assert_eq!(players.name_at(hdmi(1)), Some("Chromecast"));
        assert_eq!(players.name_at(hdmi(2)), None);
        let names: Vec<_> = players.names().collect();
        assert_eq!(names, [(PLAYER, hdmi(1), "Chromecast")]);
        // It says its place once more, for example after a pause in its picture.
        players.hear(&place(PLAYER, 0x10), now);
        assert_eq!(ask(&mut players), []);
        // Another device can have the same address later.
        players.found(0);
        players.found(0);
        assert_eq!(players.name_at(hdmi(1)), None);
        assert_eq!(ask(&mut players), [(PLAYER, Say::AskPlace)]);
    }

    #[test]
    fn a_device_without_a_name_is_left_alone() {
        let (mut players, _) = players(1);
        let mut asked = Vec::new();
        for _ in 0..10 {
            players.found(1 << (PLAYER - 1));
            asked.append(&mut players.words());
        }
        assert_eq!(asked, [(PLAYER, Say::AskName); TRIES as usize]);
        assert_eq!(players.names().count(), 0);
    }

    #[test]
    fn another_device_at_the_same_socket_gets_its_own_name() {
        let (mut players, now) = players(1);
        let named = |name: &str| [b"\x40\x47", name.as_bytes()].concat();
        let ask = |players: &mut Players| {
            players.found(1 << (PLAYER - 1));
            players.words()
        };
        players.hear(&named("Chromecast"), now);
        players.plugged(hdmi(2));
        assert_eq!(ask(&mut players), []);
        players.plugged(hdmi(1));
        assert_eq!(ask(&mut players), [(PLAYER, Say::AskName)]);
        assert_eq!(players.name_at(hdmi(1)), Some("Chromecast"), "most often");
        players.hear(&named("Console"), now);
        assert_eq!(players.name_at(hdmi(1)), Some("Console"));
        // The next one never tells its name.
        players.plugged(hdmi(1));
        for _ in 0..=TRIES {
            ask(&mut players);
        }
        assert_eq!(players.name_at(hdmi(1)), None);
    }

    #[test]
    fn a_device_on_a_switch_does_not_name_the_socket() {
        let (mut players, now) = players(1);
        players.hear(&place(8, 0x12), now);
        players.hear(&[b"\x80\x47".as_slice(), b"Console"].concat(), now);
        assert_eq!(players.name_at(hdmi(1)), None);
        let names: Vec<_> = players.names().collect();
        assert_eq!(names, [(8, hdmi(1), "Console")]);
    }

    #[test]
    fn only_a_tuner_has_channels() {
        let (mut players, now) = players(1);
        assert!(!players.has_channels());
        players.hear(&place(TUNER, 0x20), now);
        assert!(!players.has_channels());
        players.show(true, hdmi(2), now);
        assert!(players.has_channels());
        let buttons = [Key::ChannelUp, Key::ChannelDown, Key::Last];
        let buttons = buttons.map(|key| pressed(&mut players, key, now)[0]);
        let expected = [Button::ChannelUp, Button::ChannelDown, Button::LastChannel];
        assert_eq!(buttons, expected.map(|button| (TUNER, button)));
    }

    #[test]
    fn a_refused_key_is_noticed() {
        let (mut players, now) = players(1);
        let mut hear = |message| players.hear(message, now);
        assert_eq!(hear(&[0x40, 0, 0x44, 0]), Some(Want::NoKey));
        assert_eq!(hear(&[0x40, 0, 0x8f, 0]), None);
        assert_eq!(hear(&[0x50, 0, 0x44, 0]), None, "the sound bar's own");
    }

    #[test]
    fn a_device_that_begins_wants_to_be_shown() {
        let (mut players, now) = players(5);
        players.press(Key::Play, now);
        assert_eq!(players.hear(&BEGINS, now), None);
        let want = players.hear(&shows(PLAYER, 0x10), now + ms(300));
        assert_eq!(want, Some(Want::Show(hdmi(1))));
        // It has told everybody by itself, so there is nothing more to say.
        players.show(true, hdmi(1), now + ms(300));
        assert_eq!((players.words(), players.next()), (vec![], None));
        assert_eq!(
            pressed(&mut players, Key::PlayPause, now),
            [(PLAYER, Button::Pause)]
        );
        // The next film on the same device changes nothing.
        players.hear(&BEGINS, now);
        assert_eq!(players.hear(&shows(PLAYER, 0x10), now), None);
    }

    #[test]
    fn only_who_begins_wants_to_be_shown() {
        let (mut players, now) = players(5);
        let shows = shows(PLAYER, 0x10);
        assert_eq!(players.hear(&shows, now), None, "it has not begun");
        players.hear(&BEGINS, now);
        assert_eq!(players.hear(&super::tests::shows(8, 0x30), now), None);
        assert_eq!(players.hear(&shows, now + SOON), None, "too late");
        // A place without a way from here.
        players.hear(&BEGINS, now);
        assert_eq!(players.hear(&[0x4f, 0x82, 0xff, 0xff], now), None);
        // A TV that looks switched off hears it in another way.
        players.leave();
        players.hear(&BEGINS, now);
        assert_eq!(players.hear(&shows, now), None);
    }

    #[test]
    fn the_answer_to_a_call_takes_nobody_back() {
        // The TV has called this player just now, and the person has gone on to HDMI-5.
        let (mut players, now) = players(1);
        players.show(true, hdmi(5), now + ms(500));
        let shows = shows(PLAYER, 0x10);
        let late = now + ms(6000);
        players.hear(&BEGINS, late);
        assert_eq!(players.hear(&shows, late), None);
        let later = now + ANSWERS;
        players.hear(&BEGINS, later);
        assert_eq!(players.hear(&shows, later), Some(Want::Show(hdmi(1))));
    }

    #[test]
    fn only_the_device_on_the_screen_switches_the_tv_off() {
        let (mut players, now) = players(1);
        players.hear(&place(8, 0x30), now);
        for (from, want) in [(PLAYER, Some(Want::Off)), (8, None)] {
            // To the TV, or to everybody.
            for to in [0, 15] {
                assert_eq!(players.hear(&[from << 4 | to, 0x36], now), want);
            }
        }
        players.leave();
        assert_eq!(players.hear(&[0x4f, 0x36], now), None);
    }

    #[test]
    fn a_tv_that_goes_off_leaves_the_devices_alone() {
        let (mut players, now) = players(1);
        players.press(Key::Down, now);
        players.leave();
        let words = [(PLAYER, Say::Press(Button::Down)), (PLAYER, Say::Release)];
        assert_eq!(players.words(), words);
        assert_eq!(players.next(), None);
        assert!(!players.press(Key::Down, now));
        // When it comes back, it still knows who is where, and calls again.
        players.show(true, hdmi(1), now);
        players.pass(now + SETTLED);
        let call = Say::Call(Place::on(hdmi(1)));
        assert_eq!(players.words(), [(EVERYBODY, call)]);
    }

    #[test]
    fn without_the_setting_nobody_hears_anything() {
        let (mut players, now) = players(1);
        players.press(Key::Down, now);
        players.show(false, hdmi(1), now);
        players.found(1 << (PLAYER - 1));
        players.hear(&place(PLAYER, 0x10), now);
        assert!(!players.press(Key::Down, now));
        assert_eq!((players.words(), players.next()), (vec![], None));
    }
}
