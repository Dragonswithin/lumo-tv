// SPDX-License-Identifier: GPL-2.0-or-later
//! Player setup and other Player pages that still use a Settings sheet.
//!
//! The list is a page of the menu on its panel, see `Sheet`, and moves like one. Beside it
//! is more room than in the menu for what the row with the focus is about: a drawing, its
//! name and some sentences. Lumo Player has a poster there instead of the drawing, see `poster`.
//! They change when the focus has arrived at another row. If they
//! change while the focus stays, like the score of a game, they do it at once, because that
//! is the answer to a key. While the menu or the choice of the input is open, the list has no
//! bar, because those have one of their own.
use super::poster::{self, Poster};
use super::soft::{FADE, Soft};
use super::{HEADER, Hub, grid};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::motion::Glide;
use crate::shape::{circle, line, outline};
use crate::text::{BODY, Font, NAME, NUMBER, SMALL, TITLE};
use crate::view::menu;
use crate::view::sheet::{PANEL, SHOWN, Sheet};
use crate::view::style::{DIM, INK, MINT, SAFE, SOFT, WHITE, faded};
use crate::view::{Page, Row, Value};
use lumo_line::page::Value as Kind;
use std::time::Instant;

/// The room beside the list.
const DETAIL: Area = Area::new(
    PANEL.right() + 80,
    164,
    SAFE.right() - PANEL.right() - 80,
    856,
);
/// Above it.
const LINE: Area = Area::new(DETAIL.x, HEADER.y, DETAIL.width, HEADER.height);
const LIBRARY: &str = "player.tv-library";
/// The drawing, the name and the sentences, with the overhang of italic or accented letters.
const PARTS: [Area; 3] = [
    Area::new(DETAIL.x - 12, 230, 120, 120),
    Area::new(DETAIL.x - 12, 352, DETAIL.width + 24, 220),
    Area::new(DETAIL.x - 12, 572, DETAIL.width + 24, 324),
];
/// The same below a poster, which is no part of them.
const BELOW: [Area; 3] = [
    Area::new(0, 0, 0, 0),
    Area::new(DETAIL.x - 12, 616, DETAIL.width + 24, 152),
    Area::new(DETAIL.x - 12, 768, DETAIL.width + 24, 148),
];

// Player owns the wording, the server choice and the code. Recognize
// only its setup pages, never a similarly named film or app.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Setup {
    Server,
    Code,
}

impl Setup {
    fn read(hub: &Hub) -> Option<Self> {
        if !matches!(
            hub.name.as_str(),
            "player.home" | "player.servers" | "player.setup"
        ) {
            return None;
        }
        hub.page
            .rows
            .iter()
            .find_map(|row| match (&*row.id, &row.value) {
                ("address", Kind::Text(_)) => Some(Self::Server),
                ("code", Kind::Fact(code)) if digits(code) => Some(Self::Code),
                _ => None,
            })
    }

    fn help(self, hub: &Hub, busy: bool) -> &'static str {
        let row = hub.item().map_or("", |r| r.id.as_str());
        match (self, row, busy) {
            (Self::Code, "cancel", false) => "OK cancels this code. Up shows the instructions.",
            (Self::Code, _, _) => "Waiting for approval. Keep this screen open.",
            (Self::Server, "music", _) => "OK opens the sign-in of a music server.",
            (Self::Server, "photos", _) => "OK opens the sign-in of a photo server.",
            (Self::Server, "refresh", _) => "OK goes on without Jellyfin.",
            (Self::Server, "last-search", _) => "OK shows the servers found on the last search.",
            (Self::Server, "discover", true) => "Looking for Jellyfin on your network…",
            (Self::Server, _, true) => "Connecting to Jellyfin…",
            (Self::Server, id, false)
                if (id.starts_with("server.") || id == "address")
                    && hub.item().is_some_and(|row| {
                        matches!(&row.value, Kind::Text(q) if !q.secret && !q.text.is_empty())
                    }) =>
            {
                "OK opens the address. Clear is left of Done."
            }
            (Self::Server, "address", false) => {
                "OK opens the keyboard. You can type with Lumo Remote."
            }
            (Self::Server, "reconnect", false) => "OK tries again. Down lets you edit the address.",
            (Self::Server, "discover", false) => {
                "OK searches your network. You can also type an address."
            }
            _ => "OK chooses this server. Back returns to setup.",
        }
    }

    fn steps(self, canvas: &mut Canvas) {
        let x = DETAIL.x;
        let y = 282;
        let step = self == Self::Code;
        let label = |canvas: &mut Canvas, x, number: &str, title: &str, active| {
            let color = if active { MINT } else { DIM };
            let spot = Area::new(x, y - 30, 60, 60);
            if active {
                canvas.rounded(spot, 30, color);
            } else {
                canvas.rim(spot, 30, 3, color);
            }
            canvas.text(
                &SMALL,
                x + 30 - SMALL.width(number) / 2,
                y + 12,
                if active { INK } else { color },
                number,
            );
            canvas.text(&BODY, x + 78, y + 13, color, title);
        };
        label(canvas, x, "1", "Server", !step);
        let from = x + 112 + BODY.width("Server");
        canvas.rounded(
            Area::new(from, y - 2, 104, 4),
            2,
            if step { MINT } else { DIM },
        );
        label(canvas, from + 138, "2", "Quick Connect", step);
    }
}

fn digits(code: &str) -> bool {
    code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())
}

pub(super) struct List {
    late: bool,
    page: Page,
    sheet: Sheet,
    /// How much of the bar is there, 0 to 1.
    fade: Glide,
    bar: f32,
    /// What `PARTS` should show, and what they do.
    about: [String; 3],
    parts: [Soft<String>; 3],
    /// If the page has any.
    poster: Option<Poster>,
}

impl List {
    /// The page as it is when nothing moves.
    pub fn new(hub: &Hub, is_late: bool) -> Self {
        let page = page(hub, is_late);
        let bar = if hub.covered { 0.0 } else { 1.0 };
        let about = about(hub);
        Self {
            late: is_late,
            sheet: Sheet::new(&page),
            page,
            fade: Glide::new(bar, FADE),
            bar,
            parts: about.clone().map(Soft::new),
            about,
            poster: poster::has_room(hub).then(|| Poster::new(hub)),
        }
    }

    pub(super) fn targets(&self, mut add: impl FnMut(Area, usize)) {
        self.sheet.targets(|area, i, _| {
            if let Some(i) = i {
                add(area, i);
            }
        });
    }

    /// Where the parts are on this page.
    fn places(&self) -> [Area; 3] {
        if self.poster.is_some() { BELOW } else { PARTS }
    }

    /// Take over another state of the same page.
    pub fn turn_to(&mut self, before: &Hub, hub: &Hub, is_late: bool, areas: &mut Vec<Area>) {
        self.late = is_late;
        self.page = page(hub, is_late);
        if !self.sheet.is(&self.page) {
            self.sheet = Sheet::new(&self.page);
            areas.push(PANEL);
        }
        if before.clock != hub.clock {
            areas.push(LINE);
        }
        self.about = about(hub);
        let had_posters = self.poster.is_some();
        if poster::has_room(hub) {
            let poster = self.poster.get_or_insert_with(|| Poster::new(hub));
            poster.turn_to(hub);
        } else {
            self.poster = None;
        }
        let change = Setup::read(before) != Setup::read(hub)
            || had_posters != self.poster.is_some()
            || question(before) != question(hub);
        if change {
            // Setup steps and a library question extend beyond the ordinary icon.
            // Clear all of it at once, even if the focus moves too. Letters overhang the edge.
            let Area { x, width, .. } = PARTS[1];
            areas.push(Area { x, width, ..DETAIL });
        }
        if change || before.focus == hub.focus {
            let places = self.places();
            let parts = self.parts.iter_mut().zip(&self.about).zip(places);
            let changed = parts.filter_map(|((part, about), area)| part.set(about).then_some(area));
            areas.extend(changed);
        }
    }

    /// Go on to this time. The areas that look different now are added to `areas`. Returns
    /// when the next picture is due.
    pub fn follow(
        &mut self,
        hub: &Hub,
        is_late: bool,
        now: Instant,
        areas: &mut Vec<Area>,
    ) -> Option<Instant> {
        if is_late != self.late {
            self.late = is_late;
            self.page = page(hub, is_late);
        }
        areas.extend(self.sheet.follow(&self.page, now).areas);
        let target = if hub.covered { 0.0 } else { 1.0 };
        let bar = self.fade.toward(target, now);
        if std::mem::replace(&mut self.bar, bar) != bar {
            areas.push(self.sheet.bar().common(PANEL));
        }
        let mut moves = self.sheet.moves(now) || self.fade.moves(now);
        let rests = self.sheet.has_arrived();
        if let Some(poster) = &mut self.poster {
            if poster.follow(rests, now) {
                areas.push(poster::ROOM);
            }
            moves |= poster.moves(now);
        }
        let places = self.places();
        for ((part, about), area) in self.parts.iter_mut().zip(&self.about).zip(places) {
            if part.follow(about, rests, now) {
                areas.push(area);
            }
            moves |= part.moves(now);
        }
        moves.then_some(now)
    }

    pub fn draw(&self, hub: &Hub, canvas: &mut Canvas) {
        if !canvas.visible(PANEL).is_empty() {
            menu::still(canvas, &self.sheet, self.bar);
        }
        let x = DETAIL.x;
        if !canvas.visible(LINE).is_empty() {
            super::welcome::mark(canvas, x, 135, 52, MINT);
            canvas.text(&NAME, x + 82, 134, WHITE, lumo_line::player::NAME);
            hub.draw_corner(canvas);
        }
        let [mark, title, words] = &self.parts;
        let sees = |area| !canvas.visible(area).is_empty();
        let [sees_mark, sees_title, sees_words] = self.places().map(sees);
        let [title_at, words_at, count] = match self.poster {
            Some(_) => [684, 806, 3],
            None => [456, 620, 6],
        };
        let at = |y| Area::new(x, y, DETAIL.width, 0);
        let setup = Setup::read(hub);
        if let Some(poster) = &self.poster {
            poster.draw(canvas);
        } else if let Some(step) = setup {
            if !canvas
                .visible(Area::new(x, 230, DETAIL.width, 120))
                .is_empty()
            {
                step.steps(canvas);
            }
        } else if sees_mark && !mark.value.is_empty() {
            icon(canvas, &mark.value, x + 46, 290, faded(MINT, mark.presence));
        }
        if let Some(text) = question(hub) {
            // The question stays put while the focus moves between the two choices.
            // Use the icon's space as well, so even a long name leaves the action visible.
            if !canvas.visible(DETAIL).is_empty() {
                let (font, lines) = headline(text);
                let pitch = font.size + 12;
                let top = 520 - (lines.len() as i32 - 1) * pitch;
                for (i, line) in lines.iter().enumerate() {
                    canvas.text(font, x, top + i as i32 * pitch, WHITE, line);
                }
            }
        } else if sees_title && setup == Some(Setup::Code) && digits(&title.value) {
            // Separate the digits into two groups for reading at a distance.
            let (first, last) = title.value.split_at(3);
            let color = faded(WHITE, title.presence);
            canvas.text(&NUMBER, x, 492, color, first);
            canvas.text(&NUMBER, x + NUMBER.width(first) + 48, 492, color, last);
        } else if sees_title {
            let is_short = self.poster.is_none() && TITLE.width(&title.value) < DETAIL.width;
            let font = if is_short { &TITLE } else { &NAME };
            let color = faded(WHITE, title.presence);
            wrap(canvas, at(title_at), font, color, &title.value, 2);
        }
        if sees_words {
            let color = faded(SOFT, words.presence);
            wrap(
                canvas,
                at(words_at),
                &BODY,
                color,
                &words.value,
                count as usize,
            );
        }
        canvas.text(&SMALL, x, 963, DIM, "Exit   Lumo Hub");
    }
}

const OPENING: &str = "Opening…";

/// The list as a page of the menu.
fn page(hub: &Hub, is_late: bool) -> Page {
    let rows = hub.page.rows.iter().map(|row| {
        let value = match &row.value {
            Kind::Fact(text) => Value::Fact(text.clone()),
            Kind::Pick { chosen, note } => Value::Pick {
                chosen: *chosen,
                note: note.clone(),
            },
            Kind::Page { summary, .. } => Value::Page(summary.clone()),
            _ => Value::Action,
        };
        Row {
            title: row.title.clone(),
            value,
            works: row.obstacle.is_empty(),
        }
    });
    let help = if let Some(setup) = Setup::read(hub) {
        setup.help(hub, is_late)
    } else if is_late {
        OPENING
    } else if hub.page.rows.len() <= SHOWN as usize || hub.name == LIBRARY {
        // The TV's library panel always moves one row at a time.
        "Back goes up one page."
    } else {
        "Left and Right move seven rows. Back goes up one page."
    };
    Page {
        depth: 1,
        title: hub.page.title.clone(),
        about: hub.page.about.clone(),
        clock: String::new(),
        rows: rows.collect(),
        focus: hub.focus,
        help: help.into(),
        alone: false,
    }
}

fn question(hub: &Hub) -> Option<&str> {
    (hub.name == LIBRARY && !hub.page.summary.is_empty()).then_some(&hub.page.summary)
}

/// Keep an unbroken device name intact across lines, including its last letters.
fn headline(text: &str) -> (&'static Font, Vec<&str>) {
    let lines = |font: &Font| {
        let mut rest = text;
        let mut lines = Vec::new();
        while !rest.is_empty() {
            let mut gap = None;
            let mut end = rest.len();
            for (at, c) in rest.char_indices() {
                if c == ' ' {
                    gap = Some(at);
                }
                if font.width(&rest[..at + c.len_utf8()]) > DETAIL.width {
                    end = gap.unwrap_or(at);
                    break;
                }
            }
            lines.push(&rest[..end]);
            rest = rest[end..].trim_start();
        }
        lines
    };
    if TITLE.name(text).as_deref() == Some(text) {
        let large = lines(&TITLE);
        if large.len() <= 3 {
            return (&TITLE, large);
        }
    }
    (&NAME, lines(&NAME))
}

/// The name of the drawing, the title and the sentences beside the list.
fn about(hub: &Hub) -> [String; 3] {
    let item = hub.item();
    let mark = if question(hub).is_some() || Setup::read(hub).is_some() || poster::has_room(hub) {
        ""
    } else {
        item.map_or("tools", |row| row.id.as_str())
    };
    let title = if let Some(question) = question(hub) {
        question
    } else if Setup::read(hub) == Some(Setup::Code)
        && let Some(Kind::Fact(code)) = item.map(|row| &row.value)
        && digits(code)
    {
        code.as_str()
    } else {
        item.map_or("Go back", |row| row.title.as_str())
    };
    let words = item.map_or("Return to the previous page.", |row| {
        if row.obstacle.is_empty() {
            &row.help
        } else {
            &row.obstacle
        }
    });
    [mark, title, words].map(str::to_owned)
}

fn wrap(canvas: &mut Canvas, area: Area, font: &Font, color: u32, words: &str, lines: usize) {
    let height = font.size + 12;
    for (i, part) in font.lines(words, area.width, lines).iter().enumerate() {
        canvas.text(font, area.x, area.y + i as i32 * height, color, part);
    }
}

fn icon(canvas: &mut Canvas, id: &str, x: i32, y: i32, color: u32) {
    canvas.moved(x, y, |canvas| {
        let square = Area::new(-50, -50, 100, 100);
        let stroke = |canvas: &mut Canvas, a, b| canvas.draw(square, color, line(a, b, 7.0));
        match id {
            "signal" => {
                for (i, height) in [24, 42, 60, 78].into_iter().enumerate() {
                    canvas.rounded(
                        Area::new(-40 + 22 * i as i32, 38 - height, 13, height),
                        6,
                        color,
                    );
                }
            }
            "assistant" => {
                stroke(canvas, (-42.0, 0.0), (0.0, -40.0));
                stroke(canvas, (0.0, -40.0), (42.0, 0.0));
                for side in [-32.0, 32.0] {
                    stroke(canvas, (side, -8.0), (side, 36.0));
                    stroke(canvas, (side, 36.0), (0.0, 36.0));
                }
                stroke(canvas, (0.0, 36.0), (0.0, 4.0));
                canvas.draw(square, color, circle(0.0, 2.0, 9.0));
            }
            "store" => {
                canvas.rim(Area::new(-37, -20, 74, 62), 12, 7, color);
                canvas.draw(
                    Area::new(-22, -46, 44, 27),
                    color,
                    outline(circle(0.0, -20.0, 21.0), 7.0),
                );
                stroke(canvas, (-11.0, 10.0), (11.0, 10.0));
                stroke(canvas, (0.0, -1.0), (0.0, 21.0));
            }
            "guide" => {
                canvas.rim(Area::new(-25, -46, 50, 92), 18, 6, color);
                canvas.draw(square, color, outline(circle(0.0, -17.0, 14.0), 5.0));
                for y in [12.0, 25.0] {
                    stroke(canvas, (-8.0, y), (8.0, y));
                }
            }
            _ if id.starts_with("hdmi") || id == "devices" => {
                canvas.rim(Area::new(-46, -34, 92, 60), 9, 7, color);
                stroke(canvas, (-20.0, 38.0), (20.0, 38.0));
            }
            _ => grid(canvas, color, 18),
        }
    });
}

#[cfg(test)]
fn example() -> Hub {
    Hub {
        photo: None,
        covers: Vec::new(),
        web: None,
        player: None,
        ticket: 1,
        covered: false,
        film: false,
        pending: false,
        name: "player.home".into(),
        depth: 3,
        page: Default::default(),
        focus: Some(0),
        clock: String::new(),
        art: None,
    }
}

#[test]
fn a_library_question_stays_in_the_headline_on_both_choices() {
    use lumo_line::page::Row as Item;
    let mut hub = example();
    let prompt = "Let Living Room Phone browse your library?";
    hub.page.summary = prompt.into();
    hub.page.rows = vec![
        Item::new("decline", "Not Now", Kind::Action),
        Item::new("change", "Allow", Kind::Action),
    ];
    assert_eq!(about(&hub)[1], "Not Now");
    hub.name = LIBRARY.into();
    for at in 0..2 {
        hub.focus = Some(at);
        assert_eq!(about(&hub)[1], prompt);
        assert_eq!(page(&hub, false).focus, Some(at));
    }
    for name in ["Living Room Phone".into(), "W".repeat(32), "Ŵ".repeat(32)] {
        let text = format!("Stop letting {name} browse your library?");
        let (font, lines) = headline(&text);
        assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
        assert!(lines.iter().all(|line| font.width(line) <= DETAIL.width));
        let top = 520 - (lines.len() as i32 - 1) * (font.size + 12);
        assert!(top - font.size >= DETAIL.y);
    }
}

#[test]
fn only_a_scrolling_list_with_seven_row_jumps_explains_them() {
    use lumo_line::page::Row as Item;
    let mut hub = example();
    hub.page.rows = (0..SHOWN)
        .map(|i| Item::new(&format!("item.{i}"), "Item", Kind::Action))
        .collect();
    assert_eq!(page(&hub, false).help, "Back goes up one page.");
    hub.page.rows.push(Item::new("more", "More", Kind::Action));
    assert!(page(&hub, false).help.contains("seven rows"));
    hub.name = LIBRARY.into();
    assert_eq!(page(&hub, false).help, "Back goes up one page.");
}

#[test]
fn setup_is_readable_and_the_code_is_only_a_player_fact() {
    use lumo_line::page::Row as Item;
    let mut hub = example();
    hub.page
        .rows
        .push(Item::new("code", "Your code", Kind::Fact("002468".into())));
    assert!(Setup::read(&hub) == Some(Setup::Code));
    assert_eq!(about(&hub)[1], "002468");
    assert!(NUMBER.width("888888") + 48 < DETAIL.width);
    assert_eq!(page(&hub, true).help, page(&hub, false).help);
    hub.name = "player.title.code".into();
    assert!(Setup::read(&hub).is_none());
    assert_ne!(about(&hub)[1], "002468");
    hub.name = "player.home".into();
    hub.page.rows[0].value = Kind::Fact("12a456".into());
    assert!(Setup::read(&hub).is_none());

    hub.name = "player.servers".into();
    let text = Kind::Text(lumo_line::page::Question {
        title: "Check Server Address".into(),
        text: "example.invalid".into(),
        shortest: 1,
        longest: 128,
        secret: false,
    });
    hub.page.rows = vec![
        Item::new("server.0", "Review", text.clone()),
        Item::new("address", "Manual", text),
    ];
    assert!(page(&hub, false).help.contains("Clear is left of Done"));
    hub.focus = Some(1);
    assert!(page(&hub, false).help.contains("Clear is left of Done"));
    hub.focus = Some(0);
    hub.page.rows[0].value = Kind::Action;
    assert!(page(&hub, false).help.contains("chooses this server"));

    hub.page.rows[0].id = "last-search".into();
    for name in ["player.home", "player.setup"] {
        hub.name = name.into();
        assert!(Setup::read(&hub) == Some(Setup::Server));
        assert!(page(&hub, false).help.contains("last search"));
        assert!(!page(&hub, true).help.contains("Connecting"));
    }
}
