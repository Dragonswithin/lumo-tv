// SPDX-License-Identifier: GPL-2.0-or-later
//! A game console or a computer at the input that the TV shows.
//!
//! With 60 pictures per second, both send the same as any other device, and a console in 1440p the same
//! as a computer, see `Signal::purpose`. The name tells more: the one that somebody gave the input, or the
//! one that the device has for itself, see `player`. `Settings::set_source` then takes the picture of a
//! console for a game, and the one of a computer for that. A film with 24 pictures per second stays a film.
//!
//! The name of a device can come a few seconds after its first picture. Then the mode changes once
//! while the picture is there. It doesn't change back before the picture ends, also if the device no
//! longer answers. Only a device on the socket itself counts. Of several behind a switch, the TV can't
//! tell whose picture it gets.
use super::{Order, Tv};
use crate::input::{Input, Path};
use crate::signal::Source;

/// How a word in the name of a device begins, and whole words where other devices have names that
/// begin with them. They are names of their makers and what a person would write, in the languages of
/// the menu. None of them is known from a device at this TV.
struct Names {
    source: Source,
    beginnings: &'static [&'static str],
    words: &'static [&'static str],
}

const NAMES: [Names; 2] = [
    Names {
        source: Source::Console,
        beginnings: &[
            "playstation",
            "ps2",
            "ps3",
            "ps4",
            "ps5",
            "xbox",
            "nintendo",
        ],
        words: &["wii", "wiiu", "console", "consola"],
    },
    Names {
        source: Source::Computer,
        beginnings: &[
            "computer",
            "computador",
            "ordenador",
            "ordinateur",
            "laptop",
            "notebook",
            "macbook",
        ],
        words: &["pc", "mac", "imac", "desktop", "portátil", "portatil"],
    },
];

/// The words of a name in small letters.
pub(super) fn words(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let words = name.split(|letter: char| !letter.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    words.map(Into::into).collect()
}

fn source_of(name: &str) -> Option<Source> {
    let words = words(name);
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    // "Switch 2" is what that console says. A box for several cables is a switch, too.
    if matches!(words[..], ["switch"] | ["switch", "2" | "lite" | "oled"]) {
        return Some(Source::Console);
    }
    let is_known = |names: &&Names| {
        words.iter().any(|word| {
            let mut beginnings = names.beginnings.iter();
            names.words.contains(word) || beginnings.any(|begin| word.starts_with(begin))
        })
    };
    NAMES.iter().find(is_known).map(|names| names.source)
}

impl Tv {
    /// The names of what is at the input that the TV shows. The one of a person comes first.
    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        let input = self.shown();
        // A movie from the net can lie over the picture of a device.
        let is_outside = input.path() != Path::Inside;
        let names = [self.settings.input_name(input), self.players.name_at(input)];
        names.into_iter().flatten().filter(move |_| is_outside)
    }

    /// What the names say now. What they said before counts as long as its picture is there.
    fn named_source(&self) -> Option<(Input, Source)> {
        let input = self.shown();
        let known = self.names().find_map(source_of);
        let kept = self.settings.source();
        let kept = kept.filter(|(at, _)| *at == input && self.signal.is_some());
        known.map(|source| (input, source)).or(kept)
    }

    /// Notice a device with a name that says what it is, or that there is none. With another input
    /// this comes before the order that shows it, which takes the looks along.
    pub(super) fn name_source(&mut self) {
        let source = self.named_source();
        self.settings.set_source(source);
    }

    /// The same while the input stays. The chips need the new looks then, if that makes a difference
    /// to them.
    pub(super) fn follow_source(&mut self) -> Option<Order> {
        let source = self.named_source();
        // Usually nothing is new, and the looks take a while.
        if source == self.settings.source() {
            return None;
        }
        let looks = self.looks();
        self.settings.set_source(source);
        (self.looks() != looks).then_some(Order::Look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn a_name_tells_a_console_or_a_computer() {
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
            assert_eq!(source_of(name), Some(Source::Console), "{name}");
        }
        for name in [
            "PC",
            "Gaming-PC",
            "Laptop",
            "Mac mini",
            "MacBook Air",
            "Computer upstairs",
            "Portátil",
            "Ordinateur",
        ] {
            assert_eq!(source_of(name), Some(Source::Computer), "{name}");
        }
        for name in [
            "",
            "Chromecast",
            "BD",
            "HDMI Switch",
            "Switch 4x1",
            "WiiM Ultra",
            "Apple TV",
            "HTPC",
            "Machine",
            "PCM Box",
            "Upstairs",
        ] {
            assert_eq!(source_of(name), None, "{name}");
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
    fn a_computer_keeps_every_pixel_until_it_plays() {
        let (mut tv, now) = tv();
        tv.name_input(tv.input(), "PC");
        for (height, rate, mode) in [
            (1080, 60, "Computer"),
            (2160, 60, "Computer"),
            (2160, 30, "Computer"),
            (2160, 24, "Calibrated"),
            // The time counts here, as at every device with so many pictures.
            (1080, 120, "Game"),
        ] {
            let picture = signal(height, rate);
            tv.picture(Some(picture), now);
            tv.pass(now);
            assert_eq!(modes(&tv, picture), [mode; 2], "{height} at {rate}");
        }
        // The name of a person counts more than the one of the device.
        tv.hear(&named("PlayStation 5"), now);
        let picture = signal(1080, 60);
        tv.picture(Some(picture), now);
        tv.pass(now);
        assert_eq!(modes(&tv, picture), ["Computer"; 2]);
        tv.name_input(tv.input(), "Den");
        tv.pass(now);
        assert_eq!(modes(&tv, picture), ["Game"; 2]);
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
    fn a_name_that_is_known_counts_with_the_order_for_its_input() {
        let (mut tv, now) = tv();
        let named = Input::hdmi(3).unwrap();
        tv.name_input(named, "Media PC");
        let picture = signal(2160, 60);
        let mode = |tv: &Tv| tv.looks().of(picture, 100).mode;
        assert_eq!(mode(&tv), Mode::Standard);
        assert_eq!(tv.show_open(named, now), Some(Order::Show(named)));
        assert_eq!(mode(&tv), Mode::Computer);
        // So no second order has to follow.
        tv.picture(Some(picture), now);
        assert_eq!(tv.pass(now), None);
        // The TV begins with this input the next time.
        let tv = Tv::new(Settings::read(&tv.settings().text()), now);
        assert_eq!(tv.input(), named);
        assert_eq!(mode(&tv), Mode::Computer);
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
