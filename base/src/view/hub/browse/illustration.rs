// SPDX-License-Identifier: GPL-2.0-or-later
//! Original illustrations for sources, including when no server has
//! answered yet. All positions are relative to the center of the card.
use super::super::{Area, Canvas, MINT, WHITE};
use super::{Source, thumbnail};
use crate::color::{mix, with_alpha};
use crate::shape::{convex, line};

fn disk(c: &mut Canvas, x: i32, y: i32, r: i32, color: u32) {
    c.rounded(Area::new(x - r, y - r, r * 2, r * 2), r, color);
}

fn stroke(c: &mut Canvas, a: (i32, i32), b: (i32, i32), width: i32, color: u32) {
    let area = Area::new(
        a.0.min(b.0) - width,
        a.1.min(b.1) - width,
        (a.0 - b.0).abs() + width * 2,
        (a.1 - b.1).abs() + width * 2,
    );
    c.draw(
        area,
        color,
        line(
            (a.0 as f32, a.1 as f32),
            (b.0 as f32, b.1 as f32),
            width as f32,
        ),
    );
}

fn triangle(c: &mut Canvas, x: i32, y: i32, r: i32, color: u32) {
    let a = Area::new(x - r - 1, y - r - 1, r * 2 + 2, r * 2 + 2);
    let (x, y, r) = (x as f32, y as f32, r as f32);
    c.draw(
        a,
        color,
        convex([(x - r * 0.62, y - r), (x + r, y), (x - r * 0.62, y + r)]),
    );
}

fn sky(c: &mut Canvas, area: Area, top: u32, bottom: u32, ground: u32) {
    c.paint_rows(area, |x, y, row| {
        row.fill(ground);
        let end = x + row.len() as i32;
        let inset = thumbnail::trim(area, y, 18);
        let a = x.max(area.x + inset);
        let b = end.min(area.right() - inset);
        if b > a {
            let color = mix(top, bottom, ((y - area.y) * 256 / area.height) as u32);
            row[(a - x) as usize..(b - x) as usize].fill(with_alpha(color, 255));
        }
    });
}

pub(super) fn source(c: &mut Canvas, area: Area, source: Source, ground: u32) {
    if c.visible(area).is_empty() {
        return;
    }
    let (top, bottom) = match source {
        Source::Jellyfin => (0x202458, 0x785baa),
        Source::Immich => (0xd77f7c, 0xffd780),
        Source::Music => (0x114459, 0x217e81),
        Source::Usb => (0x502339, 0xb04e43),
    };
    if source != Source::Immich {
        sky(c, area, top, bottom, ground);
    }
    c.within(area, |c| {
        c.moved(area.x + area.width / 2, area.y + area.height / 2, |c| {
            let (w, h) = (area.width / 2, area.height / 2);
            match source {
                Source::Jellyfin => cinema(c, w),
                Source::Immich => mountain(c, w, h, ground),
                Source::Music => vinyl(c, w),
                Source::Usb => drive(c, w),
            }
        })
    });
}

fn drive(c: &mut Canvas, w: i32) {
    // A thumb drive with a lanyard eyelet and a two-window connector.
    // All of it fits the narrower four-source card.
    for (x, y, r) in [(-111, -81, 6), (94, 83, 4), (48, -82, 3), (-68, 83, 3)] {
        disk(c, x, y, r, 0xb0ffbf94);
    }
    for side in [-1, 1] {
        for (d, y) in [(25, 0), (53, 37), (42, -45)] {
            let x = side * (w - d);
            stroke(c, (x, y), (x - side * 38, y), 3, 0x70ffc5ad);
        }
    }
    c.rounded(Area::new(-134, -51, 214, 123), 35, 0x734d1d33);
    c.rounded(Area::new(41, -45, 92, 90), 8, 0xffffe9ce);
    for y in [-27, 10] {
        c.rounded(Area::new(94, y, 22, 17), 3, 0xff723946);
    }
    c.rounded(Area::new(-138, -61, 212, 122), 34, 0xfffd9c62);
    c.rounded(Area::new(-138, -61, 203, 114), 34, 0xffffc27e);
    disk(c, -107, -4, 14, 0xffc16448);
    disk(c, -107, -4, 9, 0xff742f41);
    stroke(c, (-55, -4), (29, -4), 5, 0xff68283d);
    disk(c, -56, -4, 8, 0xff68283d);
    triangle(c, 33, -4, 10, 0xff68283d);
    for (x, y) in [(-37, -28), (-17, 20)] {
        stroke(c, (x, -4), (x + 19, y), 5, 0xff68283d);
        stroke(c, (x + 19, y), (x + 38, y), 5, 0xff68283d);
    }
    disk(c, 1, -28, 7, 0xff68283d);
    c.rounded(Area::new(14, 13, 14, 14), 2, 0xff68283d);
}

fn cinema(c: &mut Canvas, w: i32) {
    // Threads of light converge on a stack of translucent film frames.
    for side in [-1, 1] {
        for (at, length, y) in [(44, 52, -95), (86, 42, 68), (32, 108, 4), (65, 44, 91)] {
            let x = side * (w - at);
            stroke(c, (x, y), (x - side * length, y), 3, 0x60aca9ff);
        }
        for (x, y) in [(85, -54), (42, 36), (163, -107)] {
            let x = side * (w - x);
            stroke(c, (x - 6, y), (x + 6, y), 3, 0xb0ebe2ff);
            stroke(c, (x, y - 7), (x, y + 7), 3, 0xb0ebe2ff);
        }
    }
    for (dx, dy, fill, edge) in [
        (-43, -29, 0x704f53a3, 0xff8982ec),
        (44, 25, 0x804dbad1, 0xff76d1df),
        (0, 0, 0xff23366d, 0xffe5e2ff),
    ] {
        let a = Area::new(-123 + dx, -77 + dy, 246, 154);
        c.rounded(a, 18, fill);
        c.rim(a, 18, 4, edge);
    }
    for x in [-105, 105] {
        for y in [-48, -24, 0, 24, 48] {
            c.rounded(Area::new(x - 6, y - 6, 12, 12), 3, 0xffa6b2fa);
        }
    }
    disk(c, 0, 0, 54, 0xff5161bb);
    disk(c, 0, 0, 45, 0xffa9eee9);
    triangle(c, 0, 0, 25, 0xff142344);
}

fn mountain(c: &mut Canvas, w: i32, h: i32, ground: u32) {
    // A lake, with the glow of the sun and two overlapping ridges.
    let lake = Area::new(-w, -h, 2 * w, 2 * h);
    c.paint_rows(lake, |x, y, row| {
        row.fill(ground);
        let sky = with_alpha(
            mix(0xd77f7c, 0xffd780, ((y + h) * 256 / (2 * h)) as u32),
            255,
        );
        let inset = thumbnail::trim(lake, y, 18);
        let first = (x.max(-w + inset) - x) as usize;
        let end = row.len().min((w - inset - x).max(0) as usize);
        if end <= first {
            return;
        }
        for (point, x) in row[first..end].iter_mut().zip(x + first as i32..) {
            let far = ((x + 115).abs() * 3 / 5 - 76).min((x - 173).abs() / 2 - 51);
            let near = ((x + 212).abs() * 3 / 7 - 17).min((x - 259).abs() / 2 - 28);
            let side = 114 - (x.abs() * 90 / w);
            if y >= side {
                *point = 0xff152e46;
            } else if y >= 56 {
                *point = with_alpha(
                    mix(0x528b9b, 0x194e68, ((y - 56) * 256 / (h - 56)) as u32),
                    255,
                );
            } else if y >= near {
                *point = 0xff365473;
            } else if y >= far {
                *point = 0xff9f5c72;
            } else if (x - 63).pow(2) + (y + 42).pow(2) <= 64 * 64 {
                *point = 0xffffe6a5;
            } else {
                *point = sky;
            }
        }
    });
    for (x, y, length) in [
        (-177, -78, 79),
        (-144, -65, 95),
        (124, -41, 77),
        (101, -30, 152),
    ] {
        let end = (x + length).min(w - 28);
        stroke(c, (x, y), (end, y), 5, 0x8affdfb2);
    }
    for (y, length, dx) in [
        (57, 71, 3),
        (65, 41, -1),
        (73, 52, 6),
        (82, 31, -12),
        (92, 20, 2),
    ] {
        stroke(
            c,
            (63 + dx - length / 2, y),
            (63 + dx + length / 2, y),
            4,
            0xffffc692,
        );
    }
    for (x, y) in [(-35, -78), (-10, -93)] {
        stroke(c, (x - 9, y - 4), (x, y), 3, 0xff733e57);
        stroke(c, (x, y), (x + 8, y - 6), 3, 0xff733e57);
    }
}

fn vinyl(c: &mut Canvas, w: i32) {
    for i in 0..(w / 14 - 1) {
        let h = [12, 27, 54, 31, 22, 62, 42, 20][(i % 8) as usize];
        for x in [-i * 14, i * 14] {
            stroke(c, (x, -h), (x, h), 6, 0x8c7bdfca);
        }
    }
    disk(c, 0, 0, 114, 0xff0e2538);
    for r in [104, 96, 88, 76, 68, 60] {
        c.rim(Area::new(-r, -r, 2 * r, 2 * r), r, 2, 0xff28526d);
    }
    disk(c, 0, 0, 48, 0xfff6b675);
    disk(c, 0, 0, 32, 0xffffd592);
    disk(c, 0, 0, 10, 0xff142b39);
}

pub(super) fn play(c: &mut Canvas, x: i32, y: i32) {
    disk(c, x, y, 26, 0xe2091722);
    triangle(c, x, y, 13, WHITE);
}

pub(super) fn arrow(c: &mut Canvas, x: i32, y: i32, color: u32) {
    stroke(c, (x - 12, y), (x + 12, y), 5, color);
    stroke(c, (x + 2, y - 10), (x + 12, y), 5, color);
    stroke(c, (x + 2, y + 10), (x + 12, y), 5, color);
}

/// A familiar silhouette even before the first image arrives. On
/// Immich's first page these are the categories themselves.
pub(super) fn symbol(c: &mut Canvas, x: i32, y: i32, id: &str) {
    let r = Area::new(-47, -47, 94, 94);
    c.moved(x, y, |c| match id {
        "pm-recent" | "photo" => {
            c.rim(Area::new(-48, -38, 96, 76), 12, 6, WHITE);
            disk(c, 21, -15, 9, MINT);
            for (a, b) in [
                ((-43, 21), (-13, -9)),
                ((-13, -9), (18, 22)),
                ((9, 13), (22, 2)),
                ((22, 2), (43, 21)),
            ] {
                stroke(c, a, b, 6, WHITE);
            }
        }
        "pm-day" | "pm-months" => {
            c.rim(Area::new(-42, -36, 84, 78), 12, 6, WHITE);
            for x in [-22, 22] {
                stroke(c, (x, -44), (x, -25), 7, WHITE);
            }
            stroke(c, (-40, -14), (40, -14), 6, WHITE);
            if id == "pm-day" {
                disk(c, 0, 12, 13, MINT);
            } else {
                for x in [-20, 0, 20] {
                    for y in [2, 21] {
                        disk(c, x, y, 5, MINT);
                    }
                }
            }
        }
        "pm-albums" => {
            for (width, top) in [(22, -43), (32, -30)] {
                stroke(c, (-width, top), (width, top), 6, MINT);
            }
            c.rim(Area::new(-44, -19, 88, 64), 11, 6, WHITE);
            disk(c, 0, 13, 12, WHITE);
        }
        "pm-people" => {
            c.rim(Area::new(-22, -46, 44, 44), 22, 6, WHITE);
            c.rim(Area::new(-41, 6, 82, 38), 18, 6, MINT);
        }
        "pm-favorites" => {
            for x in [-20, 20] {
                disk(c, x, -12, 25, WHITE);
            }
            c.draw(r, WHITE, convex([(-39., 3.), (39., 3.), (0., 43.)]));
        }
        "pm-videos" => {
            c.rim(Area::new(-48, -32, 66, 64), 12, 6, WHITE);
            c.draw(
                r,
                MINT,
                convex([(25., -11.), (48., -28.), (48., 28.), (25., 11.)]),
            );
        }
        "pm-short" | "begun" | "heard" | "next" | "play" | "resume" => {
            c.rim(r, 47, 6, WHITE);
            triangle(c, 0, 0, 22, MINT);
        }
        "shows" => {
            c.rim(Area::new(-46, -37, 92, 66), 12, 6, WHITE);
            stroke(c, (-23, 40), (23, 40), 6, MINT);
            triangle(c, 0, -4, 15, MINT);
        }
        "books" => {
            for x in [-47, 3] {
                c.rim(Area::new(x, -34, 44, 70), 9, 6, WHITE);
            }
            stroke(c, (0, -26), (0, 40), 6, MINT);
        }
        "music" => {
            for (x, h) in [(-32, 22), (-16, 38), (0, 47), (16, 25), (32, 13)] {
                stroke(c, (x, -h), (x, h), 9, if x < 0 { WHITE } else { MINT });
            }
        }
        "added" | "movies" => {
            c.rim(Area::new(-48, -35, 96, 70), 10, 6, WHITE);
            triangle(c, 0, 0, 18, MINT);
            for x in [-36, 36] {
                for y in [-19, 0, 19] {
                    disk(c, x, y, 4, WHITE);
                }
            }
        }
        _ => {
            c.rim(Area::new(-46, -26, 92, 64), 12, 6, WHITE);
            stroke(c, (-36, -39), (-8, -39), 6, MINT);
        }
    });
}
