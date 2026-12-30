// SPDX-License-Identifier: GPL-2.0-or-later
//! A signal on its way through the picture processor, until it is a picture.
//!
//! What a device sends is nothing to the processor at first, then something unknown, and a
//! picture after about a second. Its firmware can fail on this way. Both cases are known from
//! 1080p with 100 or 120 pictures per second over DVI after a 4K picture:
//! - It never finds out what arrives.
//! - It knows the picture, but sends it on with lines as long as those of 4K. That takes
//!   twice the time, and the converter does not know such a picture. `link` finds this out.
//!
//! Neither ends by itself, and it does not help to choose the same source again. But if the
//! processor has no source in between, it forgets the signal and begins from the start, and
//! then the picture is right. A device can also send what the TV cannot show at all, and
//! nothing helps against that. So each signal gets one new start and not more.
//!
//! `Arrival` only keeps count and decides. `picture` tells it what the processor sees and
//! gives the orders.
use crate::signal::Seen;
use std::time::{Duration, Instant};

/// How long a signal may be unknown. In ordinary changes it took the processor in the TV up
/// to 1.7 seconds.
const PATIENCE: Duration = Duration::from_secs(3);
/// What arrives within this time after an interruption by Lumo is the signal from before.
const COME_BACK: Duration = Duration::from_secs(10);

pub struct Arrival {
    seen: Seen,
    /// Since when it is like that.
    since: Instant,
    /// First recognized format in this search, even if it changes
    /// before uncover. This timestamp never drives an input decision.
    first_picture: Option<Instant>,
    /// Timing only. Keep the last measurement without a picture and
    /// the start of the one that first returned a recognized format.
    previous_query: Option<(Instant, Instant)>,
    recognized_query: Option<Instant>,
    /// Whether the socket has sent anything yet.
    has_sent: bool,
    /// Whether this signal has had its new start, and whether that did not help.
    is_second: bool,
    is_lost: bool,
    /// When Lumo has interrupted the signal, until something arrives again.
    interrupted: Option<Instant>,
}

impl Arrival {
    /// Somebody has just chosen a socket.
    pub fn new(now: Instant) -> Self {
        Self {
            seen: Seen::Nothing,
            since: now,
            first_picture: None,
            previous_query: None,
            recognized_query: None,
            has_sent: false,
            is_second: false,
            is_lost: false,
            interrupted: None,
        }
    }

    /// Avoid extra clock reads while showing an established picture.
    pub(crate) fn awaiting_picture(&self) -> bool {
        self.first_picture.is_none() && self.seen.picture().is_none()
    }

    /// Measure across the very same query that supplies the observation.
    /// Repeated empty answers matter even when the signal hasn't changed.
    pub(crate) fn measured(&mut self, seen: Seen, asked: Option<Instant>, now: Instant) {
        if let Some(start) = asked
            && self.awaiting_picture()
        {
            if seen.picture().is_some() {
                self.recognized_query = Some(start);
            } else {
                self.previous_query = Some((start, now));
            }
        }
        self.look(seen, now);
    }

    /// Take the next look at the socket.
    pub fn look(&mut self, seen: Seen, now: Instant) {
        if seen == self.seen {
            return;
        }
        let has_failed = self.is_lost || self.is_second && self.is_stuck(now);
        self.is_second = match (self.seen, seen) {
            // What comes next decides whether it is the same signal.
            (_, Seen::Nothing) => self.is_second,
            (Seen::Nothing, _) => {
                let interrupted = self.interrupted.take();
                self.is_second && interrupted.is_some_and(|since| now - since < COME_BACK)
            }
            // The processor has found out what it is.
            (Seen::Unknown, _) => self.is_second,
            (Seen::Picture(_), _) => false,
        };
        self.is_lost = self.is_second && has_failed;
        self.has_sent |= seen != Seen::Nothing;
        if let Seen::Picture(_) = seen {
            self.first_picture.get_or_insert(now);
        }
        (self.seen, self.since) = (seen, now);
    }

    /// Ages of the first and the current recognized format at uncover.
    /// Forget the first one so a later change starts a fresh measurement.
    pub fn picture_wait(&mut self, now: Instant) -> Option<(Duration, Duration)> {
        self.seen.picture()?;
        Some((now - self.first_picture.take()?, now - self.since))
    }

    /// Format once after uncover. Each age has the same origin as
    /// picture_wait, so no time spent logging separates measurements.
    pub(crate) fn query_times(&mut self, now: Instant) -> String {
        let previous = self.previous_query.take();
        let Some(start) = self.recognized_query.take() else {
            return String::new();
        };
        let age = |t| now.duration_since(t).as_millis();
        let mut times = format!(", query began {} ms before uncover", age(start));
        if let Some((begin, end)) = previous {
            use std::fmt::Write;
            let _ = write!(
                times,
                ", preceding query {} to {} ms before uncover",
                age(begin),
                age(end)
            );
        }
        times
    }

    /// Whether the processor should know by now what arrives.
    pub fn is_stuck(&self, now: Instant) -> bool {
        self.is_unknown_for(PATIENCE, now)
    }

    /// Whether something arrives, and nobody has known for this long what it is.
    pub fn is_unknown_for(&self, time: Duration, now: Instant) -> bool {
        self.seen == Seen::Unknown && now - self.since >= time
    }

    /// Whether anything arrives.
    pub fn has_signal(&self) -> bool {
        self.seen != Seen::Nothing
    }

    /// Whether this signal has not had its new start yet.
    pub fn is_first(&self) -> bool {
        !self.is_second
    }

    /// Whether only others can still help a socket without a picture: the processor sees
    /// nothing, or its new start has changed nothing.
    pub fn needs_others(&self) -> bool {
        self.seen == Seen::Nothing || self.is_second
    }

    /// The signal gets its new start now.
    pub fn start_again(&mut self, now: Instant) {
        *self = Self {
            has_sent: true,
            is_second: true,
            interrupted: Some(now),
            ..Self::new(now)
        };
    }

    /// Something else has interrupted the signal. It does not become another one by that.
    pub fn interrupt(&mut self, now: Instant) {
        self.interrupted = Some(now);
    }

    /// Whether a picture can still come of what the device sends. Many stop for a moment before
    /// they send something else.
    pub fn has_hope(&self, now: Instant) -> bool {
        match self.seen {
            Seen::Picture(_) => true,
            _ => self.has_sent && !self.is_lost && now - self.since < PATIENCE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Seen {
        Seen::from_chip([0x0057_00e3, 0, 0x0078_0001, 0, 0])
    }

    /// Tenths of a second.
    fn at(tenth: u64) -> Duration {
        Duration::from_millis(100 * tenth)
    }

    /// Look at a socket ten times per second for as long as `seen` says and return when its
    /// signal got a new start, and when a picture could still come.
    fn follow(tenths: u64, seen: impl Fn(u64) -> Seen) -> (Vec<u64>, Vec<bool>) {
        let begin = Instant::now();
        let mut arrival = Arrival::new(begin);
        let (mut starts, mut hopes) = (Vec::new(), Vec::new());
        for tenth in 0..tenths {
            let now = begin + at(tenth);
            arrival.look(seen(tenth), now);
            if arrival.is_first() && arrival.is_stuck(now) {
                arrival.start_again(now);
                starts.push(tenth);
            }
            hopes.push(arrival.has_hope(now));
        }
        (starts, hopes)
    }

    #[test]
    fn first_query_times_keep_the_last_empty_answer_and_survive_a_dropout() {
        let start = Instant::now();
        let now = |n| start + at(n);
        let mut input = Arrival::new(start);
        let observe = |input: &mut Arrival, seen, n| {
            let asked = input.awaiting_picture().then(|| now(n));
            input.measured(seen, asked, now(n + 1));
        };
        observe(&mut input, Seen::Unknown, 1);
        observe(&mut input, Seen::Unknown, 3);
        observe(&mut input, picture(), 5);
        observe(&mut input, Seen::Nothing, 7);
        observe(&mut input, picture(), 9);
        assert_eq!(input.picture_wait(now(12)), Some((at(6), at(2))));
        assert_eq!(
            input.query_times(now(12)),
            ", query began 700 ms before uncover, preceding query 900 to 800 ms before uncover"
        );
        assert!(!input.awaiting_picture());
        observe(&mut input, Seen::Nothing, 13);
        assert!(input.awaiting_picture());
        observe(&mut input, picture(), 15);
        assert_eq!(input.picture_wait(now(18)), Some((at(2), at(2))));
        assert_eq!(
            input.query_times(now(18)),
            ", query began 300 ms before uncover"
        );
        observe(&mut input, Seen::Nothing, 19);
        observe(&mut input, Seen::Unknown, 21);
        input.start_again(now(23));
        observe(&mut input, picture(), 24);
        assert_eq!(input.picture_wait(now(27)), Some((at(2), at(2))));
        assert_eq!(
            input.query_times(now(27)),
            ", query began 300 ms before uncover"
        );
    }

    #[test]
    fn recognition_times_follow_the_picture_across_a_brief_interruption() {
        let start = Instant::now();
        let now = |n| start + at(n);
        let mut signal = Arrival::new(start);
        signal.look(Seen::Unknown, now(1));
        assert_eq!(signal.picture_wait(now(2)), None);
        signal.look(picture(), now(3));
        signal.look(Seen::Nothing, now(4));
        assert_eq!(signal.picture_wait(now(5)), None);
        signal.look(picture(), now(6));
        signal.look(picture(), now(7));
        assert_eq!(signal.picture_wait(now(9)), Some((at(6), at(3))));
        assert_eq!(signal.picture_wait(now(10)), None);
        signal.look(Seen::Nothing, now(11));
        signal.look(picture(), now(12));
        assert_eq!(signal.picture_wait(now(14)), Some((at(2), at(2))));
        signal.look(Seen::Unknown, now(15));
        signal.look(picture(), now(16));
        signal.start_again(now(17));
        signal.look(picture(), now(18));
        assert_eq!(signal.picture_wait(now(22)), Some((at(4), at(4))));
    }

    #[test]
    fn an_ordinary_signal_has_the_time_that_it_needs() {
        let (starts, hopes) = follow(100, |tenth| match tenth {
            0..5 => Seen::Nothing,
            5..22 => Seen::Unknown,
            _ => picture(),
        });
        assert!(starts.is_empty());
        assert_eq!(hopes.iter().position(|hope| *hope), Some(5));
        assert!(hopes[5..].iter().all(|hope| *hope));
    }

    #[test]
    fn a_signal_that_the_tv_cannot_show_gets_one_new_start_and_then_no_more_hope() {
        let (starts, hopes) = follow(1000, |tenth| match tenth {
            // The processor sees it again half a second after its new start.
            5..36 | 40.. => Seen::Unknown,
            _ => Seen::Nothing,
        });
        assert_eq!(starts, [35]);
        let hope = |tenth: usize| (5..70).contains(&tenth);
        assert!((0..1000).all(|tenth| hopes[tenth] == hope(tenth)));
    }

    #[test]
    fn a_device_that_stops_for_a_moment_gives_no_reason_to_give_up() {
        let (_, hopes) = follow(200, |tenth| match tenth {
            10..20 | 45..55 => Seen::Unknown,
            20..25 | 55..100 => picture(),
            _ => Seen::Nothing,
        });
        // The last time it does not come back.
        let hope = |tenth: usize| (10..130).contains(&tenth);
        assert!((0..200).all(|tenth| hopes[tenth] == hope(tenth)));
    }

    #[test]
    fn what_comes_after_a_pause_or_a_picture_is_another_signal() {
        let (starts, _) = follow(300, |tenth| match tenth {
            5..60 | 70..90 | 120.. => Seen::Unknown,
            100..120 => picture(),
            _ => Seen::Nothing,
        });
        // The one from 70 on was too short.
        assert_eq!(starts, [35, 150]);
        let (starts, _) = follow(300, |tenth| match tenth {
            5..60 | 70.. => Seen::Unknown,
            _ => Seen::Nothing,
        });
        assert_eq!(starts, [35, 100]);
    }

    #[test]
    fn an_interruption_by_lumo_does_not_make_another_signal() {
        let begin = Instant::now();
        let mut arrival = Arrival::new(begin);
        // Nothing has been tried yet, so that is still possible afterwards.
        arrival.interrupt(begin);
        arrival.look(Seen::Unknown, begin + at(5));
        assert!(arrival.is_first() && !arrival.needs_others());
        arrival.start_again(begin + at(40));
        for (tenth, has_hope) in [(50, true), (90, false)] {
            arrival.look(Seen::Unknown, begin + at(tenth));
            assert!(!arrival.is_first() && arrival.needs_others());
            assert_eq!(arrival.has_hope(begin + at(tenth)), has_hope);
            arrival.interrupt(begin + at(tenth + 30));
            arrival.look(Seen::Nothing, begin + at(tenth + 31));
            // It has failed twice, so nobody needs to wait for it again.
            assert!(!arrival.has_hope(begin + at(tenth + 31)));
        }
        arrival.look(picture(), begin + at(130));
        assert!(!arrival.is_first() && arrival.has_hope(begin + at(130)));
        // After a long time it is something else.
        arrival.interrupt(begin + at(200));
        arrival.look(Seen::Nothing, begin + at(201));
        arrival.look(picture(), begin + at(301));
        assert!(arrival.is_first());
    }

    #[test]
    fn an_unknown_signal_counts_from_its_begin() {
        let begin = Instant::now();
        let mut arrival = Arrival::new(begin);
        assert!(!arrival.has_signal());
        arrival.look(Seen::Unknown, begin + at(10));
        assert!(arrival.has_signal());
        assert!(!arrival.is_unknown_for(at(50), begin + at(59)));
        assert!(arrival.is_unknown_for(at(50), begin + at(60)));
        arrival.look(picture(), begin + at(61));
        assert!(arrival.has_signal() && !arrival.is_unknown_for(at(0), begin + at(100)));
    }
}
