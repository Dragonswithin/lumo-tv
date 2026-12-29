// SPDX-License-Identifier: GPL-2.0-or-later
//! The arithmetic of colors.
//!
//! A pixel is `0xAARRGGBB`. Its color is not multiplied with its alpha, because the picture
//! processor does that when it lays the screen layer over the video. A pixel with the alpha
//! 0 is clear and always 0.
//!
//! `fade` is for a picture that is only partly there. `Inks` is for letters: it remembers
//! what comes out of their edges.

/// `a` times `b`, both 0 to 255 for nothing to all.
pub const fn part(a: u32, b: u32) -> u32 {
    let product = a * b + 128;
    (product + (product >> 8)) >> 8
}

/// The color of a pixel after another color was laid over it. `above` is the alpha of
/// that color, 1 to 255.
pub fn over(pixel: u32, color: u32, above: u32) -> u32 {
    let below = part(pixel >> 24, 255 - above);
    let alpha = above + below;
    // How much of the new color, 0 to 256. Without a division for the common cases.
    let share = match below {
        0 => 256,
        _ if alpha == 255 => above + (above >> 7),
        _ => (above * 256 + alpha / 2) / alpha,
    };
    alpha << 24 | mix(pixel, color, share)
}

/// A pixel with a color over it. `cover` is how much of it the color covers, 0 to 255.
pub fn laid(pixel: u32, color: u32, cover: u32) -> u32 {
    match part(color >> 24, cover) {
        0 => pixel,
        255 => color,
        above => over(pixel, color, above),
    }
}

/// 65536 times the way back from a color that is multiplied by this alpha.
const WHOLE: [u32; 256] = {
    let mut whole = [0; 256];
    let mut alpha = 1;
    while alpha < 256 {
        whole[alpha as usize] = (255 * 65536 + alpha / 2) / alpha;
        alpha += 1;
    }
    whole
};

/// Copy pixels whose colors are multiplied by their alpha, as WebKit paints them. The screen layer
/// does that itself, so it needs the whole colors.
#[inline(never)]
pub fn straighten(to: &mut [u32], from: &[u32]) {
    // Neighbors are often alike.
    let (mut last, mut new) = (0, 0);
    for (to, from) in to.iter_mut().zip(from) {
        if *from != last {
            last = *from;
            let alpha = last >> 24;
            let part = |shift: u32| {
                let part = (last >> shift & 255) * WHOLE[alpha as usize];
                ((part + (1 << 15)) >> 16).min(255) << shift
            };
            new = match alpha {
                0 => 0,
                255 => last,
                _ => alpha << 24 | part(16) | part(8) | part(0),
            };
        }
        *to = new;
    }
}

/// Copy pixels of which only a part is there, 0 to 255.
#[inline(never)]
pub fn fade(to: &mut [u32], from: &[u32], presence: u32) {
    if presence == 255 {
        return to.copy_from_slice(from);
    }
    // Neighbors are often alike.
    let (mut last, mut new) = (0, 0);
    for (to, from) in to.iter_mut().zip(from) {
        if *from != last {
            last = *from;
            new = laid(0, last, presence);
        }
        *to = new;
    }
}

/// A color between two others: 0 is the first, 256 the second. Without alpha.
pub const fn mix(from: u32, to: u32, share: u32) -> u32 {
    const RED_AND_BLUE: u32 = 0xff_00ff;
    const GREEN: u32 = 0x00_ff00;
    // Two colors at once: there is room for the product of one between them.
    let odd = (from & RED_AND_BLUE) * (256 - share) + (to & RED_AND_BLUE) * share;
    let even = (from & GREEN) * (256 - share) + (to & GREEN) * share;
    odd >> 8 & RED_AND_BLUE | even >> 8 & GREEN
}

/// The same color with another alpha, 0 to 255.
pub const fn with_alpha(color: u32, alpha: u32) -> u32 {
    color & 0xff_ffff | alpha << 24
}

/// A pixel that is covered as a whole, in the unit of `Ink::on`.
pub const FULL: u8 = 128;

/// A color for letters. Nearly all of a text stands on a single color, the ground. What the
/// ground becomes at an edge is worked out only once for each cover.
pub struct Ink {
    pub color: u32,
    ground: u32,
    /// For each cover, 0 to `FULL`. 0 is not worked out yet.
    known: [u32; FULL as usize + 1],
}

impl Ink {
    /// The color of a pixel under a part of a letter that covers so much of it, 0 to `FULL`.
    pub fn on(&mut self, pixel: u32, cover: u8) -> u32 {
        let known = self.known[usize::from(cover)];
        if pixel == self.ground && known != 0 {
            known
        } else {
            self.work_out(pixel, cover)
        }
    }

    #[inline(never)]
    fn work_out(&mut self, pixel: u32, cover: u8) -> u32 {
        let full = u32::from(FULL);
        let cover_of_255 = (u32::from(cover) * 255 + full / 2) / full;
        let new = match part(self.color >> 24, cover_of_255) {
            0 => pixel,
            above => over(pixel, self.color, above),
        };
        if pixel == self.ground {
            self.known[usize::from(cover)] = new;
        }
        new
    }
}

/// The last inks. A page takes turns between a few.
#[derive(Default)]
pub struct Inks(Vec<Ink>);

impl Inks {
    const MOST: usize = 4;

    /// The ink of this color for this ground.
    pub fn of(&mut self, color: u32, ground: u32) -> &mut Ink {
        let is_it = |ink: &Ink| (ink.color, ink.ground) == (color, ground);
        // The last one is first, and the one that nobody needed for the longest time goes.
        if let Some(place) = self.0.iter().position(is_it) {
            self.0[..=place].rotate_right(1);
        } else {
            self.0.truncate(Self::MOST - 1);
            let known = [0; FULL as usize + 1];
            self.0.insert(
                0,
                Ink {
                    color,
                    ground,
                    known,
                },
            );
        }
        &mut self.0[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINT: u32 = 0xff72_edc6;

    #[test]
    fn the_layer_gets_back_what_webkit_has_multiplied() {
        for alpha in 0..=255_u32 {
            // As the layer multiplies.
            let part = |color: u32| (color * alpha + 127) / 255;
            for color in 0..=255 {
                let painted = alpha << 24 | part(color) << 16 | part(255 - color) << 8;
                let mut whole = [1; 2];
                straighten(&mut whole, &[painted; 2]);
                let [red, green] = [16, 8].map(|shift| whole[0] >> shift & 255);
                assert_eq!(whole[0], whole[1]);
                let shown = alpha << 24 | part(red) << 16 | part(green) << 8;
                assert_eq!(shown, painted, "{alpha} {color}");
                assert_eq!(whole[0] >> 24, alpha);
            }
        }
    }

    #[test]
    fn a_part_of_a_picture_is_the_picture_over_nothing() {
        let picture = [0, 0, MINT, MINT, 0x8072_edc6, 0x0100_0000, 0, 0xffff_ffff];
        for presence in 0..=255 {
            let mut part = [0x1234_5678; 8];
            fade(&mut part, &picture, presence);
            assert_eq!(part, picture.map(|color| laid(0, color, presence)));
        }
    }

    #[test]
    fn colors_mix_as_they_should() {
        // Over nothing only the alpha changes, over a full color only the color.
        assert_eq!(over(0, 0xff12_3456, 128), 0x8012_3456);
        assert_eq!(over(0xff00_0000, 0xffff_ffff, 128), 0xff80_8080);
        // Half over half: three quarters, and two thirds of that are the upper color.
        let both = over(0x8000_0000, 0xffff_ffff, 128);
        assert_eq!(both >> 24, 192);
        assert!((168..=171).contains(&(both & 255)));
        assert_eq!(mix(0x102030, 0xa0b0c0, 0), 0x102030);
        assert_eq!(mix(0x102030, 0xa0b0c0, 256), 0xa0b0c0);
    }

    #[test]
    fn inks_are_the_same_as_without_a_memory() {
        let mut inks = Inks::default();
        for round in 0..3 {
            for (color, ground) in [(MINT, 0), (MINT, 0xec0a_1720), (0x4012_3456, 0xec0a_1720)] {
                for cover in 0..=FULL {
                    for pixel in [ground, 0x8000_00ff] {
                        let above = part(color >> 24, (u32::from(cover) * 255 + 64) / 128);
                        let expected = if above > 0 {
                            over(pixel, color, above)
                        } else {
                            pixel
                        };
                        assert_eq!(inks.of(color, ground).on(pixel, cover), expected, "{round}");
                    }
                }
            }
            inks.of(round, round);
        }
        assert_eq!(inks.0.len(), Inks::MOST);
        let first = inks.of(MINT, 0);
        assert_eq!((first.color, first.ground), (MINT, 0));
    }
}
