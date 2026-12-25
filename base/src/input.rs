// SPDX-License-Identifier: GPL-2.0-or-later
//! The sockets that a picture can come from.
//!
//! Everything that differs between them is here, so that no other module has to know
//! that HDMI-5 ends at another chip or in which order the board connects the others.

/// How a picture reaches the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// Through the main chip, with the number that the picture processor has for the
    /// socket.
    Chip(u32),
    /// Straight into the frame converter.
    Converter,
}

/// An HDMI socket by the number on the back of the TV, 1 to 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Input(u8);

impl Input {
    /// The one with the `retimer`.
    pub const HDMI_1: Self = Self(1);
    pub const ALL: [Self; 5] = [Self(1), Self(2), Self(3), Self(4), Self(5)];

    pub fn hdmi(number: u8) -> Option<Self> {
        (1..=5).contains(&number).then_some(Self(number))
    }

    /// The processor's number for the first channel of its receiver.
    pub const FIRST_SOURCE: u32 = 0x20;

    /// Whether a person can choose between the two cards of the socket, see `edid`. The TV's
    /// network interface has this for these two only.
    pub fn has_full_color(self) -> bool {
        matches!(self.0, 1 | 5)
    }

    /// The number on the back of the TV.
    pub fn number(self) -> u8 {
        self.0
    }

    pub fn path(self) -> Path {
        // The board connects the receiver's channels to HDMI-2, 3, 1 and 4.
        match self.0 {
            1 => Path::Chip(0x22),
            2 => Path::Chip(0x20),
            3 => Path::Chip(0x21),
            4 => Path::Chip(0x23),
            _ => Path::Converter,
        }
    }
}

/// The name that Lumo Remote shows, too.
impl std::fmt::Display for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "HDMI-{}", self.0)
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
    }
}
