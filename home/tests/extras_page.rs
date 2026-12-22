// SPDX-License-Identifier: GPL-2.0-or-later
//! The page for extras (home/src/extra/page.rs), with the handset's keys only.
//!
//! Each test plays the adapter too: it reports lists and decides whether a
//! requested change has happened. `press` confirms every new picture, so a test
//! that needs an unseen one calls `send`.
use lumo_home::{
    Choice, Home, Message, Notice, Observation, Page, Reply,
    extra::page::{Change, MOST, Name, Place, Row, Step, Text},
    port,
    remote::KEYS,
    render,
};
use lumo_manager::Signal;
use serde_json::json;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(8);
const HOME: (u8, u8) = (4, 15);
const UP: (u8, u8) = (3, 8);
const DOWN: (u8, u8) = (3, 0);
const LEFT: (u8, u8) = (3, 1);
const RIGHT: (u8, u8) = (3, 7);
const OK: (u8, u8) = (3, 2);
const BACK: (u8, u8) = (4, 0);
const EXIT: (u8, u8) = (4, 3);

fn row(name: &str, on: bool) -> Row {
    serde_json::from_value(json!({"name":name,"does":"It does something.",
        "without":"Something stops.","on":on,"works":true}))
    .unwrap()
}

struct Tv {
    home: Home,
    now: Instant,
    report: u64,
}

impl Tv {
    fn new(rows: &[Row]) -> Self {
        let mut tv = Tv {
            home: Home::new(TIMEOUT),
            now: Instant::now(),
            report: 0,
        };
        let view = Observation::hdmi(1, Signal::Absent);
        tv.send(Message::Observe {
            seq: 1,
            id: None,
            view,
        });
        tv.report(rows);
        tv
    }

    /// A TV that shows the list of these extras.
    fn listing(rows: &[Row]) -> Self {
        let mut tv = Self::new(rows);
        tv.walk(&[HOME, DOWN, RIGHT, RIGHT, OK]);
        assert_eq!(tv.shows(), (Page::Extras, Some(Step::List)));
        tv
    }

    fn send(&mut self, message: Message) -> Reply {
        self.home.handle(message, self.now)
    }

    fn report(&mut self, rows: &[Row]) -> Reply {
        self.report += 1;
        let (report, rows) = (self.report, rows.to_vec());
        let reply = self.send(Message::Extras { report, rows });
        self.present();
        reply
    }

    fn present(&mut self) {
        let screen = self.home.screen();
        let revision = screen.revision;
        if screen.page != Page::Closed && !screen.ready {
            assert_eq!(self.send(Message::Presented { revision }), Reply::Ready);
        }
    }

    fn unseen(&mut self, (group, code): (u8, u8)) -> Reply {
        let body = json!({"KEYLIST":[{"CODESET":group,"CODE":code,"ACTION":"KEYPRESS"}]});
        let (method, path) = ("PUT".into(), KEYS.into());
        self.send(Message::Remote { method, path, body })
    }

    fn press(&mut self, key: (u8, u8)) -> Reply {
        let reply = self.unseen(key);
        self.present();
        reply
    }

    fn walk(&mut self, keys: &[(u8, u8)]) {
        for &key in keys {
            assert_ne!(self.press(key), Reply::Ignored, "{key:?}");
        }
    }

    fn place(&self) -> Place {
        self.home.screen().extras.unwrap()
    }

    fn shows(&self) -> (Page, Option<Step>) {
        let screen = self.home.screen();
        (screen.page, screen.extras.map(|place| place.step))
    }

    fn notice(&self) -> Option<Notice> {
        self.home.screen().notice
    }

    fn picture(&self) -> Vec<u8> {
        render::frame(self.home.screen(), self.home.extras())
    }
}

#[test]
fn without_an_extra_home_is_as_if_the_page_did_not_exist() {
    let mut tv = Tv::new(&[]);
    tv.walk(&[HOME, DOWN, RIGHT]);
    assert_eq!(tv.press(RIGHT), Reply::Ignored);
    let screen = tv.home.screen();
    assert_eq!((screen.focus, screen.extras), (Choice::Guide, None));
    let text = serde_json::to_string(&screen).unwrap();
    assert!(!text.contains("extras"), "{text}");
}

#[test]
fn the_tile_comes_with_the_first_extra_and_goes_with_the_last() {
    let mut tv = Tv::new(&[]);
    tv.walk(&[HOME]);
    let before = tv.picture();
    assert_eq!(tv.report(&[row("A", true)]), Reply::Paint);
    assert_ne!(tv.picture(), before);
    tv.walk(&[DOWN, RIGHT, RIGHT]);
    assert_eq!(tv.home.screen().focus, Choice::Extras);
    assert_eq!(tv.press(RIGHT), Reply::Ignored);
    assert_eq!(tv.report(&[]), Reply::Paint);
    assert_eq!(tv.home.screen().focus, Choice::Guide);
    tv.walk(&[UP]);
    assert_eq!(tv.picture(), before);
}

#[test]
fn down_reaches_the_tile_below_each_input() {
    let below = |input: u8, rows: &[Row]| {
        let mut tv = Tv::new(rows);
        tv.walk(&[HOME]);
        tv.walk(&vec![RIGHT; usize::from(input) - 1]);
        assert_eq!(tv.home.screen().focus, Choice::Hdmi(port(input)));
        tv.walk(&[DOWN]);
        let tile = tv.home.screen().focus;
        tv.walk(&[UP]);
        assert_eq!(tv.home.screen().focus, Choice::Hdmi(port(input)));
        tile
    };
    use Choice::{Extras, Guide, Signal};
    let all = |rows: &[Row]| [1, 2, 3, 4, 5].map(|input| below(input, rows));
    assert_eq!(all(&[]), [Signal, Signal, Signal, Guide, Guide]);
    let one = [row("A", true)];
    assert_eq!(all(&one), [Signal, Signal, Guide, Extras, Extras]);
}

#[test]
fn every_step_has_a_way_back_and_a_way_out() {
    let steps: [&[(u8, u8)]; 3] = [&[], &[OK], &[OK, DOWN, OK]];
    for (count, path) in steps.into_iter().enumerate() {
        let mut tv = Tv::listing(&[row("A", true)]);
        tv.walk(path);
        for _ in 0..count {
            tv.walk(&[BACK]);
        }
        assert_eq!(tv.shows(), (Page::Extras, Some(Step::List)));
        tv.walk(&[BACK]);
        let screen = tv.home.screen();
        assert_eq!((screen.page, screen.focus), (Page::Home, Choice::Extras));
        tv.walk(&[OK]);
        tv.walk(path);
        assert_eq!(tv.press(EXIT), Reply::Closed);
        // The next visit begins at the list again.
        tv.walk(&[HOME, DOWN, RIGHT, RIGHT, OK]);
        assert_eq!(tv.place(), Place::default());
        assert_eq!(tv.press(LEFT), Reply::Ignored);
        assert_eq!(tv.press(RIGHT), Reply::Ignored);
    }
}

#[test]
fn a_choice_changes_nothing_until_the_next_report() {
    let mut tv = Tv::listing(&[row("A", true), row("B", true)]);
    tv.walk(&[DOWN, OK]);
    let (report, change) = (tv.report, Change::Off);
    let wanted = Reply::Change {
        report,
        row: 1,
        change,
    };
    assert_eq!(tv.press(OK), wanted);
    assert_eq!(tv.notice(), Some(Notice::Changing));
    assert!(tv.home.extras()[1].on);
    // Neither the same key again nor another one starts a second change.
    for key in [OK, DOWN, UP] {
        assert_eq!(tv.press(key), Reply::Ignored);
    }
    assert_eq!(tv.home.deadline(), Some(tv.now + TIMEOUT));
    assert_eq!(tv.report(&[row("A", true), row("B", false)]), Reply::Paint);
    assert_eq!((tv.notice(), tv.home.deadline()), (None, None));
    let place = tv.place();
    assert_eq!((place.step, place.row), (Step::List, 1));
    assert!(!tv.home.extras()[1].on);
    tv.walk(&[OK]);
    let (report, change) = (tv.report, Change::On);
    let wanted = Reply::Change {
        report,
        row: 1,
        change,
    };
    assert_eq!(tv.press(OK), wanted);
}

#[test]
fn a_removal_asks_first_and_offers_to_keep() {
    let mut tv = Tv::listing(&[row("A", true), row("B", true)]);
    tv.walk(&[DOWN, OK, DOWN, OK]);
    let place = tv.place();
    assert_eq!((place.step, place.second), (Step::Remove, false));
    // OK twice in a row keeps it.
    tv.walk(&[OK]);
    assert_eq!((tv.place().step, tv.home.deadline()), (Step::Extra, None));
    tv.walk(&[DOWN, OK, DOWN]);
    let (report, change) = (tv.report, Change::Remove);
    let wanted = Reply::Change {
        report,
        row: 1,
        change,
    };
    assert_eq!(tv.press(OK), wanted);
    assert_eq!(tv.home.extras().len(), 2);
    tv.report(&[row("A", true)]);
    assert_eq!(tv.notice(), Some(Notice::Removed));
    assert_eq!(tv.place(), Place::default());
    // With the last one the page goes, too.
    tv.walk(&[OK, DOWN, OK, DOWN, OK]);
    tv.report(&[]);
    let screen = tv.home.screen();
    assert_eq!((screen.page, screen.focus), (Page::Home, Choice::Guide));
    assert_eq!(
        (screen.notice, screen.extras),
        (Some(Notice::Removed), None)
    );
}

#[test]
fn a_change_that_did_not_happen_is_never_shown_as_done() {
    for remove in [false, true] {
        let rows = [row("A", true)];
        let ask = |tv: &mut Tv| {
            tv.walk(&[OK]);
            if remove {
                tv.walk(&[DOWN, OK, DOWN]);
            }
            assert!(matches!(tv.press(OK), Reply::Change { .. }));
        };
        let mut tv = Tv::listing(&rows);
        ask(&mut tv);
        assert_eq!(tv.report(&rows), Reply::Paint);
        assert_eq!(tv.notice(), Some(Notice::Unchanged));
        ask(&mut tv);
        // No answer at all. The owner is not kept waiting.
        tv.now += TIMEOUT;
        assert_eq!(tv.home.expire(tv.now), Some(Reply::Paint));
        tv.present();
        assert_eq!(tv.notice(), Some(Notice::Unchanged));
        assert_eq!((tv.home.deadline(), tv.home.extras()), (None, &rows[..]));
        assert_eq!(tv.place(), Place::default());
        ask(&mut tv);
    }
}

#[test]
fn an_unseen_highlight_selects_nothing() {
    let mut tv = Tv::listing(&[row("A", true), row("B", true)]);
    for (key, step) in [(DOWN, Step::List), (OK, Step::Extra), (DOWN, Step::Extra)] {
        assert_eq!(tv.unseen(key), Reply::Paint);
        assert_eq!(tv.unseen(OK), Reply::Ignored);
        assert_eq!((tv.place().step, tv.home.deadline()), (step, None));
        tv.present();
    }
    // A report draws the page again, so its picture has to be seen as well.
    let (report, rows) = (9, vec![row("A", false), row("B", true)]);
    assert_eq!(tv.send(Message::Extras { report, rows }), Reply::Paint);
    assert_eq!(tv.unseen(OK), Reply::Ignored);
}

#[test]
fn the_owner_can_leave_while_a_change_is_on_its_way() {
    for (out, page) in [
        (&[BACK, BACK][..], Page::Home),
        (&[EXIT], Page::Closed),
        (&[BACK, BACK, LEFT, OK], Page::Guide),
    ] {
        let mut tv = Tv::listing(&[row("A", true)]);
        tv.walk(&[OK, OK]);
        tv.walk(out);
        assert_eq!(tv.shows().0, page);
        let shown = tv.home.screen();
        tv.report(&[row("A", false)]);
        let after = tv.home.screen();
        assert_eq!((after.page, after.notice), (page, None));
        // Pages without extras are not even drawn again.
        assert_eq!(after.revision == shown.revision, page != Page::Home);
        assert!(!tv.home.extras()[0].on && tv.home.deadline().is_none());
    }
}

#[test]
fn a_message_about_an_input_is_never_replaced() {
    for answered in [true, false] {
        let mut tv = Tv::listing(&[row("A", true)]);
        tv.walk(&[OK, OK, BACK, BACK, UP, RIGHT]);
        let changed = tv.home.deadline().unwrap();
        tv.now += TIMEOUT / 2;
        let Reply::Switch { id, port: to } = tv.press(OK) else {
            panic!("no switch");
        };
        assert_eq!((to, tv.notice()), (port(2), Some(Notice::Switching)));
        if answered {
            tv.report(&[row("A", false)]);
        } else {
            tv.now = changed;
            assert!(tv.home.expire(tv.now).is_some());
        }
        let screen = tv.home.screen();
        assert_eq!(screen.pending, Some(port(2)));
        assert_eq!(screen.notice, Some(Notice::Switching));
        // Only the switch is still open, and it ends as always.
        assert!(tv.home.deadline().is_some_and(|until| until > changed));
        let accepted = false;
        let answer = tv.send(Message::Ack { id, accepted });
        assert_eq!(answer, Reply::Refused { id });
        tv.report(&[row("A", true)]);
        assert_eq!(tv.notice(), Some(Notice::Refused));
    }
}

#[test]
fn a_changed_list_never_moves_a_question_to_another_extra() {
    let all = [row("A", true), row("B", true), row("C", true)];
    let mut tv = Tv::listing(&all);
    tv.walk(&[DOWN, OK, DOWN, OK]);
    assert_eq!((tv.place().step, tv.place().row), (Step::Remove, 1));
    tv.report(&all[1..]);
    assert_eq!((tv.place().step, tv.place().row), (Step::Remove, 0));
    tv.report(&all[2..]);
    assert_eq!((tv.place().step, tv.place().row), (Step::List, 0));
    assert_eq!(tv.notice(), None);
}

#[test]
fn old_and_oversized_reports_are_ignored() {
    let mut tv = Tv::listing(&[row("A", true)]);
    let shown = tv.home.screen();
    for (report, count) in [(0, 0), (tv.report, 0), (tv.report + 1, MOST + 1)] {
        let rows = vec![row("B", true); count];
        assert_eq!(tv.send(Message::Extras { report, rows }), Reply::Ignored);
    }
    assert_eq!(tv.report(&[row("A", true)]), Reply::Snapshot);
    assert_eq!(tv.home.screen(), shown);
}

#[test]
fn only_text_that_fits_the_screen_is_accepted() {
    let name = |text: &str| Name::try_from(text.to_owned()).is_ok();
    assert!(name("Home Assistant") && name(&"x".repeat(24)) && name("~!"));
    for text in [
        "",
        "  ",
        "two\nlines",
        "caf\u{e9}",
        "\u{1b}[2J",
        &"x".repeat(25),
    ] {
        assert!(!name(text), "{text:?}");
    }
    assert!(serde_json::from_str::<Text<3>>("\"abcd\"").is_err());
}

#[test]
fn the_widest_texts_and_the_longest_list_stay_on_the_screen() {
    let wide = |count: usize, on, works| -> Vec<Row> {
        let row = json!({"name":"W".repeat(24),"does":"W".repeat(60),
                         "without":"W".repeat(60),"on":on,"works":works});
        vec![serde_json::from_value(row).unwrap(); count]
    };
    for (on, works) in [(true, true), (true, false), (false, true)] {
        let mut tv = Tv::listing(&wide(MOST, on, works));
        // The full list also fits into one line of Home's private stream.
        let rows = tv.home.extras().to_vec();
        let line = serde_json::to_string(&Message::Extras { report: 9, rows }).unwrap();
        assert!(line.len() < 8192);
        let mut pictures = vec![tv.picture()];
        for _ in 1..MOST {
            tv.walk(&[DOWN]);
            pictures.push(tv.picture());
        }
        assert_eq!(tv.press(DOWN), Reply::Ignored);
        pictures.dedup();
        assert_eq!(pictures.len(), MOST, "every highlight is visible");
        for key in [OK, DOWN, OK, DOWN] {
            tv.walk(&[key]);
            assert_ne!(pictures.last(), Some(&tv.picture()));
            pictures.push(tv.picture());
        }
    }
}
