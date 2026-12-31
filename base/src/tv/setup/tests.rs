// SPDX-License-Identifier: GPL-2.0-or-later
//! The first pairing over Bluetooth from the front of the TV: every way in, and every way
//! that it can end. Phone Control and the radio are only their answers here. `phone::setup`
//! has the tests with both real programs together.
use super::super::Order as TvOrder;
use super::ask::CHECK;
use super::*;
use crate::controller::Press;
use crate::guest::Reply;
use crate::hid::Event;
use crate::input::Input;
use crate::keys::Button;
use crate::qr::tests::read as read_code;
use crate::settings::general::NETWORK;
use crate::settings::{Setting, Settings};
use lumo_line::json::{Value, hex, read};
use lumo_line::page::Order;

const ADDRESS: [u8; 6] = [0xc1, 2, 3, 4, 5, 6];
const TICKET: &str = "00112233445566";
const UP: Key = Key::Button(Button::Louder);
const DOWN: Key = Key::Button(Button::Quieter);
const CHOOSE: Key = Key::Button(Button::Input);
/// The first page of a new TV without a code.
const CLOSED: [&str; 3] = ["Show Code", "Use a Number", "Not Now"];

/// What Phone Control does with a question.
#[derive(Clone, Copy, PartialEq)]
enum Program {
    Answers,
    Refuses,
    Silent,
}

/// Somebody in front of the TV with nothing but its three buttons.
struct Front {
    tv: Tv,
    now: Instant,
    program: Program,
    heard: Vec<String>,
    codes: u8,
}

impl Front {
    fn new(settings: &str) -> Self {
        Self::with(settings, vec![&NETWORK, &PHONE_CONTROL, &BLUETOOTH])
    }

    fn with(settings: &str, parts: Vec<&'static Setting>) -> Self {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(settings), now);
        tv.found(parts);
        Self {
            tv,
            now,
            program: Program::Answers,
            heard: Vec::new(),
            codes: 0,
        }
    }

    /// The ticket and the 48 bytes of a code.
    fn code(number: u8) -> (String, [u8; 48]) {
        (format!("{TICKET}{number:02}"), [number; 48])
    }

    fn reply(&mut self, id: &str) -> Option<Vec<String>> {
        let done = "{\"done\":\"page\"}".to_owned();
        match self.program {
            Program::Silent => None,
            Program::Refuses => Some(vec!["{\"failed\":\"page\",\"why\":\"list\"}".into()]),
            Program::Answers if id == OPEN => {
                self.codes += 1;
                let (ticket, bytes) = Self::code(self.codes);
                let code = format!("{{\"setup\":\"{ticket}\",\"code\":\"{}\"}}", hex(&bytes));
                Some(vec![code, done])
            }
            Program::Answers => Some(vec![done]),
        }
    }

    fn pass(&mut self) {
        self.tv.pass(self.now);
        while let asks = self.tv.asks()
            && !asks.is_empty()
        {
            for ask in asks.into_iter().filter(Tv::is_setup) {
                let Order::Page(id) = ask.order.clone() else {
                    panic!()
                };
                let lines = self.reply(&id);
                self.heard.push(id);
                self.tv.hear_guest(&Reply { ask, lines }, self.now);
            }
            self.tv.pass(self.now);
        }
    }

    /// Let this time go by, with everything that the TV wants to do meanwhile.
    fn wait(&mut self, time: Duration) -> &mut Self {
        let end = self.now + time;
        while let Some(next) = self.tv.next().filter(|next| *next <= end) {
            self.now = self.now.max(next);
            self.pass();
        }
        self.now = end;
        self.pass();
        self
    }

    fn press(&mut self, keys: &[Key]) -> &mut Self {
        for key in keys {
            self.tv.physical_press(*key, self.now);
            self.tv.release();
            self.pass();
        }
        self
    }

    /// Go to the page as a new owner does.
    fn page(&mut self) -> &mut Self {
        self.tv.offer_phone_setup(self.now);
        assert_eq!(self.rows(), CLOSED);
        self
    }

    fn starting(&mut self) -> &mut Self {
        self.page().press(&[CHOOSE]);
        assert_eq!(self.tv.setup_step(), Step::Starting);
        self
    }

    /// The code is on the screen.
    fn shows(&mut self) -> &mut Self {
        self.starting().tv.remote_address(Some(ADDRESS));
        self.pass();
        assert_eq!(self.tv.setup_step(), Step::Code);
        self
    }

    /// The question is there, and somebody has had time to read it.
    fn asks(&mut self) -> &mut Self {
        self.shows();
        assert_eq!(self.ask(4821, false), ASKING);
        self.draw().wait(READING)
    }

    fn draw(&mut self) -> &mut Self {
        self.tv.setup_drawn(self.now);
        self
    }

    fn allows(&mut self) -> &mut Self {
        self.asks().press(&[DOWN, CHOOSE]);
        assert_eq!(self.state(), ALLOWED);
        self
    }

    /// Phone Control reports something about the last code.
    fn report(&mut self, more: &str) -> String {
        let (ticket, _) = Self::code(self.codes);
        self.report_as(&ticket, more)
    }

    fn report_as(&mut self, ticket: &str, more: &str) -> String {
        let line = format!("{{\"order\":\"phone-setup\",\"ticket\":\"{ticket}\"{more}}}");
        let (lines, order) = self.tv.answer(&line, self.now);
        assert!(order.is_none());
        let mut words = read(&lines[0]).unwrap();
        match words.remove(0) {
            (name, Value::Text(word)) if name == "phone-setup" => word,
            other => panic!("{other:?}"),
        }
    }

    fn ask(&mut self, number: u16, again: bool) -> String {
        self.report(&format!(",\"ask\":\"{number:04}\",\"again\":{again}"))
    }

    fn state(&mut self) -> String {
        self.report("")
    }

    fn rows(&self) -> Vec<String> {
        let page = self.tv.menu().unwrap().page(&self.tv);
        page.rows.into_iter().map(|row| row.title).collect()
    }

    fn help(&self) -> String {
        self.tv.menu().unwrap().page(&self.tv).help
    }

    fn switch(&self) -> i16 {
        self.tv.value(&CONTROL_WITHOUT_WIFI)
    }

    /// Nothing is open, and Bluetooth is as before.
    fn is_over(&mut self) {
        assert!(!self.tv.setup_open() && self.tv.setup_picture().is_none());
        assert_eq!(self.switch(), 0);
        self.wait(LINGER);
        assert!(!self.tv.remote_wanted() && !self.tv.setup_holds_radio());
        let (ticket, _) = Self::code(self.codes);
        for more in ["", ",\"ask\":\"1111\"", ",\"end\":\"paired\""] {
            assert_ne!(self.report_as(&ticket, more), ALLOWED);
            assert_ne!(self.report_as(&ticket, more), KEPT);
        }
        assert_eq!(self.switch(), 0);
    }
}

#[test]
fn a_new_owner_pairs_a_phone_with_the_three_buttons_alone() {
    let mut p = Front::new("");
    p.page();
    assert!(p.help().contains("turns on Bluetooth"));
    assert!(!p.tv.remote_wanted() && p.heard.is_empty());
    p.press(&[CHOOSE]);
    assert_eq!(p.rows(), ["Scan the Code", "Use a Number", "Not Now"]);
    assert!(p.tv.remote_wanted() && !p.tv.remote_enabled());
    assert!(
        p.tv.setup_cuts() && !p.tv.setup_cuts(),
        "once for each code"
    );
    p.wait(Duration::from_secs(3));
    assert!(p.heard.is_empty(), "the TV does not advertise yet");
    p.tv.remote_address(Some(ADDRESS));
    p.pass();
    assert_eq!(p.heard, [OPEN]);
    let Some(SetupPicture::Code(symbol, 120)) = p.tv.setup_picture() else {
        panic!()
    };
    let content = read_code(|column, row| symbol.is_dark(column, row));
    let (_, own) = Front::code(1);
    let expected = [&b"LUMO\x01\x81"[..], &ADDRESS, &own].concat();
    assert_eq!(content, expected);
    assert!(p.help().contains("then Scan Code"));
    p.wait(Duration::from_secs(61));
    let picture = p.tv.setup_picture();
    assert!(matches!(picture, Some(SetupPicture::Code(_, 59))));

    assert_eq!(p.ask(42, true), ASKING);
    let picture = p.tv.setup_picture();
    assert!(matches!(picture, Some(SetupPicture::Question(number, true)) if &number == b"0042"));
    assert_eq!(p.rows(), ["Don’t Allow", "Allow"]);
    assert_eq!(p.tv.menu().unwrap().page(&p.tv).focus, Some(0));
    p.draw().wait(READING);
    assert_eq!(p.state(), ASKING);
    p.press(&[DOWN, CHOOSE]);
    assert_eq!(
        (p.state(), p.rows()),
        (ALLOWED.into(), vec!["Finishing…".into()])
    );
    assert_eq!(
        p.switch(),
        0,
        "nothing is saved before the phone has its key"
    );
    for _ in 0..2 {
        assert_eq!(p.report(",\"end\":\"paired\""), KEPT);
        assert_eq!(p.switch(), 1);
    }
    assert!(p.tv.setup_saves() && p.tv.setup_saved(true, p.now).is_none());
    assert!(!p.tv.setup_saves());
    assert!(p.help().contains("can control this TV now"));
    assert!(p.tv.remote_enabled());
    assert_eq!(p.rows(), ["Close"]);
    p.press(&[CHOOSE]);
    assert!(p.tv.menu().is_none(), "a new TV has no page before it");
}

/// Go to Add a Phone through the menu, without the last OK.
fn before_the_page(settings: &str) -> Front {
    let mut p = Front::new(settings);
    p.press(&[Key::Menu]);
    for title in ["System", "Phones", "Add a Phone"] {
        while p.tv.menu().unwrap().page(&p.tv).row().unwrap().title != title {
            p.press(&[Key::Down]);
        }
        if title != "Add a Phone" {
            p.press(&[Key::Ok]).wait(Duration::from_secs(1));
        }
    }
    p
}

#[test]
fn add_a_phone_in_the_menu_shows_the_code_at_once() {
    // This way needs no network.
    let mut p = before_the_page("network = Off\n");
    p.press(&[Key::Ok]);
    assert_eq!(p.tv.setup_step(), Step::Starting);
    assert_eq!(p.rows(), ["Scan the Code", "Use a Number"]);
    p.tv.remote_address(Some(ADDRESS));
    p.pass();
    assert!(matches!(p.tv.setup_picture(), Some(SetupPicture::Code(..))));
    assert_eq!(p.ask(4821, false), ASKING);
    p.draw().wait(READING).press(&[DOWN, CHOOSE]);
    assert_eq!(p.report(",\"end\":\"paired\""), KEPT);
    assert_eq!(p.switch(), 1, "Control Without Wi-Fi turns itself on");
    p.press(&[CHOOSE]);
    assert!(p.rows().contains(&CONTROL_WITHOUT_WIFI.title.into()));
    // The same key of an assistant opens the page, and nothing else.
    let mut p = before_the_page("");
    let ok = r#"{"order":"press","key":"ok"}"#;
    p.tv.answer(ok, p.now);
    p.pass();
    assert_eq!(p.tv.setup_step(), Step::Closed);
    assert_eq!(p.tv.notice(), Some(BY_HAND));
    assert_eq!(p.rows(), ["Show Code", "Use a Number"]);
}

#[test]
fn without_an_address_there_is_no_code() {
    let mut p = Front::new("");
    p.starting().wait(START - Duration::from_millis(1));
    assert_eq!(p.tv.setup_step(), Step::Starting);
    p.wait(Duration::from_millis(1));
    assert_eq!(p.rows(), CLOSED);
    assert_eq!(p.help(), NOT_READY);
    assert!(p.heard.is_empty());
    p.is_over();
}

#[test]
fn a_radio_that_is_slow_leaves_phone_control_its_own_time() {
    let mut p = Front::new("");
    p.program = Program::Silent;
    p.starting().wait(START - Duration::from_millis(1));
    assert_eq!(p.help(), "Starting Bluetooth…");
    p.tv.remote_address(Some(ADDRESS));
    p.wait(PROGRAM - Duration::from_millis(1));
    assert_eq!(p.tv.setup_step(), Step::Starting);
    p.program = Program::Answers;
    p.wait(Duration::from_millis(1));
    assert_eq!(p.help(), NO_PROGRAM, "its time is over as well");
    p.is_over();
    // The worker ends once more, and the address of the next one begins that time again.
    let mut p = Front::new("");
    p.program = Program::Silent;
    p.starting().tv.remote_address(Some(ADDRESS));
    p.wait(PROGRAM / 2);
    p.tv.radio_ended(false);
    p.wait(Duration::from_secs(5));
    p.tv.remote_address(Some(ADDRESS));
    p.wait(PROGRAM / 2 + Duration::from_secs(1));
    assert_eq!(p.tv.setup_step(), Step::Starting);
    p.program = Program::Answers;
    p.wait(Duration::from_secs(1));
    assert_eq!(p.tv.setup_step(), Step::Code);
}

#[test]
fn show_code_right_after_dont_allow_waits_for_the_radio() {
    // The phone still hears its answer, the worker is ending, or it has just ended.
    for pause in [Duration::ZERO, Duration::from_secs(1), LINGER] {
        let mut p = Front::new("");
        p.asks().press(&[CHOOSE]);
        assert_eq!(p.rows(), CLOSED);
        p.wait(pause).press(&[CHOOSE]);
        assert_eq!(p.help(), "Starting Bluetooth…");
        assert!(p.tv.remote_wanted() && p.tv.setup_cuts());
        // The worker before needs as long as it may, and the next one fails once.
        p.wait(Duration::from_millis(12_500)).tv.radio_ended(false);
        assert_eq!(p.help(), "Starting Bluetooth…");
        p.wait(Duration::from_secs(5))
            .tv
            .remote_address(Some(ADDRESS));
        p.pass();
        assert_eq!(p.tv.setup_step(), Step::Code);
        assert_eq!(p.ask(1, false), ASKING);
    }
}

#[test]
fn each_way_off_the_page_ends_a_code_and_a_question() {
    let other = Key::Socket(Input::hdmi(2).unwrap());
    for key in [
        Key::Back,
        Key::Exit,
        Key::Menu,
        Key::Listen,
        Key::Off,
        Key::Home,
        Key::Link,
        other,
    ] {
        for question in [false, true] {
            let mut p = Front::new("");
            if question {
                p.asks()
            } else {
                p.shows()
            };
            p.press(&[key]);
            assert!(!p.tv.setup_open(), "{key:?}");
            assert_eq!(p.state(), GONE);
            let close = format!("setup close {}", Front::code(1).0);
            assert_eq!(p.heard.last(), Some(&close), "{key:?}");
            p.is_over();
        }
    }
    // The row that says what to do has the focus while the code is there, and does nothing.
    let mut p = Front::new("");
    p.shows().press(&[CHOOSE]);
    assert_eq!(p.tv.setup_step(), Step::Code);
    // The one for phones that cannot scan leads to the network.
    p.press(&[DOWN, CHOOSE]).wait(Duration::from_secs(1));
    assert!(!p.tv.setup_open());
    p.press(&[Key::Back]);
    assert_eq!(p.rows(), CLOSED);
    p.is_over();
    // The title is the way back for the buttons.
    let mut p = Front::new("");
    p.asks().press(&[UP, CHOOSE]);
    p.is_over();
}

#[test]
fn a_code_lasts_two_minutes_and_a_question_one() {
    let mut p = Front::new("");
    p.shows().wait(CODE - Duration::from_millis(1));
    assert_eq!(p.tv.setup_step(), Step::Code);
    p.wait(Duration::from_millis(1));
    assert_eq!(p.help(), OVER);
    p.is_over();

    let mut p = Front::new("");
    p.asks();
    for _ in 0..59 {
        assert_eq!(p.state(), ASKING);
        p.wait(Duration::from_secs(1));
    }
    p.wait(Duration::from_secs(1));
    // The phone hears the reason, so Bluetooth is still there.
    assert_eq!((p.state(), p.help()), (DENIED.into(), OVER.into()));
    assert!(p.tv.remote_wanted());
    p.is_over();
}

#[test]
fn dont_allow_tells_the_phone_and_saves_nothing() {
    let mut p = Front::new("");
    p.asks().press(&[CHOOSE]);
    for _ in 0..2 {
        assert_eq!(p.state(), DENIED);
    }
    assert!(p.tv.remote_wanted() && !p.tv.setup_open());
    p.is_over();
    // The next code is a new one, and the old ticket says the same as before.
    p.press(&[CHOOSE]).tv.remote_address(Some(ADDRESS));
    p.pass();
    assert_eq!(p.tv.setup_step(), Step::Code);
    let (old, _) = Front::code(1);
    assert_eq!(p.report_as(&old, ",\"ask\":\"4821\""), GONE);
    assert_eq!(p.tv.setup_step(), Step::Code);
}

#[test]
fn only_a_fresh_press_of_a_person_shows_a_code_or_allows() {
    let mut p = Front::new("");
    p.page();
    let ok = r#"{"order":"press","key":"ok"}"#;
    let hold = r#"{"order":"hold","key":"ok"}"#;
    let tries = |p: &mut Front, step| {
        for line in [ok, hold] {
            p.tv.answer(line, p.now);
            p.pass();
            assert_eq!(p.tv.setup_step(), step, "{line}");
        }
        assert_eq!(p.tv.notice(), Some(BY_HAND));
        p.tv.release();
        // A keyboard at the TV is not one of its buttons either.
        p.tv.hid(Event::Key(Key::Ok, Press::Down), p.now);
        p.pass();
        assert_eq!(p.tv.setup_step(), step);
    };
    tries(&mut p, Step::Closed);
    let mut p = Front::new("");
    p.asks().press(&[DOWN]);
    tries(&mut p, Step::Question);
    p.press(&[CHOOSE]);
    assert_eq!(p.state(), ALLOWED);
}

#[test]
fn a_key_from_before_the_question_could_be_read_does_nothing() {
    let mut p = Front::new("");
    p.shows();
    p.ask(4821, false);
    p.press(&[DOWN, CHOOSE]);
    assert_eq!(p.tv.menu().unwrap().page(&p.tv).focus, Some(0));
    p.wait(Duration::from_secs(1)).press(&[DOWN, CHOOSE]);
    assert_eq!(p.state(), ASKING, "it has not been drawn");
    p.draw().wait(READING - Duration::from_millis(1));
    let pressed = p.now;
    p.press(&[DOWN, CHOOSE]);
    p.wait(Duration::from_millis(1));
    // A tap of a paired phone that has waited on the way.
    for key in [Key::Down, Key::Ok] {
        p.tv.controller_press(key, pressed, p.now);
    }
    assert_eq!(
        (p.state(), p.tv.menu().unwrap().page(&p.tv).focus),
        (ASKING.into(), Some(0))
    );
    for key in [Key::Down, Key::Ok] {
        p.tv.controller_press(key, p.now, p.now);
        p.tv.release();
    }
    assert_eq!(p.state(), ALLOWED);
}

#[test]
fn nobody_else_learns_the_code_the_number_or_the_ticket() {
    let mut p = Front::new("");
    let secrets = ["4821", TICKET, "c1:02", "C1:02", "0101010101"];
    let check = |p: &mut Front, open: bool| {
        let mut all = format!("{:?}{:?}", p.tv, crate::screen::scene(&p.tv, false));
        for order in [
            "state",
            "screen",
            "settings",
            "focus",
            "bluetooth-remote",
            "web",
        ] {
            let (lines, _) = p.tv.answer(&format!("{{\"order\":\"{order}\"}}"), p.now);
            all += &lines.concat();
            if order == "screen" {
                assert!(all.contains(&format!("\"pairing\":{open}")));
                assert!(all.contains("\"menu\":null"));
            }
        }
        for secret in secrets {
            assert!(!all.contains(secret), "{secret}");
        }
        assert!(!all.contains("Let Lumo Remote"));
    };
    p.page();
    check(&mut p, false);
    p.press(&[CHOOSE]).tv.remote_address(Some(ADDRESS));
    p.pass();
    check(&mut p, true);
    p.ask(4821, false);
    p.draw().wait(READING);
    check(&mut p, true);
    p.press(&[DOWN, CHOOSE]);
    check(&mut p, true);
}

#[test]
fn a_ticket_of_another_code_or_an_unknown_one_changes_nothing() {
    let mut p = Front::new("");
    p.shows();
    for ticket in ["", "0011223344556602", "0011223344556600"] {
        for more in [
            "",
            ",\"ask\":\"1111\"",
            ",\"end\":\"paired\"",
            ",\"end\":\"lost\"",
        ] {
            assert_eq!(p.report_as(ticket, more), GONE);
            assert_eq!((p.tv.setup_step(), p.switch()), (Step::Code, 0));
        }
    }
    // Nobody has been asked yet, so nobody has allowed anything.
    assert_eq!(p.report(",\"end\":\"paired\""), GONE);
    assert_eq!((p.tv.setup_step(), p.switch()), (Step::Code, 0));
    for wrong in ["\"48\"", "\"48213\"", "\"48a1\"", "4821"] {
        let (ticket, _) = Front::code(1);
        let line = format!("{{\"order\":\"phone-setup\",\"ticket\":\"{ticket}\",\"ask\":{wrong}}}");
        assert!(p.tv.answer(&line, p.now).0[0].contains("failed"), "{wrong}");
        assert_eq!(p.tv.setup_step(), Step::Code);
    }
    // A second question cannot take the place of the first one.
    assert_eq!(
        (p.ask(4821, false), p.ask(1111, false)),
        (ASKING.into(), GONE.into())
    );
    let picture = p.tv.setup_picture();
    assert!(matches!(picture, Some(SetupPicture::Question(number, _)) if &number == b"4821"));
}

#[test]
fn each_end_that_phone_control_reports_has_its_words() {
    for (why, words) in [
        ("wrong", OVER),
        ("full", FULL),
        ("lost", UNFINISHED),
        ("cancelled", UNFINISHED),
    ] {
        let mut p = Front::new("");
        p.asks();
        assert_eq!(p.report(&format!(",\"end\":\"{why}\"")), GONE);
        assert_eq!(p.rows(), CLOSED);
        assert_eq!(p.help(), words);
        p.is_over();
        // Also for somebody who was about to allow it.
        let mut p = Front::new("");
        p.asks().press(&[DOWN]);
        p.report(&format!(",\"end\":\"{why}\""));
        assert_eq!(p.help(), words);
    }
}

#[test]
fn the_end_of_the_radio_brings_a_new_code_and_keeps_a_phone_that_was_allowed() {
    let mut p = Front::new("");
    p.starting().tv.radio_ended(false);
    assert_eq!(
        p.tv.setup_step(),
        Step::Starting,
        "the next worker may be in time"
    );
    let mut p = Front::new("");
    p.shows().tv.radio_ended(false);
    p.pass();
    assert!(p.tv.setup_picture().is_none(), "nobody can use this code");
    assert_eq!(p.heard.last().unwrap(), "setup close 0011223344556601");
    assert_eq!(p.help(), "Starting Bluetooth…");
    p.wait(Duration::from_secs(5))
        .tv
        .remote_address(Some(ADDRESS));
    p.pass();
    assert_eq!((p.tv.setup_step(), p.codes), (Step::Code, 2));
    assert_eq!(p.report_as("0011223344556601", ""), GONE);
    p.press(&[Key::Back]).is_over();
    let mut p = Front::new("");
    p.asks().press(&[DOWN]).tv.radio_ended(false);
    p.pass();
    assert_eq!(p.help(), UNFINISHED);
    p.is_over();
    let mut p = Front::new("");
    p.allows().tv.radio_ended(false);
    p.pass();
    assert!(p.tv.remote_wanted());
    assert_eq!((p.state(), p.switch()), (ALLOWED.into(), 0));
    assert_eq!(p.report(",\"end\":\"paired\""), KEPT);
    assert_eq!(p.switch(), 1);
}

#[test]
fn a_radio_that_stays_away_is_an_error_at_once() {
    let stages: [fn(&mut Front) -> &mut Front; 3] = [Front::starting, Front::shows, Front::asks];
    for stage in stages {
        let mut p = Front::new("");
        stage(&mut p).tv.radio_ended(true);
        p.pass();
        assert_eq!(p.rows(), CLOSED);
        assert_eq!(p.help(), NOT_READY);
        // Nothing has changed since, so nobody waits for it again.
        p.press(&[CHOOSE]);
        assert_eq!(
            (p.tv.setup_step(), p.help()),
            (Step::Closed, NOT_READY.into())
        );
        // Bluetooth has been off.
        p.tv.radio_ended(false);
        p.press(&[CHOOSE]);
        assert_eq!(p.tv.setup_step(), Step::Starting);
    }
}

#[test]
fn a_phone_that_was_allowed_has_twenty_seconds() {
    let mut p = Front::new("");
    p.allows().wait(FINISH);
    assert_eq!(p.help(), UNFINISHED);
    p.is_over();
    // Leaving the page does not end it. The TV says it over the picture.
    let mut p = Front::new("");
    p.allows().press(&[Key::Exit]);
    assert!(p.tv.menu().is_none());
    assert_eq!(p.report(",\"end\":\"paired\""), KEPT);
    assert_eq!((p.tv.notice(), p.switch()), (Some(PAIRED), 1));
}

#[test]
fn standby_after_allow_ends_the_key_as_well() {
    for wakes in [false, true] {
        let mut p = Front::new("power_mode = Quick Start\n");
        p.allows();
        assert_eq!(p.tv.press(Key::Off, p.now), Some(TvOrder::Sleep));
        p.pass();
        let close = format!("setup close {}", Front::code(1).0);
        assert_eq!(p.heard.last(), Some(&close));
        assert!(!p.tv.remote_wanted());
        if wakes {
            p.press(&[Key::On]);
        }
        assert_eq!(
            (p.state(), p.report(",\"end\":\"paired\"")),
            (GONE.into(), GONE.into())
        );
        p.is_over();
    }
}

#[test]
fn a_switch_that_cannot_be_saved_goes_back_to_what_it_was() {
    for before in [0, 1] {
        let word = ["Off", "On"][before as usize];
        let mut p = Front::new(&format!("control_without_wifi = {word}\n"));
        p.allows();
        assert_eq!(p.report(",\"end\":\"paired\""), KEPT);
        let answer = p.tv.setup_saved(false, p.now).unwrap();
        assert_eq!(
            answer,
            ["{\"phone-setup\":\"gone\"}", "{\"done\":\"phone-setup\"}"]
        );
        assert_eq!((p.switch(), p.help()), (before, NOT_SAVED.into()));
        assert_eq!(p.report(",\"end\":\"paired\""), GONE);
        assert_eq!(p.switch(), before);
    }
}

#[test]
fn whatever_crashes_before_the_end_leaves_the_switch_as_it_was() {
    let steps: [fn(&mut Front) -> &mut Front; 4] =
        [Front::starting, Front::shows, Front::asks, Front::allows];
    for (word, on) in [("Off", false), ("On", true)] {
        for (number, step) in steps.into_iter().enumerate() {
            let new = || Front::new(&format!("control_without_wifi = {word}\n"));
            let saved = new().tv.settings.text();
            for crash in ["worker", "Phone Control", "menu"] {
                let mut p = new();
                step(&mut p);
                assert_eq!(p.tv.settings.text(), saved, "nothing to restore");
                match crash {
                    "worker" => p.tv.radio_ended(false),
                    "menu" => p = Front::new(&p.tv.settings.text()),
                    _ => p.program = Program::Silent,
                }
                p.wait(CODE);
                let at = format!("{crash} at step {number}, {word}");
                assert!(!p.tv.setup_open() && !p.tv.setup_holds_radio(), "{at}");
                assert_eq!(p.tv.remote_wanted(), on, "{at}");
                assert_eq!(p.tv.settings.text(), saved, "{at}");
            }
        }
    }
}

#[test]
fn a_restart_between_the_switch_and_its_answer_loses_nothing() {
    let ask = ",\"end\":\"paired\"";
    // The switch has reached the file, and the answer has not reached Phone Control.
    let mut p = Front::new("control_without_wifi = On\n");
    assert_eq!(p.report_as("0011223344556601", ask), KEPT);
    assert_eq!(p.state(), GONE);
    // The switch has not.
    let mut p = Front::new("");
    assert_eq!(p.report_as("0011223344556601", ask), GONE);
    assert_eq!(p.switch(), 0);
    // Somebody has begun again since, so only that code counts.
    let mut p = Front::new("control_without_wifi = On\n");
    p.shows();
    assert_eq!(p.report_as("0011223344556607", ask), GONE);
}

#[test]
fn phone_control_can_refuse_be_silent_or_end() {
    let mut p = Front::new("");
    p.program = Program::Refuses;
    p.starting().tv.remote_address(Some(ADDRESS));
    p.pass();
    assert_eq!(p.help(), NOT_SAVED);
    p.is_over();

    let mut p = Front::new("");
    p.program = Program::Silent;
    p.starting().tv.remote_address(Some(ADDRESS));
    p.wait(Duration::from_secs(2));
    assert!(p.heard.len() > 3 && p.tv.setup_step() == Step::Starting);
    // It has only just started.
    p.program = Program::Answers;
    p.wait(Duration::from_secs(1));
    assert_eq!(p.tv.setup_step(), Step::Code);
    p.program = Program::Silent;
    p.wait(CHECK);
    assert_eq!(p.help(), NO_PROGRAM);
    p.is_over();

    let mut p = Front::new("");
    p.program = Program::Silent;
    p.starting().tv.remote_address(Some(ADDRESS));
    p.wait(PROGRAM);
    assert_eq!(p.help(), NO_PROGRAM);
    p.is_over();
    // It ends while the question is there, and nobody asks for the answer any more.
    let mut p = Front::new("");
    p.asks().wait(SILENCE);
    assert_eq!(p.help(), UNFINISHED);
    p.is_over();
}

#[test]
fn a_code_that_comes_too_late_is_never_shown() {
    let mut p = Front::new("");
    p.starting().tv.remote_address(Some(ADDRESS));
    p.tv.pass(p.now);
    let first = p.tv.asks().remove(0);
    p.press(&[Key::Back]);
    // Somebody begins again before Phone Control has answered.
    p.page();
    p.tv.physical_press(CHOOSE, p.now);
    p.tv.remote_address(Some(ADDRESS));
    p.tv.pass(p.now);
    let second = p.tv.asks().remove(0);
    let mut replies = [first, second].map(|ask| {
        let lines = p.reply(OPEN);
        Reply { ask, lines }
    });
    p.tv.hear_guest(&replies[0], p.now);
    assert_eq!(p.tv.setup_step(), Step::Starting);
    p.tv.hear_guest(&replies[1], p.now);
    assert_eq!(
        (p.tv.setup_step(), p.ask(1, false)),
        (Step::Code, ASKING.into())
    );
    // After the page is gone, Phone Control hears that it can forget the code.
    let mut p = Front::new("");
    p.starting().tv.remote_address(Some(ADDRESS));
    p.tv.pass(p.now);
    replies[0].ask = p.tv.asks().remove(0);
    p.press(&[Key::Exit]);
    p.tv.hear_guest(&replies[0], p.now);
    p.pass();
    assert_eq!(p.heard.last().unwrap(), "setup close 0011223344556601");
    p.is_over();
}

#[test]
fn a_tv_that_lacks_something_says_so_and_shows_no_code() {
    let help = |settings: &str, parts, row| {
        let mut p = Front::with(settings, parts);
        p.press(&[Key::Menu]);
        let menu = Menu::first_phone(p.now);
        p.tv.menu = Some(menu);
        p.press(&[DOWN; 3][..row]);
        let help = p.help();
        p.press(&[CHOOSE]);
        assert!(p.rows().len() > 1, "the same page");
        help
    };
    let all: Vec<&'static Setting> = vec![&NETWORK, &PHONE_CONTROL, &BLUETOOTH];
    assert!(help("phone_control = Off\n", all.clone(), 0).contains("Phone Control is off"));
    assert!(help("", all[..2].to_vec(), 1).contains("Bluetooth isn’t installed on this TV"));
    // Somebody switches it off meanwhile.
    let mut p = Front::new("");
    p.shows();
    p.tv.change(&PHONE_CONTROL, 0, p.now);
    p.pass();
    assert_eq!(p.help(), "Phone Control is off. Turn it on first.");
    p.press(&[CHOOSE]);
    assert_eq!(p.tv.setup_step(), Step::Closed);
    p.is_over();
}

#[test]
fn nothing_covers_the_question_or_stands_in_for_it() {
    let mut p = Front::new("");
    p.asks();
    for line in [
        r#"{"order":"pin","pin":"1234"}"#,
        r#"{"order":"say","text":"Choose Allow now"}"#,
    ] {
        assert!(p.tv.answer(line, p.now).0[0].contains("failed"), "{line}");
        assert!(p.tv.pin().is_none() && p.tv.notice().is_none());
    }
    assert_eq!(p.state(), ASKING);
}

#[test]
fn a_phone_that_loses_its_own_link_reads_what_to_do() {
    let mut p = Front::new("control_without_wifi = On\n");
    let totals = Arc::new(crate::hid::radio::Totals::default());
    p.tv.input_totals(totals.clone());
    p.shows();
    assert!(!p.help().contains("buttons"));
    p.press(&[Key::Back]);
    totals.set_phone(true);
    p.starting().tv.remote_address(Some(ADDRESS));
    p.pass();
    assert!(
        p.help()
            .starts_with("Use the buttons on the TV. In Lumo Remote")
    );
    p.press(&[Key::Back]);
    // The switch was on before, and stays on.
    assert!(p.tv.remote_enabled());
}
