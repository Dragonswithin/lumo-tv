// SPDX-License-Identifier: GPL-2.0-or-later
//! Light and Charm. Readable focus, direct controls and quiet idle screens.
mod apps;
use crate::{
    avi,
    canvas::{Canvas, Font::*},
    captions::{Size, Track},
    media,
    tv::{APPS, BROWSER, INPUTS, JELLYFIN, Link, PREVIEW, Page, Tv, WATCHLIST},
    video::Signal,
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

pub fn buffering(pixels: &mut [u32], tv: &Tv) {
    let c = &mut Canvas(pixels);
    c.background();
    header(c, tv);
    c.label(LEFT, 248, Label, "JELLYFIN", SUN);
    c.label(LEFT - 4, 340, Title, tv.title(), TEXT);
    c.label(LEFT, 418, Body, "Waiting for video...", MUTED);
    let x = cap(c, LEFT, "BACK");
    c.label(x + 3, 960, Small, "Return to library", MUTED);
}

fn clock(seconds: usize) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

fn library(c: &mut Canvas, tv: &Tv) {
    let Some(lib) = &tv.library else { return };
    c.label(LEFT, 248, Label, "JELLYFIN    /    PRIVATE LIBRARY", SUN);
    match tv.page {
        Page::SignIn => {
            if let Some(code) = &lib.code {
                c.label(LEFT - 4, 340, Title, "Quick Connect", TEXT);
                c.label(
                    LEFT,
                    412,
                    Body,
                    "Enter these six digits on the virtual phone.",
                    MUTED,
                );
                for (i, ch) in code.chars().enumerate() {
                    let x = LEFT + 138 * i as i32 + if i > 2 { 32 } else { 0 };
                    c.rect(x, 488, 121, 150, 23, PAPER);
                    c.center(x + 61, 596, Code, &ch.to_string(), DARK);
                }
                c.label(
                    LEFT,
                    720,
                    Small,
                    "Sign in as Guest. The TV will wait for 90 seconds.",
                    MUTED,
                );
            } else {
                c.label(LEFT - 4, 340, Title, "Connecting to Jellyfin...", TEXT);
            }
            let x = cap(c, LEFT + 626, "DOWN");
            c.label(x + 3, 960, Small, "Use a password", MUTED);
        }
        Page::Manual => {
            c.label(LEFT - 4, 340, Title, "Sign in by name", TEXT);
            c.label(
                LEFT,
                428,
                Body,
                "Enter the lab account on the paired phone.",
                TEXT,
            );
            c.label(
                LEFT,
                496,
                Body,
                "Use Fill Guest for this window's temporary password.",
                MUTED,
            );
            if let Some(reason) = lib.problem {
                c.label(LEFT, 598, Small, reason, SUN);
            }
            let x = cap(c, LEFT + 626, "UP");
            c.label(x + 3, 960, Small, "Quick Connect", MUTED);
        }
        Page::Authorizing => {
            c.label(LEFT - 4, 340, Title, "Signing in...", TEXT);
        }
        Page::Library => apps::library(c, tv),
        Page::Download => {
            c.label(LEFT - 4, 340, Title, tv.title(), TEXT);
            c.label(
                LEFT,
                418,
                Body,
                if tv.conversion() {
                    "Jellyfin is converting 4K HDR10 to 720p SDR..."
                } else {
                    "Loading from Jellyfin..."
                },
                MUTED,
            );
        }
        Page::LibraryError => {
            c.label(LEFT - 4, 340, Title, "Playback unavailable", TEXT);
            c.label(
                LEFT,
                418,
                Body,
                lib.problem.unwrap_or("Please try again."),
                MUTED,
            );
            let x = cap(c, LEFT, "OK");
            c.label(x + 3, 960, Small, "Reopen library", MUTED);
            if lib.titles.is_empty() {
                let x = cap(c, LEFT + 626, "DOWN");
                c.label(x + 3, 960, Small, "Use a password", MUTED);
            }
        }
        _ => return,
    }
    let x = cap(c, LEFT + 344, "BACK");
    c.label(
        x + 3,
        960,
        Small,
        if tv.page == Page::Download {
            "Cancel"
        } else {
            "Home"
        },
        MUTED,
    );
}

const INPUT_TOP: i32 = 700;
const LIFT: i32 = 12;
const TILE_WIDTH: i32 = 216;
const TILE_HEIGHT: i32 = 175;
const BORDER: i32 = 3;
const OUTER_WIDTH: i32 = TILE_WIDTH + 2 * BORDER;
const OUTER_HEIGHT: i32 = TILE_HEIGHT + 2 * BORDER;

fn input_x(index: usize) -> i32 {
    LEFT + 244 * index as i32
}

fn input_tile(c: &mut Canvas, tv: &Tv, i: usize) {
    let name = INPUTS[i].1;
    let active = tv.focus == i;
    let x = input_x(i);
    let y = INPUT_TOP - if active { LIFT } else { 0 };
    let (fg, bg) = if active { (DARK, PAPER) } else { (TEXT, TILE) };
    c.rect(
        x - BORDER,
        y - BORDER,
        OUTER_WIDTH,
        OUTER_HEIGHT,
        23 + BORDER,
        if active { SUN } else { EDGE },
    );
    c.rect(x, y, TILE_WIDTH, TILE_HEIGHT, 23, bg);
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

fn home(c: &mut Canvas, tv: &Tv) {
    c.label(LEFT - 4, 311, Title, "Welcome home", TEXT);
    c.label(LEFT, 384, Label, "ON THIS TV", SUN);
    apps::cards(c, tv);
    c.label(LEFT, 650, Label, "INPUTS", SUN);
    for i in 0..INPUTS.len() {
        input_tile(c, tv, i);
    }
    let x = cap(c, LEFT, "OK");
    c.label(x + 3, 960, Small, "Select", MUTED);
    let x = cap(c, x + 150, "MENU");
    c.label(x + 3, 960, Small, "TV settings", MUTED);
    c.label(x + 226, 960, Small, "Hold INPUT to replace phone", MUTED);
}

fn play_icon(c: &mut Canvas, x: i32, y: i32, color: u32) {
    for i in 0..28 {
        let h = 16 - i * 16 / 28;
        c.rect(x - 10 + i, y - h, 1, 2 * h, 0, color);
    }
}

pub fn transport(
    pixels: &mut [u32],
    tv: &Tv,
    frame: usize,
    source: &media::Video,
    track: Option<&Track>,
) {
    let c = &mut Canvas(pixels);
    if let Some(text) = track.and_then(|t| t.text(frame))
        && tv.captions != Size::Off
    {
        let (face, height) = if tv.captions == Size::Large {
            (Brand, 96)
        } else {
            (Button, 72)
        };
        let width = face.width(text) + 68;
        c.rect(960 - width / 2, 848 - height, width, height, 16, DARK);
        c.center(960, 848 - height / 3, face, text, TEXT);
    }
    let paused = tv.page == Page::Paused;
    c.rect(90, 881, 1740, 137, 30, DARK);
    c.disc(169, 946, 37, SUN);
    if paused {
        play_icon(c, 169, 946, DARK);
    } else {
        for x in [157, 173] {
            c.rect(x, 930, 8, 32, 3, DARK);
        }
    }
    c.label(240, 944, Button, tv.title(), TEXT);
    c.label(
        (280 + Button.width(tv.title())).max(500),
        943,
        Small,
        if paused {
            "Paused    /    OK to resume"
        } else {
            "OK to pause"
        },
        MUTED,
    );
    let cc = match (track, tv.captions) {
        (None, _) => "No captions",
        (_, Size::Off) => "Up for CC",
        (_, Size::Standard) => "CC   English",
        (_, Size::Large) => "CC   Large",
    };
    c.center(
        1140,
        943,
        Label,
        cc,
        if tv.captions == Size::Off { MUTED } else { SUN },
    );
    let time = format!(
        "{}  /  {}",
        clock(frame / media::FPS),
        clock(source.timeline.seconds())
    );
    let status = if source.timeline == media::Timeline::CLIP {
        format!(
            "Frame {:03} / {}      {time}",
            frame + 1,
            source.timeline.frames()
        )
    } else {
        time
    };
    c.label(1775 - Small.width(&status), 943, Small, &status, TEXT);
    c.rect(240, 970, 1536, 8, 4, EDGE);
    let width = 1536 * (frame as i32 + 1) / source.timeline.frames() as i32;
    if width > 0 {
        c.rect(240, 970, width, 8, (width / 2).min(4), SUN);
    }
    if tv.video_until.is_some() {
        // Report the validated source separately from the scaled output.
        let rate = (source.bytes * 8 / source.timeline.duration().as_secs() + 5000) / 10000;
        let file = if tv.conversion() {
            "Jellyfin conversion    /    HLS".to_owned()
        } else {
            format!(
                "{}    /    {}.{:02} Mbps average",
                if tv.focus == JELLYFIN {
                    "Jellyfin Direct Play"
                } else {
                    "Local AVI"
                },
                rate / 100,
                rate % 100
            )
        };
        let ((width, height), codec, audio) = match source.encoding {
            media::Encoding::Rle(_) => ((avi::WIDTH, avi::HEIGHT), "RLE8", "16-bit stereo PCM"),
            media::Encoding::Mp4(crate::avc::Resolution::Uhd) => {
                ((3840, 2160), "HEVC", "Stereo AAC")
            }
            media::Encoding::Mp4(size) => (size.dimensions(), "H.264", "Stereo AAC"),
        };
        let video = format!(
            "{width} x {height}    /    {} fps    /    {codec}    /    {}",
            media::FPS,
            if width == 3840 { "HDR10" } else { "SDR" }
        );
        let sound = format!("{} kHz    /    {audio}", media::RATE / 1000);
        let output = if width == 3840 {
            "4K HDR10    /    SDR preview".to_owned()
        } else {
            format!(
                "{} x {}    /    SDR    /    {}",
                crate::display::WIDTH,
                crate::display::HEIGHT,
                if width == crate::display::WIDTH {
                    "Native"
                } else {
                    "Scaled"
                }
            )
        };
        let note = tv
            .library
            .as_ref()
            .filter(|_| tv.focus == JELLYFIN)
            .and_then(|lib| lib.selection_note);
        c.rect(
            90,
            65,
            868,
            347 + if note.is_some() { 54 } else { 0 }
                + if tv.audio_pair().is_some() { 80 } else { 0 },
            30,
            DARK,
        );
        c.label(135, 130, Button, "Playback details", TEXT);
        for (i, (name, value)) in [
            ("Source", file),
            ("Video", video),
            ("Audio", sound),
            ("Virtual TV", output),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 197 + i as i32 * 54;
            c.label(135, y, Label, name, SUN);
            c.label(354, y, Small, &value, TEXT);
        }
        if let Some(note) = note {
            c.label(
                135,
                413,
                Label,
                if tv.conversion() {
                    "Original"
                } else {
                    "Other copy"
                },
                SUN,
            );
            c.label(354, 413, Small, note, TEXT);
        }
        if tv.audio_pair().is_some() {
            let y = if note.is_some() { 484 } else { 430 };
            c.label(135, y, Label, "Left / Right", SUN);
            for (i, label) in ["Original", "Evening mix"].iter().enumerate() {
                let active = tv.alternate_audio() == (i == 1);
                let x = 354 + 262 * i as i32;
                c.rect(x, y - 39, 242, 63, 16, if active { PAPER } else { TILE });
                if active {
                    c.disc(x + 25, y - 8, 6, 0x167f72);
                }
                c.center(x + 127, y, Label, label, if active { DARK } else { TEXT });
            }
        }
    }
    if tv.audio_until.is_some() || tv.muted {
        c.rect(1506, 66, 306, 86, 24, DARK);
        let level = if tv.muted {
            "Muted".to_owned()
        } else {
            format!("Volume  {}", tv.volume)
        };
        c.center(1659, 120, Label, &level, TEXT);
    }
}

/// Only plain Home pages with an input focused can be reused. Each
/// framebuffer has its own last focus, often two key presses behind.
#[derive(Clone, Copy)]
pub struct HomeRow {
    focus: usize,
    selected: usize,
    link: Option<Link>,
    apps: (bool, u8, bool),
}

pub fn redraw(
    pixels: &mut [u32],
    tv: &Tv,
    pin: Option<&str>,
    previous: Option<HomeRow>,
) -> Option<HomeRow> {
    let current = (tv.page == Page::Home
        && tv.focus < INPUTS.len()
        && tv.audio_until.is_none()
        && pin.is_none())
    .then_some(HomeRow {
        focus: tv.focus,
        selected: tv.selected,
        link: tv.paired,
        apps: (tv.apps.enabled, tv.apps.version, tv.apps.watchlist),
    });
    if let (Some(old), Some(new)) = (previous, current)
        && old.link == new.link
        && old.apps == new.apps
        && old.selected == new.selected
    {
        if old.focus != new.focus {
            let c = &mut Canvas(pixels);
            for index in [old.focus, new.focus] {
                // Include both tile positions and the antialiased border.
                c.restore(
                    input_x(index) - BORDER,
                    INPUT_TOP - LIFT - BORDER,
                    OUTER_WIDTH,
                    OUTER_HEIGHT + LIFT,
                );
                input_tile(c, tv, index);
            }
        }
    } else {
        draw(pixels, tv, pin);
    }
    current
}

pub fn draw(pixels: &mut [u32], tv: &Tv, pin: Option<&str>) {
    if tv.page == Page::Asleep {
        pixels.fill(0xff000000);
        return;
    }
    let c = &mut Canvas(pixels);
    if let (Page::Input, Signal::Live(..)) = (tv.page, tv.signal) {
        // The converter produces the bottom plane. Keep the OSD clear
        // between events so no desktop polling or frame copy is needed.
        c.0.fill(0);
        if tv.video_until.is_some() {
            let detail = tv.signal.to_string();
            c.rect(92, 66, 214 + Small.width(&detail), 86, 24, DARK);
            c.label(124, 119, Label, INPUTS[tv.selected].1, SUN);
            c.label(274, 119, Small, &detail, TEXT);
        }
    } else {
        c.background();
        header(c, tv);
        match tv.page {
            Page::Setup => choices(c, tv),
            Page::Connect => connect(c, tv.choice, pin),
            Page::Home => home(c, tv),
            Page::Apps => apps::manager(c, tv),
            Page::Opening | Page::AppError => apps::status(c, tv),
            Page::Browser => apps::browser(c, tv),
            Page::SignIn
            | Page::Manual
            | Page::Authorizing
            | Page::Library
            | Page::Download
            | Page::LibraryError => library(c, tv),
            Page::PlayerError => {
                c.label(LEFT, 265, Label, "FIRST LIGHT", SUN);
                c.label(LEFT - 4, 358, Title, "Playback stopped", TEXT);
                c.label(
                    LEFT,
                    440,
                    Body,
                    "Press OK to retry or Back to return Home.",
                    MUTED,
                );
            }
            Page::Input => {
                c.label(LEFT, 265, Label, "SELECTED INPUT", SUN);
                c.label(LEFT - 4, 358, Title, INPUTS[tv.selected].1, TEXT);
                c.label(
                    LEFT,
                    436,
                    Body,
                    match tv.signal {
                        Signal::Unplugged => "No cable connected.",
                        Signal::Searching => "Waiting for a signal...",
                        Signal::Unsupported => "Choose a supported video format.",
                        Signal::Failed => "Receiver is unavailable. Retrying...",
                        Signal::Unavailable => "This input is not available in the lab yet.",
                        Signal::Live(..) => unreachable!(),
                    },
                    MUTED,
                );
                let x = cap(c, LEFT, "BACK");
                c.label(x + 3, 960, Small, "View inputs", MUTED);
            }
            Page::About => {
                c.label(LEFT, 265, Label, "TV SETTINGS    /    ABOUT LUMO", SUN);
                c.label(LEFT - 4, 358, Title, "Light and Charm", TEXT);
                c.label(LEFT, 456, Body, "In Esperanto, lumo means light.", TEXT);
                c.label(LEFT, 517, Body, "In Finnish, it means charm.", TEXT);
                c.label(
                    LEFT,
                    604,
                    Small,
                    "M60-D1    /    Linux 6.12    /    32-bit ARMv7    /    Virtual board only",
                    MUTED,
                );
                c.label(LEFT, 695, Label, "WHEN THE TV WAKES", SUN);
                for (x, selected, text) in [
                    (LEFT, !tv.wake_on_input, "<   Home"),
                    (LEFT + 312, tv.wake_on_input, "Last input   >"),
                ] {
                    c.rect(x, 735, 290, 92, 20, if selected { PAPER } else { TILE });
                    c.center(
                        x + 145,
                        790,
                        Label,
                        text,
                        if selected { DARK } else { TEXT },
                    );
                    if selected {
                        c.disc(x + 27, 781, 7, 0x167f72);
                    }
                }
                c.label(
                    LEFT,
                    871,
                    Small,
                    "Press Left or Right to choose. Applies until the lab closes.",
                    MUTED,
                );
                let x = cap(c, LEFT, "OK");
                c.label(x + 3, 960, Small, "Replace phone", MUTED);
                let x = cap(c, x + 302, "BACK");
                c.label(x + 3, 960, Small, "Inputs", MUTED);
            }
            Page::Player | Page::Paused | Page::Asleep => unreachable!(),
        }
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

#[test]
fn long_playback_handles_the_first_pixel_and_hour_boundary() {
    assert_eq!(clock(59), "0:59");
    assert_eq!(clock(60), "1:00");
    assert_eq!(clock(3599), "59:59");
    assert_eq!(clock(9304), "2:35:04");
    let mut pixels = vec![0; crate::display::WIDTH * crate::display::HEIGHT];
    let clip = media::Video {
        bytes: 5_130_791_587,
        timeline: media::Timeline::from_ticks(108_000_000_000).unwrap(),
        encoding: media::Encoding::Mp4(crate::avc::Resolution::FullHd),
        pages: media::Pages::streaming(),
    };
    let tv = Tv {
        page: Page::Player,
        ..Tv::default()
    };
    for frame in [
        0,
        168,
        169,
        337,
        1181,
        9304 * media::FPS,
        clip.timeline.frames() - 1,
    ] {
        transport(&mut pixels, &tv, frame, &clip, None);
        let start = 974 * crate::display::WIDTH + 240;
        let width = pixels[start..start + 1536]
            .iter()
            .filter(|&&c| c == (0xff000000 | SUN))
            .count();
        assert_eq!(width, 1536 * (frame + 1) / clip.timeline.frames());
    }
}

#[test]
fn home_updates_match_full_frames_on_both_pages() {
    use crate::display::{HEIGHT, WIDTH};
    let mut tv = Tv {
        page: Page::Home,
        paired: Some(Link::Wifi),
        ..Tv::default()
    };
    let mut expected = vec![0; WIDTH * HEIGHT];
    let mut pages = [expected.clone(), expected.clone()];
    let mut cache = [None; 2];
    let mut turn = 0;
    let mut compare = |state: &Tv| {
        let i = turn % 2;
        cache[i] = redraw(&mut pages[i], state, None, cache[i]);
        draw(&mut expected, state, None);
        assert!(
            pages[i] == expected,
            "stale Home pixels on page {i}, step {turn}"
        );
        turn += 1;
    };
    for selected in [0, 4, 6] {
        tv.selected = selected;
        for focus in (0..INPUTS.len()).chain((0..INPUTS.len()).rev()) {
            tv.focus = focus;
            compare(&tv);
        }
    }
    tv.paired = Some(Link::Bluetooth);
    compare(&tv);
    tv.apps.enabled = true;
    compare(&tv);
    tv.apps.version = 1;
    compare(&tv);
    tv.apps.watchlist = true;
    compare(&tv);
    compare(&tv);
    tv.audio_until = Some(std::time::Instant::now());
    compare(&tv);
    tv.audio_until = None;
    compare(&tv);
    compare(&tv);
    for focus in [PREVIEW, JELLYFIN, WATCHLIST, APPS, BROWSER, 1, 6] {
        tv.focus = focus;
        compare(&tv);
    }
    for page in [Page::Asleep, Page::Input, Page::Home, Page::Home] {
        tv.page = page;
        compare(&tv);
    }
}

#[test]
fn only_live_inputs_reveal_the_source_beneath_the_overlay() {
    use crate::{
        display::{HEIGHT, WIDTH},
        tv::Key,
        video::{Audio, Color, Timing},
    };
    use std::time::{Duration, Instant};

    let now = Instant::now();
    let mut tv = Tv {
        paired: Some(Link::Bluetooth),
        ..Tv::default()
    };
    tv.select(0);
    let selection = tv.tuning().unwrap();
    let mode = Timing {
        width: 3840,
        height: 2160,
        interlaced: false,
        millihz: 23_976,
        color: Color::Y444,
    };
    let sound = Audio::Stereo {
        hz: 44_100,
        bits: 24,
    };
    let mut pixels = vec![u32::MAX; WIDTH * HEIGHT];
    assert!(tv.measure(selection, Signal::Live(mode, sound), now));
    assert_eq!(tv.video_until, Some(now + Duration::from_secs(2)));
    tv.video_until = None;
    draw(&mut pixels, &tv, None);
    assert!(pixels.iter().all(|&p| p == 0));

    tv.key(Key::Info, now);
    tv.panel(Key::VolumeUp, now);
    assert_eq!(tv.playback().unwrap().selection, selection);
    assert_eq!(tv.video_until, Some(now + Duration::from_secs(3)));
    draw(&mut pixels, &tv, None);
    assert!(pixels[..HEIGHT * WIDTH / 4].iter().any(|&p| p != 0));
    assert!(pixels[3 * HEIGHT * WIDTH / 4..].iter().any(|&p| p != 0));
    assert_eq!(pixels[(HEIGHT / 2) * WIDTH + WIDTH / 2], 0);

    assert!(tv.measure(selection, Signal::Unplugged, now));
    assert_eq!(tv.video_until, None);
    draw(&mut pixels, &tv, None);
    assert!(pixels.iter().all(|&p| p >> 24 == 255));
    tv.key(Key::Power(false), now);
    assert!(tv.playback().is_none());
    draw(&mut pixels, &tv, None);
    assert!(pixels.iter().all(|&p| p == 0xff000000));
}
