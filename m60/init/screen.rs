// SPDX-License-Identifier: GPL-2.0-or-later
//! Light and Charm. Readable focus, direct controls and quiet idle screens.
use crate::{
    canvas::{Canvas, Font::*},
    tv::{INPUTS, Link, Page, Tv},
};
const PAPER: u32 = 0xfff8eb;
const SUN: u32 = 0xffc276;
const TEXT: u32 = 0xf8f7f2;
const MUTED: u32 = 0xc2d4e2;
const DARK: u32 = 0x0c2233;
const TILE: u32 = 0x172f43;
const EDGE: u32 = 0x385367;
const LEFT: i32 = 120;

fn header(c: &mut Canvas, tv: &Tv) {
    let (x, y) = (LEFT + 32, 112);
    for (a, b) in [
        ((0, -27), (0, -34)),
        ((-19, -20), (-24, -25)),
        ((19, -20), (24, -25)),
        ((-28, -3), (-34, -3)),
        ((28, -3), (34, -3)),
    ] {
        c.path(x, y, &[a, b], 5, SUN);
    }
    c.disc(x, y + 2, 18, SUN);
    c.rect(x - 19, y + 3, 38, 18, 0, 0x081929);
    c.rect(x - 26, y + 8, 52, 5, 2, SUN);
    c.rect(x - 16, y + 18, 32, 5, 2, SUN);
    c.label(x + 50, y + 14, Brand, "lumo", TEXT);
    let info = match tv.paired {
        None => "Virtual TV",
        Some(Link::Wifi) => "Wi-Fi remote",
        Some(Link::Bluetooth) => "Bluetooth remote",
    };
    let x = 1800 - Small.width(info);
    c.disc(
        x - 22,
        107,
        6,
        if tv.paired.is_some() { 0x85e7c4 } else { SUN },
    );
    c.label(x, 115, Small, info, TEXT);
}

fn connection_icon(c: &mut Canvas, x: i32, y: i32, link: Link, color: u32) {
    match link {
        Link::Wifi => {
            c.path(
                x,
                y,
                &[
                    (-28, -10),
                    (-21, -15),
                    (-12, -19),
                    (0, -21),
                    (12, -19),
                    (21, -15),
                    (28, -10),
                ],
                5,
                color,
            );
            c.path(
                x,
                y,
                &[(-19, 0), (-10, -5), (0, -7), (10, -5), (19, 0)],
                5,
                color,
            );
            c.path(
                x,
                y,
                &[(-10, 10), (-5, 7), (0, 6), (5, 7), (10, 10)],
                5,
                color,
            );
            c.disc(x, y + 21, 4, color);
        }
        Link::Bluetooth => c.path(
            x,
            y,
            &[
                (-16, 15),
                (15, -12),
                (0, -26),
                (0, 26),
                (15, 12),
                (-16, -15),
            ],
            5,
            color,
        ),
    }
}

fn cap(c: &mut Canvas, x: i32, label: &str) -> i32 {
    let w = Label.width(label) + 36;
    c.rect(x, 925, w, 52, 13, EDGE);
    c.rect(x + 2, 927, w - 4, 48, 11, TILE);
    c.center(x + w / 2, 960, Label, label, TEXT);
    x + w + 14
}

fn choices(c: &mut Canvas, tv: &Tv) {
    c.label(LEFT, 265, Label, "LUMO REMOTE", SUN);
    c.label(
        LEFT - 4,
        358,
        Title,
        if tv.paired.is_some() {
            "Replace phone"
        } else {
            "Pair your phone"
        },
        TEXT,
    );
    c.label(
        LEFT,
        421,
        Body,
        "Use the buttons on the back of the TV.",
        MUTED,
    );
    for (i, link, name, detail) in [
        (0, Link::Wifi, "Wi-Fi", "Use your home network"),
        (
            1,
            Link::Bluetooth,
            "Bluetooth",
            "Connect nearby without Wi-Fi",
        ),
    ] {
        let y = 484 + i * 163;
        let active = link == tv.choice;
        let (fg, bg) = if active { (DARK, PAPER) } else { (TEXT, TILE) };
        if active {
            c.rect(LEFT - 6, y - 6, 748, 150, 32, SUN);
            c.rect(LEFT - 2, y - 2, 740, 142, 28, DARK);
        } else {
            c.rect(LEFT - 1, y - 1, 738, 140, 27, EDGE);
        }
        c.rect(LEFT, y, 736, 138, 26, bg);
        connection_icon(c, LEFT + 70, y + 69, link, fg);
        c.label(LEFT + 134, y + 62, Button, name, fg);
        c.label(
            LEFT + 134,
            y + 102,
            Small,
            detail,
            if active { 0x405367 } else { MUTED },
        );
        let cx = LEFT + 668;
        if active {
            c.disc(cx, y + 69, 27, DARK);
        }
        c.path(
            cx,
            y + 69,
            &[(-4, -9), (5, 0), (-4, 9)],
            4,
            if active { PAPER } else { MUTED },
        );
    }
    let x = cap(c, LEFT, "VOL +");
    let x = cap(c, x, "VOL -");
    c.label(x + 3, 960, Small, "Move", MUTED);
    let x = cap(c, x + 128, "INPUT");
    c.label(x + 3, 960, Small, "Select", MUTED);
    if tv.paired.is_some() {
        c.label(
            LEFT,
            856,
            Small,
            "Hold INPUT to keep the current phone.",
            TEXT,
        );
    }
}

fn connect(c: &mut Canvas, link: Link, pin: Option<&str>) {
    c.label(
        LEFT,
        265,
        Label,
        if link == Link::Wifi {
            "WI-FI"
        } else {
            "BLUETOOTH"
        },
        SUN,
    );
    if let Some(pin) = pin {
        c.label(LEFT - 4, 358, Title, "Enter this PIN", TEXT);
        c.label(
            LEFT,
            421,
            Body,
            "Type the four digits into Lumo Remote.",
            MUTED,
        );
        for (i, ch) in pin.chars().enumerate() {
            let x = LEFT + (i as i32) * 153;
            c.rect(x, 500, 132, 158, 23, PAPER);
            c.center(x + 66, 612, Code, &ch.to_string(), DARK);
        }
        c.label(LEFT, 739, Small, "This PIN expires in 90 seconds.", MUTED);
    } else {
        c.label(LEFT - 4, 358, Title, "Open Lumo Remote", TEXT);
        let steps = if link == Link::Wifi {
            [
                "Choose Wi-Fi on the virtual phone.",
                "Tap Add a TV to request a PIN.",
                "Enter the four digits shown here.",
            ]
        } else {
            [
                "Choose Bluetooth on the virtual phone.",
                "Tap Add a TV to request a PIN.",
                "Enter the four digits shown here.",
            ]
        };
        for (i, step) in steps.iter().enumerate() {
            let y = 476 + 90 * (i as i32);
            c.disc(LEFT + 22, y - 10, 22, SUN);
            c.center(LEFT + 22, y - 2, Label, &(i + 1).to_string(), DARK);
            c.label(LEFT + 70, y, Body, step, TEXT);
        }
        c.label(
            LEFT,
            767,
            Small,
            if link == Link::Wifi {
                "Private test network    /    10.0.2.15"
            } else {
                "Virtual Bluetooth link    /    No Wi-Fi needed"
            },
            MUTED,
        );
    }
    let x = cap(c, LEFT, "INPUT");
    c.label(x + 3, 960, Small, "Back to connections", MUTED);
}

fn home(c: &mut Canvas, tv: &Tv) {
    c.label(LEFT - 4, 368, Title, "Welcome home", TEXT);
    c.label(LEFT, 437, Body, "Choose an input to watch.", MUTED);
    c.label(LEFT, 650, Label, "INPUTS", SUN);
    for (i, (_, name)) in INPUTS.iter().enumerate() {
        let active = tv.focus == i;
        let x = LEFT + 244 * i as i32;
        let y = 700 - if active { 12 } else { 0 };
        let (fg, bg) = if active { (DARK, PAPER) } else { (TEXT, TILE) };
        c.rect(x - 3, y - 3, 222, 181, 26, if active { SUN } else { EDGE });
        c.rect(x, y, 216, 175, 23, bg);
        if i < 5 {
            c.path(
                x + 108,
                y + 63,
                &[
                    (-31, -16),
                    (31, -16),
                    (31, 2),
                    (20, 15),
                    (-20, 15),
                    (-31, 2),
                    (-31, -16),
                ],
                4,
                fg,
            );
            c.rect(x + 89, y + 57, 38, 5, 2, fg);
        } else {
            for j in -1..=1 {
                c.disc(x + 108 + j * 28, y + 62, 11, fg);
                c.disc(x + 108 + j * 28, y + 62, 6, bg);
            }
        }
        c.center(x + 108, y + 133, Label, name, fg);
        if i == tv.selected {
            c.disc(x + 189, y + 25, 6, if active { 0x167f72 } else { 0x85e7c4 });
        }
    }
    let x = cap(c, LEFT, "OK");
    c.label(x + 3, 960, Small, "Select", MUTED);
    let x = cap(c, x + 150, "MENU");
    c.label(x + 3, 960, Small, "About Lumo", MUTED);
    c.label(x + 226, 960, Small, "Hold INPUT to replace phone", MUTED);
}

pub fn draw(pixels: &mut [u32], tv: &Tv, pin: Option<&str>) {
    if tv.page == Page::Asleep {
        pixels.fill(0xff000000);
        return;
    }
    let c = &mut Canvas(pixels);
    c.background();
    header(c, tv);
    match tv.page {
        Page::Setup => choices(c, tv),
        Page::Connect => connect(c, tv.choice, pin),
        Page::Home => home(c, tv),
        Page::Input => {
            c.label(LEFT, 265, Label, "SELECTED INPUT", SUN);
            c.label(LEFT - 4, 358, Title, INPUTS[tv.selected].1, TEXT);
            c.label(
                LEFT,
                436,
                Body,
                "Video is unavailable in this test build.",
                MUTED,
            );
            let x = cap(c, LEFT, "BACK");
            c.label(x + 3, 960, Small, "View inputs", MUTED);
        }
        Page::About => {
            c.label(LEFT, 265, Label, "ABOUT LUMO", SUN);
            c.label(LEFT - 4, 358, Title, "Light and Charm", TEXT);
            c.label(LEFT, 456, Body, "In Esperanto, lumo means light.", TEXT);
            c.label(LEFT, 517, Body, "In Finnish, it means charm.", TEXT);
            c.label(
                LEFT,
                657,
                Small,
                "M60-D1    /    Linux 6.12    /    32-bit ARMv7",
                MUTED,
            );
            c.label(
                LEFT,
                704,
                Small,
                "Open firmware    /    Virtual board only",
                MUTED,
            );
            let x = cap(c, LEFT, "OK");
            c.label(x + 3, 960, Small, "Replace phone", MUTED);
            let x = cap(c, x + 302, "BACK");
            c.label(x + 3, 960, Small, "Inputs", MUTED);
        }
        Page::Asleep => unreachable!(),
    }
    if tv.audio_until.is_some() {
        c.rect(1252, 905, 550, 90, 30, DARK);
        let text = if tv.muted {
            "Muted".to_owned()
        } else {
            format!("Volume  {}", tv.volume)
        };
        c.label(1284, 959, Label, &text, TEXT);
        c.rect(1470, 945, 290, 10, 5, EDGE);
        let w = 290 * i32::from(tv.volume) / 100;
        if !tv.muted && w > 0 {
            c.rect(1470, 945, w, 10, 5.min(w / 2), SUN);
        }
    }
}
