// SPDX-License-Identifier: GPL-2.0-or-later
//! The wire between the TV and the devices at its HDMI sockets: who hears what comes from
//! it, which keys go to a device there, and what a device can do with the TV.
//!
//! `player` knows the devices and finds the right one for a key. What a sound bar changes
//! about the rest of the state is in `bar`.
use super::{OffCause, Order, Tv};
use crate::cec::{Place, Say};
use crate::controller::Talk;
use crate::keys::Key;
use crate::note;
use crate::player::Want;
use std::time::Instant;

impl Tv {
    /// Take a message from the wire, `controller::Message::Wire`.
    pub fn hear(&mut self, message: &[u8], now: Instant) -> Option<Order> {
        let before = self.promise();
        self.hear_sound_bar(message, now);
        if self.promise() != before {
            // Only a sound bar does this, and that is no player.
            return Some(Order::Cards);
        }
        self.players.cover(self.input == crate::input::Input::APP);
        let want = self.players.hear(message, now);
        match want.filter(|_| !self.asleep)? {
            Want::Show(input) => {
                // Nobody has chosen this, so the log has to say where it came from.
                note!("{input}: its device has begun and wants to be shown");
                self.show(input, now)
            }
            Want::Off => self.turn_off(OffCause::Timer, now),
            Want::NoKey => {
                self.say_deaf(now);
                None
            }
        }
    }

    /// The controller has switched the TV on for the device in this place, see
    /// `controller::Reason`. Show it, if devices may do that.
    pub fn wake_for(&mut self, place: Place, now: Instant) -> Option<Order> {
        let may = self.talks_to_players();
        may.then(|| self.wake(place.input(), now))
    }

    /// Take the addresses that answer there, `controller::Message::Devices`.
    pub fn found_devices(&mut self, devices: u16, now: Instant) {
        self.find_sound_bar(devices, now);
        self.players.found(devices);
    }

    /// What the TV says to the devices, each with the address for it. Ask for it after each
    /// event and before the TV goes off. All that `work_for_sound_bar` has comes before it.
    pub fn words_for_players(&mut self) -> Vec<(u8, Say)> {
        self.players.words()
    }

    /// Tell the devices what has changed on the TV, and let the time pass for them.
    pub(super) fn follow_players(&mut self, now: Instant) {
        if !self.asleep {
            let talks = self.talks_to_players();
            self.players.show(talks, self.input, now);
        }
        self.players.pass(now);
    }

    /// Give a key to the device that the TV shows, or say why it does not get there.
    pub(super) fn pass_on(&mut self, key: Key, now: Instant) {
        if self.players.press(key, now) {
            return;
        }
        if self.talks_to_players() {
            self.say_deaf(now);
        } else {
            self.say("CEC is not enabled, so no key reaches the device.", now);
        }
    }

    /// Whether the devices at the sockets take part: they get keys, and they can switch the
    /// TV on and off.
    pub fn talks_to_players(&self) -> bool {
        let (talk, _) = self.settings.sound_bar();
        talk == Talk::Everybody
    }

    fn say_deaf(&mut self, now: Instant) {
        let input = self.input;
        self.say(
            &format!("The device at {input} takes no keys from the TV."),
            now,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cec::Button;
    use crate::input::Input;
    use crate::settings::Settings;
    use crate::settings::sound::CEC;
    use std::time::Duration;

    const PLAYER: u8 = 4;

    /// A TV with a player at HDMI-1, which it shows.
    fn tv() -> (Tv, Instant) {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.pass(now);
        tv.hear(&[0x4f, 0x84, 0x10, 0, PLAYER], now);
        tv.words_for_players();
        (tv, now)
    }

    fn tap(tv: &mut Tv, key: Key, now: Instant) -> Option<Order> {
        let order = tv.press(key, now);
        tv.release();
        // The main loop does this after each event.
        tv.pass(now);
        order
    }

    /// The buttons that the player hears for a key.
    fn pressed(tv: &mut Tv, key: Key, now: Instant) -> Vec<Button> {
        assert_eq!(tap(tv, key, now), None);
        let press = |(address, say)| match say {
            Say::Press(button) => {
                assert_eq!(address, PLAYER);
                Some(button)
            }
            _ => None,
        };
        tv.words_for_players()
            .into_iter()
            .filter_map(press)
            .collect()
    }

    /// What the player says when somebody starts a film on it.
    fn begins(tv: &mut Tv, now: Instant) -> Option<Order> {
        assert_eq!(tv.hear(&[0x40, 0x04], now), None);
        tv.hear(&[0x4f, 0x82, 0x10, 0], now)
    }

    #[test]
    fn the_tv_goes_to_a_player_that_begins() {
        let (mut tv, now) = tv();
        let hdmi_3 = Input::hdmi(3).unwrap();
        for dark in [false, true] {
            tap(&mut tv, Key::Socket(hdmi_3), now);
            tap(&mut tv, Key::Menu, now);
            if dark {
                tap(&mut tv, Key::Listen, now);
            }
            tv.words_for_players();
            let order = match dark {
                true => Order::Wake(Input::HDMI_1),
                false => Order::Show(Input::HDMI_1),
            };
            assert_eq!(begins(&mut tv, now), Some(order));
            assert_eq!((tv.input(), tv.menu().is_none()), (Input::HDMI_1, true));
            tv.pass(now);
            assert_eq!(tv.words_for_players(), [], "everybody knows it already");
            // The next film stays where it is.
            assert_eq!(begins(&mut tv, now), None);
        }
    }

    #[test]
    fn a_player_that_goes_off_takes_the_tv_with_it() {
        let (mut tv, now) = tv();
        assert_eq!(tv.hear(&[0x4f, 0x36], now), Some(Order::Off));
        assert!(tv.is_asleep());
        assert_eq!(tv.hear(&[0x4f, 0x36], now), None);
    }

    /// The same TV with Lumo Hub selected and a player at HDMI-1.
    fn tv_with_app() -> (Tv, Instant) {
        let now = Instant::now();
        let mut tv = Tv::with_app(now);
        tv.pass(now);
        tv.hear(&[0x4f, 0x84, 0x10, 0, PLAYER], now);
        tv.words_for_players();
        (tv, now)
    }

    #[test]
    fn a_player_behind_an_app_goes_off_alone() {
        let (mut tv, now) = tv_with_app();
        assert_eq!(tv.hear(&[0x4f, 0x36], now), None);
        assert!(!tv.is_asleep() && tv.hub_selected());
        // Back at its input, it is the one on the screen again.
        tap(&mut tv, Key::Socket(Input::HDMI_1), now);
        assert_eq!(tv.hear(&[0x4f, 0x36], now), Some(Order::Off));
    }

    #[test]
    fn a_device_cannot_take_the_input_from_the_hub() {
        let (mut tv, now) = tv_with_app();
        // The TV has called it when the input came. Its answer to that is no reason.
        tv.pass(now + Duration::from_secs(2));
        begins(&mut tv, now + Duration::from_secs(3));
        assert!(tv.hub_selected());
        let later = now + Duration::from_secs(60);
        tv.words_for_players();
        assert_eq!(begins(&mut tv, later), None);
        assert!(tv.hub_selected());
        assert_eq!(tv.input(), Input::APP);
        tv.pass(later);
        assert_eq!(tv.words_for_players(), [], "everybody knows it already");
    }

    #[test]
    fn a_device_wakes_the_tv_if_it_may() {
        let place = Place::on(Input::hdmi(3).unwrap());
        for (cec, input) in [(2, place.input()), (1, None), (0, None)] {
            let mut settings = Settings::default();
            settings.set(&CEC, Input::HDMI_1, cec);
            let now = Instant::now();
            let mut tv = Tv::asleep(settings, now);
            let order = tv.wake_for(place, now);
            assert_eq!(order, input.map(Order::Wake), "{cec}");
            assert_eq!(tv.is_asleep(), input.is_none());
        }
        // Nobody knows the way to it, so the TV shows what it has shown last.
        let now = Instant::now();
        let mut tv = Tv::asleep(Settings::default(), now);
        let order = tv.wake_for(Place::TV, now);
        assert_eq!(order, Some(Order::Wake(Input::HDMI_1)));
    }

    #[test]
    fn the_player_gets_what_the_tv_has_no_use_for() {
        let (mut tv, now) = tv();
        for (key, button) in [
            (Key::PlayPause, Button::Pause),
            (Key::PlayPause, Button::Play),
            (Key::Rewind, Button::Rewind),
            (Key::Up, Button::Up),
            (Key::Ok, Button::Ok),
            (Key::Back, Button::Back),
            (Key::Digit(7), Button::Digit(7)),
        ] {
            assert_eq!(pressed(&mut tv, key, now), [button], "{key:?}");
        }
        for key in [Key::Info, Key::Exit, Key::Home, Key::Menu] {
            assert_eq!(pressed(&mut tv, key, now), [], "{key:?}");
        }
        // The arrows move in the menu now. Play goes on to work.
        assert_eq!(pressed(&mut tv, Key::Up, now), []);
        assert_eq!(pressed(&mut tv, Key::Play, now), [Button::Play]);
        assert_eq!(tv.notice(), None);
    }

    #[test]
    fn a_held_key_ends_when_it_comes_up_or_nobody_says_so() {
        let (mut tv, now) = tv();
        tv.press(Key::Down, now);
        let end = now + Duration::from_secs(60);
        while let Some(next) = tv.next().filter(|next| *next < end) {
            tv.pass(next);
        }
        let words = tv.words_for_players();
        let down = (PLAYER, Say::Press(Button::Down));
        assert_eq!(words.last(), Some(&(PLAYER, Say::Release)));
        // Once in every 400 milliseconds, as far as the repetitions meet them.
        let count = words.iter().filter(|word| **word == down).count();
        assert!((24..=30).contains(&count), "{count}");
    }

    #[test]
    fn the_tv_says_why_a_key_does_nothing() {
        let (mut tv, now) = tv();
        tap(&mut tv, Key::Socket(Input::ALL[4]), now);
        for key in [Key::PlayPause, Key::Up, Key::Digit(1)] {
            tap(&mut tv, Key::Exit, now);
            tap(&mut tv, key, now);
            let why = "The device at HDMI-5 takes no keys from the TV.";
            assert_eq!(tv.notice(), Some(why), "{key:?}");
        }
        // This one also closes what is open, so it has done something.
        tap(&mut tv, Key::Back, now);
        assert_eq!(tv.notice(), None);
        tv.change(&CEC, 1, now);
        tv.pass(now);
        tap(&mut tv, Key::Play, now);
        assert!(tv.notice().unwrap().contains("CEC"));
    }

    #[test]
    fn a_player_that_refuses_a_key_does_not_do_so_in_silence() {
        let (mut tv, now) = tv();
        assert_eq!(pressed(&mut tv, Key::Play, now), [Button::Play]);
        assert_eq!(tv.notice(), None);
        tv.hear(&[0x40, 0, 0x44, 0], now);
        assert!(tv.notice().unwrap().contains("HDMI-1"));
    }

    #[test]
    fn a_tv_that_wakes_up_calls_the_player_again() {
        let (mut tv, now) = tv();
        tv.settings
            .set(&crate::settings::general::POWER_MODE, Input::ALL[0], 1);
        let called = |tv: &mut Tv, now| {
            tv.pass(now);
            tv.pass(now + Duration::from_secs(2));
            let words = tv.words_for_players().into_iter();
            words.filter(|(_, say)| matches!(say, Say::Call(_))).count()
        };
        assert_eq!(called(&mut tv, now), 1);
        assert_eq!(called(&mut tv, now + Duration::from_secs(9)), 0);
        assert_eq!(tap(&mut tv, Key::Power, now), Some(Order::Sleep));
        assert_eq!(called(&mut tv, now), 0);
        let wake = tap(&mut tv, Key::Power, now);
        assert_eq!(wake, Some(Order::Wake(Input::HDMI_1)));
        assert_eq!(called(&mut tv, now), 1);
    }
}
