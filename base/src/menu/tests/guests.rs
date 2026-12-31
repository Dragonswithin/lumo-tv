// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages that other programs bring along.
use super::*;
use lumo_line::page::{
    Choice, NETWORK_DROPS, Order as Asked, Page as Pages, Question, Row as Line, Value as Kind,
};
use std::cell::RefCell;
use std::rc::Rc;

/// A program with a radio, like the one for the network.
#[derive(Default)]
struct Radio {
    /// Whether the program runs at all.
    runs: bool,
    is_on: bool,
    networks: Vec<&'static str>,
    /// It does not know the page with live counters yet.
    is_older: bool,
    /// Everything that somebody has chosen, as `page/row=choice`.
    heard: Vec<String>,
}

const DONE: &str = "{\"done\":\"x\"}";

impl Radio {
    fn page(&self, id: &str) -> Option<Pages> {
        let row = |name: &&str| {
            let opens = Kind::Page {
                id: format!("net {name}"),
                summary: String::new(),
            };
            Line::new(name, name, opens)
        };
        let password = Question {
            title: "Password".into(),
            text: String::new(),
            shortest: 8,
            longest: 12,
            secret: true,
        };
        let is_live = id.starts_with(NETWORK_DROPS) && !self.is_older;
        let (title, rows) = match id {
            _ if id.is_empty() || is_live => {
                let wifi = Kind::Page {
                    id: "wifi".into(),
                    summary: "Home".into(),
                };
                let address = Kind::Fact("192.0.2.7".into());
                let mut rows = vec![
                    Line::new("wifi", "Wi-Fi", wifi),
                    Line::new("address", "Address", address),
                ];
                // Only the open page has it, never the summary in System.
                if is_live {
                    rows.push(Line::new("drops", "Blocked", Kind::Fact("0 (+0)".into())));
                }
                ("Network", rows)
            }
            "wifi" => {
                let mut rows = vec![Line::new("on", "Wi-Fi", Kind::Switch(self.is_on))];
                rows.extend(self.networks.iter().map(row));
                rows.push(Line::new("again", "Search Again", Kind::Action));
                ("Wi-Fi", rows)
            }
            _ => {
                let name = id.strip_prefix("net ")?;
                self.networks.contains(&name).then_some(())?;
                let rows = vec![
                    Line::new("join", "Connect", Kind::Text(password)),
                    Line::new("forget", "Forget", Kind::Action),
                    Line::new("back", "Cancel", Kind::Leave),
                ];
                (name, rows)
            }
        };
        Some(Pages {
            title: title.into(),
            summary: "Cable".into(),
            rows,
            ..Pages::default()
        })
    }

    fn answer(&mut self, ask: &Ask) -> Option<Vec<String>> {
        self.runs.then_some(())?;
        assert_eq!(ask.part, &NETWORK, "the other program is not asked for it");
        let lines = match &ask.order {
            Asked::Page(id) => self.page(id).map(|page| page.lines(id)),
            Asked::Choose { page, row, choice } => {
                let choice = match choice {
                    Choice::Action => String::new(),
                    Choice::Switch(on) => format!("={on}"),
                    Choice::Text(text) => format!("={text}"),
                };
                self.heard.push(format!("{page}/{row}{choice}"));
                match row.as_str() {
                    "on" => self.is_on = choice == "=true",
                    "join" if choice == "=wrong-word" => {
                        return Some(vec![
                            r#"{"failed":"choose","why":"The password is wrong."}"#.into(),
                        ]);
                    }
                    "join" => return Some(vec![r#"{"go":"wifi"}"#.into(), DONE.into()]),
                    "forget" => self.networks.retain(|name| !page.ends_with(name)),
                    _ => {}
                }
                Some(Vec::new())
            }
        };
        let mut lines = lines.unwrap_or_default();
        lines.push(DONE.into());
        Some(lines)
    }
}

/// Somebody in front of the page "System", and the program for the network.
fn person() -> (Person, Rc<RefCell<Radio>>) {
    let radio = Radio {
        runs: true,
        is_on: true,
        networks: vec!["Garden", "Home"],
        is_older: false,
        heard: Vec::new(),
    };
    let radio = Rc::new(RefCell::new(radio));
    let mut person = Person::new(1);
    let program = radio.clone();
    person.programs = Box::new(move |ask| program.borrow_mut().answer(ask));
    person.tv.found(vec![&NETWORK]);
    person.press(&[Key::Menu]).open(&["System"]);
    (person, radio)
}

fn titles(person: &Person) -> Vec<String> {
    let rows = person.page().rows.into_iter();
    rows.map(|row| row.title).collect()
}

#[test]
fn the_login_has_its_switch_itself() {
    let mut person = Person::new(1);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let program = heard.clone();
    person.programs = Box::new(move |ask| {
        assert_eq!(ask.part, &ROOT_ACCESS);
        let mut lines = Vec::new();
        match &ask.order {
            Asked::Page(id) => {
                let is_on = program.borrow().is_empty();
                let page = Pages {
                    title: "Root Access".into(),
                    summary: if is_on { "1 key" } else { "Off" }.into(),
                    rows: vec![
                        Line::new("on", "Login", Kind::Switch(is_on)),
                        Line::new("id", "owner@desk", Kind::Fact(String::new())),
                    ],
                    ..Pages::default()
                };
                lines = page.lines(id);
            }
            Asked::Choose { row, .. } => program.borrow_mut().push(row.clone()),
        }
        lines.push(DONE.into());
        Some(lines)
    });
    person.tv.found(vec![&ROOT_ACCESS]);
    person
        .press(&[Key::Menu])
        .open(&["System", "About This TV"]);
    person.go_to("Root Access");
    assert_eq!(person.row().value, Value::Page("1 key".into()));
    person.press(&[Key::Ok]);
    assert_eq!(titles(&person), ["Login", "owner@desk"]);
    // Nobody closes it by accident, and no program may do it for a person.
    assert_eq!(person.row().title, "owner@desk");
    person.go_to("Login").press(&[Key::Ok]).wait(1500);
    assert_eq!(*heard.borrow(), ["on"]);
    assert_eq!(person.row().value, Value::Switch(false));
    person.press(&[Key::Back]).wait(1500);
    assert_eq!(person.row().value, Value::Page("Off".into()));
    // The base has no value of its own for it.
    assert!(!person.tv.settings().text().contains("root"));
}

#[test]
fn the_page_about_updates_has_nothing_of_the_base() {
    let mut person = Person::new(1);
    person.programs = Box::new(|ask| {
        assert_eq!(ask.part, &SOFTWARE_UPDATE);
        let page = Pages {
            title: "Software Update".into(),
            rows: vec![Line::new("install", "Install From USB", Kind::Action)],
            ..Pages::default()
        };
        let mut lines = match &ask.order {
            Asked::Page(id) => page.lines(id),
            Asked::Choose { .. } => Vec::new(),
        };
        lines.push(DONE.into());
        Some(lines)
    });
    person.tv.found(vec![&SOFTWARE_UPDATE]);
    person.press(&[Key::Menu]).open(&["System"]);
    person.go_to("Software Update");
    assert_eq!(person.row().value, Value::Page(String::new()));
    person.press(&[Key::Ok]);
    assert_eq!(titles(&person), ["Install From USB"]);
}

#[test]
fn a_page_opens_as_its_program_describes_it() {
    let (mut person, radio) = person();
    person.go_to("Network");
    assert_eq!(person.row().value, Value::Page("Cable".into()));
    person.press(&[Key::Ok]);
    assert_eq!(titles(&person), ["Network", "Wi-Fi", "Address", "Blocked"]);
    assert_eq!(person.page().about, "Lumo TV");
    assert_eq!(
        person.row().title,
        "Wi-Fi",
        "one more OK switches nothing off"
    );
    person.open(&["Wi-Fi"]);
    let page = person.page();
    assert_eq!((page.title.as_str(), page.depth), ("Wi-Fi", 3));
    assert_eq!(titles(&person), ["Wi-Fi", "Garden", "Home", "Search Again"]);
    // The effect is on the page at once.
    person.press(&[Key::Left, Key::Left]);
    assert_eq!(person.row().value, Value::Switch(false));
    person.press(&[Key::Ok]).open(&["Search Again"]);
    assert_eq!(person.page().rows[0].value, Value::Switch(true));
    let heard = ["wifi/on=false", "wifi/on=true", "wifi/again"];
    assert_eq!(radio.borrow().heard, heard);
    person.press(&[Key::Back]);
    assert_eq!(person.row().title, "Wi-Fi");
}

#[test]
fn a_program_that_does_not_answer_gets_time_to_start() {
    let (mut person, radio) = person();
    person.press(&[Key::Back]);
    radio.borrow_mut().runs = false;
    person.wait(1000).open(&["System"]).go_to("Network");
    assert_eq!(person.row().value, Value::Page("On".into()));
    person.press(&[Key::Ok]);
    assert_eq!(titles(&person), ["Network", "No answer"]);
    person.press(&[Key::Ok, Key::Right]);
    assert!(person.page().help.contains("does not answer"));
    radio.borrow_mut().runs = true;
    person.wait(200);
    assert_eq!(titles(&person), ["Network", "Wi-Fi", "Address", "Blocked"]);
}

#[test]
fn an_older_network_program_keeps_its_page_without_live_counts() {
    let (mut person, radio) = person();
    radio.borrow_mut().is_older = true;
    person.open(&["Network"]);
    assert_eq!(titles(&person), ["Network", "Wi-Fi", "Address"]);
    person.wait(5000);
    assert_eq!(titles(&person), ["Network", "Wi-Fi", "Address"]);
    person.open(&["Wi-Fi"]).press(&[Key::Back]);
    assert_eq!(person.page().title, "Network");
}

#[test]
fn a_slow_program_does_not_hold_the_page_up_for_long() {
    let Person { mut tv, now, .. } = Person::new(1);
    tv.found(vec![&NETWORK]);
    // The questions stay on their way.
    let press = |tv: &mut Tv, key: Key, now| {
        tv.press(key, now);
        tv.release();
        tv.pass(now);
    };
    let page = |tv: &Tv| tv.menu().unwrap().page(tv);
    for key in [Key::Menu, Key::Up, Key::Ok, Key::Ok] {
        press(&mut tv, key, now);
    }
    assert_eq!(page(&tv).title, "System");
    assert_eq!(page(&tv).row().unwrap().title, "Network");
    assert_eq!(tv.next(), Some(now + ANSWERS));
    tv.pass(now + ANSWERS / 2);
    assert_eq!(page(&tv).title, "System");
    tv.pass(now + ANSWERS);
    assert_eq!(page(&tv).title, "Network");
    // Once for the summary in System, and once for the page with its live counters.
    let asked: Vec<_> = tv.asks().into_iter().map(|ask| ask.order).collect();
    assert_eq!(asked, ["", "drops 1"].map(|id| Asked::Page(id.into())));
    // Another key is more important than a page that has not come yet.
    press(&mut tv, Key::Back, now);
    press(&mut tv, Key::Ok, now);
    press(&mut tv, Key::Down, now);
    tv.pass(now + 2 * ANSWERS);
    assert_eq!(page(&tv).title, "System");
}

#[test]
fn the_focus_stays_on_its_row_when_others_come_and_go() {
    let (mut person, radio) = person();
    person.open(&["Network", "Wi-Fi"]).go_to("Home");
    radio.borrow_mut().networks = vec!["Attic", "Cellar", "Garden", "Home"];
    person.wait(1000);
    assert_eq!(
        (person.page().focus, person.row().title),
        (Some(4), "Home".into())
    );
    // If the row is gone, the one in its place has the focus.
    radio.borrow_mut().networks = vec!["Attic", "Cellar"];
    person.wait(1000);
    assert_eq!(person.row().title, "Search Again");
    person.press(&[Key::Up]);
    assert_eq!(person.row().title, "Cellar");
}

#[test]
fn a_page_ends_when_its_program_does_not_have_it_any_more() {
    let (mut person, radio) = person();
    person.open(&["Network", "Wi-Fi", "Home"]);
    assert_eq!(titles(&person), ["Connect", "Forget", "Cancel"]);
    person.open(&["Forget"]);
    assert_eq!(radio.borrow().heard, ["net Home/forget"]);
    assert_eq!(person.page().title, "Wi-Fi");
    assert_eq!(titles(&person), ["Wi-Fi", "Garden", "Search Again"]);
    person.open(&["Garden", "Cancel"]);
    assert_eq!(person.page().title, "Wi-Fi");
    assert_eq!(radio.borrow().heard.len(), 1, "that row changes nothing");
}

#[test]
fn a_program_can_ask_for_a_text() {
    let (mut person, radio) = person();
    person.open(&["Network", "Wi-Fi", "Home", "Connect"]);
    assert!(person.tv.keyboard().is_some());
    person.type_text("wrong-word");
    assert_eq!(person.tv.notice(), Some("The password is wrong."));
    assert_eq!(person.page().title, "Home");
    person.open(&["Connect"]).type_text("right-word");
    assert_eq!(person.page().title, "Wi-Fi", "the program goes back there");
    let heard = ["net Home/join=wrong-word", "net Home/join=right-word"];
    assert_eq!(radio.borrow().heard, heard);
}

#[test]
fn a_text_is_for_the_row_that_asked_for_it() {
    let (mut person, _) = person();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (program, count) = (heard.clone(), Rc::new(RefCell::new(0)));
    let rows = count.clone();
    person.programs = Box::new(move |ask| {
        if let Asked::Choose { row, .. } = &ask.order {
            program.borrow_mut().push(row.clone());
            return Some(vec![DONE.into()]);
        }
        let row = |place: i32| {
            let question = Question {
                title: "Text".into(),
                text: String::new(),
                shortest: 1,
                longest: 9,
                secret: false,
            };
            Line::new(&format!("row {place}"), "Row", Kind::Text(question))
        };
        let Asked::Page(id) = &ask.order else {
            unreachable!()
        };
        let page = Pages {
            rows: (*rows.borrow()..3).map(row).collect(),
            ..Pages::default()
        };
        Some([page.lines(id), vec![DONE.into()]].concat())
    });
    person.wait(1000).press(&[Key::Ok, Key::Down]);
    // The question for the page is on its way when the keyboard opens.
    let (tv, now) = (&mut person.tv, person.now + Duration::from_secs(1));
    tv.pass(now);
    let late = tv.asks().remove(0);
    tv.press(Key::Ok, now);
    tv.release();
    assert!(tv.keyboard().is_some());
    *count.borrow_mut() = 1;
    let lines = (person.programs)(&late);
    person.tv.hear_guest(&Reply { ask: late, lines }, now);
    person.now = now;
    assert_eq!(titles(&person).len(), 3, "the first row is gone meanwhile");
    person.type_text("a");
    assert_eq!(*heard.borrow(), ["row 1"], "it was the second one before");
}

#[test]
fn nobody_asks_the_cast_receiver_for_pages() {
    let (mut person, _) = person();
    person.press(&[Key::Exit]);
    person.tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    person.tv.change(&GOOGLE_TERMS, 1, person.now);
    // `Radio::answer` fails if somebody asks for another program than the network.
    person
        .press(&[Key::Menu])
        .open(&["System", "Apps", "Google Chromecast"]);
    let own = crate::settings::cast::ALL.map(|setting| setting.title);
    assert_eq!(titles(&person), own);
    person.wait(5000).press(&[Key::Back]);
    assert_eq!(person.row().value, Value::Page("On".into()));
}

#[test]
fn nobody_asks_a_program_that_is_switched_off() {
    let (mut person, _) = person();
    person.open(&["Network", "Network"]);
    assert_eq!(person.tv.value(&NETWORK), 0);
    assert_eq!(titles(&person), ["Network"]);
    person.programs = Box::new(|_| panic!("it does not run"));
    person.wait(5000).press(&[Key::Back]);
    assert_eq!(person.row().value, Value::Page("Off".into()));
    person.press(&[Key::Ok]);
    assert_eq!(titles(&person), ["Network"]);
}
