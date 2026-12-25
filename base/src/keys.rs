// SPDX-License-Identifier: GPL-2.0-or-later
//! The keys that the power controller or another program reports, by the names of what
//! they do.
//!
//! The four buttons on the back of the TV have numbers of their own. Power does there
//! what it does on a remote control. The other three are a `Button`, because they also
//! have to move through a menu when nobody has a remote control.
//!
//! The TV comes with a small remote control that has no arrows, no OK and no Menu. Its keys
//! are Power, Input, Link, the size of the picture, the volume, the channels, Play and
//! Pause in one, Mute and the picture mode. What they mean while something is open on the
//! screen is in `Tv::meaning`.
use crate::input::Input;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Off if the TV is on. While it is off, the controller turns it on by itself.
    Power,
    /// Only for one of the two, so that it does not matter whether the TV is on already.
    On,
    Off,
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    Exit,
    Menu,
    Home,
    /// Opens the choice of the input.
    Input,
    /// Chooses an input at once.
    Socket(Input),
    Louder,
    Quieter,
    Mute,
    /// Mute, held for a few seconds: only the sound stays.
    Listen,
    Info,
    Sleep,
    PictureMode,
    /// The size of the picture.
    Size,
    /// Shows how to pair a phone.
    Link,
    ChannelUp,
    ChannelDown,
    /// Goes back to the channel before, or to the input before.
    Last,
    Play,
    Pause,
    /// One key for both.
    PlayPause,
    Stop,
    Rewind,
    Forward,
    Digit(u8),
    /// A button on the TV itself.
    Button(Button),
}

/// Those with a word of their own. The sockets and the digits have a number.
const NAMES: [(&str, Key); 31] = [
    ("power", Key::Power),
    ("on", Key::On),
    ("off", Key::Off),
    ("up", Key::Up),
    ("down", Key::Down),
    ("left", Key::Left),
    ("right", Key::Right),
    ("ok", Key::Ok),
    ("back", Key::Back),
    ("exit", Key::Exit),
    ("menu", Key::Menu),
    ("home", Key::Home),
    ("input", Key::Input),
    ("louder", Key::Louder),
    ("quieter", Key::Quieter),
    ("mute", Key::Mute),
    ("listen", Key::Listen),
    ("info", Key::Info),
    ("sleep", Key::Sleep),
    ("picture_mode", Key::PictureMode),
    ("size", Key::Size),
    ("link", Key::Link),
    ("channel_up", Key::ChannelUp),
    ("channel_down", Key::ChannelDown),
    ("last", Key::Last),
    ("play", Key::Play),
    ("pause", Key::Pause),
    ("play_pause", Key::PlayPause),
    ("stop", Key::Stop),
    ("rewind", Key::Rewind),
    ("forward", Key::Forward),
];

/// The buttons on the back of the TV, except for Power.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Input,
    Louder,
    Quieter,
}

impl Key {
    /// The key with this number, unless Lumo has no use for it.
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0x01..=0x09 => Self::Digit(code),
            0x0a => Self::Digit(0),
            0x0b | 0x7c => Self::Power,
            0x0c => Self::Input,
            0x0d => Self::Up,
            0x0e => Self::Down,
            0x0f => Self::Left,
            0x10 => Self::Right,
            0x11 => Self::Ok,
            0x12 => Self::Exit,
            0x13 => Self::Back,
            0x14 => Self::Menu,
            0x1b => Self::ChannelUp,
            0x1c => Self::ChannelDown,
            0x1d => Self::Louder,
            0x1e => Self::Quieter,
            0x1f => Self::Mute,
            0x20 => Self::Size,
            0x21 => Self::PictureMode,
            0x23 | 0xb5 => Self::Home,
            0x24 => Self::Last,
            0x25 => Self::Info,
            0x46 => Self::Rewind,
            0x47 => Self::Forward,
            // Pause. The small remote control has a single key for both, which sends this. Where
            // Play has its own, this one still does what it says as long as the TV is right
            // about whether the device plays, and otherwise with the second press.
            0x48 => Self::PlayPause,
            0x49 => Self::Play,
            0x4a => Self::Stop,
            0x4c => Self::Link,
            0x51 => Self::Button(Button::Input),
            0x53 => Self::Button(Button::Louder),
            0x54 => Self::Button(Button::Quieter),
            0x7e => Self::Listen,
            0xaa..=0xae => Self::Socket(Input::hdmi(code - 0xa9)?),
            0xba => Self::Sleep,
            _ => return None,
        })
    }

    /// The key with this name, for programs that press one.
    pub fn named(name: &str) -> Option<Self> {
        let known = NAMES.iter().find(|(known, _)| *known == name);
        known.map(|(_, key)| *key).or_else(|| {
            let number = |text: &str| text.parse().ok().filter(|_| text.len() == 1);
            match name.strip_prefix("hdmi") {
                Some(socket) => Input::hdmi(number(socket)?).map(Self::Socket),
                None => number(name).map(Self::Digit),
            }
        })
    }

    /// Whether holding the key means pressing it again and again.
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::Up
                | Self::Down
                | Self::Left
                | Self::Right
                | Self::Louder
                | Self::Quieter
                | Self::ChannelUp
                | Self::ChannelDown
                | Self::Rewind
                | Self::Forward
                | Self::Button(Button::Louder | Button::Quieter)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_socket_has_its_key() {
        for (code, input) in (0xaa..).zip(Input::ALL) {
            assert_eq!(Key::from_code(code), Some(Key::Socket(input)));
        }
        assert_eq!(Key::from_code(0xaf), None);
        assert_eq!(Key::from_code(0), None);
    }

    #[test]
    fn a_program_can_press_every_key_of_the_remote_control() {
        let names = NAMES.iter().map(|(name, _)| (*name).to_owned());
        let sockets = Input::ALL.map(|input| format!("hdmi{}", input.number()));
        let digits = (0..=9).map(|digit: u8| digit.to_string());
        let names: Vec<_> = names.chain(sockets).chain(digits).collect();
        let keys: Vec<_> = names.iter().filter_map(|name| Key::named(name)).collect();
        assert_eq!(keys.len(), names.len());
        for (i, key) in keys.iter().enumerate() {
            assert!(!keys[i + 1..].contains(key), "{key:?} has two names");
        }
        for key in (0..=255).filter_map(Key::from_code) {
            let on_tv = matches!(key, Key::Button(_));
            assert!(on_tv || keys.contains(&key), "{key:?}");
        }
        for name in [
            "", "Up", "hdmi", "hdmi0", "hdmi6", "hdmi11", "10", "+1", "nothing",
        ] {
            assert_eq!(Key::named(name), None, "{name}");
        }
    }

    #[test]
    fn only_few_keys_have_two_numbers() {
        let keys: Vec<_> = (0..=255).filter_map(Key::from_code).collect();
        for key in &keys {
            let times = keys.iter().filter(|other| *other == key).count();
            let twice = matches!(key, Key::Power | Key::Home);
            assert_eq!(times, if twice { 2 } else { 1 }, "{key:?}");
        }
    }
}
