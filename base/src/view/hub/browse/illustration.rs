// SPDX-License-Identifier: GPL-2.0-or-later
//! Original illustrations for sources, including when no server has
//! answered yet. All positions are relative to the center of the card.
use super::super::{Area, Canvas, MINT, WHITE};
use super::{Hub, Source, thumbnail};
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

/// The card and the large picture beside an action use the same drawing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Subject {
    Player,
    Weather,
    Store,
    Inputs,
    Console,
    Hub,
    Guide,
    Settings,
    Browser,
    Desktop,
    Lantern,
    Count,
    Score,
    Apps,
}

fn package(id: &str) -> Subject {
    match id {
        "lanternbay" => Subject::Lantern,
        "quickcount" => Subject::Count,
        "scoreboard" => Subject::Score,
        _ => Subject::Apps,
    }
}

pub(super) fn app(id: &str) -> Subject {
    match id {
        "tv.player" | "player" => Subject::Player,
        "app.weather" | "web.weather" => Subject::Weather,
        lumo_line::desktop::CARD => Subject::Desktop,
        _ if id.starts_with("app.") => package(&id[4..]),
        "store" => Subject::Store,
        "inputs" | "signal" | "chromecast" => Subject::Inputs,
        "lumohub" => Subject::Hub,
        "edit" | "tvtools" | "tv.locks" => Subject::Settings,
        "guide" | "assistant" => Subject::Guide,
        _ if id.starts_with("web.") || id.starts_with("account.") => Subject::Browser,
        _ => Subject::Apps,
    }
}

pub(super) fn selected(hub: &Hub) -> Subject {
    match hub.name.as_str() {
        "store" => Subject::Store,
        "assistant" | "guide" => Subject::Guide,
        "signal" => Subject::Inputs,
        "devices" => {
            if hub.item().is_some_and(|row| row.id == "lumohub") {
                Subject::Hub
            } else if hub.page.about.to_ascii_lowercase().contains("console") {
                Subject::Console
            } else {
                Subject::Inputs
            }
        }
        name if name.starts_with("detail.") || name.starts_with("remove.") => Subject::Store,
        name if name.starts_with("run.") => package(name.split('.').nth(1).unwrap_or_default()),
        _ => hub.item().map_or(Subject::Hub, |row| app(&row.id)),
    }
}

pub(super) fn card(c: &mut Canvas, area: Area, subject: Subject, ground: u32) {
    if c.visible(area).is_empty() {
        return;
    }
    let (top, bottom) = match subject {
        Subject::Player => return source(c, area, Source::Jellyfin, ground),
        Subject::Weather => (0x215577, 0x5baaba),
        Subject::Store => (0x642f52, 0xd46753),
        Subject::Inputs | Subject::Hub => (0x12505b, 0x408b79),
        Subject::Console => (0x173145, 0x2b5d6e),
        Subject::Guide | Subject::Settings => (0x233969, 0x4976a3),
        Subject::Browser => (0x352b65, 0x866196),
        Subject::Desktop => (0x1c3f5e, 0x3f8fa8),
        Subject::Lantern => (0x112846, 0x5367a0),
        Subject::Score => (0x37566c, 0x248083),
        Subject::Count | Subject::Apps => (0x283566, 0x575497),
    };
    sky(c, area, top, bottom, ground);
    c.within(area, |c| {
        c.moved(area.x + area.width / 2, area.y + area.height / 2, |c| {
            for side in [-1, 1] {
                for (x, y, n) in [(126, -62, 25), (127, 52, 40), (151, -8, 17)] {
                    stroke(c, (side * x, y), (side * (x + n), y), 3, 0x44ffffff);
                }
                for (x, y) in [(113, -26), (94, 75), (83, -78)] {
                    disk(c, side * x, y, 3, 0x88ffffff);
                }
            }
            match subject {
                Subject::Player => unreachable!(),
                Subject::Weather => weather(c),
                Subject::Store => store(c),
                Subject::Inputs => inputs(c),
                Subject::Console => console(c),
                Subject::Hub => super::super::welcome::mark(c, -79, 68, 140, MINT),
                Subject::Settings => {
                    for (x, y) in [(-39, -54), (48, 0), (-7, 54)] {
                        stroke(c, (-91, y), (91, y), 11, 0xffc4def9);
                        disk(c, x, y, 24, 0xff214764);
                        disk(c, x, y, 17, MINT);
                    }
                }
                Subject::Guide => {
                    c.rounded(Area::new(-43, -91, 86, 187), 32, 0xff244266);
                    c.rounded(Area::new(-47, -96, 86, 187), 32, 0xffcbf2f5);
                    disk(c, -4, -41, 31, 0xff255371);
                    disk(c, -4, -41, 16, MINT);
                    for y in [16, 46] {
                        for x in [-20, 12] {
                            disk(c, x, y, 10, 0xff346584);
                        }
                    }
                }
                Subject::Browser => {
                    c.rounded(Area::new(-105, -63, 224, 154), 22, 0xff362951);
                    c.rounded(Area::new(-112, -74, 224, 154), 22, 0xffeae1fa);
                    c.rounded(Area::new(-102, -29, 204, 99), 13, 0xff6254a3);
                    for x in [-87, -62, -37] {
                        disk(c, x, -51, 6, 0xff82559b);
                    }
                    triangle(c, 0, 20, 29, MINT);
                }
                Subject::Desktop => desktop(c),
                Subject::Lantern => lantern(c),
                Subject::Score => cup(c),
                Subject::Count | Subject::Apps => {
                    for (x, y, ink) in [
                        (-84, -84, MINT),
                        (7, -84, 0xffffdc8b),
                        (-84, 7, 0xffc8c5ff),
                        (7, 7, 0xffff9f78),
                    ] {
                        c.rounded(Area::new(x + 4, y + 8, 77, 77), 20, 0xff323264);
                        c.rounded(Area::new(x, y, 77, 77), 20, ink);
                    }
                    if subject == Subject::Count {
                        let ink = 0xff323264;
                        for (x, y) in [(-46, -46), (46, -46), (46, 46)] {
                            stroke(c, (x - 18, y), (x + 18, y), 8, ink);
                        }
                        stroke(c, (-46, -64), (-46, -28), 8, ink);
                        for sign in [-1, 1] {
                            stroke(c, (-60, 46 - sign * 14), (-32, 46 + sign * 14), 8, ink);
                            disk(c, 46, 46 + sign * 15, 5, ink);
                        }
                    }
                }
            }
        })
    });
}

/// A screen on its foot with two windows and a bar below them.
fn desktop(c: &mut Canvas) {
    c.rounded(Area::new(-22, 50, 44, 30), 4, 0xff8fb0c8);
    c.rounded(Area::new(-56, 74, 112, 12), 6, 0xffd8ebf7);
    c.rounded(Area::new(-114, -86, 228, 146), 17, 0xffd8ebf7);
    c.rounded(Area::new(-105, -77, 210, 128), 10, 0xff17324c);
    for (x, y, w, h, ink) in [(-91, -63, 106, 74, MINT), (-20, -38, 108, 68, 0xffffbf6e)] {
        c.rounded(Area::new(x, y, w, h), 9, ink);
        c.rounded(Area::new(x + 5, y + 17, w - 10, h - 22), 5, 0xfff7fbff);
    }
    c.rounded(Area::new(-105, 37, 210, 14), 6, 0xff5b87a8);
    disk(c, -94, 44, 4, MINT);
}

fn weather(c: &mut Canvas) {
    for (x, y) in [(0, 1), (1, 0), (0, -1), (-1, 0)] {
        stroke(
            c,
            (-36 + x * 63, -23 + y * 63),
            (-36 + x * 75, -23 + y * 75),
            6,
            0xffffd88e,
        );
        stroke(
            c,
            (-36 + (x + y) * 44, -23 + (x - y) * 44),
            (-36 + (x + y) * 52, -23 + (x - y) * 52),
            6,
            0xffffd88e,
        );
    }
    disk(c, -36, -23, 49, 0xffffbf56);
    disk(c, -36, -23, 43, 0xffffdc7e);
    c.rounded(Area::new(-79, 17, 187, 59), 30, 0x881c5874);
    for (x, y, r) in [(-45, 29, 36), (9, 10, 55), (65, 21, 40)] {
        disk(c, x, y, r, 0xffd2edf5);
    }
    c.rounded(Area::new(-80, 23, 185, 42), 21, 0xffd2edf5);
    disk(c, 22, 14, 42, 0xfffff8ea);
    disk(c, 73, 28, 31, 0xfffff8ea);
    c.rounded(Area::new(-22, 18, 118, 41), 19, 0xfffff8ea);
}

fn store(c: &mut Canvas) {
    c.rim(Area::new(-38, -81, 76, 78), 36, 10, 0xffffd187);
    c.rounded(Area::new(-76, -30, 160, 121), 23, 0x88371839);
    c.rounded(Area::new(-82, -41, 164, 122), 22, 0xfff89c58);
    c.rounded(Area::new(-82, -41, 158, 116), 21, 0xffffd096);
    for (x, y) in [(-29, -11), (5, -11), (-29, 23)] {
        c.rounded(Area::new(x, y, 25, 25), 6, 0xff87374b);
    }
    stroke(c, (8, 35), (28, 35), 6, 0xff87374b);
    stroke(c, (18, 25), (18, 45), 6, 0xff87374b);
}

fn inputs(c: &mut Canvas) {
    c.rounded(Area::new(-93, -63, 196, 134), 18, 0x660a2737);
    c.rounded(Area::new(-93, -72, 196, 128), 17, 0xff153849);
    c.rim(Area::new(-93, -72, 196, 128), 17, 7, 0xffabfae2);
    stroke(c, (6, 60), (6, 76), 9, 0xffabfae2);
    stroke(c, (-41, 77), (52, 77), 7, 0xffabfae2);
    c.rounded(Area::new(-99, -35, 21, 55), 8, 0xff286d67);
    stroke(c, (-131, -8), (30, -8), 11, 0xffffdd96);
    stroke(c, (0, -38), (30, -8), 11, 0xffffdd96);
    stroke(c, (0, 22), (30, -8), 11, 0xffffdd96);
}

fn console(c: &mut Canvas) {
    for x in [-137, 137] {
        disk(c, x, 47, 55, 0x55122a39);
    }
    c.rounded(Area::new(-175, -74, 350, 155), 77, 0xffa5f4dd);
    for x in [-110, 110] {
        c.rounded(Area::new(x - 56, -22, 112, 138), 56, 0xffa5f4dd);
    }
    c.rounded(Area::new(-166, -73, 332, 143), 72, 0xffdbf6ef);
    for x in [-55, 55] {
        disk(c, x, 53, 33, 0xff99d6c9);
        disk(c, x, 53, 24, 0xff204253);
    }
    stroke(c, (-133, -10), (-74, -10), 16, 0xff245066);
    stroke(c, (-104, -39), (-104, 19), 16, 0xff245066);
    for (x, y, color) in [
        (105, -36, 0xffebaa4c),
        (105, 16, 0xff45b994),
        (79, -10, 0xff6485cf),
        (131, -10, 0xffe57776),
    ] {
        disk(c, x, y, 10, color);
    }
    disk(c, 0, -12, 15, 0xff19495b);
    triangle(c, -1, -12, 7, 0xffa5f4dd);
}

fn lantern(c: &mut Canvas) {
    // A lighthouse with two beams, visible even on the narrowest card.
    for side in [-1, 1] {
        let end = (side * 143) as f32;
        c.draw(
            Area::new(-145, -93, 290, 86),
            0x89ffdf94,
            convex([
                (0., -52.),
                (end, -52. - 39. * side as f32),
                (end, -52. + 39. * side as f32),
            ]),
        );
        stroke(c, (side * 60, 74), (side * 104, 74), 6, 0xff97cded);
    }
    disk(c, 0, -49, 43, 0xff313557);
    c.rounded(Area::new(-29, -64, 58, 36), 6, 0xffffe5a3);
    c.draw(
        Area::new(-52, -26, 104, 95),
        WHITE,
        convex([(-31., -24.), (31., -24.), (49., 67.), (-49., 67.)]),
    );
    c.rounded(Area::new(-38, 5, 76, 22), 2, 0xffec755e);
    for (y, w) in [(-26, 45), (68, 58)] {
        c.rounded(Area::new(-w, y - 6, w * 2, 12), 6, 0xff313557);
    }
    stroke(c, (-76, 86), (76, 86), 6, 0xff97cded);
}

fn cup(c: &mut Canvas) {
    let gold = 0xfff6b756;
    c.rim(Area::new(-100, -61, 200, 84), 35, 11, gold);
    c.rounded(Area::new(-15, 20, 30, 56), 8, gold);
    c.rounded(Area::new(-61, -78, 122, 122), 61, gold);
    c.rounded(Area::new(-61, -78, 122, 106), 42, 0xffffdd86);
    c.rounded(Area::new(-68, -81, 136, 15), 7, 0xfffff1c2);
    c.rounded(Area::new(-57, 62, 114, 25), 10, 0xff213c50);
    disk(c, 0, -21, 26, 0xffcb7843);
    triangle(c, 0, -21, 14, 0xffffedbb);
}
