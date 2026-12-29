// SPDX-License-Identifier: GPL-2.0-or-later
//! Keeps sound that was mixed from many channels below full level.
//!
//! The channels of surround sound can all be loud at the same moment, and then their sum is more than
//! a sample can say. Making everything quieter for that would put each such film 8 dB below all
//! others, for a few moments that most films never have. So `Peaks` turns the sound down only around
//! such a moment.
//!
//! It looks at a packet in steps of a millisecond and moves the gain in straight lines from the end of
//! one step to the end of the next. Both ends are low enough for the loudest sample between them, so
//! all of it is. Only the first step of a packet can begin with a gain that is too high, because the
//! packet before did not know what follows. What is still too loud there gets cut, for less than a
//! millisecond.
use super::rate::Pair;

/// The pairs in a step of a millisecond, at the player's 48 kHz. A change of the level is no click
/// when it takes so long.
const STEP: usize = 48;
/// So much louder it can get from one step to the next: 20 dB in a second. If that was faster, the
/// gain would follow each swing of a deep bass, and one hears that as distortion.
const RISE: f32 = 1.0023;

pub(super) struct Peaks {
    /// What the last pair was multiplied by.
    gain: f32,
}

impl Peaks {
    pub fn new() -> Self {
        Self { gain: 1.0 }
    }

    /// Turn down what is louder than full level, which is 1.
    pub fn lower(&mut self, pairs: &mut [Pair]) {
        let highest = |step: &[Pair]| {
            let peak = |peak: f32, value: &f32| peak.max(value.abs());
            1.0 / step.as_flattened().iter().fold(1.0, peak)
        };
        let gains: Vec<f32> = pairs.chunks(STEP).map(highest).collect();
        for (i, step) in pairs.chunks_mut(STEP).enumerate() {
            // Low enough for this step and for the beginning of the next one.
            let both = gains[i..].iter().take(2).copied();
            let end = both.fold(self.gain * RISE, f32::min);
            let rise = (end - self.gain) / step.len() as f32;
            for (place, pair) in (1..).zip(step) {
                let gain = self.gain + rise * place as f32;
                *pair = pair.map(|value| value * gain);
            }
            self.gain = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone on the left, and the same on the right half as loud.
    fn tone(level: f32, pairs: usize) -> Vec<Pair> {
        let wave = |i| level * (i as f32 * 0.13).sin();
        (0..pairs).map(|i| [wave(i), wave(i) / 2.0]).collect()
    }

    fn peak(pairs: &[Pair]) -> f32 {
        let loudest = |peak: f32, value: &f32| peak.max(value.abs());
        pairs.as_flattened().iter().fold(0.0, loudest)
    }

    #[test]
    fn sound_that_fits_is_not_touched() {
        let mut peaks = Peaks::new();
        for level in [0.0, 0.5, 1.0] {
            let quiet = tone(level, 960);
            let mut pairs = quiet.clone();
            peaks.lower(&mut pairs);
            assert_eq!(pairs, quiet);
        }
    }

    #[test]
    fn a_loud_moment_gets_quieter_before_it_comes_and_slowly_louder_after_it() {
        let mut peaks = Peaks::new();
        let mut pairs = vec![[0.1, -0.1]; 960];
        pairs[480..490].fill([2.5, -1.0]);
        peaks.lower(&mut pairs);
        // Both sides together, or the sound would move to one of them.
        assert_eq!(pairs[485], [1.0, -0.4]);
        assert!(peak(&pairs) <= 1.0);
        assert_eq!(pairs[431], [0.1, -0.1]);
        // Nothing jumps outside of the moment itself.
        for side in [&pairs[..480], &pairs[490..]] {
            assert!(
                side.windows(2)
                    .all(|two| (two[1][0] - two[0][0]).abs() < 0.0015)
            );
        }
        // 8 dB below, it needs four tenths of a second.
        for (packets, is_over) in [(18, false), (3, true)] {
            for _ in 0..packets {
                pairs.fill([0.1, -0.1]);
                peaks.lower(&mut pairs);
            }
            assert_eq!(pairs[959][0] == 0.1, is_over, "{:?}", pairs[959]);
        }
    }

    #[test]
    fn steady_loud_sound_keeps_its_form() {
        let mut peaks = Peaks::new();
        let mut pairs = tone(2.0, 9600);
        // Packets of 2.5 and of 20 ms, as Opus has them.
        let (short, long) = pairs.split_at_mut(4800);
        short
            .chunks_mut(120)
            .chain(long.chunks_mut(960))
            .for_each(|packet| peaks.lower(packet));
        let settled = &pairs[STEP..];
        // A hair too much in the first step of a packet, see above.
        assert!(peak(settled) < 1.005 && peak(&settled[4800..]) > 0.99);
        for (pair, before) in settled.iter().zip(&tone(2.0, 9600)[STEP..]) {
            assert!(
                (pair[0] - before[0] / 2.0).abs() < 0.03,
                "{pair:?} of {before:?}"
            );
        }
    }
}
