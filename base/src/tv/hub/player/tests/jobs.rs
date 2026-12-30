// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use lumo_line::player::News;
use serde_json::{Value as Json, json};

mod cursors;
mod launch;
mod usb;

const FIRST: &str = "00112233445566778899aabbccddeeff";
const SECOND: &str = "ffeeddccbbaa99887766554433221100";
const THIRD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn setup(now: Instant) -> Tv {
    let mut tv = open(now);
    tv.found(vec![
        &HUB,
        &NETWORK,
        &PLAYER,
        &crate::settings::general::PHONE_CONTROL,
    ]);
    answer(&mut tv, "home", vec![leave()], now);
    tv
}

fn poll(ticket: u64, visit: &str, seq: u32) -> Json {
    json!({"order":"library-job","ticket":ticket.to_string(),"visit":visit,"seq":seq})
}

fn search(ticket: u64, visit: &str, seq: u32) -> Json {
    let mut call = poll(ticket, visit, seq);
    call["body"] = json!({
        "VERSION":1, "VISIT": visit, "SEQ": seq, "OP":"SEARCH", "QUERY":"a private request",
        "REF":THIRD,"OFFSET":0,"LIMIT":8
    })
    .to_string()
    .into();
    call["radio"] = true.into();
    call
}

fn check(tv: &mut Tv, call: &Json, now: Instant) -> Json {
    let (lines, effect) = tv.answer(&call.to_string(), now);
    assert!(effect.is_none());
    let [line, end] = lines.as_slice() else {
        panic!("missing answer")
    };
    assert_eq!(end, r#"{"done":"library-job"}"#);
    let result: Json = serde_json::from_str(line).unwrap();
    serde_json::from_str(result["result"].as_str().unwrap()).unwrap()
}

fn next(tv: &mut Tv) -> Ask {
    let mut messages = tv.asks();
    assert_eq!(messages.len(), 1);
    assert!(tv.asks().is_empty());
    let ask = messages.pop().unwrap();
    assert!(ask.library_job());
    ask
}

fn finish(tv: &mut Tv, ask: Ask, body: &Json, now: Instant) {
    let lines = Some(ask.order.answer(Ok(vec![body.to_string()])));
    let reply = Reply { ask, lines };
    assert!(!format!("{reply:?}").contains("private"));
    tv.hear_guest(&reply, now);
}

#[test]
fn library_job_matches_the_request_and_does_not_touch_the_display() {
    let now = Instant::now();
    let mut tv = setup(now);
    let ticket = tv.library_ticket().unwrap();
    let before = tv.hub_frame().unwrap();
    let put = search(ticket, FIRST, 1);
    let read = poll(ticket, FIRST, 1);
    assert!(!crate::tv::only_asks(&put.to_string()));
    assert!(!crate::tv::only_asks(&read.to_string()));
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    let ask = next(&mut tv);
    let Request::Page(id) = &ask.order else {
        panic!()
    };
    assert_eq!(
        id,
        &format!("library {ticket} 1 {}", put["body"].as_str().unwrap())
    );
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    assert!(tv.asks().is_empty());
    let answer = json!({"STATE":"READY","ITEMS":[{"TITLE":"a private reply"}]});
    finish(&mut tv, ask, &answer, now);
    assert_eq!(check(&mut tv, &read, now), answer);
    assert_eq!(check(&mut tv, &put, now), answer);
    assert!(!format!("{tv:?}").contains("a private"));
    assert!(tv.asks().is_empty());
    assert_eq!(before.page, tv.hub_frame().unwrap().page);
    assert_eq!(before.ticket, tv.hub_frame().unwrap().ticket);
    let end = now + Duration::from_secs(30);
    assert!(tv.next().is_some_and(|d| d <= end));
    tv.pass(end);
    assert_eq!(check(&mut tv, &read, end)["STATE"], "STALE");
}

#[test]
fn library_job_replaces_pending_and_drains_canceled_results() {
    let now = Instant::now();
    let mut tv = setup(now);
    let t = tv.library_ticket().unwrap();
    let pending = |tv: &mut Tv, v, n| {
        assert_eq!(check(tv, &search(t, v, n), now)["STATE"], "PENDING");
    };
    pending(&mut tv, FIRST, 1);
    let old = next(&mut tv);
    pending(&mut tv, FIRST, 2);
    pending(&mut tv, SECOND, 1);
    pending(&mut tv, FIRST, 3);
    assert!(tv.asks().is_empty());
    assert_eq!(check(&mut tv, &search(t, THIRD, 1), now)["STATE"], "BUSY");
    finish(&mut tv, old, &json!({"STATE":"READY"}), now);
    assert_eq!(check(&mut tv, &poll(t, FIRST, 1), now)["STATE"], "STALE");
    assert_eq!(check(&mut tv, &poll(t, FIRST, 2), now)["STATE"], "STALE");
    assert_eq!(check(&mut tv, &poll(t, FIRST, 3), now)["STATE"], "PENDING");
    let cancel = json!({"order":"library-job","ticket":t.to_string(),"visit":SECOND});
    let running = next(&mut tv);
    assert_eq!(check(&mut tv, &cancel, now)["STATE"], "CLOSED");
    finish(&mut tv, running, &json!({"STATE":"READY"}), now);
    assert_eq!(check(&mut tv, &poll(t, SECOND, 1), now)["STATE"], "STALE");
    let ask = next(&mut tv);
    tv.hear_guest(&Reply { ask, lines: None }, now);
    assert_eq!(
        check(&mut tv, &poll(t, FIRST, 3), now)["STATE"],
        "UNAVAILABLE"
    );
    pending(&mut tv, THIRD, 1);
}

#[test]
fn library_job_dies_on_a_changed_source_lock_or_standby() {
    let now = Instant::now();
    let mut tv = setup(now);
    let t = tv.library_ticket().unwrap();
    let player = tv.player_visit().unwrap();
    check(&mut tv, &search(t, FIRST, 1), now);
    let ask = next(&mut tv);
    tv.player_news(player + 1, News::LibraryChanged, now);
    assert_eq!(tv.library_ticket(), Some(t));
    tv.player_news(player, News::LibraryChanged, now);
    let changed = tv.library_ticket().unwrap();
    assert_ne!(t, changed);
    assert_eq!(tv.player_visit(), Some(player));
    finish(&mut tv, ask, &json!({"STATE":"READY"}), now);
    assert_eq!(check(&mut tv, &poll(t, FIRST, 1), now)["STATE"], "STALE");
    check(&mut tv, &search(changed, SECOND, 1), now);
    let ask = next(&mut tv);
    assert!(
        matches!(&ask.order, Request::Page(id) if id.starts_with(&format!("library {player} 1 ")))
    );
    tv.set_pin(Some("4711")).unwrap();
    tv.settings.lock_app("player", true);
    finish(&mut tv, ask, &json!({"STATE":"READY"}), now);
    let read = poll(changed, SECOND, 1);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "CLOSED");
    tv.settings.lock_app("player", false);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "STALE");
    tv.press(Key::Off, now);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "CLOSED");
}

#[test]
fn library_job_rejects_mismatched_and_unapproved_operations() {
    let now = Instant::now();
    let mut tv = setup(now);
    let t = tv.library_ticket().unwrap();
    let bad = |tv: &mut Tv, call: Json| {
        let (lines, _) = tv.answer(&call.to_string(), now);
        assert!(lines.len() == 1 && lines[0].starts_with(r#"{"failed":"library-job""#));
        assert!(tv.asks().is_empty());
    };
    for (field, value) in [
        ("visit", json!(FIRST.to_uppercase())),
        ("ticket", json!(format!("0{t}"))),
        ("seq", json!(2)),
        ("seq", json!(0)),
        ("seq", json!(4294967296u64)),
        ("radio", json!(1)),
        ("other", json!("no")),
        ("visit", json!(SECOND)),
    ] {
        let mut call = search(t, FIRST, 1);
        call[field] = value;
        bad(&mut tv, call);
    }
    for op in ["ASK", "PLAY", "ART", "choose"] {
        let mut call = search(t, FIRST, 1);
        call["body"] = json!({"VERSION":1,"VISIT":FIRST,"SEQ":1,"OP":op})
            .to_string()
            .into();
        bad(&mut tv, call);
    }
    let mut put = search(t, FIRST, 1);
    put["body"] = json!({"VERSION":1,"VISIT":FIRST,"SEQ":1,"OP":"SEARCH","QUERY":"x".repeat(4096)})
        .to_string()
        .into();
    bad(&mut tv, put);
    let mut put = search(t, FIRST, 1);
    put["body"] = put["body"]
        .as_str()
        .unwrap()
        .replacen('{', r#"{"OP":"PLAY","#, 1)
        .into();
    bad(&mut tv, put);
    check(&mut tv, &search(t, FIRST, u32::MAX), now);
    let ask = next(&mut tv);
    finish(&mut tv, ask, &json!({"STATE":"READY","SEQ":1}), now);
    assert_eq!(
        check(&mut tv, &poll(t, FIRST, u32::MAX), now)["STATE"],
        "UNAVAILABLE"
    );
}

#[test]
fn library_job_caps_the_escaped_result_and_discards_completed_cancellations() {
    let now = Instant::now();
    let mut tv = setup(now);
    let ticket = tv.library_ticket().unwrap();
    for (seq, op) in [(1, "LIST"), (2, "TITLE")] {
        let mut put = poll(ticket, FIRST, seq);
        put["radio"] = false.into();
        let mut body = json!({"VERSION":1,"SEQ":seq,"VISIT":FIRST,"OP":op,"REF":THIRD});
        if op == "LIST" {
            body["REF"] = "ROOT".into();
            body["OFFSET"] = 0.into();
            body["LIMIT"] = 20.into();
        }
        put["body"] = body.to_string().into();
        assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
        let ask = next(&mut tv);
        assert!(
            matches!(&ask.order, Request::Page(id) if id.starts_with(&format!("library {ticket} 0 ")))
        );
        let item = json!({"STATE":"READY","TEXT":"\"".repeat(18000)});
        assert!(item.to_string().len() < 65536);
        finish(&mut tv, ask, &item, now);
        let read = poll(ticket, FIRST, seq);
        assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
        let cancel = json!({"order":"library-job","ticket":ticket.to_string(),"visit":FIRST});
        assert_eq!(check(&mut tv, &cancel, now)["STATE"], "CLOSED");
        assert_eq!(check(&mut tv, &read, now)["STATE"], "STALE");
    }
}

#[test]
fn library_job_is_not_a_guest_menu_page_or_a_choice() {
    let now = Instant::now();
    let mut tv = setup(now);
    let ticket = tv.library_ticket().unwrap();
    let put = search(ticket, FIRST, 1);
    let id = format!("library {ticket} 1 {}", put["body"].as_str().unwrap());
    let page = tv.guests_mut().number(&PLAYER, &id, now);
    tv.guests_mut().want(&[page], now);
    tv.guests_mut().choose(page, "any".into(), Choice::Action);
    assert!(tv.asks().is_empty());
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    let ask = next(&mut tv);
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"READY","TITLE":"private reply"}),
        now,
    );
    assert!(tv.guests().page(page).is_none());
    for order in ["state", "screen", "focus", "library", "transport"] {
        let (lines, _) = tv.answer(&json!({"order":order}).to_string(), now);
        assert!(
            !lines
                .iter()
                .any(|s| s.contains("private") || s.contains(FIRST))
        );
    }
}
