// SPDX-License-Identifier: GPL-2.0-or-later
//! A complete 1080p BGRA surface on demand. No device files, GPU, animation
//! clock or desktop font server. Fixed labels, validated HDMI values and the
//! checked texts of installed extras only.
mod extras;

use crate::extra::page::Row;
use crate::setup::{Link, Setup, Step};
use crate::{Choice, HEIGHT, Notice, PIXEL_BYTES, PORTS, Page, Screen, WIDTH, number, port};
use lumo_manager::{Signal, Source};

const MASKS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/home-glyphs"));
const INK: u32 = 0x0a1720;
const TILE: u32 = 0x192c38;
const WHITE: u32 = 0xf4f5ef;
const SOFT: u32 = 0xb0c5cf;
const MINT: u32 = 0x72edc6;
const GOLD: u32 = 0xffbf80;
const SKY: u32 = 0x9cc9ff;

#[derive(Clone, Copy)]
enum Font {
    Tag,
    Body,
    Label,
    Name,
    Title,
}
use Font::*;

fn blend(a: u32, b: u32, k: u32) -> u32 {
    let inv = 256 - k;
    let rb = ((a & 0xff00ff) * inv + (b & 0xff00ff) * k) >> 8;
    let g = ((a & 0x00ff00) * inv + (b & 0x00ff00) * k) >> 8;
    (rb & 0xff00ff) | (g & 0xff00)
}

/// The table entry of one printable character, and how far it moves the pen.
fn glyph(font: Font, ch: u8) -> (&'static [u8], i32) {
    let i = (font as usize * 95 + usize::from(ch - 32)) * 9;
    let g = &MASKS[i..i + 9];
    let closer = match font {
        Title => 3,
        Name => 2,
        Label => 1,
        _ => 0,
    };
    (g, i32::from(g[8]) - closer)
}

/// How wide `Canvas::text` draws this line, in pixels.
fn width(font: Font, s: &str) -> usize {
    s.bytes().map(|ch| glyph(font, ch).1).sum::<i32>().max(0) as usize
}

struct Canvas(Vec<u8>);

impl Canvas {
    fn run(&mut self, x: usize, y: usize, length: usize, rgb: u32) {
        let start = (y * WIDTH + x) * 4;
        let color = (0xff000000 | rgb).to_le_bytes();
        self.0[start..start + length * 4]
            .as_chunks_mut::<4>()
            .0
            .fill(color);
    }
    fn dot(&mut self, x: i32, y: i32, rgb: u32, k: u32) {
        if k == 0 || x < 0 || y < 0 || x >= WIDTH as i32 || y >= HEIGHT as i32 {
            return;
        }
        let at = (y as usize * WIDTH + x as usize) * 4;
        let pixel = &mut self.0[at..at + 4];
        let base = u32::from_le_bytes(pixel[..].try_into().unwrap());
        pixel.copy_from_slice(&(0xff000000 | blend(base, rgb, k)).to_le_bytes());
    }
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, r: usize, c: u32) {
        assert!(x + w <= WIDTH && y + h <= HEIGHT && 2 * r <= w.min(h));
        for i in 0..h {
            let inset = if i.min(h - 1 - i) >= r {
                0
            } else {
                let radius = r as u32 * 16;
                let dy = radius - i.min(h - 1 - i) as u32 * 16 - 8;
                let edge = radius - (radius * radius - dy * dy).isqrt();
                let inset = edge.div_ceil(16) as usize;
                if inset > 0 {
                    let a = (inset as u32 * 16 - edge) * 16;
                    self.dot((x + inset - 1) as i32, (y + i) as i32, c, a);
                    self.dot((x + w - inset) as i32, (y + i) as i32, c, a);
                }
                inset
            };
            self.run(x + inset, y + i, w - 2 * inset, c);
        }
    }
    fn text(&mut self, x: usize, base: usize, font: Font, s: &str, c: u32) {
        let mut pen = x as i32;
        for ch in s.bytes() {
            let (g, step) = glyph(font, ch);
            let off = 5 * 95 * 9 + u32::from_le_bytes(g[..4].try_into().unwrap()) as usize;
            let (w, h) = (g[4] as usize, g[5] as usize);
            let x = pen + i32::from(g[6] as i8);
            let y = base as i32 + i32::from(g[7] as i8);
            assert!(
                x >= 0 && x + w as i32 <= WIDTH as i32 && y >= 0 && y + h as i32 <= HEIGHT as i32
            );
            for row in 0..h {
                for col in 0..w {
                    let alpha = MASKS[off + row * w + col];
                    self.dot(
                        x + col as i32,
                        y + row as i32,
                        c,
                        alpha as u32 + u32::from(alpha == 255),
                    );
                }
            }
            pen += step;
        }
    }
    fn brand(&mut self) {
        for (i, h) in [26, 46, 36, 20].into_iter().enumerate() {
            self.rect(104 + i * 14, 94 - h, 10, h, 5, MINT);
        }
        self.text(171, 91, Name, "Lumo", WHITE);
        self.text(312, 90, Body, "TV", SOFT);
    }
    fn input_icon(&mut self, x: usize, y: usize, c: u32, bg: u32) {
        self.rect(x, y, 64, 37, 8, c);
        self.rect(x + 9, y + 21, 46, 24, 7, c);
        self.rect(x + 5, y + 5, 54, 26, 4, bg);
        self.rect(x + 14, y + 22, 36, 18, 3, bg);
        for n in 0..5 {
            self.rect(x + 14 + n * 8, y + 12, 4, 9, 2, c);
        }
    }
    fn app_icon(&mut self, x: usize, y: usize, signal: bool, c: u32) {
        if signal {
            for (n, h) in [16, 34, 52, 70].into_iter().enumerate() {
                self.rect(x + 16 * n, y + 70 - h, 10, h, 5, c);
            }
        } else {
            self.rect(x + 6, y - 4, 48, 82, 19, c);
            self.rect(x + 11, y + 1, 38, 72, 15, TILE);
            self.rect(x + 18, y + 8, 24, 24, 12, c);
            self.rect(x + 24, y + 14, 12, 12, 6, TILE);
            for row in 0..2 {
                for col in 0..2 {
                    self.rect(x + 18 + 14 * col, y + 42 + 13 * row, 10, 6, 3, c);
                }
            }
        }
    }
    fn horizon(&mut self) {
        // A quiet, original landscape. The silhouettes use integer curve
        // segments so a guest and a desktop render identical pixels.
        for i in 0..239 {
            let sky = blend(0x27556a, 0xffaa75, (i * i * 256 / 57000) as u32);
            for j in 0..57 {
                self.run(
                    700 + j * 20,
                    142 + i,
                    20,
                    blend(INK, sky, (j * j * 256 / 3136) as u32),
                );
            }
        }
        self.rect(1525, 185, 130, 130, 65, 0xffdf9d);
        for (poly, color) in [
            ([305, 286, 250, 271, 212, 254, 287, 216, 248, 185], 0x436576),
            ([342, 305, 291, 312, 254, 289, 315, 278, 261, 231], 0x204555),
            ([354, 317, 343, 282, 318, 355, 337, 292, 308, 266], 0x122f3b),
            ([343, 358, 352, 365, 344, 363, 329, 346, 315, 290], INK),
        ] {
            for x in 0..900 {
                let seg = x / 100;
                let k = x % 100;
                let y = (poly[seg] * (100 - k) + poly[seg + 1] * k) / 100;
                let tint = blend(INK, color, (x.min(420) * 256 / 420) as u32);
                for j in y..381 {
                    self.run(940 + x, j, 1, tint);
                }
            }
        }
        // Feather the edges into the background.
        for y in 142..381 {
            for j in 0..1140 {
                let fade = (y - 142).min(381 - y).min(30) * 256 / 30;
                let alpha = fade.min((1140 - j).min(126) * 256 / 126);
                if alpha != 256 {
                    self.dot(700 + j, y, INK, 256 - alpha as u32);
                }
            }
        }
    }

    fn home(&mut self, s: Screen) {
        self.horizon();
        let title = match s.focus {
            Choice::Hdmi(p) => format!("HDMI-{}", number(p)),
            Choice::Signal => "Signal info".into(),
            Choice::Guide => "Remote guide".into(),
            Choice::Extras => "Extras".into(),
        };
        let hint = match s.focus {
            Choice::Hdmi(p) if Some(Source::Hdmi(p)) == s.input.map(|v| v.source) => {
                match s.input.unwrap().signal {
                    Signal::Present => "Video detected. Press OK to return.",
                    Signal::Absent => "No signal. Check the connected device.",
                    Signal::Unknown => "Current input. Press OK to return.",
                }
            }
            Choice::Hdmi(_) => "Press OK to switch to this input.",
            Choice::Signal => "Check the current input and its video signal.",
            Choice::Guide => "Learn the controls for Lumo Home.",
            Choice::Extras => "Turn off or remove what you do not need.",
        };
        self.text(104, 191, Tag, "HOME", MINT);
        self.text(100, 274, Title, &title, WHITE);
        self.text(104, 334, Body, hint, SOFT);
        self.text(104, 433, Label, "Inputs", WHITE);
        for n in PORTS {
            let p = port(n);
            let x = 104 + usize::from(n - 1) * 346;
            let active = s.input.is_some_and(|v| v.source == Source::Hdmi(p));
            let allowed = s.input.is_some_and(|v| v.allows(p));
            let focus = s.focus == Choice::Hdmi(p) && allowed;
            let (bg, fg) = if focus {
                (MINT, INK)
            } else if allowed {
                (TILE, WHITE)
            } else {
                (0x111f2a, 0x8196a2)
            };
            self.rect(x, 468, 328, 189, 25, bg);
            self.input_icon(x + 30, 497, fg, bg);
            if active {
                self.rect(x + 151, 493, 150, 47, 23, if focus { INK } else { MINT });
                self.text(x + 171, 525, Tag, "Current", if focus { MINT } else { INK });
            }
            self.text(x + 30, 606, Label, &format!("HDMI-{n}"), fg);
            if !allowed {
                self.text(x + 30, 637, Tag, "Unavailable", fg);
            }
        }
        self.text(104, 730, Label, "Apps", WHITE);
        // The third tile is there only while an extra is installed.
        let (count, wide) = match s.extras {
            Some(_) => (3, 558),
            None => (2, 847),
        };
        let tiles = [
            (
                Choice::Signal,
                "Signal info",
                "Input and video status",
                MINT,
            ),
            (
                Choice::Guide,
                "Remote guide",
                "Buttons and navigation",
                GOLD,
            ),
            (Choice::Extras, "Extras", "Turn off or remove", SKY),
        ];
        for (i, (choice, name, sub, tint)) in tiles.into_iter().take(count).enumerate() {
            let x = 104 + i * (1712 - wide) / (count - 1);
            let focus = s.focus == choice;
            if focus {
                self.rect(x - 5, 758, wide + 10, 170, 29, MINT);
            }
            let bg = if focus { 0x203e46 } else { TILE };
            self.rect(x, 763, wide, 160, 25, bg);
            if choice == Choice::Extras {
                self.extras_icon(x + 44, 807, tint, bg);
            } else {
                self.app_icon(x + 44, 807, i == 0, tint);
            }
            self.text(x + 150, 834, Label, name, WHITE);
            self.text(x + 150, 881, Body, sub, SOFT);
        }
    }

    fn app(&mut self, s: Screen) {
        let info = s.page == Page::Signal;
        self.text(104, 204, Tag, "LUMO APPS", MINT);
        self.text(
            100,
            293,
            Title,
            if info { "Signal info" } else { "Remote guide" },
            WHITE,
        );
        self.app_icon(1700, 208, info, if info { MINT } else { GOLD });
        let guide = [
            ("Home", "Open Lumo Home"),
            ("Arrows", "Move the highlight"),
            ("OK", "Open an app or select an input"),
            ("Back", "Return to Home"),
            ("Exit", "Close Lumo and return to the TV"),
        ];
        let current = source_label(s);
        let format = s.input.and_then(|v| v.video).map(|v| v.caption());
        let signal = match s.input.map(|v| v.signal) {
            Some(Signal::Present) => format.as_deref().unwrap_or("Video detected"),
            Some(Signal::Absent) => "No signal",
            _ => "Unknown",
        };
        let available = s
            .input
            .map(|v| v.available.iter().filter(|&&a| a).count().to_string());
        let rows = if info {
            vec![
                ("Selected input", current.as_str()),
                ("Video signal", signal),
                (
                    "Available HDMI inputs",
                    available.as_deref().unwrap_or("Unknown"),
                ),
            ]
        } else {
            guide.to_vec()
        };
        for (i, (label, value)) in rows.into_iter().enumerate() {
            let y = 370 + i * 111;
            self.rect(104, y, 1712, 98, 17, TILE);
            self.text(138, y + 60, Body, label, SOFT);
            self.text(647, y + 62, Label, value, WHITE);
        }
    }
}

impl Canvas {
    fn connection(&mut self, x: usize, y: usize, link: Link, color: u32) {
        if link == Link::Wifi {
            for i in -48_i32..=48 {
                for j in 1_i32..=64 {
                    let r = i * i + j * j;
                    if i.abs() * 3 <= j * 4
                        && [24, 43, 61].into_iter().any(|radius| {
                            ((radius - 4) * (radius - 4)..=radius * radius).contains(&r)
                        })
                    {
                        self.dot(x as i32 + i, y as i32 + 28 - j, color, 256);
                    }
                }
            }
            self.rect(x - 6, y + 20, 12, 12, 6, color);
        } else {
            self.rect(x - 3, y - 40, 6, 80, 3, color);
            for d in 0..=21 {
                for i in [x + d, x - d] {
                    self.rect(i - 3, y + d - 3, 6, 6, 3, color);
                    self.rect(i - 3, y - d - 3, 6, 6, 3, color);
                }
                self.rect(x + d - 3, y - 43 + d, 6, 6, 3, color);
                self.rect(x + d - 3, y + 37 - d, 6, 6, 3, color);
            }
        }
    }

    fn setup_choices(&mut self, selected: Link) {
        self.text(104, 191, Tag, "WELCOME", MINT);
        self.text(100, 274, Title, "Pair your phone", WHITE);
        self.text(
            104,
            334,
            Body,
            "Use the buttons on the back of the TV.",
            SOFT,
        );
        self.text(104, 450, Label, "Choose a connection", WHITE);
        for (x, link, name, hint) in [
            (
                104,
                Link::Wifi,
                "Wi-Fi",
                "Use the same network as your phone.",
            ),
            (
                972,
                Link::Bluetooth,
                "Bluetooth",
                "Connect a nearby phone without Wi-Fi.",
            ),
        ] {
            let active = selected == link;
            let (bg, fg) = if active { (MINT, INK) } else { (TILE, WHITE) };
            self.rect(x, 484, 844, 280, 30, bg);
            self.connection(x + 83, 559, link, if active { INK } else { MINT });
            self.text(x + 42, 664, Name, name, fg);
            self.text(
                x + 42,
                718,
                Body,
                hint,
                if active { 0x153d3a } else { SOFT },
            );
            if active {
                self.rect(x + 711, 520, 94, 49, 24, INK);
                self.text(x + 725, 553, Tag, "Next", MINT);
            }
        }
        self.text(
            104,
            880,
            Body,
            "You'll need Lumo Remote on your phone.",
            SOFT,
        );
        self.text(
            104,
            1010,
            Body,
            "Volume + or -   Move                     Input   Select",
            WHITE,
        );
    }

    fn setup_connection(&mut self, link: Link, pin: Option<&str>) {
        let (tag, prompt) = match link {
            Link::Wifi => (
                "WI-FI",
                "Connect your phone to the same network as this TV.",
            ),
            Link::Bluetooth => (
                "BLUETOOTH",
                "Keep your phone nearby with Bluetooth turned on.",
            ),
        };
        self.text(104, 191, Tag, tag, MINT);
        if let Some(code) = pin {
            self.text(100, 274, Title, "Enter this code", WHITE);
            self.text(
                104,
                334,
                Body,
                "Type these four digits in Lumo Remote.",
                SOFT,
            );
            for i in 0..4 {
                let x = 104 + i * 200;
                self.rect(x, 485, 180, 214, 28, TILE);
                self.text(x + 66, 618, Title, &code[i..i + 1], MINT);
            }
            self.text(
                104,
                815,
                Body,
                "Only share the code with the phone you want to pair.",
                SOFT,
            );
        } else {
            self.text(100, 274, Title, "Find this TV", WHITE);
            self.text(104, 334, Body, prompt, SOFT);
            for (y, number, step) in [
                (514, "1", "Open Lumo Remote on your phone."),
                (635, "2", "Select Lumo TV to see your pairing code."),
            ] {
                self.rect(104, y - 50, 78, 78, 39, MINT);
                self.text(131, y, Label, number, INK);
                self.text(216, y, Label, step, WHITE);
            }
        }
        self.text(104, 1010, Body, "Volume + or -   Change connection", WHITE);
    }
}

/// Paint only for the local display. Pairing digits must never enter the
/// normal screen snapshot, a log, or a saved test image.
pub fn setup_frame(setup: Setup, pin: Option<&str>) -> Option<Vec<u8>> {
    if setup.step() == Step::Complete
        || pin.is_some_and(|code| {
            setup.selected().is_none()
                || code.len() != 4
                || !code.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return None;
    }
    let mut c = Canvas(vec![0; PIXEL_BYTES]);
    c.run(0, 0, WIDTH * HEIGHT, INK);
    c.brand();
    c.horizon();
    if setup.step() == Step::Choose {
        c.setup_choices(setup.choice());
    } else {
        c.setup_connection(setup.choice(), pin);
    }
    Some(c.0)
}

fn source_label(s: Screen) -> String {
    match s.input.map(|v| v.source) {
        Some(Source::Hdmi(p)) => format!("HDMI-{}", number(p)),
        Some(Source::Apps) => "Apps".into(),
        Some(Source::Other) => "Other input".into(),
        None => "Input unknown".into(),
    }
}

/// Closed is transparent. The compositor can release the window outright.
/// `rows` are the installed extras from `Home::extras`.
pub fn frame(s: Screen, rows: &[Row]) -> Vec<u8> {
    let mut c = Canvas(vec![0; PIXEL_BYTES]);
    if s.page == Page::Closed {
        return c.0;
    }
    c.run(0, 0, WIDTH * HEIGHT, INK);
    c.brand();
    c.rect(1494, 43, 322, 65, 32, TILE);
    c.rect(
        1525,
        67,
        16,
        16,
        8,
        if s.input.is_some() { MINT } else { GOLD },
    );
    c.text(1564, 85, Body, &source_label(s), WHITE);
    match s.page {
        Page::Home => c.home(s),
        Page::Extras => c.extras(s.extras.unwrap_or_default(), rows),
        _ => c.app(s),
    }
    let hint = match s.notice {
        Some(Notice::Switching) => "Switching input...",
        Some(Notice::Refused) => "The TV declined the switch. Choose another input.",
        Some(Notice::Unavailable) => "Input unavailable. Choose another input.",
        Some(Notice::NoSource) => "Waiting for input information. Local apps are available.",
        Some(Notice::Unconfirmed) => "Input unconfirmed. Waiting for a fresh reading.",
        Some(Notice::Changing) => "One moment...",
        Some(Notice::Unchanged) => "The TV did not confirm this change.",
        Some(Notice::Removed) => "Removed. The rest of the TV stays the same.",
        None if s.page == Page::Extras => extras::keys(s.extras),
        None if s.page == Page::Home => {
            "Arrows   Move                     OK   Select                     Exit   Close"
        }
        None => "Back   Home                     Exit   Close",
    };
    c.text(
        104,
        1010,
        Body,
        hint,
        if s.notice.is_some() { GOLD } else { SOFT },
    );
    c.0
}
