// SPDX-License-Identifier: GPL-2.0-or-later
//! Brings plain stereo of any rate to the 48,000 pairs per second that the TV's player takes.
//!
//! Each new pair is a weighted sum of the old ones around its time, a sinc with a Blackman window.
//! A straight line between the two nearest would be shorter, but music has 44,100 pairs per second,
//! and there one can hear it: 15 kHz loses 3 dB, and 10 kHz brings a second tone at 13.9 kHz, only
//! 23 dB below. If there are more old pairs than new ones, the same sum takes away what is too high
//! for the new rate and would come back as a lower tone.
//!
//! `Rate` keeps the latest old pairs and the time of the next new one, so a packet can have any
//! length. All sound comes out half a window late, 0.54 ms at 44,100.
use std::f32::consts::PI;

pub(super) type Pair = [f32; 2];

const NEW: u32 = 48_000;
/// So many old pairs count on each side of a new one. At 44,100 everything to 19 kHz passes, and
/// what does not belong there and could be heard is at least 70 dB quieter. It costs 96
/// multiplications for a new pair.
const HALF: usize = 24;
/// The most places between two old pairs that get weights of their own. Of the usual rates, 11,025
/// needs most, 640. For a strange one the nearest place has to do.
const PLACES: u32 = 1024;

pub(super) struct Rate {
    old: u32,
    /// The weights for each place that a new pair can have between two old ones, place by place.
    weights: Vec<f32>,
    places: u32,
    /// How many old pairs a new one needs.
    window: usize,
    pairs: Vec<Pair>,
    /// The place of the next new pair, in 1/48,000 of the way from one old pair to the next.
    next: u32,
}

impl Rate {
    pub fn new(old: u32) -> Self {
        let exact = NEW / common(old, NEW);
        let places = exact.min(PLACES);
        // The middle of a place that stands for several.
        let middle = if places == exact { 0.0 } else { 0.5 };
        // Among closer old pairs, the window has to reach as far as `HALF` of the new ones.
        let closer = (old as f32 / NEW as f32).max(1.0);
        let half = (HALF as f32 * closer).ceil() as usize;
        let window = 2 * half;
        let mut weights = Vec::with_capacity(places as usize * window);
        for place in 0..places {
            let time = (half - 1) as f32 + (place as f32 + middle) / places as f32;
            let row: Vec<f32> = (0..window)
                .map(|pair| weight((pair as f32 - time) / closer))
                .collect();
            // Every place has to be equally loud.
            let sum: f32 = row.iter().sum();
            weights.extend(row.iter().map(|weight| weight / sum));
        }
        let mut rate = Self {
            old,
            weights,
            places,
            window,
            pairs: Vec::new(),
            next: 0,
        };
        rate.reset();
        rate
    }

    pub fn is_like(&self, other: &Self) -> bool {
        self.old == other.old
    }

    /// Something else follows. Silence takes the place of what came before.
    pub fn reset(&mut self) {
        self.pairs.clear();
        self.pairs.resize(self.window - 1, [0.0; 2]);
        self.next = 0;
    }

    pub fn convert(&mut self, more: impl Iterator<Item = Pair>, mut put: impl FnMut(Pair)) {
        self.pairs.extend(more);
        let mut from = 0;
        while let Some(pairs) = self.pairs.get(from..from + self.window) {
            let row = (self.next * self.places / NEW) as usize * self.window;
            put(sum(pairs, &self.weights[row..row + self.window]));
            self.next += self.old;
            from += (self.next / NEW) as usize;
            self.next %= NEW;
        }
        self.pairs.drain(..from);
    }
}

/// The weighted sum of all pairs. There are as many weights.
fn sum(pairs: &[Pair], weights: &[f32]) -> Pair {
    let (fours, rest) = pairs.as_chunks();
    let (their_weights, other_weights) = weights.as_chunks();
    let mut sum = sum_of_fours(fours, their_weights);
    for (pair, weight) in rest.iter().zip(other_weights) {
        sum[0] += pair[0] * weight;
        sum[1] += pair[1] * weight;
    }
    sum
}

/// The same for four at a time. The processor of the M60-D1 does that in a third of the time, but
/// Rust's target for it does not count on these instructions. One by one, music with 44,100 pairs
/// per second took 3 % of a processor on the thread that also hands on the pictures of a movie.
#[cfg(target_arch = "arm")]
fn sum_of_fours(pairs: &[[Pair; 4]], weights: &[[f32; 4]]) -> Pair {
    let count = pairs.len().min(weights.len());
    let mut sum = [0.0; 2];
    // SAFETY: this reads `count` blocks behind each of the two addresses, which both slices have,
    // and writes one pair.
    unsafe {
        core::arch::asm!(
            ".fpu neon",
            "vmov.i32 q3, #0",
            "vmov.i32 q4, #0",
            "cmp {count}, #0",
            "beq 3f",
            "2:",
            "vld2.32 {{d0-d3}}, [{pairs}]!",
            "vld1.32 {{d4-d5}}, [{weights}]!",
            "vmla.f32 q3, q0, q2",
            "vmla.f32 q4, q1, q2",
            "subs {count}, {count}, #1",
            "bne 2b",
            "3:",
            "vadd.f32 d6, d6, d7",
            "vadd.f32 d8, d8, d9",
            "vpadd.f32 d6, d6, d8",
            "vst1.32 {{d6}}, [{sum}]",
            count = inout(reg) count => _,
            pairs = inout(reg) pairs.as_ptr() => _,
            weights = inout(reg) weights.as_ptr() => _,
            sum = in(reg) sum.as_mut_ptr(),
            out("d0") _,
            out("d1") _,
            out("d2") _,
            out("d3") _,
            out("d4") _,
            out("d5") _,
            out("d6") _,
            out("d7") _,
            out("d8") _,
            out("d9") _,
            options(nostack)
        );
    }
    sum
}

/// The same for the tests on another computer.
#[cfg(not(target_arch = "arm"))]
fn sum_of_fours(pairs: &[[Pair; 4]], weights: &[[f32; 4]]) -> Pair {
    let mut sum = [0.0; 2];
    let weighted = pairs.as_flattened().iter().zip(weights.as_flattened());
    for (pair, weight) in weighted {
        sum[0] += pair[0] * weight;
        sum[1] += pair[1] * weight;
    }
    sum
}

/// The weight of a pair so far away from the new one.
fn weight(away: f32) -> f32 {
    let part = away / HALF as f32;
    if part.abs() >= 1.0 {
        return 0.0;
    }
    let window = 0.42 + 0.5 * (PI * part).cos() + 0.08 * (2.0 * PI * part).cos();
    let sinc = match PI * away {
        0.0 => 1.0,
        x => x.sin() / x,
    };
    sinc * window
}

/// The largest number that divides both.
fn common(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of a tone at half of full level, the right side a quarter turn later.
    fn tone(rate: u32, hertz: f32) -> impl Iterator<Item = Pair> {
        (0..rate).map(move |i| {
            let turn = 2.0 * std::f64::consts::PI * f64::from(hertz) * f64::from(i);
            let (sin, cos) = (turn / f64::from(rate)).sin_cos();
            [sin as f32 / 2.0, cos as f32 / 2.0]
        })
    }
    /// In decibels against the tone: how much of `hertz` is there, and everything else together.
    /// The first tenth of a second is the change from silence.
    fn heard(pairs: &[Pair], hertz: f32) -> [f32; 2] {
        let pairs = &pairs[4800..pairs.len() / 480 * 480];
        let mut tone = [0.0; 2];
        let mut all = 0.0;
        for (i, pair) in pairs.iter().enumerate() {
            let turn = 2.0 * std::f64::consts::PI * f64::from(hertz) * i as f64 / 48_000.0;
            let (sin, cos) = turn.sin_cos();
            let left = f64::from(pair[0]);
            tone[0] += left * sin;
            tone[1] += left * cos;
            all += left * left;
        }
        let count = pairs.len() as f64;
        // Power of a sine at half level: one eighth.
        let level = 2.0 * (tone[0] * tone[0] + tone[1] * tone[1]) / (count * count);
        let rest = (all / count - level).abs();
        [level, rest].map(|power| (10.0 * (8.0 * power).max(1e-12).log10()) as f32)
    }
    fn convert(rate: u32, hertz: f32) -> Vec<Pair> {
        let mut out = Vec::new();
        Rate::new(rate).convert(tone(rate, hertz), |pair| out.push(pair));
        out
    }

    #[test]
    fn a_tone_stays_as_loud_as_it_was_and_brings_no_other() {
        for (rate, highest) in [
            (8_000, 3_400.0),
            (11_025, 4_800.0),
            (22_050, 9_600.0),
            (32_000, 14_000.0),
            (44_100, 19_000.0),
            (88_200, 20_000.0),
            (96_000, 20_000.0),
            (192_000, 20_000.0),
        ] {
            for hertz in [100.0, 1_000.0, highest / 2.0, highest] {
                let [level, rest] = heard(&convert(rate, hertz), hertz);
                assert!(level.abs() < 0.1, "{rate}, {hertz}: {level} dB");
                assert!(rest < -68.0, "{rate}, {hertz}: {rest} dB beside it");
            }
        }
    }

    #[test]
    fn four_at_a_time_give_the_same_sum_as_one_by_one() {
        let pairs: Vec<_> = tone(44_100, 997.0).take(51).collect();
        let weights: Vec<_> = (0..51).map(|i| weight(i as f32 - 24.3)).collect();
        for count in 0..=pairs.len() {
            let mut plain = [0.0; 2];
            for (pair, weight) in pairs.iter().zip(&weights[..count]) {
                plain[0] += pair[0] * weight;
                plain[1] += pair[1] * weight;
            }
            let fast = sum(&pairs[..count], &weights[..count]);
            for (fast, plain) in fast.into_iter().zip(plain) {
                assert!((fast - plain).abs() < 1e-6, "{count}: {fast}, {plain}");
            }
        }
    }

    #[test]
    fn what_is_too_high_for_the_new_rate_does_not_come_back_lower() {
        for rate in [88_200, 96_000, 176_400, 192_000] {
            for hertz in [28_000.0, 35_000.0, 40_000.0] {
                let [level, rest] = heard(&convert(rate, hertz), 48_000.0 - hertz);
                assert!(level.max(rest) < -68.0, "{rate}, {hertz}: {level}, {rest}");
            }
        }
    }

    #[test]
    fn packets_of_any_length_give_the_same_as_the_whole_and_never_drift() {
        for rate in [8_000, 44_100, 48_001, 96_000] {
            let whole = convert(rate, 440.0);
            assert_eq!(whole.len(), 48_000);
            let mut parts = Vec::new();
            let mut packets = Rate::new(rate);
            let mut left = tone(rate, 440.0).peekable();
            for length in [1, 7, 1024, 3, 2000].into_iter().cycle() {
                if left.peek().is_none() {
                    break;
                }
                packets.convert(left.by_ref().take(length), |pair| parts.push(pair));
            }
            assert!(parts == whole, "{rate}");
        }
    }

    #[test]
    fn after_a_reset_nothing_of_the_old_sound_is_left() {
        let mut rate = Rate::new(44_100);
        rate.convert([[1.0; 2]; 333].into_iter(), |_| {});
        rate.reset();
        let mut out = Vec::new();
        rate.convert(tone(44_100, 440.0), |pair| out.push(pair));
        assert!(out == convert(44_100, 440.0));
    }

    /// 44,056 is the rate of old video tape. It would need 6,000 places.
    #[test]
    fn a_strange_rate_takes_the_nearest_place() {
        let mut rate = Rate::new(44_056);
        assert_eq!(rate.weights.len(), 1024 * 48);
        let mut out = Vec::new();
        rate.convert(tone(44_056, 10_000.0), |pair| out.push(pair));
        let [level, rest] = heard(&out, 10_000.0);
        assert!(level.abs() < 0.1 && rest < -55.0, "{level}, {rest}");
    }
}
