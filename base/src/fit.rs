// SPDX-License-Identifier: GPL-2.0-or-later
//! How large a picture is on the screen, and where.
//!
//! A `Fit` is what a person can set. Together with the shape of a picture it makes a
//! `Frame`: the part of the picture that is visible, and the part of the screen that it
//! fills. The rest of the screen is black. All of this is plain geometry. `picture` hands
//! the frame to the picture processor, which can only do this for HDMI-1 to HDMI-4.
use crate::{HEIGHT, WIDTH};

/// How a picture gets onto a screen of another shape. The names are the words of the TV's
/// network interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aspect {
    /// All of the picture in its own shape, as large as the screen allows.
    Normal,
    /// The 4:3 middle of the picture fills the screen. That removes the bars at the sides
    /// of an old program that a channel sends in a wide picture.
    Stretch,
    /// All of the picture fills the screen, whatever its shape is.
    Wide,
    /// Like `Normal`, but `ZOOM` times as large. That removes bars above and below.
    Zoom,
}

/// The shape of old programs.
const OLD: f32 = 4.0 / 3.0;
/// A wide program inside an old picture has bars above and below, and the old picture has
/// some at its sides. This much larger, the program fills the screen exactly. A film in
/// 2.39:1 keeps bars of only 5 lines.
const ZOOM: f32 = 4.0 / 3.0;
/// The width and the height of the screen, in the units of a `Frame`.
const SCREEN: [f32; 2] = [WIDTH as f32, HEIGHT as f32];
/// What one step of the size moves an edge, as a part of the picture. Old TVs hid up to a
/// twentieth of the picture behind each edge, and some devices still allow for that. All
/// 50 steps make up for it.
const STEP: f32 = 0.05 / 50.0;
/// What one step of the position moves the picture: whole pixels, so that it stays sharp.
/// All 50 steps are about as far as those of the size.
const MOVE: [f32; 2] = [2.0, 1.0];

/// What a person has set. The numbers go from -50 to 50.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub aspect: Aspect,
    /// How far the left and the right edge move outward, in steps of the picture's width.
    pub wider: i8,
    /// The same for the upper and the lower edge and the picture's height.
    pub higher: i8,
    /// How far the picture moves.
    pub right: i8,
    pub up: i8,
}

impl Fit {
    /// All of the picture in its own shape, in the middle of the screen.
    pub const USUAL: Self = Self {
        aspect: Aspect::Normal,
        wider: 0,
        higher: 0,
        right: 0,
        up: 0,
    };

    /// Where a picture has to be that is `shape` times as wide as high.
    pub fn frame(&self, shape: f32) -> Frame {
        let [width, height] = self.size(shape);
        let larger = |steps: i8| 1.0 + 2.0 * f32::from(steps) * STEP;
        let right = f32::from(self.right) * MOVE[0];
        let up = f32::from(self.up) * MOVE[1];
        Frame {
            across: Side::cut(width * larger(self.wider), right, SCREEN[0]),
            down: Side::cut(height * larger(self.higher), -up, SCREEN[1]),
        }
    }

    /// The width and the height of the whole picture. What does not fit on the screen is
    /// not visible.
    fn size(&self, shape: f32) -> [f32; 2] {
        let [width, height] = SCREEN;
        let whole = [width.min(height * shape), height.min(width / shape)];
        match self.aspect {
            Aspect::Normal => whole,
            Aspect::Stretch => [width * (shape / OLD).max(1.0), height],
            Aspect::Wide => SCREEN,
            Aspect::Zoom => whole.map(|length| length * ZOOM),
        }
    }
}

/// One direction of a `Frame`: from left to right, or from the top down.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Side {
    /// Where the visible part of the picture begins and ends, from 0 to 1.
    part: [f32; 2],
    /// Where it is on the screen.
    place: [f32; 2],
}

impl Side {
    /// Leave out what is not on the screen. The picture has about this length on it. It is
    /// this far from the middle of the screen. The processor can only place whole pixels.
    fn cut(length: f32, moved: f32, screen: f32) -> Self {
        let border = ((screen - length) / 2.0).round();
        let length = screen - 2.0 * border;
        let first = border + moved;
        let place = [first, first + length].map(|edge| edge.clamp(0.0, screen));
        let part = place.map(|edge| (edge - first) / length);
        Self { part, place }
    }
}

/// The visible part of a picture and its place on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    across: Side,
    down: Side,
}

impl Frame {
    /// The length of `words`.
    pub const WORDS: usize = 27;

    /// The form that the picture processor takes: two zeros, six rectangles and a one. A
    /// rectangle is its left, right, upper and lower edge as floating-point numbers. The
    /// first two belong to the picture: all of it, and the visible part. The next two are
    /// the same for the screen, and the last two are all of the screen again.
    ///
    /// The numbers go straight into the steps of its scaler. All of a 1080p picture makes
    /// it take exactly one step per pixel, so such a picture stays sharp.
    pub fn words(&self) -> [u32; Self::WORDS] {
        /// The width and the height of every picture for the processor.
        const UNITS: f32 = 2000.0;
        let Self { across, down } = self;
        let units = |part: [f32; 2]| part.map(|edge| edge * UNITS);
        let screen = [[0.0, SCREEN[0]], [0.0, SCREEN[1]]];
        let rectangles = [
            [[0.0, UNITS]; 2],
            [units(across.part), units(down.part)],
            screen,
            [across.place, down.place],
            screen,
            screen,
        ];
        let mut words = [0; Self::WORDS];
        for (word, edge) in words[2..]
            .iter_mut()
            .zip(rectangles.iter().flatten().flatten())
        {
            *word = edge.to_bits();
        }
        words[Self::WORDS - 1] = 1;
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: f32 = 16.0 / 9.0;

    fn with(aspect: Aspect) -> Fit {
        Fit {
            aspect,
            ..Fit::USUAL
        }
    }

    /// The visible part in thousandths, and its place on the screen in pixels: left, right,
    /// top and bottom.
    fn seen(fit: Fit, shape: f32) -> [[i32; 4]; 2] {
        let Frame { across, down } = fit.frame(shape);
        let [part, place] = [[across.part, down.part], [across.place, down.place]];
        let round = |sides: [[f32; 2]; 2], by: f32| {
            let [[left, right], [top, bottom]] = sides;
            [left, right, top, bottom].map(|edge| (edge * by).round() as i32)
        };
        [round(part, 1000.0), round(place, 1.0)]
    }

    const WHOLE: [i32; 4] = [0, 1000, 0, 1000];
    const FULL: [i32; 4] = [0, 1920, 0, 1080];

    #[test]
    fn a_wide_picture_fills_the_screen() {
        assert_eq!(seen(with(Aspect::Normal), NEW), [WHOLE, FULL]);
        assert_eq!(seen(with(Aspect::Wide), NEW), [WHOLE, FULL]);
        let middle = [125, 875, 0, 1000];
        assert_eq!(seen(with(Aspect::Stretch), NEW), [middle, FULL]);
        let inside = [125, 875, 125, 875];
        assert_eq!(seen(with(Aspect::Zoom), NEW), [inside, FULL]);
    }

    #[test]
    fn an_old_picture_has_bars_at_its_sides_unless_somebody_wants_none() {
        let bars = [240, 1680, 0, 1080];
        assert_eq!(seen(with(Aspect::Normal), OLD), [WHOLE, bars]);
        assert_eq!(seen(with(Aspect::Wide), OLD), [WHOLE, FULL]);
        assert_eq!(seen(with(Aspect::Stretch), OLD), [WHOLE, FULL]);
        // The wide program inside it has exactly these lines.
        let wide = [0, 1000, 125, 875];
        assert_eq!(seen(with(Aspect::Zoom), OLD), [wide, FULL]);
    }

    #[test]
    fn the_picture_of_a_cinema_has_bars_above_and_below() {
        let bars = [0, 1920, 34, 1046];
        assert_eq!(seen(with(Aspect::Normal), 4096.0 / 2160.0), [WHOLE, bars]);
        // A film in 2.39:1 inside a wide picture.
        let film = 1920.0 / 2.39 * ZOOM;
        assert!((4.0..5.0).contains(&((1080.0 - film) / 2.0)));
    }

    #[test]
    fn all_steps_make_up_for_a_twentieth_at_each_edge() {
        let larger = Fit {
            wider: 50,
            higher: 50,
            ..Fit::USUAL
        };
        let part = [45, 955, 45, 955];
        assert_eq!(seen(larger, NEW), [part, FULL]);
        let smaller = Fit {
            wider: -50,
            higher: -50,
            ..Fit::USUAL
        };
        let place = [96, 1824, 54, 1026];
        assert_eq!(seen(smaller, NEW), [WHOLE, place]);
    }

    #[test]
    fn a_moved_picture_leaves_the_screen_on_one_side() {
        let moved = Fit {
            right: 50,
            up: 50,
            ..Fit::USUAL
        };
        let [part, place] = seen(moved, NEW);
        assert_eq!(part, [0, 948, 46, 1000]);
        assert_eq!(place, [100, 1920, 0, 1030]);
        // Something that is larger than the screen only shows another part.
        let zoomed = Fit {
            aspect: Aspect::Zoom,
            up: 50,
            ..Fit::USUAL
        };
        assert_eq!(seen(zoomed, NEW), [[125, 875, 160, 910], FULL]);
    }

    #[test]
    fn every_edge_is_on_a_whole_pixel_of_the_screen() {
        let steps = [-50, -33, -7, -1, 0, 1, 8, 29, 50];
        let words = [Aspect::Normal, Aspect::Stretch, Aspect::Wide, Aspect::Zoom];
        for (aspect, shape) in words
            .into_iter()
            .flat_map(|a| [(a, NEW), (a, OLD), (a, 1.9)])
        {
            for (size, position) in steps.into_iter().flat_map(|s| steps.map(|p| (s, p))) {
                let fit = Fit {
                    aspect,
                    wider: size,
                    higher: size,
                    right: position,
                    up: position,
                };
                let Frame { across, down } = fit.frame(shape);
                for (side, screen) in [(across, SCREEN[0]), (down, SCREEN[1])] {
                    let [first, last] = side.place;
                    assert_eq!((first.fract(), last.fract()), (0.0, 0.0), "{fit:?}");
                    assert!(0.0 <= first && first < last && last <= screen, "{fit:?}");
                    let [begin, end] = side.part;
                    assert!(0.0 <= begin && begin < end && end <= 1.0, "{fit:?}");
                }
            }
        }
    }

    #[test]
    fn a_moved_picture_keeps_its_size_to_the_pixel() {
        for right in [-50, -11, 3, 50] {
            let fit = Fit {
                right,
                ..Fit::USUAL
            };
            let Side { part, place } = fit.frame(NEW).across;
            let pixels = (part[1] - part[0]) * SCREEN[0];
            assert!((pixels - (place[1] - place[0])).abs() < 0.001, "{right}");
        }
    }

    #[test]
    fn the_processor_gets_six_rectangles() {
        let words = with(Aspect::Normal).frame(OLD).words();
        assert_eq!((words[0], words[1], words[26]), (0, 0, 1));
        let edges: Vec<_> = words[2..26]
            .iter()
            .map(|word| f32::from_bits(*word))
            .collect();
        assert_eq!(edges[..4], [0.0, 2000.0, 0.0, 2000.0]);
        assert_eq!(edges[4..8], edges[..4]);
        assert_eq!(edges[8..12], [0.0, 1920.0, 0.0, 1080.0]);
        assert_eq!(edges[12..16], [240.0, 1680.0, 0.0, 1080.0]);
        assert_eq!(edges[16..20], edges[8..12]);
        assert_eq!(edges[20..], edges[8..12]);
    }
}
