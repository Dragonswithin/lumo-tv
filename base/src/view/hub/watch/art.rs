// SPDX-License-Identifier: GPL-2.0-or-later
//! Still illustrations for Watch. The sky fades into the TV's ink behind
//! the text. There are no decoded covers, thumbnails or playback frames.
use crate::area::Area;
use crate::canvas::Canvas;
use crate::color::mix;
use crate::shape::{convex, line};
use crate::view::style::{GOLD, INK, SOFT, WHITE};

/// Opaque colors in 256 steps. Using integers keeps the ARM and host
/// pictures the same, including at the edges of the sun and mountains.
fn tint(from: u32, to: u32, share: i32) -> u32 {
    0xff00_0000 | mix(from, to, share.clamp(0, 256) as u32)
}

// Heights in 256ths of a pixel, for a smooth edge on a shallow slope.
// Draw the light on each face separately from the blue side of the ridge.
type Ridge = (&'static [(i32, i32)], u32);
const HILLS: &[Ridge] = &[
    (
        &[
            (416, 401),
            (754, 276),
            (1150, 362),
            (1200, 332),
            (1328, 419),
            (1386, 382),
            (1512, 339),
            (1604, 384),
            (1772, 219),
            (1920, 275),
        ],
        0xffc4_7972,
    ),
    (
        &[
            (416, 380),
            (1000, 359),
            (1218, 448),
            (1352, 462),
            (1448, 420),
            (1550, 403),
            (1732, 292),
            (1920, 255),
        ],
        0xff93_606e,
    ),
    (
        &[
            (416, 389),
            (627, 283),
            (768, 323),
            (836, 275),
            (876, 289),
            (953, 191),
            (1038, 250),
            (1070, 330),
            (1138, 359),
            (1247, 435),
            (1438, 514),
            (1920, 456),
        ],
        0xffe4_9b78,
    ),
    (
        &[
            (416, 389),
            (627, 283),
            (768, 323),
            (836, 275),
            (876, 293),
            (911, 252),
            (939, 263),
            (963, 247),
            (988, 279),
            (1019, 275),
            (1070, 330),
            (1138, 359),
            (1247, 435),
            (1438, 514),
            (1920, 456),
        ],
        0xffb0_6767,
    ),
    (
        &[
            (416, 389),
            (627, 283),
            (768, 323),
            (807, 305),
            (837, 328),
            (873, 312),
            (911, 252),
            (939, 263),
            (967, 305),
            (1011, 319),
            (1067, 379),
            (1247, 435),
            (1438, 514),
            (1920, 456),
        ],
        0xff3f_415b,
    ),
    (
        &[
            (416, 400),
            (722, 386),
            (887, 436),
            (1111, 412),
            (1306, 517),
            (1491, 455),
            (1665, 338),
            (1702, 331),
            (1782, 231),
            (1810, 252),
            (1888, 183),
            (1920, 205),
        ],
        0xffef_996f,
    ),
    (
        &[
            (416, 400),
            (722, 386),
            (887, 436),
            (1111, 412),
            (1306, 517),
            (1491, 455),
            (1665, 355),
            (1714, 351),
            (1720, 373),
            (1772, 302),
            (1800, 312),
            (1843, 280),
            (1887, 206),
            (1920, 216),
        ],
        0xff30_3c56,
    ),
    (
        &[
            (416, 515),
            (683, 461),
            (961, 481),
            (1132, 492),
            (1364, 559),
            (1604, 524),
            (1767, 460),
            (1920, 397),
        ],
        0xff1a_3044,
    ),
];

fn height(x: i32, points: &[(i32, i32)]) -> i32 {
    for pair in points.windows(2) {
        let ((a, b), (c, d)) = (pair[0], pair[1]);
        if x < c {
            return b * 256 + (x - a) * (d - b) * 256 / (c - a);
        }
    }
    i32::MAX
}

fn sky(x: i32, y: i32, dusk: u32) -> u32 {
    let d = (x - 1394).pow(2) + (y - 336).pow(2);
    // A soft falloff keeps the clock in shade and avoids a sharp halo.
    let radius = (256 - (d >> 10)).max(0);
    let glow = (radius * radius * (y - 70).clamp(0, 256)) >> 16;
    let light = tint(dusk, GOLD, glow);
    tint(
        light,
        tint(0xff76_786a, 0xffff_efbc, (y - 157) * 5 / 4),
        128 * 128 - d,
    )
}

fn terrain(heights: &[i32; HILLS.len()], x: i32, y: i32, dusk: u32) -> u32 {
    // Work from front to back. The sky never needs drawing beneath a
    // mountain. Only the one-pixel edge needs the color behind it.
    if y >= 183 {
        let mut edge = None;
        for (&top, &(_, shade)) in heights.iter().zip(HILLS).rev() {
            match y * 256 - top {
                256.. => return edge.map_or(shade, |(light, cover)| tint(shade, light, cover)),
                cover @ 1.. if edge.is_none() => edge = Some((shade, cover)),
                _ => {}
            }
        }
        if let Some((light, cover)) = edge {
            return tint(sky(x, y, dusk), light, cover);
        }
    }
    sky(x, y, dusk)
}

/// The place of the landscape. It fades into the ink at the left and below.
pub(super) const LANDSCAPE: Area = Area::new(416, 0, 1504, 580);

/// Draw all of it. This is only fast enough to do it once, see `Picture`.
pub(super) fn landscape(canvas: &mut Canvas) {
    let columns: Vec<[i32; HILLS.len()]> = (LANDSCAPE.x..LANDSCAPE.right())
        .map(|x| std::array::from_fn(|n| height(x, HILLS[n].0)))
        .collect();
    canvas.paint_rows(LANDSCAPE, |left, y, row| {
        let dusk = tint(0xff11_2334, 0xff4a_5267, y - 64);
        let dusk = tint(dusk, 0xffdd_806c, (y - 218) * 2);
        let fade = ((580 - y) * 3).min(256);
        for (x, pixel) in (left..).zip(row) {
            let heights = &columns[(x - LANDSCAPE.x) as usize];
            let color = terrain(heights, x, y, dusk);
            let exposure = (((x - 416) * 2 / 7).min(256) * fade) >> 8;
            *pixel = tint(INK, color, exposure);
        }
    });
    for (x, y, w) in [
        (720, 175, 312),
        (1030, 264, 230),
        (1328, 314, 276),
        (1492, 225, 344),
    ] {
        let (l, r, t) = (x as f32, (x + w) as f32, y as f32);
        let cloud = convex([
            (l, t + 9.),
            (l + w as f32 * 0.56, t),
            (r, t + 4.),
            (r - 84., t + 10.),
        ]);
        canvas.draw(Area::new(x, y, w, 11), 0x32ff_e9ce, cloud);
    }
    for (x, y, r) in [
        (785, 105, 2),
        (878, 68, 2),
        (1073, 83, 1),
        (1121, 141, 2),
        (1226, 43, 2),
        (1474, 64, 2),
        (1546, 36, 1),
        (1690, 175, 2),
        (1788, 78, 1),
        (1878, 38, 2),
    ] {
        canvas.rounded(Area::new(x, y, r * 2, r * 2), r, 0x6acd_e3e5);
    }
    for (x, y, w) in [(1298., 151., 23.), (1222., 209., 16.), (1469., 174., 13.)] {
        let area = Area::new(
            (x - w - 4.) as i32,
            (y - w) as i32,
            2 * w as i32 + 8,
            w as i32 + 6,
        );
        for side in [-w, w] {
            let up = if side > 0. { 0.76 } else { 0.49 };
            let wing = line((x, y), (x + side * 0.42, y - w * up * 0.8), w / 4.);
            let tip = line(
                (x + side * 0.42, y - w * up * 0.8),
                (x + side, y - w * up),
                w / 4.,
            );
            canvas.draw(area, 0xff1c_2937, |x, y| wing(x, y).min(tip(x, y)));
        }
    }
    // Overlapping silhouettes hide their own bases at the edge of the shelf.
    for (x, h) in [
        (823, 75),
        (854, 95),
        (889, 80),
        (927, 153),
        (966, 89),
        (997, 113),
        (1031, 75),
        (1068, 96),
        (1114, 47),
        (1150, 65),
        (1215, 44),
        (1255, 56),
        (1326, 37),
        (1564, 54),
        (1610, 74),
        (1651, 112),
        (1694, 93),
        (1731, 146),
        (1767, 94),
        (1794, 160),
        (1831, 124),
        (1868, 201),
        (1900, 331),
    ] {
        pine(canvas, x, h);
    }
}

fn pine(canvas: &mut Canvas, x: i32, height: i32) {
    let top = 580 - height;
    let span = height / 4;
    if canvas
        .visible(Area::new(x - span, top, 2 * span, height))
        .is_empty()
    {
        return;
    }
    let h = height as f32;
    let center = x as f32;
    for i in 0..5 {
        let y = top as f32 + h * i as f32 * 0.16;
        let w = h * (0.062 + i as f32 * 0.045);
        let end = y + h * 0.36;
        let tree = convex([(center, y), (center + w, end), (center - w, end)]);
        canvas.draw(
            Area::new(x - span, y as i32, 2 * span, 580 - y as i32),
            INK,
            tree,
        );
    }
}

// Keep each scene at its natural aspect on a wide shelf with only one
// favorite. At four pins the center of the drawing still fits the card.
pub(super) fn poster(canvas: &mut Canvas, area: Area, id: &str, wrapped: bool) {
    let picture = match id {
        "store" => coast,
        "guide" => orbit,
        "assistant" => waves,
        _ => dawn,
    };
    let width = area.width;
    // Lift the shade by one line when the label wraps over the picture.
    let light_at_top = if wrapped { 199 } else { 268 };
    canvas.paint(area, |x, y| {
        let (x, y) = (x - area.x, y - area.y);
        let scene = picture((x - width + 560).max(0), y);
        // Stronger shade under the title, including a second line on a
        // narrow card. The corners meet the solid ink behind the shelf.
        let light = (light_at_top - y * 3 / 2)
            .min(x - width + 668)
            .clamp(30, 256);
        let dx = 22 - x.min(width - 1 - x);
        let dy = 22 - y.min(area.height - 1 - y);
        let edge = if dx > 0 && dy > 0 {
            (23 * 23 - dx * dx - dy * dy) * 6
        } else {
            256
        };
        tint(INK, scene, light.min(edge))
    });
    if matches!(id, "store" | "guide") {
        for (x, y, r) in [
            (49, 22, 1),
            (105, 39, 2),
            (128, 84, 1),
            (219, 39, 1),
            (238, 88, 1),
            (248, 22, 2),
            (259, 65, 1),
            (501, 28, 1),
            (534, 86, 1),
        ] {
            let left = area.right() - 560 + x;
            if left > area.x + 24 {
                canvas.rounded(Area::new(left, area.y + y, r * 2, r * 2), r, SOFT);
            }
        }
        let (x, y) = (area.right() - 292, area.y + 18);
        canvas.rounded(Area::new(x - 5, y - 1, 12, 3), 1, WHITE);
        canvas.rounded(Area::new(x, y - 6, 2, 13), 1, WHITE);
    }
}

fn coast(x: i32, y: i32) -> u32 {
    let mut color = tint(0xff12_344e, 0xff3a_9ca6, y + x / 4);
    // Moon, beams and lantern.
    let moon = (x - 322).pow(2) + (y - 52).pow(2);
    color = tint(color, 0xffff_f4c9, (49 * 49 - moon) * 3);
    let d = (x - 441).abs();
    if d > 17 && d < 284 && (y - 36).abs() * 9 < d {
        color = tint(color, 0xffff_eaa4, 81 - d / 5);
    }
    if y > 112 + (x - 148).abs() / 8 || y > 156 - (x - 225).abs() / 5 {
        color = 0xff10_596c;
    }
    if y > 148 - (x - 262).abs() / 6 {
        color = 0xff12_364e;
    }
    if y > 146 {
        color = 0xff1a_4c65;
    }
    if d <= 12 + (y - 46) / 10 && y > 42 {
        color = if (70..95).contains(&y) {
            0xfffc_eacc
        } else {
            GOLD
        };
    }
    if d < 14 && (25..45).contains(&y) {
        color = 0xffff_e395;
    }
    if d <= 19 && (d <= y - 8 && y <= 25 || (45..52).contains(&y)) {
        color = INK;
    }
    if y > 112 + d / 3 || y > 105 + (560 - x) / 2 {
        color = 0xff0c_2538;
    }
    color
}

fn orbit(x: i32, y: i32) -> u32 {
    let mut color = tint(0xff20_1e43, 0xff76_456b, x / 3);
    let (dx, dy) = (x - 351, y - 68);
    let sphere = dx * dx + dy * dy;
    let side = 8 * dy + 3 * dx;
    let ellipse = (dx * 8 - dy * 3).pow(2) / 64 + side * side;
    let ring = (238 * 238 - ellipse).min(ellipse - 198 * 198);
    let gold = tint(0xffc1_91ae, 0xffff_d28e, (x - 180) * 2);
    color = tint(color, gold, ring / 12);
    let light = (dx - 39).pow(2) + (dy + 100).pow(2);
    let surface = tint(0xffff_dda8, 0xffca_706e, light / 23);
    let surface = tint(surface, 0xff34_2246, (light - 3800) / 56);
    color = tint(color, surface, 105 * 105 - sphere);
    if side > 0 {
        color = tint(color, gold, ring / 12);
    }
    let moon = (x - 186).pow(2) + (y - 14).pow(2);
    let small = tint(
        0xffff_be84,
        0xff36_2048,
        ((x - 203).pow(2) + (y - 1).pow(2)) / 5,
    );
    tint(color, small, (25 * 25 - moon) * 5)
}

fn waves(x: i32, y: i32) -> u32 {
    // A family of offset crests. The deep edge under each catches the
    // light of the next, like the repeating bars of the Lumo mark.
    let dx = x - 374;
    let curve = y - dx * dx / 322;
    let sea = tint(0xff13_3249, 0xff36_9498, x / 2);
    let crest = tint(0xff40_c2b3, 0xff14_6387, (x - 290).max(0));
    let layer = (curve + 163).rem_euclid(46);
    let color = tint(crest, 0xff0a_3859, layer * 3 + y / 2);
    tint(sea, color, (curve + 118) * 12)
}

fn dawn(x: i32, y: i32) -> u32 {
    let sky = tint(0xff38_3967, 0xffed_9072, (x / 4 + y) * 2 - 122);
    let sun = (x - 410).pow(2) + (y - 88).pow(2);
    let mut color = tint(sky, 0xffff_e6ac, (55 * 55 - sun) * 2);
    if y > 42 + (x - 236).abs() / 2 || y > 14 + (x - 552).abs() * 2 / 3 {
        color = 0xff6a_4a68;
    }
    if y > 120 - (x - 405).abs() / 4 {
        color = 0xff2b_3157;
    }
    if y > 160 - (x - 232).abs() / 4 {
        color = INK;
    }
    color
}

#[cfg(test)]
mod tests {
    use super::*;

    // Measure the artwork before lettering, so even a different clock,
    // input label or line break has the contrast of the TV menus.
    fn readable(canvas: &Canvas, ink: u32, bounds: Area, stride: usize) {
        let light = |color: u32| {
            let channel = |shift: u32| {
                let c = ((color >> shift) & 255) as f32 / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let pixels = canvas.pixels();
        let mut brightest = 0.0_f32;
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                brightest = brightest.max(light(pixels[y as usize * stride + x as usize]));
            }
        }
        let ratio = (light(ink) + 0.05) / (brightest + 0.05);
        assert!(ratio >= 4.5, "{bounds:?} has contrast {ratio:.2}");
    }

    #[test]
    fn input_clock_and_two_line_favorites_stay_legible() {
        let mut canvas = Canvas::new();
        canvas.rounded(Area::SCREEN, 0, INK);
        landscape(&mut canvas);
        readable(&canvas, SOFT, Area::new(1260, 94, 564, 44), crate::WIDTH);
        readable(&canvas, WHITE, Area::new(96, 234, 864, 92), crate::WIDTH);
        let area = Area::new(0, 0, 414, 188);
        let mut card = Canvas::sized(area);
        poster(&mut card, area, "hdmi3", true);
        readable(&card, WHITE, Area::new(30, 19, 140, 32), 414);
        readable(&card, WHITE, Area::new(30, 73, 354, 93), 414);
    }
}
