// SPDX-License-Identifier: GPL-2.0-or-later
//! What would look better if somebody changed the device at the input, or its socket.
//!
//! A device often sends less than it can, and nobody notices before somebody looks at its settings.
//! `Tv::advice` compares the picture that arrives with what this TV shows and what `edid` promises at the
//! socket. The menu has a page with the result, see `Place::Advice`. Nothing of this comes onto the screen by
//! itself, and nothing changes by itself.
//!
//! Each piece of advice needs a reason that the TV measures: a size, a rate, halves of a picture, or a
//! socket that takes less than another one. What a console can send is only known from its name, see
//! `source`. A usual picture from a device that can do HDR gives no advice, because consoles only send HDR
//! with a game that has it.
use super::Tv;
use super::source::words;
use crate::edid;
use crate::input::Path;
use crate::settings::general::FULL_COLOR;
use crate::signal::{Purpose, Signal, Source};

/// The pixels of the panel.
const PANEL: (u16, u16) = (3840, 2160);
/// A picture for every second or third one of the panel. A film with 24 has to stay as it is.
const SLOW: std::ops::RangeInclusive<u16> = 25..=30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Advice {
    /// 1080i.
    WholePictures,
    /// 720p, as many boxes send it until somebody looks at their settings.
    MoreLines,
    /// Less than 4K from a console that has it.
    ConsoleIn4K,
    /// Another size than the one of the panel from a computer.
    ComputerIn4K,
    MorePictures,
    /// Every pixel can have a color of its own in 4K at 60, but only at another socket.
    OtherSocket,
    /// The same if the setting of this socket was on.
    FullColor,
    /// A console with HDR on an input whose EDID omits HDR.
    SocketWithHdr,
}

/// What a console with this name can send. A name that fits several consoles says nothing.
struct Abilities {
    uhd: bool,
    hdr: bool,
}

impl Abilities {
    fn of(name: &str) -> Self {
        let words = words(name);
        let words: Vec<_> = words.iter().map(String::as_str).collect();
        let has = |word: &str| words.contains(&word);
        let playstation = |number: &str| {
            let [short, long] = ["ps", "playstation"].map(|begin| format!("{begin}{number}"));
            has(&short) || has(&long) || has("playstation") && has(number)
        };
        let xbox = has("xbox") && (has("series") || has("one") && (has("x") || has("s")));
        let switch = has("switch") && has("2");
        let uhd = playstation("5") || playstation("4") && has("pro") || xbox || switch;
        Self {
            uhd,
            hdr: uhd || playstation("4"),
        }
    }
}

impl Advice {
    /// What to do, for the row.
    pub fn title(self) -> &'static str {
        match self {
            Self::WholePictures => "Choose 1080p for Motion",
            Self::MoreLines => "Choose 1080p or 4K",
            Self::ConsoleIn4K => "Choose 4K on the Console",
            Self::ComputerIn4K => "Choose 4K on the Computer",
            Self::MorePictures => "Choose 60 Hz",
            Self::OtherSocket => "Use HDMI-1",
            Self::FullColor => "Turn On Full UHD Color",
            Self::SocketWithHdr => "Use HDMI-1 to HDMI-4",
        }
    }

    /// Why, and where.
    pub fn reason(self) -> &'static str {
        match self {
            Self::WholePictures => {
                "The device sends only half of the lines at a time. With 1080p or 4K in its display \
                 settings, moving edges are smooth."
            }
            Self::MoreLines => {
                "The device sends 720p. If its display settings have more, the picture gets sharper."
            }
            Self::ConsoleIn4K => {
                "It can send 4K, but it sends less. Look for the resolution in its video settings."
            }
            Self::ComputerIn4K => {
                "The screen has 3840 x 2160 points. If the computer can send just as many, text is \
                 sharper."
            }
            Self::MorePictures => {
                "The device sends no more than 30 pictures per second. With 60 in its display \
                 settings, everything moves more smoothly."
            }
            Self::OtherSocket => {
                "Only HDMI-1 takes 4K at 60 Hz with a color for every single point. Thin letters are \
                 sharper there."
            }
            Self::FullColor => {
                "It is under Inputs, HDMI-1, and needs a good cable. Then a computer can send a color \
                 for every single point."
            }
            Self::SocketWithHdr => {
                "For HDR games, try HDMI-1 to HDMI-4. Lumo tells the console these inputs support HDR."
            }
        }
    }
}

impl Tv {
    /// What is worth a try with the present picture, the largest gain first.
    pub(crate) fn advice(&self) -> Vec<Advice> {
        let input = self.shown();
        let Some(signal) = self.signal.filter(|_| input.path() != Path::Inside) else {
            return Vec::new();
        };
        let Signal {
            width,
            height,
            interlaced,
            rate,
            ..
        } = signal;
        let purpose = signal.purpose();
        // Preserve both film cadence and the 1080p120 path on HDMI-5. Moving a console
        // for HDR could cost the viewer the higher refresh rate.
        if purpose == Purpose::Film || rate > 60 {
            return Vec::new();
        }
        let source = self.settings.source().map(|(_, source)| source);
        let is_console = source == Some(Source::Console);
        // Nobody has to name a computer if its size gives it away.
        let is_computer = match source {
            Some(source) => source == Source::Computer,
            None => purpose == Purpose::Computer,
        };
        let abilities: Vec<_> = self.names().map(Abilities::of).collect();
        let is_small = height < PANEL.1;
        let socket = input.number();
        let takes_all = |full_color| edid::takes_all(socket, full_color);
        // A computer in 4K at a rate that only fits with fewer colors, or that may be so low for that
        // reason.
        let wants_colors = is_computer && !is_small;
        [
            (
                Advice::ConsoleIn4K,
                is_console && is_small && abilities.iter().any(|can| can.uhd),
            ),
            (
                Advice::ComputerIn4K,
                is_computer && (width, height) != PANEL,
            ),
            (Advice::WholePictures, interlaced && height == 1080),
            (
                Advice::MoreLines,
                source.is_none() && purpose == Purpose::Any && height == 720,
            ),
            (
                Advice::MorePictures,
                (is_console || is_computer) && !interlaced && SLOW.contains(&rate),
            ),
            (Advice::OtherSocket, wants_colors && !takes_all(true)),
            (
                Advice::FullColor,
                wants_colors && takes_all(true) && self.settings.value(&FULL_COLOR, input) == 0,
            ),
            (
                Advice::SocketWithHdr,
                is_console
                    && signal.hdr.is_none()
                    && !edid::advertises_hdr(socket)
                    && abilities.iter().any(|can| can.hdr),
            ),
        ]
        .into_iter()
        .filter_map(|(advice, fits)| fits.then_some(advice))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Advice::*;
    use super::*;
    use crate::input::Input;
    use crate::settings::Settings;
    use crate::settings::cast::GOOGLE_TERMS;
    use std::time::Instant;

    /// What the TV says about this picture at this socket, whose device or person says this name.
    fn advice(socket: u8, name: &str, size: (u16, u16), rate: u16) -> Vec<Advice> {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.show_open(Input::hdmi(socket).unwrap(), now);
        tv.name_input(tv.input(), name);
        tv.picture(Some(signal(size, rate)), now);
        tv.pass(now);
        tv.advice()
    }

    fn signal((width, height): (u16, u16), rate: u16) -> Signal {
        Signal {
            width,
            height,
            interlaced: false,
            rate,
            hdr: None,
        }
    }

    const HD: (u16, u16) = (1280, 720);
    const FULL_HD: (u16, u16) = (1920, 1080);

    #[test]
    fn a_console_hears_about_what_it_can_do() {
        for name in [
            "PS5",
            "PlayStation 5",
            "PS4 Pro",
            "Xbox Series S",
            "Switch 2",
        ] {
            assert_eq!(advice(1, name, FULL_HD, 60), [ConsoleIn4K], "{name}");
            assert_eq!(advice(1, name, PANEL, 60), [], "{name}");
            assert_eq!(advice(5, name, PANEL, 60), [SocketWithHdr], "{name}");
        }
        // The TV cannot know which one it is, or it is one that can do no more.
        for name in [
            "Xbox",
            "Console",
            "PlayStation 3",
            "Switch",
            "Nintendo Switch",
        ] {
            assert_eq!(advice(5, name, FULL_HD, 60), [], "{name}");
        }
        assert_eq!(advice(5, "PlayStation 4", FULL_HD, 60), [SocketWithHdr]);
        // Somebody has chosen this, and it is no mistake.
        assert_eq!(advice(1, "PS5", FULL_HD, 120), []);
        assert_eq!(advice(5, "PS5", FULL_HD, 120), []);
        assert_eq!(advice(1, "PS5", PANEL, 30), [MorePictures]);
        assert_eq!(advice(1, "PS5", FULL_HD, 24), []);
    }

    #[test]
    fn a_computer_hears_about_sharp_letters() {
        assert_eq!(advice(1, "PC", FULL_HD, 60), [ComputerIn4K]);
        // Its size says what it is.
        assert_eq!(advice(1, "Desk", (1366, 768), 60), [ComputerIn4K]);
        assert_eq!(advice(1, "Desk", FULL_HD, 60), []);
        assert_eq!(advice(1, "PC", (4096, 2160), 60), [ComputerIn4K]);
        assert_eq!(advice(1, "PC", PANEL, 60), []);
        assert_eq!(advice(2, "PC", PANEL, 60), [OtherSocket]);
        assert_eq!(advice(2, "PC", PANEL, 30), [MorePictures, OtherSocket]);
        assert_eq!(advice(5, "PC", FULL_HD, 120), []);
        assert_eq!(advice(2, "PC", PANEL, 24), []);
    }

    #[test]
    fn full_color_is_only_missing_where_the_socket_has_it() {
        let now = Instant::now();
        for (socket, expected) in [(1, FullColor), (2, OtherSocket)] {
            let mut tv = Tv::new(Settings::default(), now);
            let input = Input::hdmi(socket).unwrap();
            tv.show_open(input, now);
            tv.name_input(input, "PC");
            tv.picture(Some(signal(PANEL, 60)), now);
            tv.pass(now);
            // The cable was too bad for it, or somebody did not want it.
            tv.change_of(&FULL_COLOR, input, 0, now);
            assert_eq!(tv.advice(), [expected]);
        }
    }

    #[test]
    fn other_devices_hear_only_what_is_certain() {
        for name in ["", "BD", "Chromecast"] {
            assert_eq!(advice(1, name, HD, 60), [MoreLines]);
            for (size, rate) in [
                (FULL_HD, 60),
                (FULL_HD, 24),
                (PANEL, 30),
                (PANEL, 60),
                // Old players and consoles have no more.
                ((720, 576), 50),
                ((720, 240), 60),
            ] {
                assert_eq!(advice(5, name, size, rate), [], "{size:?} at {rate}");
            }
        }
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        assert_eq!(tv.advice(), []);
        let halves = Signal {
            interlaced: true,
            ..signal(FULL_HD, 60)
        };
        tv.picture(Some(halves), now);
        assert_eq!(tv.advice(), [WholePictures]);
    }

    #[test]
    fn a_movie_from_the_net_has_no_device_to_change() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.found(vec![&GOOGLE_TERMS]);
        tv.change(&GOOGLE_TERMS, 1, now);
        tv.show_open(Input::CAST, now);
        assert_eq!(tv.input(), Input::CAST);
        tv.picture(Some(signal(HD, 30)), now);
        assert_eq!(tv.advice(), []);
    }
}
