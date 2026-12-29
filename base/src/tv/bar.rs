// SPDX-License-Identifier: GPL-2.0-or-later
//! A sound bar in the place of the TV's speakers: what the talk with it and the rest of the
//! state have to do with each other.
//!
//! `sound_bar` decides what to say and when. It hears from here what the controller brings
//! from the wire between the HDMI devices, what the TV shows and what is set. While the
//! sound bar plays, the volume and Mute are its own, for the keys, the screen and the
//! phones. Those of the TV stay as they are for the time after that.
use super::{Tv, VOLUME_STAYS};
use crate::cec::Level;
use crate::input::Input;
use crate::sound_bar::{Order, Wish};
use std::time::Instant;

impl Tv {
    /// Take a message from the wire. It can be from any device.
    pub(super) fn hear_sound_bar(&mut self, message: &[u8], now: Instant) {
        let before = self.bar.level();
        let orders = self.bar.hear(message, now);
        self.work.extend(orders);
        if let Some(formats) = self.bar.known() {
            self.settings.remember_sound_bar(formats);
        }
        // Somebody may use the remote control of the sound bar. The first level after it has
        // begun to play is no change.
        let level = self.bar.level().filter(|level| Some(*level) != before);
        if before.is_some() && level.is_some() {
            self.volume_until = Some(now + VOLUME_STAYS);
        }
    }

    /// Take the addresses that answer there.
    pub(super) fn find_sound_bar(&mut self, devices: u16, now: Instant) {
        let orders = self.bar.devices(devices, now);
        self.work.extend(orders);
    }

    /// The chips have opened or closed the return channel, `worker::News::Channel`.
    pub fn return_channel(&mut self, open: bool, now: Instant) {
        let orders = self.bar.channel(open, now);
        self.work.extend(orders);
    }

    /// What others have to do for the sound bar, in this order. Ask for it after each event
    /// and before the TV goes off.
    pub fn work_for_sound_bar(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.work)
    }

    /// Whether a sound bar plays the sound.
    pub fn sound_bar_plays(&self) -> bool {
        self.bar.plays()
    }

    /// How loud the sound is, wherever it plays.
    pub fn level(&self) -> Level {
        if self.bar.plays() {
            let unknown = Level {
                volume: None,
                muted: false,
            };
            return self.bar.level().unwrap_or(unknown);
        }
        Level {
            volume: Some(self.volume()),
            muted: self.muted,
        }
    }

    /// Tell the sound bar what has changed on the TV, and let the time pass for it.
    pub(super) fn follow_sound_bar(&mut self, now: Instant) {
        if !self.asleep {
            let (talk, wanted) = self.settings.sound_bar();
            let there = self.connected(Input::HDMI_1) == Some(true);
            for orders in [
                self.bar.set(talk, wanted, now),
                self.bar.show(Some(self.input), now),
                self.bar.plugged(there, now),
            ] {
                self.work.extend(orders);
            }
        }
        let orders = self.bar.pass(now);
        self.work.extend(orders);
    }

    /// The TV goes off, and the sound bar with it.
    pub(super) fn leave_sound_bar(&mut self) {
        let orders = self.bar.leave();
        self.work.extend(orders);
    }

    pub(super) fn wish(&mut self, wish: Wish, now: Instant) {
        let orders = self.bar.wish(wish, now);
        self.work.extend(orders);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cec::{Button, Say};
    use crate::controller::Talk;
    use crate::edid;
    use crate::format::{Format, Heard};
    use crate::keys::Key;
    use crate::settings::Settings;
    use crate::settings::general::{MUTE, POWER_MODE, VOLUME};
    use crate::settings::sound::{BALANCE, CEC, SPEAKERS, VOLUME_LEVELING};
    use crate::tv::Order as Task;
    use std::time::Duration;

    /// What the emulator's test sound bar says.
    const PLACE: [u8; 5] = [0x5f, 0x84, 0x10, 0, 5];
    const OPEN: [u8; 2] = [0x50, 0xc0];
    const CLOSE: [u8; 2] = [0x50, 0xc5];
    const AMPLIFIES: [u8; 3] = [0x5f, 0x72, 1];

    fn level(volume: u8, muted: bool) -> [u8; 3] {
        [0x50, 0x7a, volume | u8::from(muted) << 7]
    }

    /// The buttons of the sound bar that the TV has pressed.
    fn pressed(tv: &mut Tv) -> Vec<Button> {
        let press = |order| match order {
            Order::Say(Say::Press(button)) => Some(button),
            _ => None,
        };
        let work = tv.work_for_sound_bar().into_iter();
        work.filter_map(press).collect()
    }

    fn tap(tv: &mut Tv, key: Key, now: Instant) -> Option<Task> {
        let order = tv.press(key, now);
        tv.release();
        order
    }

    /// A TV with a sound bar that plays at this volume.
    fn playing(volume: u8) -> (Tv, Instant) {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.pass(now);
        tv.hear(&PLACE, now);
        tv.hear(&OPEN, now);
        tv.return_channel(true, now);
        tv.hear(&AMPLIFIES, now);
        tv.hear(&level(volume, false), now);
        let work = tv.work_for_sound_bar();
        assert_eq!(work[0], Order::Talk(Talk::Everybody));
        assert!(work.contains(&Order::Channel(true)) && work.contains(&Order::Plays(true, None)));
        assert!(tv.sound_bar_plays());
        // Nobody has touched the volume.
        assert!(!tv.shows_volume());
        (tv, now)
    }

    #[test]
    fn the_volume_of_a_sound_bar_takes_the_place_of_the_tv_s_own() {
        let (mut tv, now) = playing(35);
        assert_eq!((tv.value(&VOLUME), tv.volume()), (35, 20));
        assert_eq!(tap(&mut tv, Key::Louder, now), None);
        assert_eq!(pressed(&mut tv), [Button::Louder]);
        assert!(tv.shows_volume());
        tv.hear(&level(37, false), now);
        assert_eq!((tv.value(&VOLUME), tv.volume()), (37, 20));
        // A phone wants a certain volume, which takes several presses.
        assert_eq!(tv.change(&VOLUME, 34, now), None);
        for volume in [36, 35, 34] {
            assert_eq!(pressed(&mut tv), [Button::Quieter]);
            tv.hear(&level(volume, false), now);
        }
        assert_eq!(pressed(&mut tv), []);
        assert_eq!(tv.value(&VOLUME), 34);
    }

    #[test]
    fn mute_silences_the_sound_bar() {
        let (mut tv, now) = playing(35);
        assert_eq!(tap(&mut tv, Key::Mute, now), None);
        assert_eq!(pressed(&mut tv), [Button::Mute]);
        tv.hear(&level(35, true), now);
        assert_eq!((tv.value(&MUTE), tv.muted()), (1, false));
        assert_eq!(tv.change(&MUTE, 0, now), None);
        assert_eq!(pressed(&mut tv), [Button::Mute]);
    }

    #[test]
    fn a_sound_bar_that_is_silent_too_gets_the_same_words() {
        for muted in [false, true] {
            let (mut tv, now) = playing(35);
            tv.hear(&level(35, muted), now);
            tv.hears(Some(Heard {
                format: Format::Dts,
                leaves: Format::Stereo,
            }));
            tv.pass(now);
            assert_eq!(tv.notice().is_none(), muted);
        }
    }

    #[test]
    fn the_screen_shows_what_the_remote_control_of_the_sound_bar_changes() {
        let (mut tv, now) = playing(35);
        tv.hear(&level(35, false), now);
        assert!(!tv.shows_volume());
        tv.hear(&level(36, false), now);
        assert!(tv.shows_volume());
        // One that does not know its volume shows nothing, but its keys go on working.
        tv.hear(&level(0x7f, false), now);
        assert!(!tv.shows_volume() && tv.obstacle(&VOLUME).is_some());
        tap(&mut tv, Key::Quieter, now);
        assert_eq!(pressed(&mut tv), [Button::Quieter]);
    }

    #[test]
    fn the_sockets_remember_what_the_sound_bar_can_play() {
        let (mut tv, now) = playing(35);
        let promised = |settings: &Settings| settings.promised_sound().to_string();
        assert_eq!(promised(tv.settings()), "stereo");
        let dolby = [0x50, 0xa3, 0x15, 7, 80];
        let change = edid::SURROUND.then_some(Task::Cards);
        assert_eq!(tv.hear(&dolby, now), change);
        assert_eq!(tv.hear(&dolby, now), None);
        // It goes off, and no device has to start again for that. Neither has it later.
        assert_eq!(tv.hear(&CLOSE, now), None);
        assert!(!tv.sound_bar_plays());
        assert_eq!(promised(tv.settings()), "stereo, Dolby Digital");
        let kept = Settings::read(&tv.settings().text());
        assert_eq!(promised(&kept), "stereo, Dolby Digital");
        // Another one has none of the formats.
        assert_eq!(tv.hear(&[0x50, 0, 0xa4, 3], now), change);
        assert_eq!(promised(tv.settings()), "stereo");
    }

    #[test]
    fn without_the_sound_bar_the_tv_has_its_own_volume_again() {
        let (mut tv, now) = playing(35);
        assert!(tv.obstacle(&VOLUME_LEVELING).is_some() && tv.obstacle(&BALANCE).is_some());
        // On is for a person who wants the speakers in any case.
        assert_eq!(tv.change(&SPEAKERS, 1, now), Some(Task::Tone));
        tv.pass(now);
        let work = tv.work_for_sound_bar();
        assert_eq!(*work.last().unwrap(), Order::Plays(false, None));
        assert_eq!((tv.value(&VOLUME), tv.obstacle(&BALANCE)), (20, None));
        assert_eq!(tap(&mut tv, Key::Louder, now), Some(Task::Volume));
        assert_eq!(tv.volume(), 21);
    }

    #[test]
    fn the_sound_bar_goes_off_and_on_with_the_tv() {
        for (mode, task) in [(0, Task::Off), (1, Task::Sleep)] {
            let (mut tv, now) = playing(35);
            tv.change(&POWER_MODE, mode, now);
            assert_eq!(tap(&mut tv, Key::Power, now), Some(task));
            // The main loop calls this once more before it carries anything out.
            tv.pass(now);
            let work = [
                Order::Say(Say::Off),
                Order::Channel(false),
                Order::Plays(false, None),
            ];
            assert_eq!(tv.work_for_sound_bar(), work);
            // Nothing happens until the TV wakes up. In standby this does not even come.
            tv.return_channel(false, now);
            let later = now + Duration::from_secs(60);
            tv.pass(later);
            assert_eq!(tv.work_for_sound_bar(), []);
            if task == Task::Off {
                continue;
            }
            tap(&mut tv, Key::Power, later);
            tv.pass(later);
            assert_eq!(pressed(&mut tv), [Button::On]);
        }
    }

    #[test]
    fn without_cec_the_tv_says_nothing() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read("cec_function = Disabled\n"), now);
        assert_eq!(tv.value(&CEC), 0);
        tv.pass(now);
        tv.hear(&PLACE, now);
        tv.found_devices(1 << 4, now);
        let work = tv.work_for_sound_bar();
        assert!(work.iter().all(|order| !matches!(order, Order::Talk(_))));
        assert!(!tv.sound_bar_plays());
    }
}
