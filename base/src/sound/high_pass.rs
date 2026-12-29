// SPDX-License-Identifier: GPL-2.0-or-later
//! The filter that protects the speakers of the TV from deep bass.
//!
//! A small speaker plays next to nothing of a sound below its range. Its cone still moves,
//! and further than for any sound that it can play. At a loud volume that can break it. So
//! this filter takes deep bass away. The effects in the main processor apply it to the
//! sound for the speakers only. A device at a socket gets the bass, because it may have a
//! speaker for it.
//!
//! It is a Butterworth filter: nothing above its edge gets louder, and everything below
//! falls as steeply as the order allows. It is made of parts of the second order. The
//! output of a part is b0 times its input, b1 and b2 times the two inputs before that, and
//! a1 and a2 times the two outputs before. `list` writes all parts down in the form of the
//! effects. The factors are only right for one sampling rate, so each rate has its own list.
//!
//! The effects calculate with 32 bits, and a number that gets too large wraps around. In
//! parts that use their own output again, that could start a loud tone without an end. So
//! the first part makes the sound smaller, and a gain behind the last one takes it back.
//! With this no sound at all can bring a number to the end of its range.
use std::array;
use std::f64::consts::PI;

/// Numbers of the settings for this filter: a switch, and the list. The effects have filters of
/// their own for the time without a list, but those are weak. The one for 48 kHz lets the full
/// swing through at 50 Hz if the volume and the bass band are at their highest.
pub const ON: u32 = 0x1001_6406;
pub const LIST: u32 = 0x1001_6408;

/// Hertz. The lowest band of the equalizer is here, so no setting asks for deeper sound. The
/// resonance of speakers that fit into a flat TV is usually above this. Below it the cone
/// moves as far as the voltage pushes it, and hardly any sound comes out.
const EDGE: f64 = 100.0;
/// Every order takes away 6 dB more per octave. This is the most that the effects take, and
/// it is needed, because the settings lift what is left: the bass band by 12 dB, the
/// loudest volume by 10 dB, and surround by 12 dB if both sides are opposite. Even with all
/// of them 60 Hz stays 10 dB below the full swing, and 50 Hz stays 26 dB below.
const ORDER: usize = 10;
/// Bits by which the first part makes the sound smaller. The numbers inside can get 7 times
/// as large as what comes in.
const SMALLER: u32 = 3;

/// Words of the list. The effects copy all of them for every order.
pub const WORDS: usize = 33;
/// The factors have 32 bits, and this many of them are in front of the point.
const SHIFT: u32 = 2;
const ONE: f64 = (1u32 << (32 - SHIFT)) as f64;
/// The gain behind the last part: bits to shift by, and one half in the upper 16 bits. It
/// stops at the end of the range.
const GAIN: [u32; 2] = [1 + SMALLER, 0x7fff_ffff];

/// The filter for sound with this many samples in a second, in the form of the effects: the
/// order, a shift and the factors of each part, and the gain.
pub fn list(rate: u32) -> [u32; WORDS] {
    let mut list = [0; WORDS];
    let word = |factor: f64| (factor * ONE).round() as i32 as u32;
    let parts = parts(rate).map(|factors| [&[SHIFT], &factors.map(word)[..]].concat());
    let words = [vec![ORDER as u32], parts.concat(), GAIN.to_vec()].concat();
    list[..words.len()].copy_from_slice(&words);
    list
}

/// The factors b0, b1, b2, a1 and a2 of each part. The last part lifts the sound around the
/// edge by 10 dB, and the ones before it take more than that away there.
fn parts(rate: u32) -> [[f64; 5]; ORDER / 2] {
    let edge = (PI * EDGE / f64::from(rate)).tan();
    let square = edge * edge;
    array::from_fn(|i| {
        let angle = PI * (2 * i + 1) as f64 / (2 * ORDER) as f64;
        let damping = 2.0 * angle.cos() * edge;
        let size = 1.0 / f64::from(if i == 0 { 1 << SMALLER } else { 1 });
        let outputs = [2.0 * (1.0 - square), damping - 1.0 - square];
        [size, -2.0 * size, size, outputs[0], outputs[1]]
            .map(|factor| factor / (1.0 + damping + square))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tone::louder;

    /// All rates that the effects can work with.
    const RATES: [u32; 3] = [32000, 44100, 48000];

    /// The factors of the parts, read back from the list.
    fn read(rate: u32) -> Vec<[f64; 5]> {
        let list = list(rate);
        assert_eq!(list[0] as usize, ORDER);
        let (parts, gain) = list[1..].as_chunks();
        assert_eq!(gain, GAIN);
        let read = |[shift, factors @ ..]: &[u32; 6]| {
            assert_eq!(*shift, SHIFT);
            factors.map(|factor| f64::from(factor as i32) / ONE)
        };
        parts.iter().map(read).collect()
    }

    /// What the filter does to a sine of this frequency.
    fn decibels(rate: u32, hertz: f64) -> f64 {
        let angle = 2.0 * PI * hertz / f64::from(rate);
        let size = |now: f64, before: f64, earlier: f64| {
            let ((sin, cos), (sin2, cos2)) = (angle.sin_cos(), (2.0 * angle).sin_cos());
            (now + before * cos + earlier * cos2).hypot(before * sin + earlier * sin2)
        };
        let part = |[b0, b1, b2, a1, a2]: [f64; 5]| size(b0, b1, b2) / size(1.0, -a1, -a2);
        let gain = f64::from(1 << SMALLER);
        20.0 * (gain * read(rate).into_iter().map(part).product::<f64>()).log10()
    }

    #[test]
    fn deep_bass_stays_far_below_the_full_swing_with_every_setting() {
        let volume = 20.0 * (f64::from(louder(100).1) / f64::from(louder(80).1)).log10();
        assert!((volume - 10.0).abs() < 0.01);
        let (band, surround) = (12.0, 12.0);
        for rate in RATES {
            for (hertz, most) in [(60, -10.0), (50, -26.0), (40, -45.0), (5, -45.0)] {
                let left = decibels(rate, f64::from(hertz)) + volume + band + surround;
                assert!(left < most, "{hertz} Hz has {left} dB at a rate of {rate}");
            }
        }
    }

    #[test]
    fn what_the_speakers_can_play_stays_as_it_is() {
        for rate in RATES {
            assert!((decibels(rate, EDGE) + 3.01).abs() < 0.01);
            assert!((decibels(rate, 120.0) + 0.11).abs() < 0.01);
            for hertz in (150..rate / 2).step_by(50) {
                let change = decibels(rate, f64::from(hertz));
                assert!(change.abs() < 0.01, "{hertz} Hz at a rate of {rate}");
            }
        }
    }

    #[test]
    fn no_sound_brings_a_number_to_the_end_of_its_range() {
        // The sizes of all that follows a single 1 add up to the most that any sound within
        // the range can cause. Here 1 is the end of the range.
        for rate in RATES {
            let mut sound = vec![0.0; 48000];
            sound[0] = 1.0;
            for [b0, b1, b2, a1, a2] in read(rate) {
                let (mut next, mut later, mut most) = (0.0, 0.0, [0.0f64; 3]);
                for sample in &mut sound {
                    let output = b0 * *sample + next;
                    next = b1 * *sample + a1 * output + later;
                    later = b2 * *sample + a2 * output;
                    *sample = output;
                    for (most, number) in most.iter_mut().zip([output, next, later]) {
                        *most += f64::abs(number);
                    }
                }
                assert!(most.iter().all(|most| *most < 0.9), "{most:?} at {rate}");
            }
            assert!(sound[47000..].iter().all(|sample| sample.abs() < 1e-9));
        }
    }
}
