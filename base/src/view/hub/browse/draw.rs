// SPDX-License-Identifier: GPL-2.0-or-later
//! Large focus targets inside the TV's safe edges. Keep source selection
//! independent of network art. A shelf has its own proportions, and
//! titles and tracks keep one picture alongside the remote actions.
use super::super::{
    BODY, Canvas, INK, Kind, MINT, NAME, SAFE, SMALL, SOFT, TITLE, WHITE, note, right, welcome,
};
use super::{
    Area, Browse, Hub, Item, Layout, Page, Picture, Section, Source, illustration, picture,
    thumbnail::{self, Fit},
};
use crate::language::say;
use crate::text::{Font, LABEL};
use crate::tv::services;
use crate::view::style::RIM;
use std::borrow::Cow;

const PANEL: u32 = 0xff152936;
const ACTIVE: u32 = 0xff1d3b46;
const SPACE: i32 = 32;
pub(super) const HEAD: Area = Area::new(80, 54, 1760, 196);
pub(super) const FOOT: Area = Area::new(80, 902, 1760, 124);
pub(super) const FEATURE: Area = Area::new(80, 246, 668, 656);

fn pad(a: Area, by: i32) -> Area {
    Area::new(a.x - by, a.y - by, a.width + by * 2, a.height + by * 2)
}

fn text(c: &mut Canvas, font: &Font, area: Area, y: i32, color: u32, words: &str) {
    c.text(font, area.x, y, color, &font.fit(words, area.width));
}

fn caption(c: &mut Canvas, area: Area, words: &str, color: u32) {
    let text = SMALL.fit(words, area.width - 20);
    let x = area.x + (area.width - SMALL.width(&text)) / 2;
    c.text(
        &SMALL,
        x,
        area.y + (area.height + SMALL.capital) / 2,
        color,
        &text,
    );
}

fn focus(c: &mut Canvas, area: Area, radius: i32) {
    c.rim(pad(area, 10), radius + 10, 6, MINT);
}

fn button(c: &mut Canvas, area: Area, row: &Item, active: bool) {
    c.rounded(area, area.height / 2, if active { MINT } else { PANEL });
    if !active {
        c.rim(area, area.height / 2, 2, RIM);
    }
    caption(c, area, &row.title, if active { INK } else { WHITE });
}

impl Layout {
    fn tool(self, at: usize) -> Area {
        match self.page {
            Page::Home(Source::Usb) => Area::new(SAFE.right() - 274, 157, 274, 72),
            Page::Sources => Area::new(SAFE.right() - 264, 923, 264, 80),
            // It says the order, in any of the three languages.
            Page::Shelf(_) => Area::new(SAFE.right() - 720, 157, 720, 72),
            Page::Services => Area::new(SAFE.right() - 440, 157, 440, 72),
            _ => Area::new(
                SAFE.right() - 440 + 228 * (at - self.cells) as i32,
                157,
                212,
                72,
            ),
        }
    }

    pub(super) fn cell(self, index: usize, first: usize) -> Area {
        if index < self.featured {
            let n = self.featured as i32;
            let width = (SAFE.width - (n - 1) * SPACE) / n;
            return Area::new(SAFE.x + index as i32 * (width + SPACE), 269, width, 290);
        }
        let at = if self.featured > 0 && first == 0 {
            self.across + index - self.featured
        } else {
            index - first
        };
        let column = (at % self.across) as i32;
        let line = (at / self.across) as i32;
        let n = self.across as i32;
        let width = (SAFE.width - (n - 1) * SPACE) / n;
        let x = SAFE.x + column * (width + SPACE);
        match self.page {
            Page::Insert => Area::new(817 + column * 376, 663, 340, 88),
            Page::Home(Source::Usb) if self.cells <= 4 => Area::new(x, 391, width, 290),
            Page::Sources if n == 1 => Area::new(490, 312, 940, 516),
            Page::Sources => Area::new(x, 312, width, 516),
            Page::Home(_) => Area::new(x, 269 + line * 324, width, 290),
            Page::Shelf(_) if self.down == 1 => Area::new(x, 275, width, 542),
            Page::Shelf(_) => Area::new(x, 263 + line * 326, width, 300),
            Page::Services => Area::new(x, 268 + line * 126, width, 100),
            Page::Title => Area::new(772, 273 + line * 102, 1052, 86),
            Page::Record(_) => Area::new(772, 259 + line * 80, 1052, 70),
        }
    }

    pub(super) fn damage(self, at: usize, first: usize) -> Area {
        if at >= self.cells {
            pad(self.tool(at), 4)
        } else if self.hub && self.page == Page::Title {
            // The highlight fills the row. Only cards have an outer rim.
            self.cell(at, first)
        } else {
            pad(self.cell(at, first), 12)
        }
    }
}

impl Browse {
    /// Hit the exact window on screen. The last card keeps it scrolled
    /// even when the highlight moves down to Settings.
    pub(in crate::view::hub) fn targets(&self, focus: usize, mut add: impl FnMut(Area, usize)) {
        let cells = self.visible(focus);
        for i in cells.clone() {
            add(self.layout.cell(i, cells.start), i);
        }
        for i in self.layout.cells..self.layout.cells + self.layout.tools {
            add(self.layout.tool(i), i);
        }
    }

    /// A local app can change every button's next action without changing
    /// a single visible row. In Scoreboard, a point changes only the score.
    pub(super) fn hub_changes(
        &mut self,
        before: &Hub,
        hub: &Hub,
        scrolled: bool,
        areas: &mut Vec<Area>,
    ) {
        let layout = self.layout;
        let cards = layout.page == Page::Sources;
        if before.clock != hub.clock
            || before.page.title != hub.page.title
            || tag(before) != tag(hub)
        {
            areas.push(HEAD);
        }
        if before.item().map(|row| hub_help(before, row))
            != hub.item().map(|row| hub_help(hub, row))
            || layout.cells > layout.across * layout.down && before.focus != hub.focus
        {
            areas.push(FOOT);
        }
        if self.panel.is_some() {
            let old = details(before);
            let new = details(hub);
            if illustration::selected(before) != illustration::selected(hub) || old.card != new.card
            {
                self.panel = Some(panel(hub));
                areas.push(FEATURE);
            } else if old.title != new.title || old.lines != new.lines {
                let y = new.card.bottom();
                areas.push(Area::new(FEATURE.x, y, FEATURE.width, FEATURE.bottom() - y));
            }
        }
        let visible = self.visible(hub.focus.unwrap_or(0));
        let first = visible.start;
        for at in visible.chain(layout.cells..layout.cells + layout.tools) {
            let a = &before.page.rows[at];
            let b = &hub.page.rows[at];
            if (scrolled && at < layout.cells)
                || (before.focus == Some(at)) != (hub.focus == Some(at))
                || a.id != b.id
                || a.title != b.title
                || note(a) != note(b)
                || cards && a.help != b.help
            {
                areas.push(layout.damage(at, first));
            }
        }
    }

    pub(in crate::view::hub) fn draw(&self, hub: &Hub, c: &mut Canvas) {
        let layout = self.layout;
        let current = hub.focus.unwrap_or(0);
        let visible = self.visible(current);
        if !c.visible(HEAD).is_empty() {
            self.heading(hub, c);
        }
        if layout.page == Page::Insert {
            let panel = Area::new(SAFE.x, 300, SAFE.width, 530);
            c.rounded(panel, 34, PANEL);
            illustration::source(c, Area::new(SAFE.x + 24, 324, 637, 482), Source::Usb, PANEL);
            let area = Area::new(817, 0, 946, 0);
            text(c, &NAME, area, 438, WHITE, &hub.page.about);
            for (i, line) in BODY
                .lines(&hub.page.rows[0].help, area.width, 3)
                .iter()
                .enumerate()
            {
                c.text(&BODY, area.x, 507 + 53 * i as i32, SOFT, line);
            }
        }
        for at in visible.clone() {
            let cell = layout.cell(at, visible.start);
            if c.visible(pad(cell, 12)).is_empty() {
                continue;
            }
            let row = &hub.page.rows[at];
            let active = at == current && (!layout.hub || hub.focus.is_some());
            match layout.page {
                Page::Insert => button(c, cell, row, active),
                Page::Sources => source_card(c, cell, row, active, layout.hub),
                Page::Home(_) if at < layout.featured => highlight(c, cell, hub, at, active),
                Page::Home(source) => home(c, cell, hub, source, at, active),
                Page::Shelf(section) => cover(c, cell, hub, section, at, active),
                Page::Services => tile(c, cell, row, at, active),
                Page::Record(_) | Page::Title => {
                    let current_input = hub.name == "devices" && row.id == "lumohub";
                    choice(c, cell, row, active, current_input)
                }
            }
        }
        for at in layout.cells..layout.cells + layout.tools {
            let area = layout.tool(at);
            if !c.visible(area).is_empty() {
                let mut row = hub.page.rows[at].clone();
                row.title = crate::language::tell(&row.title);
                button(c, area, &row, at == current);
            }
        }
        if matches!(layout.page, Page::Record(_) | Page::Title) && !c.visible(FEATURE).is_empty() {
            feature(c, hub, layout.page, self.panel.as_deref());
        }
        if !c.visible(FOOT).is_empty() {
            self.foot(hub, c, current);
        }
    }

    fn heading(&self, hub: &Hub, c: &mut Canvas) {
        welcome::mark(c, SAFE.x, 116, 46, MINT);
        let name = if self.layout.hub {
            lumo_line::hub::NAME
        } else {
            lumo_line::player::NAME
        };
        c.text(&LABEL, 160, 112, WHITE, name);
        if !hub.clock.is_empty() {
            right(c, &SMALL, SAFE.right(), 111, SOFT, &hub.clock);
        }
        let title = &hub.page.title;
        match self.layout.page {
            Page::Sources => text(c, &TITLE, SAFE, 239, WHITE, title),
            Page::Home(_) => text(c, &NAME, Area::new(SAFE.x, 0, 1200, 0), 210, WHITE, title),
            p => {
                let order = self.layout.tools > 0;
                let tag = match p {
                    _ if order => "",
                    Page::Shelf(s) | Page::Record(s) if s.label() != title => s.label(),
                    Page::Title if self.layout.hub => tag(hub),
                    _ => "",
                };
                let tag = SMALL.fit(tag, SAFE.width / 2);
                let width = SAFE.width - SMALL.width(&tag) - if tag.is_empty() { 0 } else { 52 };
                let width = width - if order { 760 } else { 0 };
                text(c, &NAME, Area::new(SAFE.x, 0, width, 0), 212, WHITE, title);
                right(c, &SMALL, SAFE.right(), 208, MINT, &tag);
            }
        }
    }

    fn foot(&self, hub: &Hub, c: &mut Canvas, at: usize) {
        let area = Area::new(SAFE.x, 0, 1394, 0);
        if self.late {
            let opening = if self.layout.hub {
                say("Opening…")
            } else {
                "Opening…   Back to Lumo Hub."
            };
            text(c, &BODY, area, 973, SOFT, opening);
            return;
        }
        let Some(row) = hub.item() else { return };
        let cards = self.layout.page == Page::Sources;
        if cards || self.layout.hub {
            let spaced;
            let message = if self.layout.hub {
                let help = hub_help(hub, row);
                if help == hub.page.about {
                    help
                } else {
                    // Translators use one space after each key and a
                    // middle dot between controls. Apply the same gaps
                    // as the Player footer after translating the labels.
                    spaced = help
                        .split(" · ")
                        .map(|pair| pair.replacen(' ', "   ", 1))
                        .collect::<Vec<_>>()
                        .join("          ");
                    &spaced
                }
            } else {
                match (hub.page.about.as_str(), row.id.as_str()) {
                    ("", "settings") => &row.help,
                    ("", _) => "OK   Open source          Back   Lumo Hub",
                    (message, _) => message,
                }
            };
            let count = self.layout.cells;
            let mut width = area.width;
            if at < count && count > self.layout.across * self.layout.down {
                let pos = format!("{}  /  {}", at + 1, count);
                let end = if cards { area.right() } else { SAFE.right() };
                width = width.min(end - SAFE.x - SMALL.width(&pos) - 36);
                right(c, &SMALL, end, 975, SOFT, &pos);
            }
            text(c, &SMALL, Area { width, ..area }, 975, SOFT, message);
            return;
        }
        match self.layout.page {
            Page::Insert => {
                text(
                    c,
                    &SMALL,
                    area,
                    973,
                    SOFT,
                    "Read only    ·    Remove the drive before restarting the TV.",
                );
                return;
            }
            Page::Home(_) => {
                let summary = note(row);
                let task = if !row.help.is_empty() {
                    &row.help
                } else if !summary.is_empty() {
                    summary
                } else if row.id == "search" {
                    "Search this source"
                } else if row.id == "settings" {
                    "Manage your accounts"
                } else {
                    "OK   Open          Back   Change source"
                };
                text(c, &BODY, area, 973, SOFT, task);
            }
            Page::Shelf(_) => {
                let help = if row.help.is_empty() {
                    note(row)
                } else {
                    &row.help
                };
                let status = if note(row) != help && !note(row).is_empty() {
                    format!("{}   ·   {}", note(row), help)
                } else {
                    help.into()
                };
                text(c, &LABEL, area, 951, WHITE, &row.title);
                text(c, &SMALL, area, 1002, SOFT, &status);
            }
            _ => {
                let help = if row.help.is_empty() {
                    note(row)
                } else {
                    &row.help
                };
                for (line, words) in SMALL.lines(help, area.width, 2).iter().enumerate() {
                    c.text(&SMALL, area.x, 951 + line as i32 * 46, SOFT, words);
                }
            }
        }
        let count = self.layout.cells;
        if at < count {
            let counter = format!("{}  /  {}", at + 1, count);
            right(c, &SMALL, SAFE.right(), 973, SOFT, &counter);
        }
    }
}

fn tag(hub: &Hub) -> &str {
    match hub.name.as_str() {
        lumo_line::hub::ROOT | "devices" | "edit" => "",
        page if page.starts_with("run.") => "",
        _ => &hub.page.about,
    }
}

fn hub_help<'a>(hub: &'a Hub, row: &Item) -> &'a str {
    match hub.name.as_str() {
        lumo_line::hub::ROOT if row.id == "settings" => say("OK Open · Up Apps and inputs"),
        lumo_line::hub::ROOT if !hub.page.about.is_empty() => &hub.page.about,
        lumo_line::hub::ROOT => say("OK Open · Down Settings"),
        "devices" if row.id == "lumohub" => say("Back Lumo Hub"),
        "devices" => say("OK Switch input · Back Lumo Hub"),
        "edit" if !hub.page.about.is_empty() => &hub.page.about,
        "edit" if row.id != "defaults" => say("OK Move · Back Settings"),
        "tools" | services::ALL => say("OK Open · Back Lumo Hub"),
        services::CHOICE => say("OK Add or remove · Back Previous page"),
        "guide" | "assistant" => say("Up/Down Steps · Back Previous page"),
        page if page.starts_with("run.") => say("OK Choose · Back Lumo Hub"),
        _ => say("OK Select · Back Previous page"),
    }
}

fn source_card(c: &mut Canvas, a: Area, row: &Item, active: bool, hub: bool) {
    c.rounded(a, 30, if active { ACTIVE } else { PANEL });
    if active {
        focus(c, a, 30)
    } else {
        c.rim(a, 30, 2, RIM)
    }
    let narrow = a.width < 500;
    let picture = Area::new(
        a.x + 14,
        a.y + 14,
        a.width - 28,
        if narrow { 224 } else { 284 },
    );
    let ground = if active { ACTIVE } else { PANEL };
    if hub {
        illustration::card(c, picture, illustration::app(&row.id), ground);
    } else if let Some(source) = Source::read(&row.id) {
        illustration::source(c, picture, source, ground);
    }
    let left = a.x + 34;
    let band = Area::new(left, 0, a.width - 68, 0);
    let label = SMALL.fit(
        note(row),
        if narrow {
            band.width - 81
        } else {
            band.width / 2
        },
    );
    let status_width = SMALL.width(&label);
    let title = if narrow {
        band
    } else {
        Area::new(left, 0, band.width - status_width - 45, 0)
    };
    let font = if (hub && narrow) || NAME.width(&row.title) > title.width {
        &LABEL
    } else {
        &NAME
    };
    text(
        c,
        font,
        title,
        a.y + if narrow { 312 } else { 370 },
        WHITE,
        &row.title,
    );
    let end = a.right() - 35;
    let status_end = if narrow {
        left + status_width + 25
    } else {
        end
    };
    let baseline = a.y + if narrow { 476 } else { 365 };
    let dot = Area::new(status_end - status_width - 25, baseline - 18, 13, 13);
    if !label.is_empty() {
        c.rounded(
            dot,
            7,
            if hub || label == "Signed in" {
                MINT
            } else {
                SOFT
            },
        );
        right(c, &SMALL, status_end, baseline, SOFT, &label);
    }
    // Package descriptions can include instructions for use. A first
    // sentence fits better between the title and the status on the card.
    let help = if hub {
        row.help
            .split_once(". ")
            .map_or(row.help.as_str(), |(first, _)| first)
    } else {
        &row.help
    };
    for (i, words) in SMALL
        .lines(help, band.width - if narrow { 0 } else { 36 }, 2)
        .iter()
        .enumerate()
    {
        c.text(
            &SMALL,
            left,
            a.y + if narrow { 366 } else { 428 } + i as i32 * 44,
            SOFT,
            words,
        );
    }
    if active {
        illustration::arrow(c, end - 16, a.y + if narrow { 465 } else { 417 }, MINT);
    }
}

const PALETTES: [u32; 6] = [
    0xff2e4273, 0xff215565, 0xff604477, 0xff305868, 0xff6d434c, 0xff375771,
];

/// Our own picture for a streaming app: its name on a color. The note is there only if it matters.
/// So much stays free beside the longest name on a tile.
pub(super) const TILE_EDGE: i32 = 10;

fn tile(c: &mut Canvas, a: Area, row: &Item, at: usize, active: bool) {
    if active {
        focus(c, a, 20);
    }
    // One color more in each line than it has tiles, so that no two neighbors are the same.
    c.rounded(a, 20, PALETTES[(at + at / 4) % PALETTES.len()]);
    let note = note(row);
    let mut line = |font: &Font, y: i32, color: u32, words: &str| {
        let words = font.fit(words, a.width - 2 * TILE_EDGE);
        let x = a.x + (a.width - font.width(&words)) / 2;
        c.text(font, x, a.y + y, color, &words);
    };
    let fits = BODY.width(&row.title) <= a.width - 36;
    let name = if fits { &BODY } else { &SMALL };
    if note.is_empty() {
        line(name, (a.height + name.capital) / 2, WHITE, &row.title);
    } else {
        line(name, 46, WHITE, &row.title);
        line(&SMALL, 84, MINT, note);
    }
}

/// Keep the saved place legible on both light and dark covers.
/// The strip stays inside the artwork's existing repaint area.
fn progress(c: &mut Canvas, media: Area, row: &Item) {
    let Some(percent @ 1..=99) = row.progress else {
        return;
    };
    let track = Area::new(media.x + 16, media.bottom() - 22, media.width - 32, 8);
    let width = (track.width * i32::from(percent) / 100).clamp(3, track.width - 3);
    c.rounded(pad(track, 3), 7, INK);
    c.rounded(track, 4, 0xff526877);
    c.rounded(Area { width, ..track }, 4, MINT);
}

fn highlight(c: &mut Canvas, a: Area, hub: &Hub, at: usize, active: bool) {
    let row = &hub.page.rows[at];
    let ground = if active { ACTIVE } else { PANEL };
    if active {
        focus(c, a, 22)
    }
    c.rounded(a, 22, ground);
    let narrow = a.width < 480;
    let image = Area::new(
        a.x + 18,
        a.y + 18,
        if narrow { 126 } else { 172 },
        a.height - 36,
    );
    if let Some(art) = picture(hub, row) {
        thumbnail::draw(c, image, art, Fit::Whole, 14, ground);
    } else {
        c.rounded(image, 14, PALETTES[at]);
        illustration::symbol(
            c,
            image.x + image.width / 2,
            image.y + image.height / 2,
            &row.id,
        );
    }
    progress(c, image, row);
    let x = image.right() + 22;
    let width = a.right() - x - 18;
    let mut y = a.y + 64;
    for line in SMALL.lines(&row.title, width, 2) {
        c.text(&SMALL, x, y, MINT, &line);
        y += 40;
    }
    let font = if narrow { &BODY } else { &LABEL };
    for line in font.lines(note(row), width, 2) {
        c.text(font, x, y + 20, WHITE, &line);
        y += 49;
    }
    if y < a.bottom() - 42 {
        // Leave the whole line in the footer. Drop a year or duration
        // here before cutting a detail in half on the narrower card.
        let mut detail = row.help.as_str();
        while SMALL.width(detail) > width
            && let Some((part, _)) = detail.rsplit_once(" · ")
        {
            detail = part;
        }
        text(
            c,
            &SMALL,
            Area::new(x, 0, width, 0),
            a.bottom() - 32,
            SOFT,
            detail,
        );
    }
}

fn home(c: &mut Canvas, a: Area, hub: &Hub, source: Source, at: usize, active: bool) {
    let row = &hub.page.rows[at];
    let band = Area::new(a.x + 18, 0, a.width - 36, 0);
    let title = &row.title;
    let detail = if source == Source::Jellyfin {
        ""
    } else {
        note(row)
    };
    let heading = if !detail.is_empty() { 228 } else { 248 };
    let media = Area::new(
        a.x + 8,
        a.y + 8,
        a.width - 16,
        if detail.is_empty() { 186 } else { 162 },
    );
    if active {
        focus(c, a, 22);
    }
    c.rounded(a, 22, if active { ACTIVE } else { PANEL });
    if let Some(art) = picture(hub, row) {
        c.rounded(media, 16, PALETTES[at % 6]);
        // Keep portrait text intact when a server sends a poster
        // instead of a wide representative picture for the library.
        let fit = if art.size[0] < art.size[1] {
            Fit::Whole
        } else {
            Fit::Crop
        };
        thumbnail::draw(c, media, art, fit, 16, if active { ACTIVE } else { PANEL });
    } else {
        let index =
            (at + match source {
                Source::Immich => 1,
                Source::Music => 3,
                _ => 0,
            }) % PALETTES.len();
        c.rounded(media, 16, PALETTES[index]);
        let symbol = if source == Source::Usb {
            ["folder", "pm-videos", "photo", "music"][at % 4]
        } else if source == Source::Music {
            "music"
        } else {
            match row.help.as_str() {
                "Movies" => "movies",
                "Shows" => "shows",
                "Music" | "Music videos" => "music",
                "Audiobooks" => "books",
                "Home videos" => "pm-videos",
                _ => &row.id,
            }
        };
        illustration::symbol(
            c,
            media.x + media.width / 2,
            media.y + media.height / 2,
            symbol,
        );
    }
    let font = if BODY.width(title) <= band.width {
        &BODY
    } else {
        &SMALL
    };
    text(c, font, band, a.y + heading, WHITE, title);
    if !detail.is_empty() {
        text(c, &SMALL, band, a.y + 271, SOFT, detail);
    }
}

fn cover(c: &mut Canvas, a: Area, hub: &Hub, section: Section, at: usize, active: bool) {
    let row = &hub.page.rows[at];
    let media = Area::new(a.x, a.y, a.width, a.height - 50);
    let is_film = matches!(
        section,
        Section::Movies | Section::Shows | Section::Seasons | Section::Books
    );
    let is_music = matches!(section, Section::Music | Section::Albums | Section::Artists);
    let opens_title = matches!(&row.value, Kind::Page { id, .. } if id.starts_with("title."));
    if active {
        focus(c, media, 14)
    }
    c.rounded(media, 14, PANEL);
    if let Some(art) = picture(hub, row) {
        let fit = if is_film || is_music {
            Fit::Whole
        } else {
            Fit::Crop
        };
        thumbnail::draw(c, media, art, fit, 14, INK);
    } else {
        let glyph = match section {
            Section::Photos => "photo",
            Section::Videos => "pm-videos",
            Section::People => "pm-people",
            // In a mixed folder the action still identifies the file,
            // even before its thumbnail arrives.
            Section::Library if matches!(row.value, Kind::Photo(_)) => "photo",
            Section::Library if matches!(row.value, Kind::Pick { .. }) => "music",
            Section::Library if opens_title => "pm-videos",
            _ if is_film => "movies",
            _ if is_music => "music",
            _ => "folder",
        };
        c.rounded(media, 14, PALETTES[at % PALETTES.len()]);
        illustration::symbol(c, a.x + a.width / 2, a.y + media.height / 2, glyph);
    }
    let play = section == Section::Videos
        || matches!(section, Section::Photos | Section::Library) && opens_title;
    if play {
        illustration::play(c, media.right() - 38, media.bottom() - 38);
    }
    let width = media.width - if play { 58 } else { 0 };
    progress(c, Area { width, ..media }, row);
    text(
        c,
        &SMALL,
        a,
        a.bottom() - 6,
        if active { MINT } else { WHITE },
        &row.title,
    );
}

fn choice(c: &mut Canvas, area: Area, row: &Item, active: bool, current: bool) {
    let (ink, hint) = if active {
        c.rounded(area, 20, MINT);
        (INK, INK)
    } else {
        c.rounded(area, 20, PANEL);
        (WHITE, SOFT)
    };
    let middle = area.y + area.height / 2;
    let summary = match &row.value {
        Kind::Pick { note, .. } => note,
        _ => note(row),
    };
    let chosen = current || matches!(row.value, Kind::Pick { chosen: true, .. });
    let extra = if chosen { 36 } else { 0 };
    if chosen {
        c.rounded(
            Area::new(area.x + 22, middle - 8, 16, 16),
            8,
            if active { INK } else { MINT },
        );
    }
    let summary = SMALL.fit(summary, area.width / 2);
    let label = Area::new(
        area.x + 24 + extra,
        0,
        area.width - 68 - extra - SMALL.width(&summary),
        0,
    );
    text(c, &BODY, label, middle + BODY.capital / 2, ink, &row.title);
    right(
        c,
        &SMALL,
        area.right() - 24,
        middle + SMALL.capital / 2,
        hint,
        &summary,
    );
}

const CARD: Area = Area::new(96, 265, 626, 500);

struct Details<'a> {
    title: Vec<Cow<'a, str>>,
    lines: Vec<Cow<'a, str>>,
    card: Area,
}

fn details(hub: &Hub) -> Details<'_> {
    let row = hub.item();
    let input = hub.name == "devices";
    let title = if input || hub.name.starts_with("run.") {
        &hub.page.about
    } else {
        row.map_or("", |r| r.title.as_str())
    };
    let help = match row {
        Some(row) if !row.obstacle.is_empty() => &row.obstacle,
        _ if input => &hub.page.summary,
        Some(row) => &row.help,
        None => "",
    };
    // Standard rows use the same two baselines as a Player title.
    // Borrow room from the picture for a long device name, app text
    // or a warning before a choice such as removing an installed app.
    let title = BODY.lines(title, CARD.width, 2);
    let lines = SMALL.lines(help, CARD.width, 6);
    let extra = title.len().saturating_sub(1) * 46 + lines.len().saturating_sub(1) * 42;
    let card = Area {
        height: CARD.height - extra as i32,
        ..CARD
    };
    Details { title, lines, card }
}

pub(super) fn panel(hub: &Hub) -> Box<Picture> {
    let image = pad(details(hub).card, -12);
    let subject = illustration::selected(hub);
    Box::new(Picture::new(image, |c| {
        illustration::card(c, image, subject, PANEL)
    }))
}

fn feature(c: &mut Canvas, hub: &Hub, page: Page, panel: Option<&Picture>) {
    let title = page == Page::Title;
    let description = panel.map(|_| details(hub));
    let card = description.as_ref().map_or(CARD, |d| d.card);
    let image = pad(card, -12);
    c.rounded(card, 26, PANEL);
    if let Some((panel, description)) = panel.zip(description) {
        panel.draw(c);
        let mut y = card.bottom() + 60;
        for line in description.title {
            c.text(&BODY, card.x, y, WHITE, &line);
            y += 46;
        }
        for line in description.lines {
            c.text(&SMALL, card.x, y + 5, SOFT, &line);
            y += 42;
        }
        return;
    } else if let Some(art) = hub.art.as_ref().filter(|a| !a.is_none()) {
        thumbnail::draw(c, image, art, Fit::Whole, 14, PANEL);
    } else {
        let glyph = if title {
            "movies"
        } else if hub
            .item()
            .is_some_and(|r| matches!(r.value, Kind::Page { .. }))
        {
            "folder"
        } else {
            "music"
        };
        illustration::symbol(c, card.x + card.width / 2, card.y + card.height / 2, glyph);
    }
    let first = if title {
        &hub.page.about
    } else {
        // The footer has room for the full album or track description.
        // Use the shorter line beside the list for the remote action.
        match hub.item().map(|row| (&row.value, row.id.as_str())) {
            Some((Kind::Page { .. }, _)) => "OK   Open",
            Some((Kind::Pick { .. }, _)) if page == Page::Record(Section::Chapters) => {
                "OK   Play from this chapter"
            }
            Some((Kind::Pick { .. }, _)) => "OK   Play from this track",
            Some((_, "resume")) => "OK   Continue listening",
            Some((_, "shuffle")) => "OK   Play in random order",
            Some((_, "play")) => "OK   Play from the beginning",
            _ => "",
        }
    };
    text(c, &BODY, card, 825, WHITE, first);
    if title {
        text(c, &SMALL, card, 876, SOFT, &hub.page.summary);
    }
}
