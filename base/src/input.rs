// SPDX-License-Identifier: GPL-2.0-or-later
//! The places that a picture can come from: the sockets, and Chromecast and apps inside the TV.
//!
//! Everything that differs between them is here, so that no other module has to know
//! that HDMI-5 ends at another chip or in which order the board connects the others.

use lumo_line::cast;

/// How a picture reaches the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// Through the main chip, with the number that the picture processor has for the
    /// socket.
    Chip(u32),
    /// Straight into the frame converter.
    Converter,
    /// From no socket. A program of the TV draws it into the layer that the picture processor
    /// has between the picture and Lumo's own layer, see `cast/src/screen.rs`.
    Inside,
}

/// An HDMI socket by the number on the back of the TV, 1 to 5, or `CAST` or `APP`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Input(u8);

/// Only sockets go to the chips. A software source can have a card and a
/// stable remote ID without inventing another HDMI port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Socket(Input),
    Hub,
    Menu,
}

impl Card {
    pub fn id(self) -> String {
        match self {
            Self::Socket(input) => input.id(),
            Self::Hub => lumo_line::hub::ID.into(),
            Self::Menu => "menu".into(),
        }
    }
}

impl Input {
    /// The one with the `retimer`.
    pub const HDMI_1: Self = Self(1);
    /// The sockets.
    pub const ALL: [Self; 5] = [Self(1), Self(2), Self(3), Self(4), Self(5)];
    /// What a phone sends to the Chromecast in the TV. It is only there with `lumo-cast`.
    pub const CAST: Self = Self(6);
    /// A film in an app of Lumo Hub. Nobody can choose this: it takes the place of the chosen
    /// input until the film is over, see `tv::film`.
    pub const APP: Self = Self(7);

    pub fn hdmi(number: u8) -> Option<Self> {
        (1..=5).contains(&number).then_some(Self(number))
    }

    /// The one with this place in `CURRENT_INPUT`, counted from 0.
    pub fn at(place: i16) -> Option<Self> {
        let all = Self::ALL.into_iter().chain([Self::CAST]);
        all.into_iter().nth(usize::try_from(place).ok()?)
    }

    /// The processor's number for the first channel of its receiver.
    pub const FIRST_SOURCE: u32 = 0x20;

    /// Whether it is one of the sockets on the back of the TV.
    pub fn is_socket(self) -> bool {
        self.path() != Path::Inside
    }

    /// The number on the back of the TV. `CAST` and `APP` have the next ones, which are on no
    /// socket.
    pub fn number(self) -> u8 {
        self.0
    }

    /// The short name in files and for programs.
    pub fn id(self) -> String {
        match self {
            Self::CAST => cast::ID.into(),
            Self::APP => "app".into(),
            Self(number) => format!("hdmi{number}"),
        }
    }

    pub fn path(self) -> Path {
        // The board connects the receiver's channels to HDMI-2, 3, 1 and 4.
        match self.0 {
            1 => Path::Chip(0x22),
            2 => Path::Chip(0x20),
            3 => Path::Chip(0x21),
            4 => Path::Chip(0x23),
            5 => Path::Converter,
            _ => Path::Inside,
        }
    }
}

/// The name that Lumo Remote shows, too.
impl std::fmt::Display for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match *self {
            Self::CAST => f.write_str(cast::NAME),
            Self::APP => f.write_str("an app"),
            Self(number) => write!(f, "HDMI-{number}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_socket_has_a_way_of_its_own() {
        for (i, a) in Input::ALL.iter().enumerate() {
            assert_eq!(Input::hdmi(a.number()), Some(*a));
            assert!(Input::ALL[i + 1..].iter().all(|b| a.path() != b.path()));
        }
        assert_eq!(Input::hdmi(0), None);
        assert_eq!(Input::hdmi(6), None);
        assert_eq!(Input(3).to_string(), "HDMI-3");
        assert_eq!(Input(3).id(), "hdmi3");
        assert!(!Input::ALL.contains(&Input::CAST));
        assert_eq!(Input::CAST.path(), Path::Inside);
        assert_eq!(Input::APP.path(), Path::Inside);
        assert_eq!(Input::CAST.id(), "chromecast");
        assert_eq!(Input::at(0), Input::hdmi(1));
        assert_eq!(Input::at(5), Some(Input::CAST));
        assert_eq!([-1, 6].map(Input::at), [None; 2]);
    }
}
