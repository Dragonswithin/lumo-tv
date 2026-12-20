// SPDX-License-Identifier: GPL-2.0-or-later
//! Native app manager and the drawing surface shared by TV documents.
use super::*;
use crate::canvas::Font;

const ICE: u32 = 0xa3cbff;
const MINT: u32 = 0x85e7c4;

fn fit(c: &mut Canvas, x: i32, y: i32, width: i32, font: Font, label: &str, color: u32) {
    if font.width(label) <= width {
        c.label(x, y, font, label, color);
    } else {
        // Document strings use the same printable ASCII as the TV fonts.
        let mut end = label.len();
        while end > 0 && Small.width(&label[..end]) + Small.width("...") > width {
            end -= 1;
        }
        if end == label.len() {
            c.label(x, y, Small, label, color);
        } else {
            c.label(x, y, Small, &format!("{}...", &label[..end]), color);
        }
    }
}

pub(super) fn cards(c: &mut Canvas, tv: &Tv) {
    let mut x = LEFT;
    let compact = tv.apps.watchlist && tv.apps.version != 0;
    let width = if compact { 316 } else { 397 };
    let text = if compact { 98 } else { 123 };
    for (index, title, subtitle, accent) in [
        (PREVIEW, "First Light", "8 seconds", SUN),
        (JELLYFIN, "Jellyfin", "Your library", ICE),
        (WATCHLIST, "Watchlist", "Saved titles", 0xf6c9ac),
        (
            APPS,
            "Apps",
            if tv.apps.version == 0 {
                "Get Jellyfin"
            } else {
                "Manage apps"
            },
            MINT,
        ),
        (BROWSER, "Browser", "Movie night", 0xedb8e1),
    ] {
        if !tv.home_card(index) {
            continue;
        }
        let active = tv.focus == index;
        let (fg, bg, ink) = if active {
            (DARK, PAPER, DARK)
        } else {
            (TEXT, TILE, accent)
        };
        c.rect(
            x - 3,
            417,
            width + 6,
            142,
            28,
            if active { SUN } else { EDGE },
        );
        c.rect(x, 420, width, 136, 25, bg);
        let center = x + if compact { 50 } else { 65 };
        match index {
            JELLYFIN => {
                for (i, h) in [(0, 31), (1, 54), (2, 42)] {
                    c.rect(center - 23 + 17 * i, 488 - h / 2, 12, h, 6, ink);
                }
            }
            WATCHLIST => {
                c.rect(center - 21, 461, 42, 54, 7, ink);
                for i in 0..3 {
                    c.rect(center - 12, 474 + 12 * i, 24, 4, 2, bg);
                }
            }
            APPS => {
                for i in 0..4 {
                    c.rect(
                        center - 27 + 31 * (i % 2),
                        461 + 31 * (i / 2),
                        23,
                        23,
                        6,
                        ink,
                    );
                }
            }
            BROWSER => {
                c.rect(center - 32, 462, 64, 52, 10, ink);
                c.rect(center - 27, 476, 54, 33, 5, bg);
                for i in 0..3 {
                    c.disc(center - 22 + i * 9, 469, 2, bg);
                }
            }
            _ => {
                c.disc(center, 488, 32, ink);
                play_icon(c, center, 488, bg);
            }
        }
        c.label(x + text, 480, Button, title, fg);
        c.label(
            x + text,
            521,
            Small,
            subtitle,
            if active { 0x405367 } else { MUTED },
        );
        x += width + if compact { 24 } else { 28 };
    }
}

pub(super) fn manager(c: &mut Canvas, tv: &Tv) {
    let state = &tv.apps;
    let other = state.offline;
    let version = state.current_version();
    let name = if other { "Watchlist" } else { "Jellyfin" };
    c.label(
        LEFT,
        248,
        Label,
        if other {
            "APPS    /    2 OF 2"
        } else {
            "APPS    /    1 OF 2"
        },
        SUN,
    );
    c.label(
        LEFT - 4,
        345,
        Title,
        &if state.confirm {
            format!("Remove {name}?")
        } else {
            name.to_owned()
        },
        TEXT,
    );
    let version_label = match version {
        0 => "Version 1 available",
        1 => "Version 1 installed",
        _ => "Version 2 installed",
    };
    c.label(LEFT, 413, Body, version_label, ICE);
    c.rect(LEFT, 478, 890, 326, 28, TILE);
    c.label(LEFT + 40, 536, Label, "PUBLISHED BY LUMO LAB", MINT);
    if other {
        if state.confirm {
            c.label(
                LEFT + 40,
                606,
                Body,
                "Erase this list and remove Watchlist.",
                TEXT,
            );
            c.label(
                LEFT + 40,
                707,
                Small,
                "Your other apps will keep their own data.",
                MUTED,
            );
        } else {
            c.label(
                LEFT + 40,
                604,
                Body,
                "Save up to four titles on this TV",
                TEXT,
            );
            c.label(
                LEFT + 40,
                658,
                Body,
                "Private storage only. Works offline.",
                TEXT,
            );
            c.label(
                LEFT + 40,
                748,
                Small,
                &format!("Version 1    /    {} bytes", state.size),
                MUTED,
            );
        }
    } else if state.confirm {
        c.label(
            LEFT + 40,
            606,
            Body,
            "Remove both versions and sign out.",
            TEXT,
        );
        c.label(
            LEFT + 40,
            662,
            Body,
            "This TV will forget your playback settings.",
            TEXT,
        );
        c.label(
            LEFT + 40,
            745,
            Small,
            "Your library and watch history stay on the server.",
            MUTED,
        );
    } else {
        c.label(
            LEFT + 40,
            604,
            Body,
            "Read titles and progress from Jellyfin",
            TEXT,
        );
        c.label(LEFT + 40, 658, Body, "Play films in the TV player", TEXT);
        let offer = match state.version {
            0 => "Version 1",
            1 => "Version 2 adds title search",
            _ => "Previous version without search",
        };
        c.label(
            LEFT + 40,
            748,
            Small,
            &format!("{offer}    /    {} bytes", state.size),
            MUTED,
        );
    }
    let x = LEFT + 957;
    if let Some(progress) = state.progress {
        c.label(
            x,
            570,
            Button,
            &format!(
                "{} {name}",
                if version == 0 {
                    "Installing"
                } else {
                    "Updating"
                }
            ),
            TEXT,
        );
        c.rect(x, 625, 610, 14, 7, EDGE);
        if progress != 0 {
            c.rect(x, 625, 610 * progress as i32 / 100, 14, 7, MINT);
        }
        c.label(x, 700, Body, &format!("{progress}%"), MINT);
    } else {
        let choices: &[&str] = if state.confirm {
            &["Cancel", "Remove app and data"]
        } else if other {
            if version == 0 {
                &["Install Watchlist"]
            } else {
                &["Open Watchlist", "Uninstall"]
            }
        } else {
            match state.version {
                0 => &["Install Jellyfin"],
                1 => &["Open Jellyfin", "Update to version 2", "Uninstall"],
                _ => &["Open Jellyfin", "Restore version 1", "Uninstall"],
            }
        };
        for (i, option) in choices.iter().enumerate() {
            let active = state.row == i;
            let y = 478 + i as i32 * 116;
            if active {
                c.rect(x - 3, y - 3, 666, 100, 25, SUN);
            }
            c.rect(x, y, 660, 94, 22, if active { PAPER } else { TILE });
            c.label(
                x + 34,
                y + 59,
                Button,
                option,
                if active { DARK } else { TEXT },
            );
        }
    }
    if !state.confirm
        && let Some(text) = state.notice
    {
        c.label(LEFT, 875, Body, text, MINT);
    }
    if !state.confirm && state.progress.is_none() {
        let x = cap(c, LEFT + 348, if other { "LEFT" } else { "RIGHT" });
        c.label(
            x + 3,
            960,
            Small,
            if other { "Jellyfin" } else { "Watchlist" },
            MUTED,
        );
    }
    let x = cap(c, LEFT, "BACK");
    c.label(
        x + 3,
        960,
        Small,
        if state.confirm || state.progress.is_some() {
            "Cancel"
        } else {
            "Home"
        },
        MUTED,
    );
}

pub(super) fn status(c: &mut Canvas, tv: &Tv) {
    c.label(
        LEFT,
        248,
        Label,
        match tv.focus {
            JELLYFIN => "JELLYFIN",
            WATCHLIST => "WATCHLIST",
            _ => "BROWSER",
        },
        SUN,
    );
    c.label(
        LEFT - 4,
        340,
        Title,
        if tv.page == Page::Opening {
            "Opening..."
        } else if tv.apps.home_at.is_some() {
            "App closed"
        } else {
            "Unable to open"
        },
        TEXT,
    );
    if let Some(message) = tv.apps.problem {
        c.label(LEFT, 420, Body, message, MUTED);
        if tv.apps.home_at.is_some() {
            c.label(LEFT, 484, Body, "Returning to Home in a moment.", TEXT);
        }
        let x = cap(c, LEFT, "OK");
        c.label(x + 3, 960, Small, "Try again", MUTED);
    }
    let x = cap(c, LEFT + 344, "BACK");
    c.label(x + 3, 960, Small, "Home", MUTED);
}

pub(super) fn browser(c: &mut Canvas, tv: &Tv) {
    let Some(frame) = &tv.apps.frame else {
        return;
    };
    c.label(
        LEFT,
        248,
        Label,
        if tv.focus == WATCHLIST {
            "WATCHLIST    /    OFFLINE"
        } else {
            "BROWSER    /    LOCAL PAGE"
        },
        SUN,
    );
    fit(
        c,
        LEFT - 4,
        340,
        1650,
        Title,
        &frame.title,
        frame.accent.unwrap_or(TEXT),
    );
    fit(c, LEFT, 407, 1650, Body, &frame.hint, MUTED);
    for (i, row) in frame.rows.iter().enumerate() {
        let y = 473 + 133 * i as i32;
        if tv.focus == WATCHLIST {
            let y = 441 + 93 * i as i32;
            let focused = frame.focus == i;
            let fg = row.color.unwrap_or(TEXT);
            let bg = row.background.unwrap_or(TILE);
            if focused {
                c.rect(LEFT - 3, y - 3, 1326, 83, 24, SUN);
            }
            c.rect(LEFT, y, 1320, 77, 21, bg);
            if row.input {
                c.rect(LEFT + 36, y + 22, 4, 33, 2, fg);
            } else {
                c.disc(LEFT + 39, y + 38, 7, fg);
            }
            fit(c, LEFT + 78, y + 50, 1200, Button, &row.label, fg);
            continue;
        }
        let focused = frame.focus == i;
        let fg = row.color.unwrap_or(TEXT);
        let bg = row.background.unwrap_or(TILE);
        c.rect(
            LEFT - 3,
            y - 3,
            1146,
            112,
            26,
            if focused { SUN } else { EDGE },
        );
        c.rect(LEFT, y, 1140, 106, 23, bg);
        if row.input {
            c.rect(LEFT + 56, y + 32, 4, 42, 2, fg);
            c.rect(LEFT + 45, y + 32, 26, 4, 2, fg);
            c.rect(LEFT + 45, y + 70, 26, 4, 2, fg);
            if focused {
                c.label(LEFT + 1201, y + 63, Label, "TYPE ON YOUR PHONE", MINT);
            }
        } else {
            c.disc(LEFT + 58, y + 53, 26, fg);
            if i == 1 {
                play_icon(c, LEFT + 58, y + 53, bg);
            } else {
                c.rect(LEFT + 46, y + 50, 24, 6, 3, bg);
            }
        }
        fit(c, LEFT + 119, y + 65, 970, Button, &row.label, fg);
    }
    let x = cap(c, LEFT, "OK");
    c.label(x + 3, 960, Small, "Select", MUTED);
    let x = cap(c, LEFT + 344, "BACK");
    c.label(x + 3, 960, Small, "Home", MUTED);
}

pub(super) fn library(c: &mut Canvas, tv: &Tv) {
    let Some(frame) = &tv.apps.frame else {
        c.label(LEFT - 4, 340, Title, "Loading library...", TEXT);
        return;
    };
    fit(
        c,
        LEFT - 4,
        340,
        1650,
        Title,
        &frame.title,
        frame.accent.unwrap_or(TEXT),
    );
    for (i, row) in frame.rows.iter().enumerate() {
        let active = i == frame.focus;
        let fg = row.color.unwrap_or(TEXT);
        let bg = row.background.unwrap_or(TILE);
        if row.item.is_none() {
            let (x, width) = if row.input {
                (LEFT + 366, 750)
            } else {
                (LEFT, 336)
            };
            if active {
                c.rect(x - 3, 831, width + 6, 76, 23, SUN);
            }
            c.rect(x, 834, width, 70, 20, bg);
            fit(c, x + 26, 878, width - 48, Label, &row.label, fg);
            continue;
        }
        let y = 401 + 145 * i as i32;
        c.rect(
            LEFT - 3,
            y - 3,
            924,
            127,
            25,
            if active { SUN } else { EDGE },
        );
        c.rect(LEFT, y, 918, 121, 22, bg);
        c.disc(LEFT + 64, y + 60, 32, if active { DARK } else { SUN });
        play_icon(c, LEFT + 64, y + 60, bg);
        fit(c, LEFT + 125, y + 73, 482, Button, &row.label, fg);
        fit(
            c,
            LEFT + 647,
            y + 69,
            260,
            Small,
            &row.detail,
            if active { 0x405367 } else { MUTED },
        );
        if row.progress != 0 {
            let progress = (482 * row.progress / 10000) as i32;
            c.rect(
                LEFT + 125,
                y + 94,
                482,
                7,
                3,
                if active { 0xd9d4c8 } else { EDGE },
            );
            c.rect(
                LEFT + 125,
                y + 94,
                progress.clamp(6, 482),
                7,
                3,
                if active { 0x167f72 } else { SUN },
            );
        }
        if row.quality != 0 {
            let (x, y) = (LEFT + 1112, y + 60);
            c.rect(x - 174, y - 51, 348, 102, 24, TILE);
            for (i, quality) in [(0, "720p"), (1, "1080p")] {
                let chosen = (i == 0) == (row.quality == 720);
                if chosen {
                    c.rect(
                        x - 166 + i * 170,
                        y - 43,
                        162,
                        86,
                        18,
                        if active { SUN } else { PAPER },
                    );
                }
                c.center(
                    x - 85 + i * 170,
                    y + 10,
                    Label,
                    quality,
                    if chosen { DARK } else { TEXT },
                );
            }
        }
    }
    let x = cap(c, LEFT, "OK");
    let selected = &frame.rows[frame.focus];
    let action = if selected.input {
        "Find"
    } else if selected.item.is_none() {
        "Sign out"
    } else if selected.progress != 0 {
        "Resume"
    } else {
        "Play"
    };
    c.label(x + 3, 960, Small, action, MUTED);
    fit(c, LEFT + 634, 960, 1010, Small, &frame.hint, MUTED);
}
