// SPDX-License-Identifier: GPL-2.0-or-later
//! The same server picture can be a cover, a preview and a detail.
//! Resample just the damaged rows. There is no second cache of pixels.
use super::super::{Area, Art, Canvas};
use crate::color::{mix, with_alpha};

/// A pair of source pixels and the fraction of the way between them.
/// Use pixel centers so the two sides have the same margin.
fn sample(at: i32, length: i32, source: i32) -> (usize, usize, u32) {
    let point = (i64::from(2 * at + 1) * i64::from(source) * 128 / i64::from(length) - 128)
        .clamp(0, i64::from(source - 1) * 256);
    let first = point / 256;
    (
        first as usize,
        (first + 1).min(i64::from(source - 1)) as usize,
        (point % 256) as u32,
    )
}

fn color(data: &[[u8; 3]], at: usize) -> u32 {
    let [r, g, b] = data[at];
    u32::from_be_bytes([0, r, g, b])
}

#[derive(Clone, Copy)]
pub(super) enum Fit {
    /// Center crop for the gallery. The full-screen viewer never crops.
    Crop,
    /// Keep every edge of a poster with lettering on it.
    Whole,
}

fn scaled(area: Area, [w, h]: [i32; 2], fit: Fit) -> Area {
    let wide = area.width * h >= area.height * w;
    let (width, height) = if wide == matches!(fit, Fit::Crop) {
        (area.width, (area.width * h / w).max(1))
    } else {
        ((area.height * w / h).max(1), area.height)
    };
    Area::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

/// The corner of an opaque card. Only the outer few lines are shorter.
pub(super) fn trim(area: Area, y: i32, radius: i32) -> i32 {
    let edge = (y - area.y).min(area.bottom() - y - 1);
    if edge >= radius {
        return 0;
    }
    let dy = radius as f32 - edge as f32 - 0.5;
    radius - ((radius * radius) as f32 - dy * dy).sqrt().round() as i32
}

pub(super) fn draw(canvas: &mut Canvas, area: Area, art: &Art, fit: Fit, radius: i32, ground: u32) {
    if canvas.visible(area).is_empty() || art.is_none() {
        return;
    }
    let [w, h] = art.size.map(i32::from);
    let target = scaled(area, [w, h], fit);
    let clip = target.common(area);
    let pixels = art.colors.as_chunks::<3>().0;
    let columns: Vec<_> = (clip.x..clip.right())
        .map(|x| sample(x - target.x, target.width, w))
        .collect();
    let radius = radius.min(clip.width / 2).min(clip.height / 2);
    canvas.paint_rows(clip, |x, y, row| {
        let inset = trim(clip, y, radius);
        // paint_rows replaces every pixel even if the damage is only
        // a corner. Leave the color of the panel under the curve.
        if inset != 0 {
            row.fill(ground);
        }
        let first = x.max(clip.x + inset);
        let end = (x + row.len() as i32).min(clip.right() - inset);
        if first >= end {
            return;
        }
        let (a, b, y_part) = sample(y - target.y, target.height, h);
        let upper = &pixels[a * w as usize..];
        let lower = &pixels[b * w as usize..];
        let columns = &columns[(first - clip.x) as usize..];
        let row = &mut row[(first - x) as usize..(end - x) as usize];
        for (pixel, &(left, right, x_part)) in row.iter_mut().zip(columns) {
            let line = |data| mix(color(data, left), color(data, right), x_part);
            *pixel = with_alpha(mix(line(upper), line(lower), y_part), 255);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_the_whole_poster_and_crop_keeps_its_center() {
        let tile = Area::new(10, 20, 400, 240);
        assert_eq!(
            scaled(tile, [300, 400], Fit::Whole),
            Area::new(120, 20, 180, 240)
        );
        assert_eq!(
            scaled(tile, [800, 200], Fit::Crop),
            Area::new(-270, 20, 960, 240)
        );
        for x in 0..400 {
            assert_eq!(sample(x, 400, 1), (0, 0, 0));
        }
        assert_eq!(sample(299, 300, 300), (299, 299, 0));
    }
}
