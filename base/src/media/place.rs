// SPDX-License-Identifier: GPL-2.0-or-later
//! Where the pictures of a movie belong on the screen.
//!
//! The usual place is the middle, as large as their shape allows. A page of the Cast receiver can
//! also have its movie in a part of the screen, or cut off or stretched. It leaves a hole there and
//! says where that is, see `Kind::VideoPlace`. For nearly all movies the hole is the usual place.
//!
//! The picture processor can need half a second for a new place, and this program does nothing else
//! meanwhile. So a page is not followed blindly:
//!
//! - A hole that is only a pixel or two from the usual place is that place.
//! - The qualities of one film are rounded to whole pixels, each for itself. So a film with black bars
//!   can be a row higher in one than in the other. That is no other place, and it stays in the one
//!   that it has.
//! - While a page moves its movie, the pictures stay where they are.
//! - The base knows the shape of a new movie before the page does. Until then the hole is that of the
//!   movie before, which would squeeze the new pictures. So a hole of another shape than theirs only
//!   counts if the page leaves it like that for a while.
//! - A page that hides its movie can name a hole of no size, or one beside the screen. That is no
//!   place, and the pictures keep theirs.
use crate::fit::{Fit, Frame, NEAR};
use std::time::{Duration, Instant};

/// How long a page has to leave its movie in one place before the pictures go there.
const SETTLED: Duration = Duration::from_millis(250);
/// How long a page may take to lay itself out for pictures of another shape.
const LAID_OUT: Duration = Duration::from_secs(1);
/// Shapes that are less than this apart are the same. The sizes of one movie are whole numbers of
/// pixels: 426x240 differs from 1920x1080 by 0.2 percent.
const ALIKE: f32 = 0.01;

/// Keep the page's rectangle for later comparisons. If it asked for the usual fit,
/// a change of decoder size must not turn it into a request to stretch the film.
#[derive(Clone, Copy)]
struct Accepted {
    area: [i16; 4],
    fitted: bool,
}

#[derive(Default)]
pub(super) struct Place {
    /// Where the page has had the movie last, while it could be seen: from the left, from the top, the
    /// width and the height. And since when.
    wish: Option<([i16; 4], Instant)>,
    /// Where the pictures are because of that.
    accepted: Option<Accepted>,
    /// The width of the pictures by their height.
    shape: f32,
    /// Since when pictures of that shape come out of the decoder.
    since: Option<Instant>,
}

impl Place {
    pub fn move_to(&mut self, area: [i16; 4], now: Instant) {
        if Frame::at(area).snapped().is_large_enough() {
            self.wish = Some((area, now));
        }
    }

    /// The first picture of the movie has come out of the decoder.
    pub fn begin(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// Where pictures of this width and height go now. `last` is what this has said before, also in the
    /// stream before a seek, which can begin again in another quality.
    pub fn frame(&mut self, [width, height]: [u16; 2], last: Option<Frame>, now: Instant) -> Frame {
        let shape = f32::from(width) / f32::from(height);
        let usual = Fit::USUAL.frame(shape).snapped();
        self.follow(shape, &usual, now);
        let own = self
            .accepted
            .filter(|a| !a.fitted)
            .map(|a| Frame::at(a.area).snapped());
        let wanted = own.filter(|own| !own.is_near(&usual)).unwrap_or(usual);
        // Always from the place that the pictures really have, so small steps cannot add up.
        last.filter(|last| last.is_near(&wanted)).unwrap_or(wanted)
    }

    fn follow(&mut self, shape: f32, usual: &Frame, now: Instant) {
        if (shape - self.shape).abs() > ALIKE * self.shape {
            self.since = self.since.map(|_| now);
            self.accepted = self.accepted.filter(|a| has_shape(a.area, shape));
        }
        self.shape = shape;
        let Some((area, wished)) = self.wish else {
            return;
        };
        // The page can change its height just before the decoder changes size. Compare it
        // with the last accepted hole first. Against the old picture the two independent
        // roundings can put the same edge three pixels apart. Keep the latest wish in case
        // the shape changes and the old hole no longer fits.
        if self
            .accepted
            .is_some_and(|a| a.area == area || Frame::at(a.area).is_near(&Frame::at(area)))
        {
            return;
        }
        let is_over = |since: Instant, time| now.saturating_duration_since(since) >= time;
        let counts = match self.since {
            Some(since) if !has_shape(area, shape) => is_over(since.max(wished), LAID_OUT),
            None => has_shape(area, shape),
            Some(since) => wished <= since || is_over(wished, SETTLED),
        };
        if counts {
            let fitted = Frame::at(area).snapped().is_near(usual);
            self.accepted = Some(Accepted { area, fitted });
        }
    }
}

/// Whether pictures of this shape fill the area without being squeezed.
fn has_shape([_, _, width, height]: [i16; 4], shape: f32) -> bool {
    let [width, height] = [width, height].map(f32::from);
    (width - height * shape).abs() <= NEAR || (height - width / shape).abs() <= NEAR
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: [u16; 2] = [1920, 1080];
    const OLD: [u16; 2] = [640, 480];
    const ALL: [i16; 4] = [0, 0, 1920, 1080];
    /// The hole of a movie in the old shape as large as the screen, and a small one of a wide movie.
    const OLD_HOLE: [i16; 4] = [240, 0, 1440, 1080];
    const SMALL: [i16; 4] = [192, 216, 768, 432];

    /// A movie that has begun at the time zero, and what `frame` says so many milliseconds later. The
    /// last one is what it has said before.
    struct Trial(Place, Instant, Option<Frame>);

    impl Trial {
        fn new(wish: Option<[i16; 4]>) -> Self {
            let (mut place, now) = (Place::default(), Instant::now());
            if let Some(area) = wish {
                place.move_to(area, now);
            }
            place.begin(now);
            Self(place, now, None)
        }

        fn at(&mut self, shape: [u16; 2], ms: u64) -> Frame {
            let now = self.1 + Duration::from_millis(ms);
            *self.2.insert(self.0.frame(shape, self.2, now))
        }

        fn move_to(&mut self, area: [i16; 4], ms: u64) {
            self.0.move_to(area, self.1 + Duration::from_millis(ms));
        }
    }

    fn at(area: [i16; 4]) -> Frame {
        Frame::at(area)
    }

    #[test]
    fn a_movie_without_a_word_from_the_page_is_as_large_as_its_shape_allows() {
        let mut trial = Trial::new(None);
        assert_eq!(trial.at(WIDE, 0), at(ALL));
        assert_eq!(trial.at(OLD, 5_000), at(OLD_HOLE));
        assert_eq!(trial.at([1080, 1920], 5_000), at([656, 0, 608, 1080]));
        // The smallest sizes of a movie are not quite as wide. That is no other place.
        assert_eq!(trial.at([426, 240], 9_000), at(ALL));
    }

    #[test]
    fn a_seek_goes_on_in_the_place_of_the_movie() {
        // The receiver says it again before the first picture.
        let (mut place, now) = (Place::default(), Instant::now());
        assert_eq!(place.frame(WIDE, None, now), at(ALL));
        place.move_to(SMALL, now);
        assert_eq!(place.frame(WIDE, None, now), at(SMALL));
        place.begin(now);
        assert_eq!(place.frame(WIDE, None, now), at(SMALL));
    }

    #[test]
    fn the_pictures_wait_until_the_page_has_stopped_moving_them() {
        let mut trial = Trial::new(Some(ALL));
        assert_eq!(trial.at(WIDE, 0), at(ALL));
        for step in 1..=10_i16 {
            let ms = 1_000 + 33 * step as u64;
            trial.move_to(
                [19 * step, 21 * step, 1920 - 112 * step, 1080 - 63 * step],
                ms,
            );
            assert_eq!(trial.at(WIDE, ms), at(ALL));
        }
        trial.move_to(SMALL, 1_350);
        assert_eq!(trial.at(WIDE, 1_599), at(ALL));
        assert_eq!(trial.at(WIDE, 1_600), at(SMALL));
        // And back.
        trial.move_to(ALL, 9_000);
        assert_eq!(trial.at(WIDE, 9_100), at(SMALL));
        assert_eq!(trial.at(WIDE, 9_250), at(ALL));
    }

    #[test]
    fn the_hole_of_the_movie_before_does_not_squeeze_the_next_one() {
        let mut trial = Trial::new(Some(OLD_HOLE));
        assert_eq!(trial.at(WIDE, 0), at(ALL));
        trial.move_to(ALL, 400);
        for ms in [400, 2_000, 60_000] {
            assert_eq!(trial.at(WIDE, ms), at(ALL));
        }
        // The same in the middle of a movie: advertisements can have another shape.
        assert_eq!(trial.at(OLD, 70_000), at(OLD_HOLE));
        trial.move_to(OLD_HOLE, 70_400);
        assert_eq!(trial.at(OLD, 80_000), at(OLD_HOLE));
    }

    #[test]
    fn a_page_can_stretch_a_movie_if_it_means_it() {
        // Nothing comes out of the decoder yet, however long that takes.
        let (mut place, now) = (Place::default(), Instant::now());
        place.move_to(ALL, now);
        let begun = now + Duration::from_secs(4);
        assert_eq!(place.frame(OLD, None, begun), at(OLD_HOLE));
        place.begin(begun);
        let mut trial = Trial(place, begun, None);
        assert_eq!(trial.at(OLD, 999), at(OLD_HOLE));
        assert_eq!(trial.at(OLD, 1_000), at(ALL));
        // Another size of the same shape changes nothing.
        assert_eq!(trial.at([320, 240], 1_100), at(ALL));
    }

    #[test]
    fn a_pixel_or_two_are_not_worth_another_place() {
        // A film in 3840x1714 and what a real page has said about it.
        let mut trial = Trial::new(Some([2, 111, 1917, 857]));
        let usual = Fit::USUAL.frame(3840.0 / 1714.0);
        for ms in [0, 5_000] {
            assert_eq!(trial.at([3840, 1714], ms), usual);
        }
    }

    #[test]
    fn a_new_quality_of_a_wide_film_keeps_its_place() {
        // The sizes of one film in two qualities, 855 and 856 rows high on this screen.
        let [small, large] = [[1280, 570], [1920, 856]];
        let mut trial = Trial::new(None);
        let first = trial.at(small, 0);
        assert_ne!(first, Fit::USUAL.frame(1920.0 / 856.0));
        for ms in 1..=4 {
            assert_eq!(trial.at(large, 6_000 * ms), first);
            assert_eq!(trial.at(small, 6_000 * ms + 3_000), first);
        }
        // Small steps count together as soon as somebody could see them.
        assert_eq!(trial.at([1920, 858], 60_000), first);
        let moved = trial.at([1920, 860], 61_000);
        assert_eq!(moved, Fit::USUAL.frame(1920.0 / 860.0));
        assert_eq!(trial.at([1920, 858], 62_000), moved);
        // The same with a page that says where it has the film.
        let mut trial = Trial::new(Some([0, 112, 1920, 857]));
        assert_eq!(trial.at(small, 0), trial.at(large, 6_000));
    }

    #[test]
    fn a_seek_into_another_quality_does_not_move_a_wide_film() {
        let [small, large] = [[1280, 570], [1920, 856]];
        for hole in [None, Some([0, 113, 1920, 857])] {
            let last = Trial::new(hole).at(large, 0);
            // The stream after a seek knows nothing of the one before.
            let after = |shape| Trial(Trial::new(hole).0, Instant::now(), Some(last)).at(shape, 0);
            assert_eq!([after(small), after(large)], [last; 2]);
            // An advertisement has a place of its own, and the film comes back to its own one.
            assert_eq!(after(WIDE), at(ALL));
        }
    }

    #[test]
    fn a_seek_to_a_larger_picture_then_a_return_keeps_the_low_opening() {
        let [small, large] = [[1280, 570], [1920, 856]];
        let [low, high] = [[0, 113, 1920, 855], [0, 113, 1920, 857]];
        let first = Trial::new(Some(low)).at(small, 0);
        // The movie that replaces the old one first hears the page at the new size.
        // On the way back the page may lead the decoder, or the decoder may go first.
        for at in [3_150, 4_200] {
            let mut trial = Trial::new(Some(high));
            trial.2 = Some(first);
            assert_eq!(trial.at(large, 0), first);
            if at < 4_000 {
                trial.move_to(low, at);
                assert_eq!(trial.at(large, 3_900), first);
            }
            assert_eq!(trial.at(small, 4_000), first);
            if at > 4_000 {
                trial.move_to(low, at);
            }
            assert_eq!(trial.at(small, 4_600), first);
            // A different layout on the page still goes through.
            trial.move_to(SMALL, 5_000);
            assert_eq!(trial.at(WIDE, 6_000), Frame::at(SMALL));
        }
    }

    #[test]
    fn a_quality_change_can_move_the_page_before_the_new_picture_arrives() {
        // Cast asks for a top of 112.5 on both streams, rounded to 113.
        // It first asks about 0.8 s before the change reaches the processor.
        let [small, large] = [[1280, 570], [1920, 856]];
        let [low, high] = [[0, 113, 1920, 855], [0, 113, 1920, 857]];
        let mut trial = Trial::new(Some(low));
        let first = trial.at(small, 0);
        trial.move_to(high, 5_200);
        assert_eq!(trial.at(small, 5_600), first);
        assert_eq!(trial.at(large, 6_000), first);
        trial.move_to(low, 11_200);
        assert_eq!(trial.at(large, 11_600), first);
        assert_eq!(trial.at(small, 12_000), first);
    }

    #[test]
    fn small_moves_of_the_page_count_from_the_last_accepted_hole() {
        let [x, y, w, h] = SMALL;
        let mut trial = Trial::new(Some(SMALL));
        assert_eq!(trial.at(WIDE, 0), at(SMALL));
        // The page changes its mind while a larger move is still pending.
        trial.move_to([x + 30, y, w, h], 1_000);
        trial.move_to([x + 2, y, w, h], 1_100);
        assert_eq!(trial.at(WIDE, 1_400), at(SMALL));
        let moved = [x + 4, y, w, h];
        trial.move_to(moved, 1_500);
        assert_eq!(trial.at(WIDE, 1_750), at(moved));
        trial.move_to(SMALL, 2_000);
        assert_eq!(trial.at(WIDE, 2_250), at(SMALL));
    }

    #[test]
    fn a_movie_that_the_page_hides_stays_where_it_is() {
        for hidden in [[0; 4], [900, 500, 32, 18], [1920, 0, 1920, 1080]] {
            let mut trial = Trial::new(Some(SMALL));
            assert_eq!(trial.at(WIDE, 0), at(SMALL));
            trial.move_to(hidden, 1_000);
            assert_eq!(trial.at(WIDE, 60_000), at(SMALL));
            // One that the page has not shown yet gets the usual place.
            let mut trial = Trial::new(Some(hidden));
            assert_eq!(trial.at(WIDE, 60_000), at(ALL));
            trial.move_to(SMALL, 61_000);
            assert_eq!(trial.at(WIDE, 61_250), at(SMALL));
        }
    }
}
