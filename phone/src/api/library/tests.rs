// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::api::tests::{Lab, request};
use crate::program::Failure;
use lumo_line::page::{Choice, Order, Page};
use std::{cell::RefCell, rc::Rc};
mod play;

#[derive(Default)]
struct Panel {
    ticket: Option<&'static str>,
    prompts: usize,
    jobs: Vec<Value>,
    result: Option<Value>,
    canceled: usize,
    touches: usize,
    lost: bool,
    no_ticket: bool,
    failed: bool,
}

impl Program for Rc<RefCell<Panel>> {
    fn ask(&mut self, v: &Value) -> Result<Vec<Value>, Failure> {
        let mut panel = self.borrow_mut();
        if v["order"] == "library-job" {
            assert_eq!(v["ticket"], panel.ticket.unwrap());
            if v.get("body").is_some() {
                panel.jobs.push(v.clone());
                if std::mem::take(&mut panel.lost) {
                    return Err(Failure::Silent);
                }
            }
            if std::mem::take(&mut panel.failed) {
                return Err(Failure::Refused("test transport".into()));
            }
            let result = panel
                .result
                .clone()
                .unwrap_or_else(|| json!({"STATE":"PENDING"}));
            return Ok(vec![json!({"result":result.to_string()})]);
        }
        if v["order"] == "state" {
            return crate::program::tests::Base::new("").ask(v);
        }
        assert_eq!(v["order"], "library");
        if std::mem::take(&mut panel.no_ticket) {
            return Err(Failure::Silent);
        }
        if let Some(alias) = v.get("ask") {
            assert!(tag(alias.as_str().unwrap()));
            assert_eq!(v["ticket"], panel.ticket.unwrap());
            assert!(v["name"].as_str().unwrap().chars().count() <= 32);
            panel.prompts += 1;
        }
        Ok(vec![json!({"library":panel.ticket})])
    }
    fn tell(&mut self, v: &Value) -> Result<(), Failure> {
        assert_eq!(v["order"], "library-job");
        if v["touch"] == true {
            assert_eq!(v.as_object().unwrap().len(), 4);
            self.borrow_mut().touches += 1;
            return Ok(());
        }
        assert_eq!(v.as_object().unwrap().len(), 3);
        self.borrow_mut().canceled += 1;
        Ok(())
    }
}
fn open(label: &str) -> (Lab, Rc<RefCell<Panel>>) {
    let mut lab = Lab::new(label);
    let panel = Rc::new(RefCell::new(Panel {
        ticket: Some("10"),
        ..Default::default()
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

fn list(visit: &Value, seq: u32, limit: u32) -> Value {
    json!({"VERSION":1,"VISIT":visit["VISIT"],"SEQ":seq,"OP":"LIST","REF":"ROOT","OFFSET":0,"LIMIT":limit})
}
const REF: &str = "11112222333344445555666677778888";
fn row() -> Value {
    json!({"REF":REF,"KIND":"source","NAME":"Movies","SUBTITLE":"A shelf","DURATION_MS":null,"RESUME_MS":null,"FLAGS":["LIST","SEARCH"]})
}
fn page() -> Value {
    json!({"STATE":"PAGE","ROWS":[row()],"NEXT_OFFSET":null,"LIST":"00001111222233334444555566667777"})
}
fn poll(v: &Value, n: u32) -> String {
    format!("{PATH}?VISIT={}&SEQ={n}", v["VISIT"].as_str().unwrap())
}
fn radio(lab: &mut Lab, method: &str, path: &str, data: &str) -> Value {
    let req = request(Some(lab.key()), method, path, data);
    let crate::reply::Delivery::Now(answer) =
        lab.interface.deliver_over(&req, Instant::now(), None, true)
    else {
        unreachable!()
    };
    answer.body
}

#[test]
fn the_last_answer_expires_while_status_reads_keep_the_cursor_alive_then_idle_drops_it() {
    let (mut lab, panel) = open("library-deadlines");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    panel.borrow_mut().result = Some(page());
    assert_eq!(
        lab.ask("PUT", PATH, &list(&v, 1, 20).to_string()).body["ITEM"]["STATE"],
        "PAGE"
    );
    let first = lab.interface.deadline().unwrap();
    let status = request(Some(lab.key()), "GET", PATH, "");
    let later = first - Duration::from_secs(5);
    assert_eq!(
        lab.interface.answer(&status, later).body["ITEM"]["VISIT"],
        v["VISIT"]
    );
    assert_eq!(panel.borrow().touches, 1);
    lab.interface.go_on(first);
    assert!(lab.interface.library.0[0].last.is_none());
    assert_eq!(panel.borrow().canceled, 0);
    assert_eq!(lab.interface.deadline(), Some(later + LIFE));
    lab.interface.go_on(later + LIFE);
    assert_eq!(panel.borrow().canceled, 1);
    assert!(lab.interface.deadline().is_none());
}

#[test]
fn no_dispatch_before_consent_and_no_result_after_an_interrupted_search() {
    let (mut lab, panel) = open("library-privacy");
    let v = lab.get(PATH)["ITEM"].clone();
    let first = list(&v, 1, 20);
    assert_eq!(
        lab.ask("PUT", PATH, &first.to_string()).body["ITEM"],
        status(1, ALLOW)
    );
    assert_eq!((panel.borrow().prompts, panel.borrow().jobs.len()), (0, 0));
    decision(&mut lab, Choice::Switch(true));
    let msg=json!({"VERSION":1,"VISIT":v["VISIT"],"SEQ":2,"OP":"SEARCH","REF":REF,"QUERY":"A made-up film","OFFSET":0,"LIMIT":8}).to_string();
    for _ in 0..2 {
        assert_eq!(
            lab.ask("PUT", PATH, &msg).body["ITEM"],
            status(2, "PENDING")
        );
    }
    assert_eq!(panel.borrow().jobs.len(), 1);
    assert_eq!(
        lab.ask("PUT", PATH, &list(&v, 2, 8).to_string()).body["STATUS"]["RESULT"],
        "INVALID_PARAMETER"
    );
    decision(&mut lab, Choice::Switch(false));
    panel.borrow_mut().result = Some(page());
    assert_eq!(lab.get(&poll(&v, 2))["ITEM"], status(2, ALLOW));
    assert_eq!(panel.borrow().canceled, 1);
    decision(&mut lab, Choice::Switch(true));
    assert_eq!(lab.get(&poll(&v, 2))["ITEM"], status(2, "STALE"));
}

#[test]
fn a_replacement_owns_the_result_and_the_smaller_radio_budget_also_applies_to_polls() {
    let (mut lab, panel) = open("library-budget");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    let first = list(&v, 1, 20).to_string();
    assert_eq!(
        radio(&mut lab, "PUT", PATH, &first)["STATUS"]["RESULT"],
        "INVALID_PARAMETER"
    );
    assert_eq!(
        lab.ask("PUT", PATH, &first).body["ITEM"],
        status(1, "PENDING")
    );
    assert_eq!(
        radio(&mut lab, "GET", &poll(&v, 1), "")["ITEM"],
        status(1, "UNAVAILABLE")
    );
    assert_eq!(
        radio(&mut lab, "PUT", PATH, &list(&v, 2, 8).to_string())["ITEM"],
        status(2, "PENDING")
    );
    assert_eq!(panel.borrow().jobs[1]["radio"], true);
    assert_eq!(lab.get(&poll(&v, 1))["ITEM"], status(1, "STALE"));
    panel.borrow_mut().result = Some(page());
    let good = radio(&mut lab, "GET", &poll(&v, 2), "");
    assert_eq!(good["ITEM"]["ROWS"][0], row());
    assert!(good.to_string().len() <= 4096);
    assert_eq!(lab.get(&poll(&v, 2)), good);
    // Unplugging a USB drive invalidates only its retained answer in
    // Base. A repeat cannot keep handing out disconnected media.
    panel.borrow_mut().result = Some(json!({"STATE":"STALE"}));
    assert_eq!(lab.get(&poll(&v, 2))["ITEM"], status(2, "STALE"));
    assert_eq!(panel.borrow().jobs.len(), 2);
    panel.borrow_mut().ticket = Some("11");
    assert_eq!(lab.get(&poll(&v, 2))["ITEM"], status(2, "STALE"));
}

#[test]
fn request_shapes_and_reply_fields_are_checked_in_both_directions() {
    let (mut lab, panel) = open("library-invalid");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    let good = list(&v, 1, 8);
    for (k, x) in [
        ("REF", json!("not a ref")),
        ("OFFSET", json!(5001)),
        ("LIMIT", json!(false)),
        ("LIMIT", json!(0)),
        ("LIMIT", json!(20.0)),
        ("OP", json!("UNKNOWN")),
        ("NAME", json!("x")),
    ] {
        let mut wrong = good.clone();
        wrong[k] = x;
        assert_eq!(
            lab.ask("PUT", PATH, &wrong.to_string()).body["STATUS"]["RESULT"],
            "INVALID_PARAMETER"
        );
    }
    for query in [String::new(), " ".into(), "α".repeat(129)] {
        let mut wrong = good.clone();
        wrong["OP"] = "SEARCH".into();
        wrong["REF"] = REF.into();
        wrong["QUERY"] = query.into();
        assert_eq!(
            lab.ask("PUT", PATH, &wrong.to_string()).body["STATUS"]["RESULT"],
            "INVALID_PARAMETER"
        );
    }
    assert!(panel.borrow().jobs.is_empty());
    let mut bad = page();
    bad["ROWS"][0]["HIDDEN"] = true.into();
    panel.borrow_mut().result = Some(bad);
    let result = lab.ask("PUT", PATH, &good.to_string()).body;
    assert_eq!(result["STATUS"]["RESULT"], "FAILURE");
    assert!(result.get("ITEM").is_none());
    let title = json!({"VERSION":1,"VISIT":v["VISIT"],"SEQ":2,"OP":"TITLE","REF":REF});
    panel.borrow_mut().result = Some(json!({"STATE":"TITLE","ROW":row(),"ABOUT":"α".repeat(512)}));
    assert_eq!(
        lab.ask("PUT", PATH, &title.to_string()).body["ITEM"]["STATE"],
        "TITLE"
    );
}
