// SPDX-License-Identifier: GPL-2.0-or-later
//! The colors, the panels and the small drawings that all elements share.
//!
//! Only dark colors let the picture shine through. Bright ones are opaque, so that they
//! look the same over every picture.
use crate::area::Area;
use crate::canvas::Canvas;
use crate::color::{mix, part, with_alpha};
use crate::shape::{circle, convex, line, outline};

/// The part of the screen that all elements keep to. A TV may cut off a twentieth of the
/// picture at each edge: 96 pixels at the sides, and 54 above and below.
pub const SAFE: Area = Area::new(96, 64, 1728, 956);

/// `INK`, `WHITE`, `SOFT`, `MINT` and `GOLD` are the colors of Lumo's Home app. `DIM` is
/// as dark as letters may be. On `GLASS` over a white picture, its contrast still is 4.5
/// to 1.
pub const INK: u32 = 0xff0a_1720;
pub const WHITE: u32 = 0xfff4_f5ef;
pub const SOFT: u32 = 0xffb0_c5cf;
pub const DIM: u32 = 0xff86_9ca8;
pub const MINT: u32 = 0xff72_edc6;
pub const GOLD: u32 = 0xffff_bf80;
/// What is off, like the volume of a silent TV.
pub const QUIET: u32 = 0xff34_4a57;

/// The ground of a panel lets an eighth of the picture through, and the one of the menu,
/// with its many words, a little less.
pub const GLASS: u32 = with_alpha(INK, 0xe0);
pub const THICK_GLASS: u32 = with_alpha(INK, 0xec);
pub const RIM: u32 = 0xff3a_4f5c;

/// A page under a keyboard or menu shows around the edges, including
/// the rounded corners. Leave solid ink beneath the panel so the words
/// of the page cannot mix with the ones on top. Skip the hidden drawing.
pub(super) fn behind_panel(
    canvas: &mut Canvas,
    panel: Area,
    radius: i32,
    page: impl Fn(&mut Canvas),
) {
    if panel.is_empty() {
        return page(canvas);
    }
    // Outside of the round corners the page is there.
    let sides = [panel.x, panel.right() - radius];
    let ends = [panel.y, panel.bottom() - radius];
    let corners = sides.map(|x| ends.map(|y| Area::new(x, y, radius, radius)));
    let beside = Area::SCREEN.without(panel);
    for area in beside.chain(corners.into_iter().flatten()) {
        if !canvas.visible(area).is_empty() {
            canvas.within(area, &page);
        }
    }
    canvas.rounded(panel, radius, INK);
}

/// The dark ground of an element.
pub fn panel(canvas: &mut Canvas, area: Area, radius: i32) {
    canvas.rounded(area, radius, GLASS);
    canvas.rim(area, radius, 2, RIM);
}

/// What looks different after a box with round corners has gone from one place to another
/// and everything else, also in the box, stands still.
pub fn moved(before: Area, after: Area, radius: i32) -> Vec<Area> {
    if before.common(after).is_empty() {
        return vec![before, after];
    }
    // What a box covers without the columns, or without the rows, of its corners.
    let without = |area: Area, x: i32, y: i32| {
        Area::new(
            area.x + x,
            area.y + y,
            area.width - 2 * x,
            area.height - 2 * y,
        )
    };
    let covered = |x, y| without(before, x, y).common(without(after, x, y));
    let (high, wide) = (covered(radius, 0), covered(0, radius));
    let size = |area: Area| area.width * area.height;
    let same = if size(high) > size(wide) { high } else { wide };
    before.around(after).without(same).collect()
}

/// The same color with only a part of it there, 0 to 1.
pub fn faded(color: u32, presence: f32) -> u32 {
    with_alpha(color, part(color >> 24, (presence * 255.0) as u32))
}

/// A color between two others: 0 is the first, 1 the second.
pub fn between(from: u32, to: u32, share: f32) -> u32 {
    let share = (share * 256.0) as u32;
    let alpha = ((from >> 24) * (256 - share) + (to >> 24) * share) >> 8;
    with_alpha(mix(from, to, share), alpha)
}

/// The place of a loudspeaker around 0, 0.
pub const SPEAKER_AREA: Area = Area::new(-34, -28, 72, 56);

/// A loudspeaker. Of its two waves, the first `waves` are bright. It has a cross instead if
/// there is no sound.
pub fn speaker(canvas: &mut Canvas, color: u32, waves: usize) {
    let area = SPEAKER_AREA;
    canvas.rounded(Area::new(-28, -10, 16, 20), 4, color);
    let cone = [(-18.0, -9.0), (0.0, -24.0), (0.0, 24.0), (-18.0, 9.0)];
    canvas.draw(area, color, convex(cone));
    if waves == 0 {
        canvas.draw(area, color, line((12.0, -10.0), (32.0, 10.0), 6.0));
        canvas.draw(area, color, line((12.0, 10.0), (32.0, -10.0), 6.0));
        return;
    }
    for (i, radius) in [17.0, 31.0].into_iter().enumerate() {
        let ring = outline(circle(0.0, 0.0, radius), 6.0);
        // A quarter of the ring, to the right.
        let quarter = |x: f32, y: f32| (y.abs() - x) * std::f32::consts::FRAC_1_SQRT_2;
        let color = if i < waves {
            color
        } else {
            with_alpha(color, 0x48)
        };
        canvas.draw(area, color, move |x, y| ring(x, y).max(quarter(x, y)));
    }
}

/// A screen around 0, 0: there is a picture.
pub fn screen(canvas: &mut Canvas, color: u32) {
    let area = Area::new(-30, -24, 60, 48);
    canvas.rounded(Area::new(-28, -22, 56, 36), 7, color);
    canvas.draw(area, color, line((-11.0, 20.0), (11.0, 20.0), 5.0));
}

/// The moon around 0, 0: a device sleeps.
pub fn moon(canvas: &mut Canvas, color: u32) {
    let (full, shadow) = (circle(-2.0, 2.0, 21.0), circle(9.0, -7.0, 18.0));
    let area = Area::new(-26, -22, 52, 48);
    canvas.draw(area, color, move |x, y| full(x, y).max(-shadow(x, y)));
}

/// Three lines around 0, 0: the menu.
pub fn lines(canvas: &mut Canvas, color: u32) {
    for y in [-18, -3, 12] {
        canvas.rounded(Area::new(-22, y, 44, 6), 3, color);
    }
}

/// An HDMI socket around 0, 0: filled with a plug, or empty.
pub fn socket(canvas: &mut Canvas, color: u32, filled: bool) {
    let area = Area::new(-32, -18, 64, 36);
    let form = [
        (-28.0, -14.0),
        (28.0, -14.0),
        (28.0, 3.0),
        (18.0, 14.0),
        (-18.0, 14.0),
        (-28.0, 3.0),
    ];
    let form = convex(form);
    if filled {
        canvas.draw(area, color, form);
    } else {
        canvas.draw(area, color, outline(form, 5.0));
        canvas.draw(area, color, line((-14.0, -1.0), (14.0, -1.0), 5.0));
    }
}

/// An arrow with its point near `x`, to the right with `way` 1 and to the left with -1.
pub fn arrow(canvas: &mut Canvas, x: i32, y: i32, way: i32, color: u32) {
    canvas.moved(x, y, |canvas| {
        let (back, point) = ((way * -9) as f32, (way * 2) as f32);
        let [upper, lower] = [-10.0, 10.0].map(|end| line((back, end), (point, 0.0), 5.0));
        let both = move |x: f32, y: f32| upper(x, y).min(lower(x, y));
        canvas.draw(Area::new(-14, -14, 28, 28), color, both);
    });
}

/// A large arrow to the left with its point at `x`: go back.
pub fn back(canvas: &mut Canvas, x: i32, y: i32, color: u32) {
    canvas.moved(x, y, |canvas| {
        let [upper, lower] = [-14.0, 14.0].map(|end| line((17.0, end), (3.0, 0.0), 6.0));
        let both = move |x: f32, y: f32| upper(x, y).min(lower(x, y));
        canvas.draw(Area::new(-2, -20, 26, 40), color, both);
    });
}

/// A wide arrow around `x`, `y`, down with `way` 1 and up with -1: there is more.
pub fn more(canvas: &mut Canvas, x: i32, y: i32, way: i32, color: u32) {
    canvas.moved(x, y, |canvas| {
        let (back, point) = ((way * -4) as f32, (way * 5) as f32);
        let [left, right] = [-19.0, 19.0].map(|end| line((end, back), (0.0, point), 6.0));
        let both = move |x: f32, y: f32| left(x, y).min(right(x, y));
        canvas.draw(Area::new(-24, -9, 48, 18), color, both);
    });
}

/// A cross around `x`, `y`: close this.
pub fn cross(canvas: &mut Canvas, x: i32, y: i32, color: u32) {
    canvas.moved(x, y, |canvas| {
        let down = line((-13.0, -13.0), (13.0, 13.0), 5.0);
        let up = line((-13.0, 13.0), (13.0, -13.0), 5.0);
        let both = move |x: f32, y: f32| down(x, y).min(up(x, y));
        canvas.draw(Area::new(-18, -18, 36, 36), color, both);
    });
}

/// A check around `x`, `y`: this one is chosen.
pub fn check(canvas: &mut Canvas, x: i32, y: i32, color: u32) {
    canvas.moved(x, y, |canvas| {
        let short = line((-13.0, 1.0), (-4.0, 10.0), 6.0);
        let long = line((-4.0, 10.0), (13.0, -9.0), 6.0);
        let both = move |x: f32, y: f32| short(x, y).min(long(x, y));
        canvas.draw(Area::new(-18, -14, 36, 30), color, both);
    });
}

/// A switch. It has two colors when it is off and two when it is on, one for the track
/// and one for the knob. `on` is how far it is between both, 0 to 1.
pub fn switch(canvas: &mut Canvas, area: Area, [off, full]: [[u32; 2]; 2], on: f32) {
    let radius = area.height / 2;
    canvas.rounded(area, radius, between(off[0], full[0], on));
    let (space, size) = (6, area.height - 12);
    let way = ((area.width - area.height) as f32 * on).round() as i32;
    let knob = Area::new(area.x + space + way, area.y + space, size, size);
    canvas.rounded(knob, size / 2, between(off[1], full[1], on));
}
