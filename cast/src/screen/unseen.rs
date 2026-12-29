// SPDX-License-Identifier: GPL-2.0-or-later
//! How often Google's receiver may draw while the TV shows something else.
//!
//! The receiver does not know that nobody sees its page. A page that moves would be drawn 60 times
//! per second for as long as its app is open, and that takes the graphics chip and the memory from
//! everything else. The TV's decoder made 56 instead of 58 pictures per second in 1440p behind such a
//! page. The receiver only goes on after the answer that its last page is on the screen, see
//! `frames`. So `screen` holds that answer back for a page that nobody sees, for as long as this
//! file says, and gives it at once when somebody chooses Chromecast.
//!
//! The answer never stays out altogether. The receiver's graphics thread waits for it, and an app
//! that needs this thread could not follow its phone any more.
use std::time::{Duration, Instant};

/// An app can load while the TV shows something else or is off, and it should be ready when somebody
/// chooses Chromecast. The slowest one needs 18 seconds on the TV until its movie begins. `screen`
/// begins anew with `default` when somebody starts an app.
const START: Duration = Duration::from_secs(20);
/// From one picture to the next after that.
const REST: Duration = Duration::from_secs(1);
/// A page that has not moved for so long can be another app when it moves again. This has to be
/// more than `REST` and the time for one picture on a busy TV.
const STILL: Duration = Duration::from_secs(3);

/// Since when the page moves without being seen, and its last picture.
#[derive(Default)]
pub struct Unseen(Option<(Instant, Instant)>);

impl Unseen {
    /// A picture of the page is finished. Gives how long the receiver has to wait for the answer.
    pub fn rest(&mut self, now: Instant, is_seen: bool) -> Duration {
        if is_seen {
            self.0 = None;
            return Duration::ZERO;
        }
        let moving = self.0.filter(|(_, last)| now < *last + STILL);
        let begin = moving.map_or(now, |(begin, _)| begin);
        self.0 = Some((begin, now));
        if now < begin + START {
            Duration::ZERO
        } else {
            REST
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Duration = Duration::from_micros(16_667);

    /// Draw until `end`, as a page does that always moves. Gives the number of pictures.
    fn draw(unseen: &mut Unseen, now: &mut Instant, end: Instant, is_seen: bool) -> u32 {
        let mut pictures = 0;
        while *now < end {
            *now += unseen.rest(*now, is_seen) + PICTURE;
            pictures += 1;
        }
        pictures
    }

    #[test]
    fn a_page_that_nobody_sees_gets_time_to_load_and_then_one_picture_per_second() {
        let (mut unseen, mut now) = (Unseen::default(), Instant::now());
        let begin = now;
        let loading = draw(&mut unseen, &mut now, begin + START, false);
        assert!((1199..=1201).contains(&loading), "{loading}");
        let minute = now + Duration::from_secs(60);
        let later = draw(&mut unseen, &mut now, minute, false);
        assert!((58..=60).contains(&later), "{later}");
    }

    #[test]
    fn a_page_on_the_screen_never_waits_and_gets_its_time_again_afterwards() {
        let (mut unseen, mut now) = (Unseen::default(), Instant::now());
        let hidden = now + START * 2;
        draw(&mut unseen, &mut now, hidden, false);
        let seen = now + Duration::from_secs(5);
        let pictures = draw(&mut unseen, &mut now, seen, true);
        assert!((299..=301).contains(&pictures), "{pictures}");
        assert_eq!(unseen.rest(now, false), Duration::ZERO);
        assert_eq!(unseen.rest(now + PICTURE, false), Duration::ZERO);
    }

    #[test]
    fn a_page_that_has_stood_still_may_be_another_app() {
        let (mut unseen, mut now) = (Unseen::default(), Instant::now());
        let end = now + START * 2;
        draw(&mut unseen, &mut now, end, false);
        assert_eq!(unseen.rest(now, false), REST);
        assert_eq!(unseen.rest(now + STILL, false), Duration::ZERO);
        // One that shows a new picture every few seconds costs next to nothing.
        for _ in 0..20 {
            now += STILL * 2;
            assert_eq!(unseen.rest(now, false), Duration::ZERO);
        }
    }
}
