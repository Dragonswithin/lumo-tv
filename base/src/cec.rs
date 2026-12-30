// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV and the devices at its sockets say to each other over HDMI (HDMI-CEC).
//!
//! All sockets share one slow wire. A message on it has a sender, a receiver, a code and
//! a few more bytes, and takes up to 0.4 seconds. Every device has an address there: the
//! TV is 0 and a sound bar is 5. It also has a place, which is the way to it through the
//! sockets: 1.0.0.0 is on HDMI-1 itself, and 1.2.0.0 on the second socket of a device
//! there.
//!
//! This module has only the words that `sound_bar` and `player` need, by the names and
//! numbers of the HDMI 1.4 standard. The power controller drives the wire, see
//! `controller`. It sends a disturbed message again, and it answers the usual questions to
//! the TV by itself, such as those for its place and its power.
use crate::format::{Format, Formats};
use crate::input::Input;

const TV: u8 = 0;
/// The address of every sound system.
pub const SOUND_BAR: u8 = 5;
/// A message with this one has no single receiver.
pub const EVERYBODY: u8 = 15;

/// Codes of the messages, with their names in the standard.
mod code {
    /// Feature Abort. The code of the refused message and a reason follow.
    pub const REFUSE: u8 = 0x00;
    /// Image View On
    pub const BEGIN: u8 = 0x04;
    /// Text View On, which also asks the TV to close its menus.
    pub const BEGIN_CLEAR: u8 = 0x0d;
    /// Standby
    pub const OFF: u8 = 0x36;
    /// User Control Pressed
    pub const PRESS: u8 = 0x44;
    /// User Control Released
    pub const RELEASE: u8 = 0x45;
    /// Give OSD Name
    pub const ASK_NAME: u8 = 0x46;
    /// Set OSD Name
    pub const NAME: u8 = 0x47;
    /// System Audio Mode Request
    pub const AMPLIFY: u8 = 0x70;
    /// Give Audio Status
    pub const ASK_LEVEL: u8 = 0x71;
    /// Set System Audio Mode
    pub const AMPLIFIES: u8 = 0x72;
    /// Report Audio Status
    pub const LEVEL: u8 = 0x7a;
    /// Give System Audio Mode Status
    pub const ASK_AMPLIFIES: u8 = 0x7d;
    /// System Audio Mode Status
    pub const STILL_AMPLIFIES: u8 = 0x7e;
    /// Routing Change
    pub const ROUTE: u8 = 0x80;
    /// Active Source
    pub const SHOW: u8 = 0x82;
    /// Give Physical Address
    pub const ASK_PLACE: u8 = 0x83;
    /// Report Physical Address
    pub const PLACE: u8 = 0x84;
    /// Set Stream Path
    pub const CALL: u8 = 0x86;
    /// Give Device Power Status
    pub const ASK_POWER: u8 = 0x8f;
    /// Report Power Status
    pub const POWER: u8 = 0x90;
    /// Report Short Audio Descriptor
    pub const FORMATS: u8 = 0xa3;
    /// Request Short Audio Descriptor
    pub const ASK_FORMATS: u8 = 0xa4;
    /// Initiate ARC
    pub const OPEN: u8 = 0xc0;
    /// Report ARC Initiated
    pub const IS_OPEN: u8 = 0xc1;
    /// Report ARC Terminated
    pub const IS_CLOSED: u8 = 0xc2;
    /// Request ARC Initiation
    pub const ASK_OPEN: u8 = 0xc3;
    /// Request ARC Termination
    pub const ASK_CLOSE: u8 = 0xc4;
    /// Terminate ARC
    pub const CLOSE: u8 = 0xc5;
}

/// Invalid operand, a reason of `REFUSE`. For `ASK_FORMATS` it means that the device has none
/// of these formats.
const NONE_OF_THEM: u8 = 3;
/// The rates of a format in `FORMATS` are bits. This one is 48 kHz, which films have.
const FOR_FILMS: u8 = 4;

/// The way to a device, one digit for each socket on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place(u16);

impl Place {
    /// The TV itself, for example its own menu or an app.
    pub const TV: Self = Self(0);

    /// The device that is on a socket of the TV itself.
    pub fn on(input: Input) -> Self {
        if input.is_socket() {
            Self(u16::from(input.number()) << 12)
        } else {
            // Local apps live at the TV, never on a fictitious HDMI port.
            Self::TV
        }
    }

    /// The socket of the TV that leads there.
    pub fn input(self) -> Option<Input> {
        Input::hdmi((self.0 >> 12) as u8)
    }

    /// How many sockets are on the way.
    pub fn depth(self) -> u32 {
        4 - self.0.trailing_zeros().min(16) / 4
    }
}

impl From<[u8; 2]> for Place {
    /// Read a place as it is on the wire.
    fn from(bytes: [u8; 2]) -> Self {
        Self(u16::from_be_bytes(bytes))
    }
}

impl From<Option<Input>> for Place {
    fn from(input: Option<Input>) -> Self {
        input.map_or(Self::TV, Self::on)
    }
}

/// A key on the remote control of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Ok,
    Up,
    Down,
    Left,
    Right,
    Back,
    Digit(u8),
    ChannelUp,
    ChannelDown,
    /// The channel before the present one.
    LastChannel,
    Louder,
    Quieter,
    /// Silent, or not any more.
    Mute,
    Play,
    Stop,
    Pause,
    Rewind,
    Forward,
    /// It only switches on, and does nothing if the device is on.
    On,
}

impl Button {
    /// Its number in the standard.
    fn code(self) -> u8 {
        match self {
            Self::Ok => 0x00,
            Self::Up => 0x01,
            Self::Down => 0x02,
            Self::Left => 0x03,
            Self::Right => 0x04,
            // The standard calls it Exit, and players go back one step with it.
            Self::Back => 0x0d,
            Self::Digit(digit) => 0x20 + digit,
            Self::ChannelUp => 0x30,
            Self::ChannelDown => 0x31,
            Self::LastChannel => 0x32,
            Self::Louder => 0x41,
            Self::Quieter => 0x42,
            Self::Mute => 0x43,
            Self::Play => 0x44,
            Self::Stop => 0x45,
            Self::Pause => 0x46,
            Self::Rewind => 0x48,
            Self::Forward => 0x49,
            Self::On => 0x6d,
        }
    }
}

/// Something that the TV says to a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    /// Where are you?
    AskPlace,
    /// What shall people read as your name?
    AskName,
    /// Are you on?
    AskPower,
    Press(Button),
    Release,
    /// To the sound bar: open the return channel, please. It has the say, so it answers with
    /// `Heard::Open`.
    AskOpen,
    AskClose,
    IsOpen,
    IsClosed,
    /// Be the speakers for what comes from this place, or stop it.
    Amplify(Option<Place>),
    AskLevel,
    /// Which compressed formats can you play?
    AskFormats,
    /// Are you still the speakers?
    AskAmplifies,
    /// The TV shows something else. Everybody hears this.
    Route(Place, Place),
    /// The device in this place shall come out of its standby and send its picture. Everybody
    /// hears this.
    Call(Place),
    /// Go to standby.
    Off,
}

impl Say {
    /// The message for the device with the address `to`, unless everybody hears it anyway.
    pub fn bytes(self, to: u8) -> Vec<u8> {
        let (receiver, code, places) = match self {
            Self::AskPlace => (to, code::ASK_PLACE, vec![]),
            Self::AskName => (to, code::ASK_NAME, vec![]),
            Self::AskPower => (to, code::ASK_POWER, vec![]),
            Self::Press(button) => return vec![TV << 4 | to, code::PRESS, button.code()],
            Self::Release => (to, code::RELEASE, vec![]),
            Self::AskOpen => (to, code::ASK_OPEN, vec![]),
            Self::AskClose => (to, code::ASK_CLOSE, vec![]),
            Self::IsOpen => (to, code::IS_OPEN, vec![]),
            Self::IsClosed => (to, code::IS_CLOSED, vec![]),
            Self::Amplify(place) => (to, code::AMPLIFY, place.into_iter().collect()),
            Self::AskLevel => (to, code::ASK_LEVEL, vec![]),
            Self::AskFormats => {
                let mut bytes = vec![TV << 4 | to, code::ASK_FORMATS];
                bytes.extend(Format::COMPRESSED.map(Format::code));
                return bytes;
            }
            Self::AskAmplifies => (to, code::ASK_AMPLIFIES, vec![]),
            Self::Route(from, to) => (EVERYBODY, code::ROUTE, vec![from, to]),
            Self::Call(place) => (EVERYBODY, code::CALL, vec![place]),
            Self::Off => (to, code::OFF, vec![]),
        };
        let mut bytes = vec![TV << 4 | receiver, code];
        bytes.extend(places.iter().flat_map(|place| place.0.to_be_bytes()));
        bytes
    }
}

/// How loud the sound bar is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    /// 0 to 100, or `None` if the sound bar does not know it.
    pub volume: Option<u8>,
    pub muted: bool,
}

/// Something that a device says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Place(Place),
    /// What the device calls itself, for example "Chromecast". It has at most 14 letters, all
    /// of them in ASCII and none of them a control character.
    Name(String),
    /// It begins to send a picture and wants the TV to be on. `Shows` comes next.
    Begins,
    /// The picture that it sends comes from this place. It says so after `Begins`, and when
    /// the TV has called it with `Say::Call`.
    Shows(Place),
    /// It does not know `Say::Press`, or cannot obey it at the moment.
    RefusesKey,
    /// Whether it is on. It is not while it is still starting.
    Power(bool),
    /// Open the return channel now.
    Open,
    /// Close it now.
    Close,
    /// It has begun or stopped to be the speakers of the TV.
    Amplifies(bool),
    /// The answer to `Say::AskAmplifies`. After a power cut it is `false` without a word
    /// before.
    StillAmplifies(bool),
    Level(Level),
    /// The compressed formats that it can play.
    Formats(Formats),
    /// It goes to standby, and wants everybody else to do so.
    Off,
}

impl Heard {
    /// Read a message: the address of the device that says it, and what it says. `None`
    /// stands for a message to somebody else, and for one that Lumo does not need.
    pub fn read(message: &[u8]) -> Option<(u8, Self)> {
        let [addresses, code, rest @ ..] = message else {
            return None;
        };
        let (from, to) = (addresses >> 4, addresses & 15);
        if ![TV, EVERYBODY].contains(&to) {
            return None;
        }
        let place = |high: &u8, low: &u8| Place::from([*high, *low]);
        let heard = match (*code, rest) {
            (code::PLACE, [high, low, ..]) => Self::Place(place(high, low)),
            (code::NAME, letters) => Self::Name(name(letters)?),
            (code::BEGIN | code::BEGIN_CLEAR, _) => Self::Begins,
            (code::SHOW, [high, low, ..]) => Self::Shows(place(high, low)),
            (code::REFUSE, [code::PRESS, ..]) => Self::RefusesKey,
            (code::POWER, [state, ..]) => Self::Power(*state == 0),
            (code::OPEN, _) => Self::Open,
            (code::CLOSE, _) => Self::Close,
            (code::AMPLIFIES, [on, ..]) => Self::Amplifies(*on == 1),
            (code::STILL_AMPLIFIES, [on, ..]) => Self::StillAmplifies(*on == 1),
            (code::LEVEL, [level, ..]) => Self::Level(Level {
                // The numbers above 100 have no meaning, or stand for an unknown volume.
                volume: Some(level & 0x7f).filter(|volume| *volume <= 100),
                muted: level >> 7 == 1,
            }),
            (code::FORMATS, each) => Self::Formats(formats(each)),
            (code::REFUSE, [code::ASK_FORMATS, NONE_OF_THEM, ..]) => Self::Formats(Formats::NONE),
            (code::OFF, _) => Self::Off,
            _ => return None,
        };
        Some((from, heard))
    }
}

/// The letters of `NAME`, without what some devices fill it up with.
fn name(letters: &[u8]) -> Option<String> {
    let name = str::from_utf8(letters).ok()?.trim_matches(['\0', ' ']);
    let is_fine = !name.is_empty() && name.bytes().all(|letter| matches!(letter, b' '..=b'~'));
    is_fine.then(|| name.into())
}

/// The formats that `FORMATS` names. Each has three bytes: its number, the rates, and how fast
/// the data may come.
fn formats(message: &[u8]) -> Formats {
    let (each, _) = message.as_chunks::<3>();
    let for_films = each.iter().filter(|[_, rates, _]| rates & FOR_FILMS != 0);
    let codes = for_films.map(|[number, ..]| number >> 3 & 15);
    let all = Format::COMPRESSED.into_iter();
    codes
        .filter_map(|code| all.clone().find(|format| format.code() == code))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdmi(number: u8) -> Input {
        Input::hdmi(number).unwrap()
    }

    #[test]
    fn the_tv_speaks_by_the_standard() {
        let place = Place::on(hdmi(3));
        let to_bar = |say: Say| say.bytes(SOUND_BAR);
        assert_eq!(to_bar(Say::Press(Button::Louder)), [0x05, 0x44, 0x41]);
        assert_eq!(to_bar(Say::Release), [0x05, 0x45]);
        assert_eq!(to_bar(Say::Amplify(Some(place))), [0x05, 0x70, 0x30, 0]);
        assert_eq!(to_bar(Say::Amplify(None)), [0x05, 0x70]);
        assert_eq!(Say::Press(Button::Digit(9)).bytes(4), [0x04, 0x44, 0x29]);
        // These two have no single receiver.
        for to in [4, EVERYBODY] {
            let route = Say::Route(Place::TV, place).bytes(to);
            assert_eq!(route, [0x0f, 0x80, 0, 0, 0x30, 0]);
            assert_eq!(Say::Call(place).bytes(to), [0x0f, 0x86, 0x30, 0]);
        }
    }

    #[test]
    fn the_tv_hears_what_is_for_it_and_from_whom() {
        let place = Place::on(Input::HDMI_1);
        for from in [4, 5] {
            let addresses = from << 4 | 15;
            let heard = Heard::read(&[addresses, 0x84, 0x10, 0, from]);
            assert_eq!(heard, Some((from, Heard::Place(place))));
            let heard = Heard::read(&[addresses, 0x82, 0x10, 0]);
            assert_eq!(heard, Some((from, Heard::Shows(place))));
        }
        for code in [0x04, 0x0d] {
            assert_eq!(Heard::read(&[0x40, code]), Some((4, Heard::Begins)));
        }
        assert_eq!(Heard::read(&[0x54, 0xc0]), None, "it is for a player");
        assert_eq!(Heard::read(&[0x50, 0xc0]), Some((5, Heard::Open)));
        let refuses = Some((4, Heard::RefusesKey));
        assert_eq!(Heard::read(&[0x40, 0x00, 0x44, 0]), refuses);
        assert_eq!(Heard::read(&[0x40, 0x00, 0x8f, 0]), None, "of a question");
        // Nothing, a question if anybody is there, and a message that ends too early.
        for short in [&[][..], &[0x50], &[0x50, 0x7a], &[0x5f, 0x84, 0x10]] {
            assert_eq!(Heard::read(short), None, "{short:x?}");
        }
    }

    #[test]
    fn a_device_has_a_name_that_people_can_read() {
        assert_eq!(Say::AskName.bytes(4), [0x04, 0x46]);
        let name = |letters: &[u8]| match Heard::read(&[&[0x40, 0x47], letters].concat()) {
            Some((4, Heard::Name(name))) => Some(name),
            None => None,
            other => panic!("{other:?}"),
        };
        assert_eq!(name(b"Chromecast").unwrap(), "Chromecast");
        assert_eq!(name(b" Disc Player\0\0").unwrap(), "Disc Player");
        for bad in [
            &b""[..],
            b"\0\0",
            b"  ",
            b"a\nb",
            b"\x1b[2J",
            &[0xe4, 0x62],
            "\u{e4}".as_bytes(),
        ] {
            assert_eq!(name(bad), None, "{bad:x?}");
        }
    }

    #[test]
    fn a_place_tells_the_way() {
        for (place, input, depth) in [
            (0x0000, None, 0),
            (0x1000, Some(hdmi(1)), 1),
            (0x5000, Some(hdmi(5)), 1),
            (0x1200, Some(hdmi(1)), 2),
            (0x1201, Some(hdmi(1)), 4),
            // Nobody knows the way.
            (0xffff, None, 4),
        ] {
            let place = Place(place);
            assert_eq!((place.input(), place.depth()), (input, depth), "{place:x?}");
        }
    }

    #[test]
    fn the_sound_bar_names_the_formats_that_it_can_play() {
        assert_eq!(Say::AskFormats.bytes(SOUND_BAR), [0x05, 0xa4, 2, 10, 7]);
        let formats = |message: &[u8]| match Heard::read(message) {
            Some((SOUND_BAR, Heard::Formats(formats))) => Some(formats.to_string()),
            None => None,
            other => panic!("{other:?}"),
        };
        // Stereo, and Dolby Digital with six channels at up to 48 kHz and 640 kbit/s.
        let message = [0x50, 0xa3, 0x09, 7, 7, 0x15, 7, 80];
        assert_eq!(formats(&message).unwrap(), "stereo, Dolby Digital");
        // DTS only at 44.1 kHz, Dolby Digital Plus, and a piece that is cut off.
        let message = [0x50, 0xa3, 0x3d, 2, 192, 0x57, 4, 3, 0x15, 7];
        assert_eq!(formats(&message).unwrap(), "stereo, Dolby Digital Plus");
        // It has none of them, or does not know the question, which says nothing.
        assert_eq!(formats(&[0x50, 0, 0xa4, 3]).unwrap(), "stereo");
        assert_eq!(formats(&[0x50, 0, 0xa4, 0]), None);
        assert_eq!(formats(&[0x50, 0, 0x71, 3]), None);
    }

    #[test]
    fn the_level_has_a_volume_a_mute_and_an_unknown_value() {
        let level = |byte| match Heard::read(&[0x50, 0x7a, byte]) {
            Some((SOUND_BAR, Heard::Level(level))) => (level.volume, level.muted),
            other => panic!("{other:?}"),
        };
        assert_eq!(level(0x16), (Some(22), false));
        assert_eq!(level(0x96), (Some(22), true));
        assert_eq!(level(100), (Some(100), false));
        assert_eq!(level(0x7f), (None, false));
    }
}
