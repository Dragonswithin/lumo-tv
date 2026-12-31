// SPDX-License-Identifier: GPL-2.0-or-later
//! Which shape the pictures of a movie have on the screen, how large they are in the decoder, and
//! from which time on.
//!
//! The sender says the shape before the picture that begins with another one, see `Kind::VideoShape`.
//! That is the width and height with square dots. It is up to a second before this picture is on the
//! screen, and until then the display has to show the ones before it in their own shape. A movie that
//! says nothing fills the screen.
//!
//! The decoder does not know about the shape of the dots. 1920x804 with dots of 804:803 has the shape
//! of 1922x804 and still is 1920 wide in there. So `movie` reads the size in the decoder from the
//! headers of the pictures with `Size::all`, and all limits go by that. The shape only stands in for
//! it as long as no header has said anything.
use super::vp8;
use lumo_line::cast::h264;
use lumo_line::cast::video::{Code, hevc, vp9};
use std::collections::VecDeque;

/// The shape of the screen.
const USUAL: [u16; 2] = [16, 9];

/// How large a picture is for the decoder, whatever the shape of its dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    /// With the borders that fill its last blocks.
    pub coded: [u16; 2],
    /// Without them.
    pub visible: [u16; 2],
}

impl Size {
    fn plain(size: [u16; 2]) -> Self {
        Self {
            coded: size,
            visible: size,
        }
    }

    /// What the headers in front of a picture say, the first one first. Most pictures have none.
    pub fn all(code: Code, head: &[u8]) -> Vec<Self> {
        match code {
            Code::H264 => h264::sequences(head)
                .map(|set| Self {
                    coded: set.coded,
                    visible: set.visible,
                })
                .collect(),
            Code::Hevc => hevc::headers(head)
                .flatten()
                .map(|set| Self {
                    // No decoder has more than such a number can say.
                    coded: set.coded.map(|side| side.try_into().unwrap_or(u16::MAX)),
                    visible: set.visible,
                })
                .collect(),
            Code::Vp9 => (vp9::pictures(head).into_iter().flatten())
                .filter_map(|picture| picture.size().map(Self::plain))
                .collect(),
            Code::Vp8 => vp8::size(head).map(Self::plain).into_iter().collect(),
        }
    }

    /// Whether the decoder takes such a picture at any rate.
    pub fn fits(self, code: Code) -> bool {
        code.holds(self.coded) && code.rate(self.visible).is_some()
    }
}

/// Pictures of one shape and size.
struct Part {
    shape: [u16; 2],
    /// Nothing until a header has said it.
    size: Option<Size>,
    /// The time of the first picture, which can still be on its way.
    from: Option<i64>,
}

impl Part {
    fn size(&self) -> Size {
        self.size.unwrap_or(Size::plain(self.shape))
    }
}

/// The part on the screen and those behind it.
#[derive(Default)]
pub(super) struct Shapes(VecDeque<Part>);

impl Shapes {
    /// The next picture begins with this one. Without a header of its own it is as large in the
    /// decoder as those before it.
    pub fn announce(&mut self, shape: [u16; 2]) {
        self.0.pop_back_if(|part| part.from.is_none());
        let size = self.0.back().and_then(|part| part.size);
        self.0.push_back(Part {
            shape,
            size,
            from: None,
        });
    }

    /// The next picture has this size in the decoder. It can change without another shape. In a movie
    /// that never says its shape, nobody asks for it.
    pub fn measure(&mut self, size: Size) {
        let Some(last) = self.0.back_mut() else {
            return;
        };
        if last.from.is_none() || last.size.is_none() {
            last.size = Some(size);
        } else if last.size != Some(size) {
            let shape = last.shape;
            self.0.push_back(Part {
                shape,
                size: Some(size),
                from: None,
            });
        }
    }

    /// The shape of the part that comes in now, even if the display still shows the one before.
    pub fn incoming(&self) -> Option<[u16; 2]> {
        self.0.back().map(|part| part.shape)
    }

    /// The visible size of that part, for a decoder update while feeding it.
    pub fn incoming_size(&self) -> Option<[u16; 2]> {
        self.0.back().map(|part| part.size().visible)
    }

    /// The size of the last part if it has no picture yet. This can be well ahead of the display
    /// clock.
    pub fn pending(&self) -> Option<Size> {
        let part = self.0.back().filter(|part| part.from.is_none());
        part.map(Part::size)
    }

    /// A picture with this time has come.
    pub fn note(&mut self, pts: i64) {
        if let Some(Part { from, .. }) = self.0.back_mut() {
            from.get_or_insert(pts);
        }
    }

    /// The part at this time. The time never goes back.
    fn part(&mut self, position: i64) -> Option<&Part> {
        let has_begun = |part: &Part| part.from.is_some_and(|from| from <= position);
        while self.0.get(1).is_some_and(has_begun) {
            self.0.pop_front();
        }
        self.0.front()
    }

    /// The visible size of the pictures in the decoder at this time, as far as anybody has said it.
    pub fn size_at(&mut self, position: i64) -> Option<[u16; 2]> {
        self.part(position).map(|part| part.size().visible)
    }

    /// The shape on the screen at this time, and the usual one if the movie says nothing.
    pub fn at(&mut self, position: i64) -> [u16; 2] {
        self.part(position).map_or(USUAL, |part| part.shape)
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
        assert_eq!((shapes.size_at(0), shapes.at(0)), (None, USUAL));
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

    #[test]
    fn the_size_in_the_decoder_is_not_the_shape_on_the_screen() {
        let film = Size {
            coded: [1920, 816],
            visible: [1920, 804],
        };
        let small = Size::plain([1280, 536]);
        let mut shapes = Shapes::default();
        // Nobody has said a shape, so there is nothing to compare with.
        shapes.measure(film);
        assert_eq!(shapes.size_at(0), None);
        shapes.announce([1922, 804]);
        assert_eq!(shapes.pending(), Some(Size::plain([1922, 804])));
        shapes.measure(film);
        assert_eq!(shapes.pending(), Some(film));
        shapes.note(0);
        assert_eq!(
            (shapes.size_at(0), shapes.at(0)),
            (Some([1920, 804]), [1922, 804])
        );
        // The same header comes again with every key picture.
        shapes.measure(film);
        assert_eq!((shapes.pending(), shapes.0.len()), (None, 1));
        // Another size in the same shape, and then another shape without a header.
        shapes.measure(small);
        shapes.note(1_000);
        assert_eq!(
            (shapes.size_at(999), shapes.at(999)),
            (Some([1920, 804]), [1922, 804])
        );
        assert_eq!(shapes.size_at(1_000), Some([1280, 536]));
        assert_eq!(shapes.at(1_000), [1922, 804]);
        shapes.announce(HD);
        assert_eq!(
            (shapes.incoming(), shapes.pending()),
            (Some(HD), Some(small))
        );
        assert_eq!(shapes.incoming_size(), Some([1280, 536]));
    }
}
