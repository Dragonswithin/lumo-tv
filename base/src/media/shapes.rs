// SPDX-License-Identifier: GPL-2.0-or-later
//! For which width and height the pictures of a movie were made, and from which time on.
//!
//! The receiver says it before the picture that begins with another one, see `Kind::VideoShape`.
//! That is up to a second before this picture is on the screen, and until then the display has to
//! show the ones before it in their own shape. A movie that says nothing fills the screen.
use std::collections::VecDeque;

/// The shape of the screen.
const USUAL: [u16; 2] = [16, 9];

/// Each shape with the time of its first picture, which can still be on its way.
#[derive(Default)]
pub(super) struct Shapes(VecDeque<([u16; 2], Option<i64>)>);

impl Shapes {
    /// The next picture begins with this one.
    pub fn announce(&mut self, shape: [u16; 2]) {
        self.0.pop_back_if(|(_, from)| from.is_none());
        self.0.push_back((shape, None));
    }

    /// The size to use for a decoder update while feeding the new
    /// part, even if the display still shows the preceding part.
    pub fn incoming(&self) -> Option<[u16; 2]> {
        self.0.back().map(|(shape, _)| *shape)
    }

    /// The last announcement that has no picture yet. This can be
    /// well ahead of the size at the display clock.
    pub fn pending(&self) -> Option<[u16; 2]> {
        self.0
            .back()
            .and_then(|&(size, from)| from.is_none().then_some(size))
    }

    /// A picture with this time has come.
    pub fn note(&mut self, pts: i64) {
        if let Some((_, from @ None)) = self.0.back_mut() {
            *from = Some(pts);
        }
    }

    /// What the movie has said about its picture at this time. The time never goes back.
    pub fn known(&mut self, position: i64) -> Option<[u16; 2]> {
        let has_begun = |from: Option<i64>| from.is_some_and(|from| from <= position);
        while (self.0.get(1)).is_some_and(|(_, from)| has_begun(*from)) {
            self.0.pop_front();
        }
        self.0.front().map(|(shape, _)| *shape)
    }

    /// The same, and the usual one if it says nothing.
    pub fn at(&mut self, position: i64) -> [u16; 2] {
        self.known(position).unwrap_or(USUAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: [u16; 2] = [1280, 720];
    const OLD: [u16; 2] = [640, 480];
    const UPRIGHT: [u16; 2] = [1080, 1920];

    #[test]
    fn a_shape_counts_when_its_first_picture_is_on_the_screen() {
        let mut shapes = Shapes::default();
        assert_eq!((shapes.known(0), shapes.at(0)), (None, USUAL));
        shapes.announce(HD);
        // It is known before the first picture, so that everything can be ready for that.
        assert_eq!(shapes.at(0), HD);
        [0, 40, 20].into_iter().for_each(|pts| shapes.note(pts));
        shapes.announce(OLD);
        assert_eq!(shapes.incoming(), Some(OLD));
        assert_eq!(shapes.at(50), HD);
        shapes.note(1_000);
        assert_eq!([shapes.at(999), shapes.at(1_000)], [HD, OLD]);
        assert_eq!(shapes.at(5_000), OLD);
    }

    #[test]
    fn a_seek_begins_with_the_shape_of_its_own_place() {
        let mut shapes = Shapes::default();
        // The older pictures before that place are never seen.
        for (shape, pts) in [(HD, 0), (OLD, 500), (UPRIGHT, 2_000)] {
            shapes.announce(shape);
            shapes.note(pts);
        }
        assert_eq!(shapes.at(1_200), OLD);
        assert_eq!(shapes.at(2_000), UPRIGHT);
    }

    #[test]
    fn shapes_without_a_picture_take_no_room() {
        let mut shapes = Shapes::default();
        (0..1_000).for_each(|_| shapes.announce(OLD));
        shapes.announce(HD);
        assert_eq!((shapes.0.len(), shapes.at(0)), (1, HD));
    }
}
