// SPDX-License-Identifier: GPL-2.0-or-later
//! The question whether somebody hears the compressed sound that leaves the TV.
//!
//! Only a sound bar at the return channel can say what it plays. For a device at the optical
//! socket a person says it with `DIGITAL_AUDIO_OUT`, and can be wrong. Then the device is silent
//! or makes a noise, and the TV cannot know. So it asks the first time that a format leaves
//! this way. No brings stereo back at once, and Yes counts until somebody changes the setting,
//! see `Settings::remember_heard`.
//!
//! Who does not answer may be busy with the film, so nothing changes, and the TV asks again with
//! the next one. The page is `menu::Menu::audible`.
use super::Tv;
use crate::format::Format;
use crate::menu::Menu;
use crate::settings::sound::DIGITAL_AUDIO_OUT;
use crate::tv::Order;
use std::time::{Duration, Instant};

/// The device needs a moment for a new format, and a person needs one to notice that it is
/// silent.
const SETTLES: Duration = Duration::from_secs(4);

/// A format that leaves although nobody knows whether the device plays it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Doubt {
    format: Format,
    /// When the TV asks. `None` once it has.
    due: Option<Instant>,
}

impl Tv {
    /// The format that leaves at the moment, if neither the device nor a person has said that it
    /// can be heard.
    fn in_doubt(&self) -> Option<Format> {
        let format = self.sound?.leaves;
        let is_known = self.bar.known().is_some_and(|known| known.has(format));
        let is_sure = !format.is_compressed() || is_known || self.settings.was_heard(format);
        (!is_sure).then_some(format)
    }

    /// Whether a person can see the question now and expects to hear something.
    fn may_ask(&self) -> bool {
        !self.is_open() && self.pin.is_none() && !self.listening && !self.level().muted
    }

    /// When the TV asks, as long as nothing is in the way.
    pub(super) fn asks_at(&self) -> Option<Instant> {
        self.doubt?.due.filter(|_| self.may_ask())
    }

    /// Ask once for every film that nobody has said anything about.
    pub(super) fn ask_whether_heard(&mut self, now: Instant) {
        let format = self.in_doubt();
        if self.doubt.map(|doubt| doubt.format) != format {
            let due = Some(now + SETTLES);
            self.doubt = format.map(|format| Doubt { format, due });
        }
        if self.asks_at().is_some_and(|due| due <= now)
            && let Some(doubt) = &mut self.doubt
        {
            doubt.due = None;
            self.menu = Some(Menu::audible(doubt.format, now));
        }
    }

    /// Somebody hears this format.
    pub(crate) fn is_heard(&mut self, format: Format) {
        self.settings.remember_heard(format);
    }

    /// Nobody does. The sockets do not promise it any more, so the devices send something else.
    pub(crate) fn is_not_heard(&mut self, format: Format, now: Instant) -> Option<Order> {
        let less = self.settings.digital_without(format);
        let order = self.change(&DIGITAL_AUDIO_OUT, less, now);
        let word = self.settings.word(&DIGITAL_AUDIO_OUT, self.input, less);
        self.say(&format!("Digital Audio Out is {word} now."), now);
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::Heard;
    use crate::input::Input;
    use crate::keys::Key;
    use crate::settings::Settings;

    const PCM: i16 = 1;
    const DOLBY_D: i16 = 2;
    const BITSTREAM: i16 = 3;
    const LATER: Duration = Duration::from_millis(1);

    fn leaves(format: Format) -> Option<Heard> {
        let leaves = format;
        Some(Heard { format, leaves })
    }

    /// A TV whose owner has just chosen this.
    fn with(digital: i16) -> (Tv, Instant) {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        assert_eq!(
            tv.change(&DIGITAL_AUDIO_OUT, digital, now),
            Some(Order::Tone)
        );
        (tv, now)
    }

    /// A film with this sound begins, and the TV has had the time to ask.
    fn film(tv: &mut Tv, format: Format, now: &mut Instant) -> bool {
        tv.hears(None);
        tv.pass(*now);
        tv.hears(leaves(format));
        tv.pass(*now);
        assert!(tv.menu().is_none(), "too early");
        *now += SETTLES;
        tv.pass(*now);
        tv.menu()
            .is_some_and(|menu| menu.page(tv).title == "Do You Hear It?")
    }

    fn tap(tv: &mut Tv, key: Key, now: Instant) -> Option<Order> {
        let order = tv.press(key, now);
        tv.release();
        order
    }

    #[test]
    fn a_format_that_nobody_hears_goes_away_with_one_press() {
        for (chosen, format, left, promise) in [
            (DOLBY_D, Format::DolbyDigital, PCM, "stereo"),
            (BITSTREAM, Format::DolbyDigital, PCM, "stereo"),
            (BITSTREAM, Format::Dts, DOLBY_D, "stereo, Dolby Digital"),
        ] {
            let (mut tv, mut now) = with(chosen);
            assert!(tv.settings().promised_sound().has(format));
            assert!(film(&mut tv, format, &mut now));
            assert_eq!(tap(&mut tv, Key::Ok, now), Some(Order::Tone));
            assert_eq!(tv.value(&DIGITAL_AUDIO_OUT), left);
            assert_eq!(tv.settings().promised_sound().to_string(), promise);
            assert!(tv.menu().is_none() && tv.notice().is_some());
        }
    }

    #[test]
    fn the_tv_asks_for_each_format_until_somebody_hears_it() {
        let (mut tv, mut now) = with(BITSTREAM);
        // Nobody answers the first two times.
        for key in [Key::Back, Key::Exit] {
            assert!(film(&mut tv, Format::DolbyDigital, &mut now), "{key:?}");
            assert_eq!(tap(&mut tv, key, now), None);
            // Not again with the same film.
            now += SETTLES;
            tv.pass(now);
            assert!(tv.menu().is_none());
        }
        assert!(film(&mut tv, Format::DolbyDigital, &mut now));
        tap(&mut tv, Key::Down, now);
        assert_eq!(tap(&mut tv, Key::Ok, now), None);
        assert_eq!(tv.value(&DIGITAL_AUDIO_OUT), BITSTREAM);
        assert!(!film(&mut tv, Format::DolbyDigital, &mut now));
        assert!(film(&mut tv, Format::Dts, &mut now));
        tap(&mut tv, Key::Back, now);
        // It counts after a new start too, but not for another choice.
        let mut tv = Tv::new(Settings::read(&tv.settings().text()), now);
        assert!(!film(&mut tv, Format::DolbyDigital, &mut now));
        tv.change(&DIGITAL_AUDIO_OUT, BITSTREAM, now);
        assert!(
            !film(&mut tv, Format::DolbyDigital, &mut now),
            "nothing has changed"
        );
        tv.change(&DIGITAL_AUDIO_OUT, DOLBY_D, now);
        assert!(film(&mut tv, Format::DolbyDigital, &mut now));
    }

    #[test]
    fn nobody_is_asked_about_sound_that_the_tv_knows_about() {
        let (mut tv, mut now) = with(BITSTREAM);
        // It leaves as stereo.
        for format in [Format::DolbyDigital, Format::Stereo] {
            let leaves = Format::Stereo;
            tv.hears(Some(Heard { format, leaves }));
            tv.pass(now);
            now += SETTLES;
            tv.pass(now);
            assert!(tv.menu().is_none(), "{format}");
        }
        // A sound bar has said that it can play Dolby Digital, but nothing about DTS.
        let (mut tv, mut now) = with(BITSTREAM);
        tv.pass(now);
        for message in [&[0x5f, 0x84, 0x10, 0, 5][..], &[0x50, 0xc0]] {
            tv.hear(message, now);
        }
        tv.return_channel(true, now);
        for message in [&[0x5f, 0x72, 1][..], &[0x50, 0xa3, 0x15, 7, 80]] {
            tv.hear(message, now);
        }
        assert!(tv.sound_bar_plays());
        assert!(!film(&mut tv, Format::DolbyDigital, &mut now));
        assert!(film(&mut tv, Format::Dts, &mut now));
    }

    #[test]
    fn the_question_waits_until_somebody_can_see_it_and_expects_sound() {
        for key in [Key::Mute, Key::Listen, Key::Menu, Key::Input] {
            let (mut tv, mut now) = with(BITSTREAM);
            tap(&mut tv, key, now);
            tv.hears(leaves(Format::Dts));
            tv.pass(now);
            now += SETTLES + LATER;
            tv.pass(now);
            let asks = |tv: &Tv| {
                tv.menu()
                    .is_some_and(|menu| menu.page(tv).title.contains('?'))
            };
            assert!(!asks(&tv), "{key:?}");
            assert!(tv.next().is_none_or(|next| next > now), "{key:?}: no rest");
            // The same key ends it, or Exit.
            let end = match key {
                Key::Mute | Key::Listen => key,
                _ => Key::Exit,
            };
            tap(&mut tv, end, now);
            tv.pass(now);
            assert!(asks(&tv), "{key:?}");
        }
        // The film ends before that.
        let (mut tv, now) = with(BITSTREAM);
        tv.hears(leaves(Format::Dts));
        tv.pass(now);
        tv.hears(leaves(Format::Stereo));
        tv.pass(now + SETTLES);
        assert!(tv.menu().is_none());
        assert_eq!(tv.input(), Input::HDMI_1);
    }
}
