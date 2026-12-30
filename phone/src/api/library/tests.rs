// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::api::tests::{Lab, request};
use crate::program::Failure;
use lumo_line::page::{Choice, Order, Page};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Panel {
    ticket: Option<&'static str>,
    prompts: usize,
}

impl Program for Rc<RefCell<Panel>> {
    fn ask(&mut self, v: &Value) -> Result<Vec<Value>, Failure> {
        assert_eq!(v["order"], "library");
        let mut panel = self.borrow_mut();
        if let Some(alias) = v.get("ask") {
            assert!(tag(alias.as_str().unwrap()));
            assert_eq!(v["ticket"], panel.ticket.unwrap());
            assert!(v["name"].as_str().unwrap().chars().count() <= 32);
            panel.prompts += 1;
        }
        Ok(vec![json!({"library":panel.ticket})])
    }
    fn tell(&mut self, _: &Value) -> Result<(), Failure> {
        unreachable!()
    }
}
fn open(label: &str) -> (Lab, Rc<RefCell<Panel>>) {
    let mut lab = Lab::new(label);
    let panel = Rc::new(RefCell::new(Panel {
        ticket: Some("10"),
        prompts: 0,
    }));
    lab.interface.base = Box::new(panel.clone());
    (lab, panel)
}
fn decision(lab: &mut Lab, choice: Choice) {
    let alias = lab.interface.phones.find(lab.key()).unwrap().alias();
    let page = if choice == Choice::Action {
        "library-refuse"
    } else {
        "library"
    };
    let line = Order::Choose {
        page: page.into(),
        row: alias,
        choice,
    }
    .line();
    assert_eq!(lab.interface.page(&line), [r#"{"done":"choose"}"#]);
}
fn question(v: &Value, n: u32) -> String {
    json!({"VERSION":1,"VISIT":v["VISIT"],"SEQ":n,"OP":"ASK"}).to_string()
}

#[test]
fn only_controllers_during_an_open_player_visit() {
    let mut lab = Lab::new("library-control");
    let assistant = lab.interface.phones.add_assistant("a", "A").unwrap();
    assert!(lab.interface.phones.allow("a", true).unwrap());
    for who in [None, Some(assistant.as_str()), Some("no")] {
        for method in ["GET", "PUT"] {
            let response = lab.ask_with(who, method, PATH, "{}");
            assert_eq!(response.code, 403);
            assert_eq!(response.body["STATUS"]["RESULT"], "REQUIRES_PAIRING");
        }
    }
    assert!(lab.base.borrow().orders.is_empty());
    assert_eq!(lab.get(PATH)["ITEM"], json!({"VERSION":1,"STATE":"CLOSED"}));
    assert_eq!(lab.base.borrow().orders, [json!({"order":"library"})]);
    let named = lab
        .interface
        .phones
        .add("ha", &format!("\n{}\u{202e}", "a".repeat(60)))
        .unwrap();
    lab.interface.phones.add("cli", "Client").unwrap();
    let lines = lab.interface.page(&Order::Page("library".into()).line());
    let page = Page::read(&lines, "library").unwrap();
    assert_eq!(page.rows.len(), 3);
    assert!(
        page.rows
            .iter()
            .all(|r| r.value == lumo_line::page::Value::Switch(false))
    );
    assert_eq!(page.rows[1].title, "a".repeat(32));
    assert!(!lines.concat().contains(&named));
}

#[test]
fn a_phone_cannot_answer_or_force_redisplay_and_off_cuts_the_visit() {
    let (mut lab, panel) = open("library-ask");
    let access = lab.get(PATH)["ITEM"].clone();
    assert_eq!(access["STATE"], ALLOW);
    assert_eq!(access["NEXT"], 1);
    let handle = access["VISIT"].as_str().unwrap();
    let first = question(&access, 1);
    for extra in [r#","ALLOW":true"#, r#","OP":"ASK""#, r#","value":"yes""#] {
        let bad = format!("{}{extra}}}", first.strip_suffix('}').unwrap());
        assert_eq!(
            lab.ask("PUT", PATH, &bad).body["STATUS"]["RESULT"],
            "INVALID_PARAMETER"
        );
    }
    assert_eq!(panel.borrow().prompts, 0);
    for _ in 0..2 {
        assert_eq!(lab.ask("PUT", PATH, &first).body["ITEM"], status(1, ALLOW));
    }
    assert_eq!(
        lab.get(&format!("{PATH}?VISIT={handle}&SEQ=1"))["ITEM"],
        status(1, ALLOW)
    );
    assert_eq!(panel.borrow().prompts, 1);
    decision(&mut lab, Choice::Action);
    lab.ask("PUT", PATH, &question(&access, 2));
    decision(&mut lab, Choice::Action);
    lab.ask("PUT", PATH, &question(&access, 3));
    assert_eq!(panel.borrow().prompts, 2);
    decision(&mut lab, Choice::Switch(true));
    assert_eq!(lab.get(PATH)["ITEM"]["STATE"], "READY");
    assert_eq!(
        lab.ask("PUT", PATH, &question(&access, 4)).body["ITEM"],
        status(4, "READY")
    );
    decision(&mut lab, Choice::Switch(false));
    let now = lab.get(PATH)["ITEM"].clone();
    assert_eq!(now["STATE"], ALLOW);
    assert_ne!(now["VISIT"], handle);
    assert_eq!(
        lab.ask("PUT", PATH, &question(&access, 5)).body["ITEM"],
        status(5, "STALE")
    );
    lab.ask("PUT", PATH, &question(&now, 1));
    assert_eq!(panel.borrow().prompts, 3);
    panel.borrow_mut().ticket = None;
    assert_eq!(
        lab.ask("PUT", PATH, &question(&now, 2)).body["ITEM"],
        status(2, "CLOSED")
    );
}

#[test]
fn visits_are_bound_to_controller_and_player_and_expire() {
    let (mut lab, panel) = open("library-two");
    let a = lab.get(PATH)["ITEM"].clone();
    let second = lab.interface.phones.add("p", "P").unwrap();
    let third = lab.interface.phones.add("t", "T").unwrap();
    let b = lab.ask_with(Some(&second), "GET", PATH, "").body["ITEM"].clone();
    assert_ne!(a["VISIT"], b["VISIT"]);
    assert_eq!(
        lab.ask_with(Some(&second), "PUT", PATH, &question(&a, 1))
            .body["ITEM"],
        status(1, "STALE")
    );
    assert_eq!(
        lab.ask_with(Some(&third), "GET", PATH, "").body["STATUS"]["RESULT"],
        "BUSY"
    );
    assert_eq!(panel.borrow().prompts, 0);
    panel.borrow_mut().ticket = Some("11");
    assert_eq!(
        lab.ask("PUT", PATH, &question(&a, 1)).body["ITEM"],
        status(1, "STALE")
    );
    let c = lab.get(PATH)["ITEM"].clone();
    assert_ne!(a["VISIT"], c["VISIT"]);
    let req = request(Some(lab.key()), "GET", PATH, "");
    let v = lab.interface.answer(&req, Instant::now() + LIFE);
    assert_ne!(v.body["ITEM"]["VISIT"], c["VISIT"]);
}
