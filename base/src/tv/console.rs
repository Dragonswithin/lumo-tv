// SPDX-License-Identifier: GPL-2.0-or-later
//! A game console at the input that the TV shows.
//!
//! With 60 pictures per second, a console sends the same as any other device, and in 1440p the same
//! as a computer, see `Signal::purpose`. Its name tells more: the one that somebody gave the input,
//! or the one that the device has for itself, see `player`. `Settings::at_console` then takes such a
//! picture for a game. A film with 24 pictures per second stays a film.
//!
//! The name of a device can come a few seconds after its first picture. Then the mode changes once
//! while the picture is there. It doesn't change back before the picture ends, also if the device no
//! longer answers. Only a device on the socket itself counts. Of several behind a switch, the TV can't
//! tell whose picture it gets.
use super::{Order, Tv};
use crate::input::Path;

/// How a word in the name of a console begins. They are names of their makers and what a person
/// would write. None of them is known from a device at this TV.
const BEGINNINGS: [&str; 7] = [
    "playstation",
    "ps2",
    "ps3",
    "ps4",
    "ps5",
    "xbox",
    "nintendo",
];
/// Whole words, because other devices have names that begin with them.
const WORDS: [&str; 4] = ["wii", "wiiu", "console", "consola"];

fn is_console(name: &str) -> bool {
    let name = name.to_lowercase();
    let words = name.split(|letter: char| !letter.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let is_known = |word: &&str| {
        WORDS.contains(word) || BEGINNINGS.iter().any(|begin| word.starts_with(begin))
    };
    // "Switch 2" is what that console says. A box for several cables is a switch, too.
    matches!(words[..], ["switch"] | ["switch", "2" | "lite" | "oled"])
        || words.iter().any(is_known)
}

impl Tv {
    /// Notice a console at the input that the TV shows, or that there is none. The chips need the
    /// new looks then, if that makes a difference to them.
    pub(super) fn follow_console(&mut self) -> Option<Order> {
        let input = self.shown();
        let names = [self.settings.input_name(input), self.players.name_at(input)];
        // A movie from the net can lie over the picture of a console.
        let is_there = input.path() != Path::Inside && names.into_iter().flatten().any(is_console);
        let was_there = self.settings.console() == Some(input);
        let console = (is_there || was_there && self.signal.is_some()).then_some(input);
        if console == self.settings.console() {
            return None;
        }
        let before = self.looks();
        self.settings.at_console(console);
        (self.looks() != before).then_some(Order::Look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Input;
    use crate::look::Mode;
    use crate::settings::Settings;
    use crate::settings::picture::{AUTOMATIC_MODE, PICTURE_MODE};
    use crate::signal::{Purpose, Signal};
    use std::time::Instant;

    const PLAYER: u8 = 4;

    fn signal(height: u16, rate: u16) -> Signal {
        Signal {
            width: height / 9 * 16,
            height,
            interlaced: false,
            rate,
            hdr: None,
        }
    }

    fn named(name: &str) -> Vec<u8> {
        [&[PLAYER << 4, 0x47], name.as_bytes()].concat()
    }

    /// A TV with a device at HDMI-1 that has said where it is. It shows this input.
    fn tv() -> (Tv, Instant) {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.pass(now);
        tv.hear(&[0x4f, 0x84, 0x10, 0, PLAYER], now);
        assert_eq!(tv.input(), Input::hdmi(1).unwrap());
        (tv, now)
    }

    /// The mode that the menu names and the one that the chips take for this picture.
    fn modes(tv: &Tv, signal: Signal) -> [String; 2] {
        let chips = tv.looks().of(signal, 100).mode;
        let name = crate::settings::modes::USUAL[chips as usize];
        [tv.settings().mode_title(tv.input()), name.into()]
    }

    #[test]
    fn a_name_tells_a_console() {
        for name in [
            "PlayStation 5",
            "PlayStation®4",
            "ps5",
            "PS4 Pro",
            "Xbox",
            "XBOX Series X",
            "Nintendo Switch",
            "Switch 2",
            "switch",
            "Wii U",
            "The kids' console",
            "Consola",
        ] {
            assert!(is_console(name), "{name}");
        }
        for name in [
            "",
            "Chromecast",
            "BD",
            "HDMI Switch",
            "Switch 4x1",
            "WiiM Ultra",
            "Apple TV",
            "PC",
            "Laptop",
            "Upstairs",
        ] {
            assert!(!is_console(name), "{name}");
        }
    }

    #[test]
    fn a_console_gets_the_mode_for_games() {
        let (mut tv, now) = tv();
        let picture = signal(1080, 60);
        tv.picture(Some(picture), now);
        assert_eq!(tv.pass(now), None);
        assert_eq!(modes(&tv, picture), ["Standard"; 2]);
        // Its name comes a moment later.
        tv.hear(&named("PlayStation 5"), now);
        assert_eq!(tv.pass(now), Some(Order::Look));
        assert_eq!(tv.pass(now), None);
        assert_eq!(modes(&tv, picture), ["Game"; 2]);
        let chosen = |tv: &Tv| tv.settings().chosen_for(tv.input());
        assert_eq!(chosen(&tv), Some(Purpose::Game));
        for (height, rate, mode) in [
            (1440, 60, "Game"),
            (2160, 60, "Game"),
            (2160, 120, "Game"),
            // The console plays a disc.
            (2160, 24, "Calibrated"),
        ] {
            let picture = signal(height, rate);
            tv.picture(Some(picture), now);
            assert_eq!(tv.pass(now), None);
            assert_eq!(modes(&tv, picture), [mode; 2], "{height} at {rate}");
        }
    }

    #[test]
    fn a_console_that_no_longer_answers_keeps_its_mode_for_this_picture() {
        let (mut tv, now) = tv();
        let picture = signal(1080, 60);
        tv.hear(&named("Switch 2"), now);
        tv.pass(now);
        tv.picture(Some(picture), now);
        for _ in 0..9 {
            tv.found_devices(0, now);
        }
        assert_eq!(tv.pass(now), None);
        assert_eq!(modes(&tv, picture), ["Game"; 2]);
        // What comes next can be from another device.
        tv.picture(None, now);
        assert_eq!(tv.pass(now), Some(Order::Look));
        tv.picture(Some(picture), now);
        assert_eq!(modes(&tv, picture), ["Standard"; 2]);
    }

    #[test]
    fn a_person_wins_and_can_name_the_console() {
        let (mut tv, now) = tv();
        let picture = signal(1080, 60);
        tv.picture(Some(picture), now);
        tv.name_input(tv.input(), "Xbox");
        assert_eq!(tv.pass(now), Some(Order::Look));
        assert_eq!(modes(&tv, picture), ["Game"; 2]);
        // Another mode counts for a console, too.
        tv.change(&PICTURE_MODE, Mode::Vivid as i16, now);
        assert_eq!(modes(&tv, picture), ["Vivid"; 2]);
        tv.change(&AUTOMATIC_MODE, 1, now);
        assert_eq!(modes(&tv, picture), ["Game"; 2]);
        // The next input has none.
        let next = Input::hdmi(2).unwrap();
        assert_eq!(tv.show_open(next, now), Some(Order::Show(next)));
        // The order takes the looks along at once, so they are right before the TV looks for a
        // console there, and no other order has to follow.
        assert_eq!(tv.looks().of(picture, 100).mode, Mode::Standard);
        assert_eq!(tv.pass(now), None);
        tv.picture(Some(picture), now);
        assert_eq!(modes(&tv, picture), ["Standard"; 2]);
    }

    #[test]
    fn another_input_keeps_a_mode_of_its_own() {
        let (mut tv, now) = tv();
        tv.name_input(tv.input(), "Xbox");
        tv.pass(now);
        let next = Input::hdmi(2).unwrap();
        for (rate, mode) in [(60, "Game"), (24, "Calibrated")] {
            tv.picture(Some(signal(1080, rate)), now);
            // A phone keeps the mode there. Nobody has seen another one than Standard.
            assert_eq!(tv.change_of(&AUTOMATIC_MODE, next, 0, now), None);
            assert_eq!(tv.settings().mode_title(next), "Standard");
            assert_eq!(tv.settings().mode_title(tv.input()), mode);
            tv.change_of(&AUTOMATIC_MODE, next, 1, now);
        }
    }

    #[test]
    fn a_movie_from_the_net_is_no_game() {
        let (mut tv, now) = tv();
        tv.name_input(tv.input(), "Console");
        tv.pass(now);
        // Whatever lies over the input takes the looks without a choice by the purpose.
        let movie = signal(1080, 60);
        assert_eq!(tv.looks().of(movie, 100).mode, Mode::Game);
        assert_eq!(tv.looks().for_movies().of(movie, 100).mode, Mode::Standard);
    }
}
