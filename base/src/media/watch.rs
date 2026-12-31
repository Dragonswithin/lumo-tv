// SPDX-License-Identifier: GPL-2.0-or-later
//! A line in the kernel's log every ten seconds about how a movie goes, for somebody who cannot see
//! the TV and cannot tell a movie that plays from one that stands still.
//!
//! It says nothing unless root has put the file of `lumo_line::look` there. `movie` asks at every
//! look and gives its counts only when a line is due. All numbers but the first are of the time since
//! the line before. `late` has the details of the packets, for a movie that stutters.
use crate::note;
use lumo_line::look;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(10);

/// What `movie` has counted since it began.
#[derive(Clone, Copy, Default)]
pub(super) struct Counts {
    /// Of the pictures on the screen now.
    pub size: Option<[u16; 2]>,
    /// In milliseconds, from its start.
    pub at: i64,
    pub shown: u32,
    pub left_out: u32,
    /// How often the clock had to wait for the sender, and how long in all.
    pub waits: u32,
    pub waited: Duration,
    /// How often the sender itself has held the movie. Our engine does that, too, when a track of the
    /// film runs dry.
    pub pauses: u32,
}

pub(super) struct Watch {
    since: Instant,
    last: Counts,
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        let last = Counts::default();
        Self { since: now, last }
    }

    pub fn look(&mut self, now: Instant, counts: impl FnOnce() -> Counts) {
        if let Some(line) = self.line(now, counts)
            && look::is_wanted()
        {
            note!("{line}");
        }
    }

    fn line(&mut self, now: Instant, counts: impl FnOnce() -> Counts) -> Option<String> {
        let time = now.saturating_duration_since(self.since);
        if time < EVERY {
            return None;
        }
        let (counts, last) = (counts(), self.last);
        (self.since, self.last) = (now, counts);
        let seconds = |ms: i64| ms as f32 / 1000.0;
        let size = counts.size.map_or("no size".into(), |[width, height]| {
            format!("{width} x {height}")
        });
        Some(format!(
            "media: at {:.1} s, {size}: played {:.1} of {:.1} s, {} pictures shown, {} left out, {} waits of {:.1} s, {} pauses",
            seconds(counts.at),
            seconds(counts.at - last.at),
            time.as_secs_f32(),
            counts.shown.saturating_sub(last.shown),
            counts.left_out.saturating_sub(last.left_out),
            counts.waits - last.waits,
            counts.waited.saturating_sub(last.waited).as_secs_f32(),
            counts.pauses - last.pauses,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_has_the_time_since_the_one_before() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let early = start + EVERY - Duration::from_millis(1);
        assert!(watch.line(early, || panic!("not due")).is_none());
        let mut counts = Counts {
            size: Some([400, 224]),
            at: 9_200,
            shown: 270,
            left_out: 9,
            waits: 4,
            waited: Duration::from_millis(800),
            pauses: 1,
        };
        assert_eq!(
            watch.line(start + EVERY, || counts).unwrap(),
            "media: at 9.2 s, 400 x 224: played 9.2 of 10.0 s, 270 pictures shown, 9 left out, 4 waits of 0.8 s, 1 pauses"
        );
        assert!(watch.line(start + EVERY, || counts).is_none());
        // It stands still for a while.
        counts.size = None;
        counts.at += 500;
        counts.shown += 15;
        assert_eq!(
            watch.line(start + 2 * EVERY, || counts).unwrap(),
            "media: at 9.7 s, no size: played 0.5 of 10.0 s, 15 pictures shown, 0 left out, 0 waits of 0.0 s, 0 pauses"
        );
    }
}
