// SPDX-License-Identifier: GPL-2.0-or-later
//! What each HDMI socket tells a connected device about this TV.
//!
//! A device reads 256 bytes from the socket (EDID, by VESA and CTA-861) before it sends
//! a picture. The first half has the size of the screen and the favorite timings, the
//! second one lists everything else that the socket takes. This module only builds
//! those bytes. The power controller serves them on HDMI-1 to HDMI-4 and the frame
//! converter on HDMI-5.
//!
//! A socket must not promise more than Lumo can show and play at the time. Every socket has
//! two cards. The careful one stops at 300 MHz, which every cable for 4K can carry. The one with
//! full color promises what the socket really takes: 600 MHz on HDMI-1, and 375 MHz on the others.
//! Both promise 10 and 12 bits per color. A cable only feels the clock, and more bits need a faster
//! one, so the limit of the card counts for them as well.
//!
//! Both promise HDR pictures on HDMI-1 to HDMI-4, whose pictures pass through the chip that
//! understands them. The careful card has enough room for a film in 4K: with half of the
//! colors (4:2:2), 12 bits fit into the space of 8. In 1080p at 60 Hz it has room for 12 bits with
//! all colors. Dolby Vision is only among them if `dolby` has set the chip up for it.
//!
//! Both can also promise the compressed sound that `Digital::promised` names, see `SURROUND`. Most
//! devices only send such sound if they find it here.
use crate::dolby;
use crate::format::{Format, Formats};
use crate::input::Input;

pub const LENGTH: usize = 256;
const HALF: usize = LENGTH / 2;

/// Whether the cards promise compressed sound at all.
///
/// A device that finds it here changes from stereo to compressed sound with every film. Until
/// the TV has noticed that, only the quick look of `sound::doors` keeps a noise at full level
/// from the speakers. On a real TV, with its sound muted, that look was in time 12 of 12 times. This
/// stays off until a person has listened to such a change as well.
pub const SURROUND: bool = false;

/// What the cards promise besides the usual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Promise {
    /// The sockets whose full color somebody has turned on. `cable` does not take it from them.
    pub by_hand: [bool; Input::ALL.len()],
    /// The sockets with full color, in the order of their numbers.
    pub full_color: [bool; Input::ALL.len()],
    /// The compressed sound that all sockets take.
    pub sound: Formats,
}

/// A timing in full: pixels and lines that are visible, then blank, and within the
/// blank part the gap before the sync pulse and the pulse itself.
struct Timing {
    /// The clock in units of 10 kHz.
    clock: u16,
    pixels: [u16; 4],
    lines: [u16; 4],
}

const UHD_60: Timing = Timing {
    clock: 59_400,
    ..UHD_30
};
const UHD_30: Timing = Timing {
    clock: 29_700,
    pixels: [3840, 560, 176, 88],
    lines: [2160, 90, 8, 10],
};
const FULL_HD_60: Timing = Timing {
    clock: 14_850,
    pixels: [1920, 280, 88, 44],
    lines: [1080, 45, 4, 5],
};

/// The visible part of the 60-inch panel in millimeters.
const PANEL: [u16; 2] = [1329, 748];
/// The highest clock without full color, in MHz.
const CAREFUL: u16 = 300;
/// 10 and 12 bits per color, both also with all colors (4:4:4).
const MORE_BITS: u8 = 0x38;
/// The last socket whose picture passes through the picture processor.
const LAST_WITH_HDR: u8 = 4;

/// Timings by their CTA-861 number, the better ones first: 3840x2160 with 30, 25 and 24
/// pictures per second, the same with 4096 pixels, 1920x1080 with 60 down to 24 and in
/// two halves, with 120 and 100, then 1280x720 and the standard definitions.
const MODES: [u8; 23] = [
    95, 94, 93, 100, 99, 98, 16, 31, 34, 33, 32, 5, 20, 63, 64, 4, 19, 3, 18, 2, 17, 6, 1,
];
/// 3840x2160 and 4096x2160 with 60 and 50 pictures per second. Below 600 MHz, they fit
/// through the socket only with a quarter of the colors (4:2:0).
const UHD: [u8; 4] = [97, 96, 102, 101];
/// The same four slow timings by the numbers that older devices know.
const OLD_UHD: [u8; 4] = [1, 2, 3, 4];

/// The highest clock that a socket takes, in MHz.
fn fastest(socket: u8, full_color: bool) -> u16 {
    match (full_color, socket) {
        (false, _) => CAREFUL,
        (true, 1) => 600,
        (true, _) => 375,
    }
}

/// Whether 3840x2160 with 60 pictures per second fits with all colors.
pub fn takes_all(socket: u8, full_color: bool) -> bool {
    fastest(socket, full_color) >= UHD_60.clock / 100
}

/// Whether Lumo advertises HDR on this input. This describes the EDID only.
pub fn advertises_hdr(socket: u8) -> bool {
    socket <= LAST_WITH_HDR
}

/// One of the two cards for a socket, 1 to 5. HDMI-5 never has `dolby_vision`.
pub fn card(socket: u8, full_color: bool, sound: Formats, dolby_vision: bool) -> [u8; LENGTH] {
    let mut card = [0; LENGTH];
    card[..HALF].copy_from_slice(&screen(takes_all(socket, full_color)));
    card[HALF..].copy_from_slice(&abilities(socket, full_color, sound, dolby_vision));
    card
}

/// The bytes for the four places of the power controller: both cards of HDMI-1 and those
/// that HDMI-2 to HDMI-4 share.
pub fn for_controller(sound: Formats, dolby_vision: bool) -> [[u8; LENGTH]; 4] {
    let places = [(1, false), (1, true), (2, false), (2, true)];
    places.map(|(socket, full)| card(socket, full, sound, dolby_vision))
}

/// The first half, for a socket that takes the fastest timing or not.
fn screen(fast: bool) -> [u8; HALF] {
    let mut half = [0; HALF];
    half[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    // The maker "LUM" in five bits a letter, product 1, no serial number, made in 2026,
    // and version 1.3 of the format.
    half[8..20].copy_from_slice(&[0x32, 0xad, 1, 0, 0, 0, 0, 0, 0, 36, 1, 3]);
    // A digital input, the size in centimeters, gamma 2.2, and: RGB color, sRGB, the
    // first timing is the panel's own.
    let size = PANEL.map(|mm| (mm / 10) as u8);
    half[20..25].copy_from_slice(&[0x80, size[0], size[1], 120, 0x0e]);
    // The colors of sRGB.
    half[25..35].copy_from_slice(&[238, 145, 163, 84, 76, 153, 38, 15, 80, 84]);
    // 640x480, 800x600 and 1024x768 with 60 pictures per second.
    half[35..38].copy_from_slice(&[0x21, 0x08, 0]);
    half[38..54].fill(1);
    half[54..72].copy_from_slice(&detail(if fast { &UHD_60 } else { &UHD_30 }));
    half[72..90].copy_from_slice(&detail(&FULL_HD_60));
    half[90..108].copy_from_slice(b"\0\0\0\xfc\0Lumo TV\n     ");
    // 23 to 120 pictures and 15 to 136 thousand lines per second, just enough for all timings
    // here, and the highest clock in units of 10 MHz.
    let clock = if fast { 60 } else { 30 };
    half[108..120].copy_from_slice(&[0, 0, 0, 0xfd, 0, 23, 120, 15, 136, clock, 0, 10]);
    half[120..126].fill(b' ');
    half[126] = 1;
    half[127] = missing(&half);
    half
}

/// A compressed format as the card describes it: its number with one less than its channels,
/// its rates, and a byte that has another meaning for each format.
fn description(format: Format) -> [u8; 3] {
    // The decoder of the TV mixes 5.1 into stereo.
    let channels = 6;
    // 48 kHz, which all films have. The TV was not tested with any other one.
    let rates = 4;
    let last = match format {
        // The highest rate of the data that the format allows, in units of 8 kbit/s.
        Format::DolbyDigital => 640 / 8,
        Format::Dts => 1536 / 8,
        // No extras, such as Atmos.
        _ => 0,
    };
    [format.code() << 3 | (channels - 1), rates, last as u8]
}

/// What a device has to know for Dolby Vision, in the first version of Dolby's own block. With
/// that one, the device leaves it to the TV to fit the light to the panel. `fast` says whether
/// 3840x2160 with 60 pictures per second fits through the socket. Others have room for half as
/// many.
///
/// The picture comes packed into RGB with 8 bits, which needs no promise. A bit for 12 bits with
/// half of the colors would allow another form, which the picture processor cannot read.
fn dolby_vision(fast: bool) -> [u8; 25] {
    /// Red, green, blue and white of sRGB, as in the first half of the card.
    const COLORS: [[f64; 2]; 4] = [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06], [0.3127, 0.3290]];
    /// The version of the part of the processor that fits the light: 2.8.
    const VERSION: u8 = 0x28;
    // Two numbers of 12 bits, with the lowest four of both in the first byte.
    let pair = |[a, b]: [u16; 2]| [(a << 4 | b & 15) as u8, (a >> 4) as u8, (b >> 4) as u8];
    let colors = COLORS.map(|color| pair(color.map(|part| (part * 4096.0).round() as u16)));
    let mut block = [0; 25];
    block[..5].copy_from_slice(&[1, 0x46, 0xd0, 0, u8::from(fast) << 1]);
    block[5..17].copy_from_slice(colors.as_flattened());
    block[17..20].copy_from_slice(&pair(dolby::light()));
    block[20] = VERSION;
    block
}

/// The second half.
fn abilities(socket: u8, full_color: bool, sound: Formats, dolby_vision: bool) -> [u8; HALF] {
    let all = takes_all(socket, full_color);
    let mut blocks = Vec::new();
    let mut block = |kind: u8, content: &[u8]| {
        blocks.push(kind << 5 | content.len() as u8);
        blocks.extend(content);
    };
    if all {
        block(2, &[&UHD[..], &MODES[..]].concat());
    } else {
        block(2, &MODES);
    }
    // Stereo PCM with 32, 44.1 and 48 kHz and 16, 20 and 24 bits.
    let mut sounds = vec![0x09, 0x07, 0x07];
    let more = (Format::COMPRESSED.into_iter()).filter(|format| sound.has(*format));
    sounds.extend(more.flat_map(description));
    block(1, &sounds);
    // Speakers on the left and on the right.
    block(4, &[1, 0, 0]);
    // The address of the socket for HDMI-CEC, 10 and 12 bits per color, the highest clock
    // that older devices understand in units of 5 MHz, and the slow UHD timings.
    let clock = (CAREFUL / 5) as u8;
    let mut hdmi = vec![0x03, 0x0c, 0, socket << 4, 0, MORE_BITS, clock];
    hdmi.extend([0x20, 0, (OLD_UHD.len() as u8) << 5]);
    hdmi.extend(OLD_UHD);
    block(3, &hdmi);
    if full_color {
        // The highest clock, the control channel that a fast signal needs, and a quarter
        // of the colors with 10 bits or also with 12.
        let clock = (fastest(socket, true) / 5) as u8;
        block(
            3,
            &[0xd8, 0x5d, 0xc4, 1, clock, 0x80, if all { 3 } else { 1 }],
        );
    }
    // The device may choose between full and limited range, and nothing is cut off at
    // the edges.
    block(7, &[0, 0xca]);
    if advertises_hdr(socket) {
        // The wide colors (BT.2020) in both usual forms.
        block(7, &[5, 0xc0, 0]);
        // The usual curve and both of an HDR picture, PQ and HLG, with a description of its
        // light. The brightness of the panel is left out on purpose. A device that fits the
        // picture to it would do so before the TV does it once more.
        block(7, &[6, 0x0d, 1]);
    }
    if all {
        // The first four timings also come with a quarter of the colors.
        block(7, &[15, 0x0f]);
    } else {
        block(7, &[&[14], &UHD[..]].concat());
    }
    // This comes last, so that nothing else moves with it. The controller writes the address of
    // HDMI-2 to HDMI-4 into their card, and it is not known how it finds the place.
    if dolby_vision && advertises_hdr(socket) {
        block(7, &self::dolby_vision(all));
    }

    let mut half = [0; HALF];
    // The whole picture is visible, basic sound, YCbCr 4:4:4 and 4:2:2, and one timing
    // of the panel's own.
    half[..4].copy_from_slice(&[2, 3, 4 + blocks.len() as u8, 0xf1]);
    half[4..4 + blocks.len()].copy_from_slice(&blocks);
    half[127] = missing(&half);
    half
}

/// A timing in the form that both halves use. Both sync pulses are positive.
fn detail(timing: &Timing) -> [u8; 18] {
    let low = |v: u16| v as u8;
    // The upper four bits of two values share a byte.
    let high = |a: u16, b: u16| (a >> 8 << 4 | b >> 8) as u8;
    let [clock_low, clock_high] = timing.clock.to_le_bytes();
    let [width, blank, front, sync] = timing.pixels;
    let [height, gap, before, pulse] = timing.lines;
    let [wide, tall] = PANEL;
    [
        clock_low,
        clock_high,
        low(width),
        low(blank),
        high(width, blank),
        low(height),
        low(gap),
        high(height, gap),
        low(front),
        low(sync),
        low(before << 4 | pulse),
        0,
        low(wide),
        low(tall),
        high(wide, tall),
        0,
        0,
        0x1e,
    ]
}

/// The byte that makes a half add up to 0.
fn missing(half: &[u8; HALF]) -> u8 {
    half.iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte))
        .wrapping_neg()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEREO: Formats = Formats::NONE;

    fn everything() -> Formats {
        Formats::from_iter(Format::COMPRESSED)
    }

    #[test]
    fn both_halves_add_up_and_name_the_socket() {
        let kinds = [(false, STEREO), (true, STEREO), (true, everything())];
        for (socket, (full, sound)) in (1..=5).flat_map(|socket| kinds.map(|kind| (socket, kind))) {
            let place = |dolby_vision| {
                let card = card(socket, full, sound, dolby_vision);
                for half in card.chunks(HALF) {
                    let sum = half.iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
                    assert_eq!(sum, 0);
                }
                let hdmi = [0x03, 0x0c, 0, socket << 4, 0];
                assert_eq!(card.windows(5).filter(|w| *w == hdmi).count(), 1);
                card.windows(5).position(|w| w == hdmi)
            };
            assert_eq!(place(false), place(true));
        }
    }

    #[test]
    fn the_blocks_fill_exactly_the_stated_length() {
        for (full, sound, dolby_vision, expected) in [
            (false, STEREO, false, vec![2, 1, 4, 3, 7, 7, 7, 7]),
            (true, STEREO, false, vec![2, 1, 4, 3, 3, 7, 7, 7, 7]),
            (true, everything(), false, vec![2, 1, 4, 3, 3, 7, 7, 7, 7]),
            // The longest one.
            (true, everything(), true, vec![2, 1, 4, 3, 3, 7, 7, 7, 7, 7]),
        ] {
            let half = abilities(1, full, sound, dolby_vision);
            let (end, mut at, mut kinds) = (usize::from(half[2]), 4, Vec::new());
            while at < end {
                kinds.push(half[at] >> 5);
                at += 1 + usize::from(half[at] & 31);
            }
            assert_eq!(at, end);
            assert_eq!(kinds, expected);
            assert!(half[end..127].iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn only_the_sockets_of_the_picture_processor_promise_hdr() {
        let has = |card: &[u8], block: &[u8]| card.windows(block.len()).any(|w| w == block);
        for (socket, full) in (1..=5).flat_map(|socket| [(socket, false), (socket, true)]) {
            let card = |dolby_vision| card(socket, full, everything(), dolby_vision);
            for dolby_vision in [false, true] {
                let card = card(dolby_vision);
                assert_eq!(has(&card, &[0xe3, 6, 0x0d, 1]), socket != 5);
                assert_eq!(has(&card, &[0xe3, 5, 0xc0, 0]), socket != 5);
            }
            let block = [0xf9, 1, 0x46, 0xd0, 0];
            assert_eq!(has(&card(true), &block), socket != 5);
            assert!(!has(&card(false), &block));
        }
    }

    #[test]
    fn dolby_vision_comes_packed_and_names_the_same_panel_as_the_rest() {
        let three = |block: &[u8], at: usize| {
            let [low, a, b] = [0, 1, 2].map(|i| u16::from(block[at + i]));
            [a << 4 | low >> 4, b << 4 | low & 15]
        };
        for (socket, full, flags) in [(1, true, 2), (1, false, 0), (2, true, 0), (2, false, 0)] {
            let half = abilities(socket, full, STEREO, true);
            let end = usize::from(half[2]);
            assert_eq!(half[end - 26], 7 << 5 | 25);
            let block = &half[end - 25..end];
            // Version 0 of the block, neither another form nor lamps that the device dims.
            assert_eq!(block[..5], [1, 0x46, 0xd0, 0, flags]);
            assert_eq!(three(block, 17), dolby::light());
            assert_eq!(block[20..], [0x28, 0, 0, 0, 0]);
            // The first half has the same colors with 10 bits, their lowest two in two bytes.
            let first = screen(false);
            for (i, at) in (0..4).zip([27, 29, 31, 33]) {
                let low = first[25 + i / 2] >> (4 - i % 2 * 4);
                let [x, y] = [low >> 2 & 3, low & 3].map(u16::from);
                let rough = [
                    u16::from(first[at]) << 2 | x,
                    u16::from(first[at + 1]) << 2 | y,
                ];
                for (fine, rough) in three(block, 5 + 3 * i).into_iter().zip(rough) {
                    assert!(fine.abs_diff(rough * 4) <= 2, "{i}: {fine} {rough}");
                }
            }
        }
    }

    #[test]
    fn compressed_sound_follows_stereo_and_is_only_there_if_it_is_promised() {
        let sounds = |sound: Formats| {
            let half = abilities(5, false, sound, false);
            let at = 5 + MODES.len();
            assert_eq!(half[at] >> 5, 1);
            half[at + 1..][..usize::from(half[at] & 31)].to_vec()
        };
        let stereo = [0x09, 7, 7];
        assert_eq!(sounds(STEREO), stereo);
        let dolby = [0x15, 4, 80];
        let only_dolby = Formats::from_iter([Format::DolbyDigital]);
        assert_eq!(sounds(only_dolby), [stereo, dolby].concat());
        let all = [stereo, dolby, [0x55, 4, 0], [0x3d, 4, 192]].concat();
        assert_eq!(sounds(everything()), all);
    }

    #[test]
    fn only_full_color_names_the_fast_clock_and_only_hdmi_1_shows_uhd_with_all_colors() {
        let forum = |card: &[u8]| {
            let mut names = card.windows(7).filter(|w| w[..3] == [0xd8, 0x5d, 0xc4]);
            names.next().map(|block| (block[4], block[6]))
        };
        for socket in 1..=5 {
            assert_eq!(forum(&card(socket, false, STEREO, true)), None);
            let expected = if socket == 1 { (120, 3) } else { (75, 1) };
            assert_eq!(forum(&card(socket, true, STEREO, true)), Some(expected));
            let first = |full| card(socket, full, STEREO, true)[HALF + 5];
            assert_eq!(first(false), MODES[0]);
            assert_eq!(first(true), if socket == 1 { UHD[0] } else { MODES[0] });
        }
        let [careful, full, others, others_full] = for_controller(STEREO, true);
        assert!(careful != full && others != others_full && careful != others);
    }

    #[test]
    fn every_card_promises_more_bits_within_its_own_clock() {
        for (socket, full) in (1..=5).flat_map(|socket| [(socket, false), (socket, true)]) {
            let card = card(socket, full, STEREO, true);
            let mut hdmi = card.windows(7).filter(|w| w[..3] == [0x03, 0x0c, 0]);
            let hdmi = hdmi.next().unwrap();
            // 12 and 10 bits per color, and all colors with both.
            assert_eq!(hdmi[5], 1 << 5 | 1 << 4 | 1 << 3, "{socket} {full}");
            assert_eq!(u16::from(hdmi[6]) * 5, 300);
        }
        // 1080p at 60 Hz with 12 bits needs half as much again as with 8.
        const { assert!(FULL_HD_60.clock / 100 * 3 / 2 < CAREFUL) };
    }

    #[test]
    fn a_timing_reads_back_as_it_was() {
        let bytes = detail(&UHD_30);
        let pair = |low: usize, high: u8| u16::from(bytes[low]) | u16::from(high) << 8;
        assert_eq!(pair(0, bytes[1]), 29_700);
        assert_eq!(pair(2, bytes[4] >> 4), 3840);
        assert_eq!(pair(3, bytes[4] & 15), 560);
        assert_eq!(pair(5, bytes[7] >> 4), 2160);
        assert_eq!(pair(12, bytes[14] >> 4), 1329);
        assert_eq!(pair(13, bytes[14] & 15), 748);
    }
}
