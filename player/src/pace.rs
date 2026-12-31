// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether a server makes a picture in 4K as fast as it plays.
//!
//! `Pace` is a mark for one film. `jellyfin` keeps the one of the `Latest` film, asks for 4K while it
//! is not set, and hands a copy of it out with each such stream. `feed` reads the stream with a
//! `Meter` and sets the mark as soon as the pictures come too late. The film is then opened again at
//! the same place, and the server is asked for 1080p until somebody opens another film.
//!
//! Nothing here waits, and nothing knows a clock of its own: the reader says when it asked for a
//! packet and when that came.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

/// So much of the film may come late altogether. One short interruption of the network is no reason
/// to give up, and more than this is a film that nobody wants to watch.
const LATE: i64 = 4_000_000;
/// Nobody asks for so long only if the film is paused. A shorter time is the film that plays.
const PAUSED: Duration = Duration::from_secs(1);
/// Being early helps no longer than what a server has ready at once.
const EARLY: i64 = 10_000_000;
/// Time lost once is forgotten slowly, by this part of what plays without a wait.
const FORGOTTEN: i64 = 50;

#[derive(Clone, Debug, Default)]
pub struct Pace(Arc<AtomicBool>);

impl Pace {
    pub fn keeps_up(&self) -> bool {
        !self.0.load(Ordering::Relaxed)
    }

    pub fn give_up(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The film that somebody opened last. The next one can be easier for the server, and the network
/// can be better by then, so it gets a new mark.
#[derive(Clone, Default)]
pub(crate) struct Latest {
    film: String,
    pace: Pace,
}

impl Latest {
    pub fn of(&mut self, film: &str) -> Pace {
        if self.film != film {
            *self = Self {
                film: film.into(),
                pace: Pace::default(),
            };
        }
        self.pace.clone()
    }

    /// Whether this film has been too much for the server in 4K.
    pub fn gave_up(&self, film: &str) -> bool {
        self.film == film && !self.pace.keeps_up()
    }
}

/// For one open stream, from its first picture on. How long the server needs to begin says nothing
/// about its speed.
pub(crate) struct Meter {
    last: Instant,
    /// The latest picture so far. They come in the order of the decoder.
    newest: i64,
    /// How far the film is ahead of somebody who watches it, in microseconds.
    lead: i64,
}

impl Meter {
    pub fn new(first: i64, now: Instant) -> Self {
        Self {
            last: now,
            newest: first,
            lead: 0,
        }
    }

    /// One more packet came, with the time of its picture if it is one. False if the film has been
    /// late for too long.
    pub fn read(&mut self, asked: Instant, came: Instant, picture: Option<i64>) -> bool {
        let us = |time: Duration| i64::try_from(time.as_micros()).unwrap_or(i64::MAX);
        let idle = asked.saturating_duration_since(self.last);
        if idle < PAUSED {
            self.lead = self.lead.saturating_sub(us(idle));
        }
        let waited = us(came.saturating_duration_since(asked));
        self.lead = self.lead.saturating_sub(waited);
        self.last = came;
        if let Some(pts) = picture {
            let more = pts.saturating_sub(self.newest).max(0);
            self.newest = self.newest.max(pts);
            let forgotten = if self.lead < 0 { more / FORGOTTEN } else { 0 };
            self.lead = self.lead.saturating_add(more + forgotten).min(EARLY);
        }
        self.lead > -LATE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_micros(41_667);

    /// Plays so many seconds from a server that finishes five seconds of the film at a time, `speed`
    /// times as fast as they play. Returns when the meter has had enough.
    fn watch(seconds: u32, speed: f64, pause: Option<u32>) -> Option<u32> {
        let start = Instant::now();
        let mut meter = Meter::new(0, start);
        let mut now = start;
        for n in 1..seconds * 24 {
            // What the decoder has taken before the next one is due.
            now += FRAME;
            if pause == Some(n / 24) && n % 24 == 0 {
                now += Duration::from_secs(600);
            }
            let made = f64::from(n / 120) * 5. / speed;
            let came = now.max(start + Duration::from_secs_f64(made));
            if !meter.read(now, came, Some((FRAME * n).as_micros() as i64)) {
                return Some(n / 24);
            }
            now = came;
        }
        None
    }

    #[test]
    fn a_server_that_keeps_up_may_hand_out_long_pieces() {
        for speed in [1., 1.05, 2., 20.] {
            assert_eq!(watch(3600, speed, None), None, "{speed}");
            assert_eq!(watch(3600, speed, Some(60)), None, "{speed}");
        }
    }

    #[test]
    fn a_server_that_is_too_slow_is_found_out_soon() {
        assert_eq!(watch(3600, 0.4, None), Some(5));
        assert!(watch(3600, 0.7, None).unwrap() <= 15);
        assert!(watch(3600, 0.9, None).unwrap() <= 50);
    }

    #[test]
    fn another_film_gets_another_chance() {
        let mut latest = Latest::default();
        latest.of("one").give_up();
        assert!(!latest.of("one").keeps_up());
        assert!(latest.of("two").keeps_up());
    }

    #[test]
    fn one_interruption_is_forgotten_and_many_are_not() {
        let hiccups = |every: u32| {
            let mut now = Instant::now();
            let mut meter = Meter::new(0, now);
            (1..3600 * 24u32).all(|n| {
                now += FRAME;
                let asked = now;
                if n % (every * 24) == 0 {
                    now += Duration::from_secs(1);
                }
                meter.read(asked, now, Some((FRAME * n).as_micros() as i64))
            })
        };
        assert!(hiccups(60));
        assert!(!hiccups(10));
    }

    #[test]
    fn sound_and_reordered_pictures_count_no_time_twice() {
        let start = Instant::now();
        let mut meter = Meter::new(0, start);
        for pts in [160_000, 80_000, 40_000, 120_000] {
            assert!(meter.read(start, start, Some(pts)));
            assert!(meter.read(start, start, None));
        }
        assert_eq!(meter.lead, 160_000);
    }
}
