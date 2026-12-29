// SPDX-License-Identifier: GPL-2.0-or-later
//! Summarize a video once, after the last frame or a clear. Count ordered
//! pictures separately from page redraws. Keep neither media timestamps
//! nor content, sender information or a per-frame trace.
use std::fmt;
use std::io::{self, Write};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Times {
    count: u64,
    total: Duration,
    longest: Duration,
}

impl Times {
    pub fn record(&mut self, span: Duration) {
        self.count += 1;
        self.total = self.total.saturating_add(span);
        self.longest = self.longest.max(span);
    }
}

/// Report wall time rather than CPU consumption. A decoder call can
/// wait for a worker and a display exchange can wait for a refresh.
impl fmt::Display for Times {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mean = self.total.as_micros() / u128::from(self.count.max(1));
        write!(out, "{mean}/{}", self.longest.as_micros())
    }
}

/// Per-page work and per-picture GPU calls have very different counts.
/// Socket send can overlap the reader. Tail includes acknowledgement
/// and scheduling after the last byte, not GPU execution time alone.
#[cfg(feature = "gpu-video")]
#[derive(Default)]
pub struct Graphics {
    pub read: Times,
    pub scan: Times,
    pub send: Times,
    pub tail: Times,
    pub upload: Times,
    plain: Times,
    blend: Times,
    redraw: Times,
    pub planes: Times,
    pub inline: u64,
}

#[cfg(feature = "gpu-video")]
impl Graphics {
    // Use the existing command-to-reply interval exactly once. This
    // includes waiting for the window driver, before display exchange.
    pub fn draw(&mut self, span: Duration, fresh: bool, visible: bool) {
        let sample = match (fresh, visible) {
            (false, _) => &mut self.redraw,
            (true, true) => &mut self.blend,
            (true, false) => &mut self.plain,
        };
        sample.record(span);
    }

    fn all_draws(&self) -> Times {
        let mut total = Times::default();
        for sample in [&self.plain, &self.blend, &self.redraw] {
            total.count += sample.count;
            total.total = total.total.saturating_add(sample.total);
            total.longest = total.longest.max(sample.longest);
        }
        total
    }

    #[cfg(test)]
    pub fn draw_counts(&self) -> [u64; 3] {
        [self.plain.count, self.blend.count, self.redraw.count]
    }

    pub fn report(&mut self) {
        let draws = self.all_draws();
        if self.read.count != 0 || draws.count != 0 || self.planes.count != 0 {
            let line = format!(
                "video: gpu reads {} inline {} mean/max us read {} scan {} send {} tail {} upload {} draw {}\n",
                self.read.count,
                self.inline,
                self.read,
                self.scan,
                self.send,
                self.tail,
                self.upload,
                draws
            );
            let _ = io::stderr().write_all(line.as_bytes());
            let line = format!(
                "video: gpu staged {} mean/max us planes {}\n\
                 video: gpu draws mean/max us plain {} {} blend {} {} redraw {} {}\n",
                self.planes.count,
                self.planes,
                self.plain.count,
                self.plain,
                self.blend.count,
                self.blend,
                self.redraw.count,
                self.redraw,
            );
            let _ = io::stderr().write_all(line.as_bytes());
        }
        *self = Self::default();
    }
}

#[derive(Default)]
pub struct Delivery {
    pub decoded: u64,
    pub replaced: u64,
    pub obsolete: u64,
    pub coalesced: u64,
    pub full: u64,
    pub decode: Times,
    pub send: Times,
}

impl Delivery {
    pub fn report(&mut self) {
        if self.decoded != 0 {
            let line = format!(
                "video: decoded {} sent {} replaced {} obsolete {} coalesced {} full {} mean/max us decode {} send {}\n",
                self.decoded,
                self.send.count,
                self.replaced,
                self.obsolete,
                self.coalesced,
                self.full,
                self.decode,
                self.send
            );
            // The screen and player share one pipe. Keep the complete
            // line in one write, shorter than the base's 200-byte limit.
            let _ = io::stderr().write_all(line.as_bytes());
        }
        *self = Self::default();
    }
}

#[derive(Default)]
pub struct Display {
    pub receive: Times,
    pub prepare: Times,
    pub exchange: Times,
    last: Option<Instant>,
    gap: Times,
    change: Times,
    previous: Option<Duration>,
    long: u64,
}

impl Display {
    /// Measure intervals only between new pictures, not a browser repaint
    /// or an acknowledgement that the pixels have been copied. Count
    /// gaps over three 60 Hz refreshes. Deliberate pauses also count.
    pub fn exchanged(&mut self, now: Instant) {
        if let Some(previous) = self.last.replace(now) {
            let gap = now.saturating_duration_since(previous);
            self.gap.record(gap);
            // A late frame and the early one that follows can have a
            // perfect mean. Also compare consecutive intervals.
            if let Some(before) = self.previous.replace(gap) {
                self.change.record(gap.abs_diff(before));
            }
            self.long += u64::from(gap > Duration::from_millis(50));
        }
    }

    pub fn report(&mut self) {
        if self.last.is_some() {
            let line = format!(
                "video: frames {} exchanges {} over50ms {} mean/max us gaps {} change {} receive {} paint {} exchange {}\n",
                self.gap.count + 1,
                self.exchange.count,
                self.long,
                self.gap,
                self.change,
                self.receive,
                self.prepare,
                self.exchange
            );
            let _ = io::stderr().write_all(line.as_bytes());
        }
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "gpu-video")]
    #[test]
    fn draw_totals_use_all_samples_before_rounding_the_mean() {
        let mut graphics = Graphics::default();
        for (us, fresh, visible) in [
            (3, true, false),
            (4, true, false),
            (5, true, true),
            (8, false, true),
            (10, false, false),
        ] {
            graphics.draw(Duration::from_micros(us), fresh, visible);
        }
        assert_eq!(graphics.draw_counts(), [2, 1, 2]);
        assert_eq!(graphics.plain.to_string(), "3/4");
        assert_eq!(graphics.blend.to_string(), "5/5");
        assert_eq!(graphics.redraw.to_string(), "9/10");
        assert_eq!(graphics.all_draws().to_string(), "6/10");
    }

    #[test]
    fn only_completed_new_frames_count_for_intervals_and_each_movie_starts_fresh() {
        let mut display = Display::default();
        let first = Instant::now();
        for ms in [0, 33, 50, 84] {
            display.exchange.record(Duration::from_millis(2));
            if ms != 50 {
                display.exchanged(first + Duration::from_millis(ms));
            }
        }
        assert_eq!(display.exchange.count, 4);
        assert_eq!(display.long, 1);
        assert_eq!(display.gap.count, 2);
        assert_eq!(display.gap.to_string(), "42000/51000");
        assert_eq!(display.change.to_string(), "18000/18000");
        display.report();
        assert_eq!(display.gap.to_string(), "0/0");
        assert!(display.last.is_none());
        assert_eq!(display.long, 0);
    }
}
