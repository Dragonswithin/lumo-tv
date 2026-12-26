// SPDX-License-Identifier: GPL-2.0-or-later
//! The plan by which the audio processor is wired.
//!
//! The audio processor is a box of blocks: sockets, volumes, delay lines, outputs. Its
//! firmware knows the blocks but not the TV around them, and it refuses every order
//! until it has a plan. A plan names the fixed wires, the first settings, the switches,
//! the outputs and the ways that can be chosen later by number.
//!
//! Lumo's plan is small. All sound goes from its socket to the main processor, which
//! plays it twice: once with the effects for the speakers, and once without them for the
//! devices at the optical and the analog socket. From there a chain of blocks leads to
//! each output. The only switch chooses the socket.
//!
//! It also chooses what the optical socket sends, because compressed sound can only go out as
//! it arrived if it goes past the blocks: Dolby Digital from the main processor, and every
//! format straight from the socket. The return channel to a sound bar carries the same signal
//! as the optical socket.
//!
//! `plan` writes this down in the firmware's form: words, lowest byte first, in nested pieces.
//! Each piece starts with four letters and its size, and a position in it counts from its own
//! start.
use crate::format::Format;
use crate::input::{Input, Path};

/// A pin of a block: the numbers of both.
type Pin = (u32, u32);

/// What the picture processor takes out of the signal of HDMI-1 to HDMI-4.
const FROM_CHIP: u32 = 0x9600;
/// What the frame converter takes out of the signal of HDMI-5.
const FROM_CONVERTER: u32 = 0x9701;
/// To the main processor, and back from it with the effects and without them.
const RECORDED: u32 = 0x9500;
const PLAYED: u32 = 0x9400;
const PLAIN: u32 = 0x9401;
/// The receiver for compressed sound that the main processor hands on as it arrived.
const HANDED_ON: u32 = 0x9700;
/// Volumes have one block for each side, and the speakers have one more for both.
const SPEAKER_VOLUME: [u32; 2] = [0x9002, 0x9003];
const SPEAKERS_VOLUME: u32 = 0x9000;
const OPTICAL_VOLUME: [u32; 2] = [0x9009, 0x900a];
const ANALOG_VOLUME: [u32; 2] = [0x9005, 0x9006];
const SPEAKER_DELAY: u32 = 0x8d00;
const OPTICAL_DELAY: u32 = 0x8d01;
const ANALOG_DELAY: u32 = 0x8d02;
const SPEAKER_OUT: u32 = 0x9a00;
const OPTICAL_OUT: u32 = 0x9800;
const ANALOG_OUT: u32 = 0x9b00;

const WIRES: [(Pin, Pin); 16] = [
    ((PLAYED, 0), (SPEAKER_VOLUME[0], 0)),
    ((PLAYED, 1), (SPEAKER_VOLUME[1], 0)),
    ((SPEAKER_VOLUME[0], 0), (SPEAKER_DELAY, 0)),
    ((SPEAKER_VOLUME[1], 0), (SPEAKER_DELAY, 1)),
    ((SPEAKER_DELAY, 0), (SPEAKER_OUT, 0)),
    ((SPEAKER_DELAY, 1), (SPEAKER_OUT, 1)),
    ((PLAIN, 0), (OPTICAL_VOLUME[0], 0)),
    ((PLAIN, 1), (OPTICAL_VOLUME[1], 0)),
    ((OPTICAL_VOLUME[0], 0), (OPTICAL_DELAY, 0)),
    ((OPTICAL_VOLUME[1], 0), (OPTICAL_DELAY, 1)),
    ((PLAIN, 0), (ANALOG_VOLUME[0], 0)),
    ((PLAIN, 1), (ANALOG_VOLUME[1], 0)),
    ((ANALOG_VOLUME[0], 0), (ANALOG_DELAY, 0)),
    ((ANALOG_VOLUME[1], 0), (ANALOG_DELAY, 1)),
    ((ANALOG_DELAY, 0), (ANALOG_OUT, 0)),
    ((ANALOG_DELAY, 1), (ANALOG_OUT, 1)),
];

/// Functions for the settings of a block, each with the block and a value.
mod setting {
    /// How strongly a block takes its sound in.
    pub const LEVEL: u32 = 0x0001;
    /// Quarter decibels.
    pub const VOLUME: u32 = 0x0102;
    pub const ON: u32 = 0x0a01;
    /// The digital line that a receiver takes its sound from.
    pub const RECEIVER_LINE: u32 = 0x0f01;
    /// What the optical socket sends: `WIRED`, or a digital line past the audio processor.
    pub const OPTICAL_LINE: u32 = 0x1001;
    /// What the optical socket says about its sound.
    pub const OPTICAL_STATUS: u32 = 0x1002;
    /// The form of the digital line from the picture processor.
    pub const IN_FORM: u32 = 0x1101;
    /// The form of the digital line to the amplifier: the one that `amplifier` expects.
    pub const SPEAKER_FORM: u32 = 0x1201;
}

/// Values for `OPTICAL_LINE` and `RECEIVER_LINE`.
mod line {
    /// The plain sound that the socket is wired to.
    pub const WIRED: u32 = 3;
    pub const FROM_CONVERTER: u32 = 4;
    pub const FROM_MAIN: u32 = 6;
    pub const FROM_CHIP: u32 = 11;
}

/// Values for `OPTICAL_STATUS`. The second sets two bits. That they stand for compressed sound
/// is only known from their use.
const IS_PLAIN: u32 = 0;
const IS_COMPRESSED: u32 = 0x0c00_0000;

/// What the firmware does not set by itself when the TV starts.
///
/// The volumes and the status would be right without a setting in the emulator, where
/// every register begins with 0. The real chip may begin with something else.
const SETTINGS: [&[u32]; 13] = [
    &[setting::ON, FROM_CONVERTER],
    &[setting::ON, SPEAKER_OUT],
    &[setting::ON, OPTICAL_OUT],
    // Clocks and bits of two lines on the board. The chips at both ends have to agree.
    &[setting::IN_FORM, FROM_CHIP, 0x0180_0000],
    &[setting::SPEAKER_FORM, SPEAKER_OUT, 0x3000_2440],
    // 8 stands for this block, and 0x20 leaves the sound as it is.
    &[setting::LEVEL, PLAYED, 8, 0x20],
    &[setting::VOLUME, SPEAKERS_VOLUME, 0],
    &[setting::VOLUME, SPEAKER_VOLUME[0], 0],
    &[setting::VOLUME, SPEAKER_VOLUME[1], 0],
    &[setting::VOLUME, OPTICAL_VOLUME[0], 0],
    &[setting::VOLUME, OPTICAL_VOLUME[1], 0],
    &[setting::VOLUME, ANALOG_VOLUME[0], 0],
    &[setting::VOLUME, ANALOG_VOLUME[1], 0],
];

/// The switch in front of the main processor and of the optical socket. An input's place in
/// the list is its number, and the same goes for the outputs.
const SWITCH: u32 = 1;
const SWITCH_IN: [Pin; 8] = [
    (FROM_CHIP, 0),
    (FROM_CHIP, 1),
    (FROM_CONVERTER, 0),
    (FROM_CONVERTER, 1),
    (OPTICAL_DELAY, 0),
    (OPTICAL_DELAY, 1),
    (HANDED_ON, 0),
    (HANDED_ON, 1),
];
const SWITCH_OUT: [Pin; 4] = [
    (RECORDED, 0),
    (RECORDED, 1),
    (OPTICAL_OUT, 0),
    (OPTICAL_OUT, 1),
];

/// The outputs, in the order of their numbers. The firmware does not look at the names in a
/// plan.
const OUTPUTS: [(&str, u32); 3] = [
    ("speakers", SPEAKER_OUT),
    ("optical", OPTICAL_OUT),
    ("analog", ANALOG_OUT),
];

/// A way to an output, chosen by its number. For the speakers and the analog socket it begins
/// at an HDMI socket and leads through the main processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Way {
    ChipToSpeakers = 1,
    /// The optical socket sends the plain sound that the main processor plays.
    PlayedToOptical = 2,
    ConverterToSpeakers = 3,
    /// It sends the Dolby Digital that the main processor hands on.
    HandedOnToOptical = 4,
    ChipToAnalog = 5,
    ConverterToAnalog = 6,
    /// It sends what arrives, whatever that is.
    ChipToOptical = 7,
    ConverterToOptical = 8,
}

impl Way {
    pub fn all() -> [Self; WAYS.len()] {
        WAYS.map(|(way, ..)| way)
    }
}

/// A digital line that also says whether its sound is plain or compressed. The audio
/// processor looks at one of them at a time, whatever its wires are connected to. The
/// numbers are its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Line {
    FromConverter = 1,
    FromChip = 7,
}

/// The ways that belong together, one to each output, and the line that tells what arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ways {
    pub speakers: Way,
    pub optical: Way,
    pub analog: Way,
    pub line: Line,
}

impl Ways {
    pub fn all(self) -> [Way; 3] {
        [self.speakers, self.optical, self.analog]
    }

    /// The ways from an input. HDMI-1 to HDMI-4 share theirs, because the picture
    /// processor only passes on the sound of the socket that it shows. For `Path::Inside` it
    /// shows none, so nothing arrives there.
    pub fn from(input: Input) -> Self {
        match input.path() {
            Path::Chip(_) | Path::Inside => Self {
                speakers: Way::ChipToSpeakers,
                optical: Way::PlayedToOptical,
                analog: Way::ChipToAnalog,
                line: Line::FromChip,
            },
            Path::Converter => Self {
                speakers: Way::ConverterToSpeakers,
                optical: Way::PlayedToOptical,
                analog: Way::ConverterToAnalog,
                line: Line::FromConverter,
            },
        }
    }

    /// The way on which this format reaches the optical socket as it arrived. The main
    /// processor hands on only Dolby Digital. That has a delay, which the way straight from
    /// the socket has not.
    pub fn untouched(self, format: Format) -> Way {
        match (format, self.line) {
            (Format::Stereo, _) => Way::PlayedToOptical,
            (Format::DolbyDigital, _) => Way::HandedOnToOptical,
            (_, Line::FromChip) => Way::ChipToOptical,
            (_, Line::FromConverter) => Way::ConverterToOptical,
        }
    }
}

/// Each way with its output, and the first of its two inputs and of its two outputs at the
/// switch.
const WAYS: [(Way, u32, [u32; 2]); 8] = [
    (Way::ChipToSpeakers, 0, [0, 0]),
    (Way::PlayedToOptical, 1, [4, 2]),
    (Way::ConverterToSpeakers, 0, [2, 0]),
    (Way::HandedOnToOptical, 1, [6, 2]),
    (Way::ChipToAnalog, 2, [0, 0]),
    (Way::ConverterToAnalog, 2, [2, 0]),
    (Way::ChipToOptical, 1, [0, 2]),
    (Way::ConverterToOptical, 1, [2, 2]),
];

/// What has to be set for a way before its wires are connected.
fn settings(way: Way) -> Vec<[u32; 3]> {
    let (line, status) = match way {
        Way::PlayedToOptical => (line::WIRED, IS_PLAIN),
        Way::HandedOnToOptical => (line::FROM_MAIN, IS_COMPRESSED),
        Way::ChipToOptical => (line::FROM_CHIP, IS_COMPRESSED),
        Way::ConverterToOptical => (line::FROM_CONVERTER, IS_COMPRESSED),
        _ => return Vec::new(),
    };
    let mut settings = vec![
        [setting::OPTICAL_LINE, OPTICAL_OUT, line],
        [setting::OPTICAL_STATUS, OPTICAL_OUT, status],
    ];
    if way == Way::HandedOnToOptical {
        settings.push([setting::RECEIVER_LINE, HANDED_ON, line]);
    }
    settings
}

/// The number of this plan. Raise it with every change of the plan: the processor keeps
/// an older one until the TV starts again, and `NUMBER` tells them apart.
pub const NUMBER: u32 = 4;

/// The whole plan.
pub fn plan() -> Vec<u32> {
    let wiring = {
        let mut parts = vec![first_settings()];
        parts.push(switch());
        group(b"GRAF", &[0, parts.len() as u32 - 1], &parts)
    };
    let parts = [
        // Tables of sound effects. Lumo has none.
        group(b"DPST", &[0, 0, 0], &[]),
        wiring,
        group(b"DCDR", &[OUTPUTS.len() as u32], &OUTPUTS.map(output)),
        group(b"PHDR", &[WAYS.len() as u32], &WAYS.map(way)),
        // Programs for effects, and tables for them.
        group(b"MSPD", &[0], &[]),
        group(b"USRD", &[0], &[]),
    ];
    let head = [
        word(b"TRID"),
        word(b"_AUD"),
        word(b"UXL\0"),
        2,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let mut plan = head.to_vec();
    for (i, part) in parts.iter().enumerate() {
        plan[5 + i] = bytes(&plan);
        plan.extend(part);
    }
    // The firmware keeps the last two words and tells them when asked.
    plan.extend([NUMBER, 0]);
    plan[4] = bytes(&plan);
    plan
}

const fn word(letters: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*letters)
}

fn bytes(words: &[u32]) -> u32 {
    words.len() as u32 * 4
}

/// A piece that holds others: letters, size, `head`, the places of the parts, the parts.
fn group(letters: &[u8; 4], head: &[u32], parts: &[Vec<u32>]) -> Vec<u32> {
    let mut piece = vec![word(letters), 0];
    piece.extend(head);
    let places = piece.len();
    piece.resize(places + parts.len(), 0);
    for (i, part) in parts.iter().enumerate() {
        piece[places + i] = bytes(&piece);
        piece.extend(part);
    }
    piece[1] = bytes(&piece);
    piece
}

/// Five words with a name.
fn name(text: &str) -> [u32; 5] {
    let mut letters = [0; 20];
    letters[..text.len()].copy_from_slice(text.as_bytes());
    std::array::from_fn(|i| u32::from_le_bytes(letters[i * 4..][..4].try_into().unwrap()))
}

fn first_settings() -> Vec<u32> {
    let mut piece = vec![
        word(b"PRST"),
        0,
        WIRES.len() as u32,
        0,
        SETTINGS.len() as u32,
    ];
    let places = piece.len();
    piece.resize(places + SETTINGS.len(), 0);
    piece[3] = bytes(&piece);
    for ((from, from_pin), (to, to_pin)) in WIRES {
        piece.extend([1, from, from_pin, to, to_pin]);
    }
    for (i, setting) in SETTINGS.iter().enumerate() {
        piece[places + i] = bytes(&piece);
        piece.extend(action(setting));
    }
    piece[1] = bytes(&piece);
    piece
}

/// A function with its values. The 0 says that it runs before the wires are connected.
fn action(setting: &[u32]) -> Vec<u32> {
    let mut piece = vec![0, setting[0], setting.len() as u32 - 1];
    piece.extend(&setting[1..]);
    piece
}

fn switch() -> Vec<u32> {
    let mut piece = vec![word(b"MUX_")];
    piece.extend(name("socket"));
    piece.extend([
        0,
        SWITCH,
        SWITCH_IN.len() as u32,
        0,
        SWITCH_OUT.len() as u32,
        0,
    ]);
    for (place, pins) in [(9, &SWITCH_IN[..]), (11, &SWITCH_OUT[..])] {
        piece[place] = bytes(&piece);
        for (number, (block, pin)) in pins.iter().enumerate() {
            piece.extend([0, 0, 0, 0, number as u32, 1, *block, *pin]);
        }
    }
    piece[6] = bytes(&piece);
    piece
}

fn output((text, block): (&str, u32)) -> Vec<u32> {
    let mut piece = vec![word(b"DVCE")];
    piece.extend(name(text));
    piece.extend([2, block, 0, 0, block, 1, 1]);
    piece
}

fn way((way, output, [from, to]): (Way, u32, [u32; 2])) -> Vec<u32> {
    let settings = settings(way);
    let mut piece = vec![word(b"PATH")];
    piece.extend(name("way"));
    piece.extend([0, way as u32, output, 2, 0, settings.len() as u32]);
    let places = piece.len();
    piece.resize(places + settings.len(), 0);
    piece[10] = bytes(&piece);
    piece.extend([SWITCH, from, to, SWITCH, from + 1, to + 1]);
    for (i, setting) in settings.iter().enumerate() {
        piece[places + i] = bytes(&piece);
        piece.extend(action(setting));
    }
    piece[6] = bytes(&piece);
    piece
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part at this place of a piece, by its four letters.
    fn at<'a>(piece: &'a [u32], place: u32, letters: &[u8; 4]) -> &'a [u32] {
        assert_eq!(place % 4, 0);
        let part = &piece[place as usize / 4..];
        assert_eq!(part[0], word(letters));
        part
    }

    #[test]
    fn the_plan_has_every_part_where_it_says() {
        let plan = plan();
        assert_eq!(plan[..3], [word(b"TRID"), word(b"_AUD"), word(b"UXL\0")]);
        assert_eq!(plan[4], bytes(&plan));
        let marks = [b"DPST", b"GRAF", b"DCDR", b"PHDR", b"MSPD", b"USRD"];
        let mut end = 13 * 4;
        for (i, mark) in marks.into_iter().enumerate() {
            // Each part follows the one before it.
            assert_eq!(plan[5 + i], end);
            end += at(&plan, plan[5 + i], mark)[1];
        }
        assert_eq!(end + 8, bytes(&plan));
    }

    #[test]
    fn a_way_sets_the_switch_and_names_its_output() {
        let plan = plan();
        let ways = at(&plan, plan[8], b"PHDR");
        assert_eq!(ways[2], 8);
        let way = |place: usize| at(ways, ways[3 + place], b"PATH");
        let switch = |way: &[u32]| way[way[10] as usize / 4..][..6].to_vec();
        let speakers = way(2);
        assert_eq!(speakers[7], Way::ConverterToSpeakers as u32);
        assert_eq!((speakers[8], speakers[9], speakers[11]), (0, 2, 0));
        assert_eq!(switch(speakers), [SWITCH, 2, 0, SWITCH, 3, 1]);
        // This one also has settings, and the last of them ends the piece.
        let optical = way(3);
        assert_eq!(optical[7..10], [Way::HandedOnToOptical as u32, 1, 2]);
        assert_eq!(switch(optical), [SWITCH, 6, 2, SWITCH, 7, 3]);
        let settings = optical[12..][..optical[11] as usize].iter();
        let settings: Vec<_> = settings
            .map(|place| &optical[*place as usize / 4..][..5])
            .collect();
        let expected = [
            [0, 0x1001, 2, OPTICAL_OUT, 6],
            [0, 0x1002, 2, OPTICAL_OUT, IS_COMPRESSED],
            [0, 0x0f01, 2, HANDED_ON, 6],
        ];
        assert_eq!(settings, expected);
        assert_eq!(optical[6], optical[14] + 5 * 4);
        let outputs = at(&plan, plan[7], b"DCDR");
        let speakers = at(outputs, outputs[3], b"DVCE");
        assert_eq!(
            speakers[6..],
            *[&[2, 0x9a00, 0, 0, 0x9a00, 1, 1], &speakers[13..]].concat()
        );
    }

    #[test]
    fn compressed_sound_has_a_way_of_its_own_to_the_optical_socket() {
        let [chip, converter] = [Input::HDMI_1, Input::hdmi(5).unwrap()].map(Ways::from);
        for ways in [chip, converter] {
            assert_eq!(ways.untouched(Format::Stereo), ways.optical);
            let dolby = ways.untouched(Format::DolbyDigital);
            assert_eq!(dolby, Way::HandedOnToOptical);
        }
        for format in [Format::DolbyDigitalPlus, Format::Dts] {
            assert_eq!(chip.untouched(format), Way::ChipToOptical);
            assert_eq!(converter.untouched(format), Way::ConverterToOptical);
        }
    }

    #[test]
    fn the_switch_leads_each_socket_to_the_main_processor() {
        let plan = plan();
        let wiring = at(&plan, plan[6], b"GRAF");
        assert_eq!(wiring[2..4], [0, 1]);
        let switch = at(wiring, wiring[5], b"MUX_");
        let pins = |list: usize| -> Vec<Pin> {
            let pins = switch[switch[list + 1] as usize / 4..].chunks(8);
            pins.take(switch[list] as usize)
                .map(|pin| (pin[6], pin[7]))
                .collect()
        };
        assert_eq!(pins(8), SWITCH_IN);
        assert_eq!(pins(10), SWITCH_OUT);
    }

    #[test]
    fn a_socket_is_judged_by_the_line_that_its_sound_comes_from() {
        for input in Input::ALL {
            let ways = Ways::from(input);
            let from_chip = ways.speakers == Way::ChipToSpeakers;
            assert_eq!(ways.line == Line::FromChip, from_chip, "{input:?}");
        }
    }

    #[test]
    fn every_block_in_a_chain_is_wired_from_both_sides() {
        let plan = plan();
        let wiring = at(&plan, plan[6], b"GRAF");
        let first = at(wiring, wiring[4], b"PRST");
        let wires: Vec<_> = first[first[3] as usize / 4..]
            .chunks(5)
            .take(first[2] as usize)
            .collect();
        // From an output, every pin leads back to what the main processor plays. Only the
        // speakers have the effects. The optical socket is behind the switch.
        for last in [SPEAKER_OUT, OPTICAL_DELAY, ANALOG_OUT] {
            let source = if last == SPEAKER_OUT { PLAYED } else { PLAIN };
            for side in 0..2 {
                let mut pin = (last, side);
                while pin.0 != source {
                    let wire = wires.iter().find(|wire| (wire[3], wire[4]) == pin);
                    let wire = wire.expect("a pin without a wire");
                    pin = (wire[1], if wire[3] == wire[1] { pin.1 } else { wire[2] });
                    let volumes = [SPEAKER_VOLUME, OPTICAL_VOLUME, ANALOG_VOLUME];
                    if volumes.as_flattened().contains(&pin.0) {
                        pin.1 = 0;
                    }
                }
                assert_eq!(pin.1, side);
            }
        }
        let settings = first[4] as usize;
        for place in &first[5..5 + settings] {
            let action = &first[*place as usize / 4..];
            assert!(action[0] == 0 && (1..=3).contains(&action[2]));
        }
    }
}
