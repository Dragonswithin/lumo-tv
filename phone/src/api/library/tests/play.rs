// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;

fn play(v: &Value, n: u32) -> Value {
    json!({"VERSION":1,"VISIT":v["VISIT"],"SEQ":n,"OP":"PLAY","LIST":page()["LIST"],"REF":REF,"MODE":"START"})
}

fn art(v: &Value, n: u32) -> String {
    json!({"VERSION":1,"VISIT":v["VISIT"],"SEQ":n,"OP":"ART","REF":REF}).to_string()
}

#[test]
fn one_start_after_the_acknowledgment_is_lost_even_when_a_duplicate_uses_bluetooth() {
    let (mut lab, panel) = open("play-ack");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    panel.borrow_mut().lost = true;
    let body = play(&v, 1).to_string();
    let first = lab.ask("PUT", PATH, &body).body;
    assert_eq!(first["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(first["ITEM"], status(1, "PENDING"));
    assert_eq!(
        radio(&mut lab, "PUT", PATH, &body)["ITEM"],
        status(1, "PENDING")
    );
    for replacement in [
        play(&v, 2).to_string(),
        list(&v, 2, 8).to_string(),
        art(&v, 2),
        question(&v, 2),
    ] {
        assert_eq!(
            lab.ask("PUT", PATH, &replacement).body["STATUS"]["RESULT"],
            "BUSY"
        );
    }
    let mut conflict = play(&v, 1);
    conflict["MODE"] = "RESUME".into();
    assert_eq!(
        lab.ask("PUT", PATH, &conflict.to_string()).body["STATUS"]["RESULT"],
        "INVALID_PARAMETER"
    );
    panel.borrow_mut().result = Some(json!({"STATE":"STARTED","ID":"17.8.4"}));
    let answer = lab.get(&poll(&v, 1))["ITEM"].clone();
    assert_eq!(
        answer,
        json!({"VERSION":1,"SEQ":1,"STATE":"STARTED","ID":"17.8.4"})
    );
    panel.borrow_mut().result = None;
    assert_eq!(lab.ask("PUT", PATH, &body).body["ITEM"], answer);
    assert_eq!(panel.borrow().jobs.len(), 1);
    panel.borrow_mut().result = Some(json!({"STATE":"STARTED","ID":null}));
    assert_eq!(
        radio(&mut lab, "PUT", PATH, &play(&v, 2).to_string())["ITEM"],
        json!({"VERSION":1,"SEQ":2,"STATE":"STARTED","ID":null})
    );
}

#[test]
fn require_known_mode_list_and_no_private_player_data_in_replies() {
    let (mut lab, panel) = open("play-format");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    for (key, wrong) in [
        ("LIST", json!("ROOT")),
        ("MODE", json!("REPLACE")),
        ("REF", json!("x")),
        ("INPUT", json!("1")),
    ] {
        let mut req = play(&v, 1);
        req[key] = wrong;
        assert_eq!(
            lab.ask("PUT", PATH, &req.to_string()).body["STATUS"]["RESULT"],
            "INVALID_PARAMETER"
        );
    }
    assert!(panel.borrow().jobs.is_empty());
    for bad in [
        json!({"STATE":"OPEN","PAGE":"private","ROW":0,"ACTION":"START"}),
        json!({"STATE":"STARTED","ID":"1.2.3","ROW":{}}),
        json!({"STATE":"STARTED","ID":"film"}),
        json!({"STATE":"STARTED"}),
    ] {
        panel.borrow_mut().result = Some(bad);
        let reply = lab.ask("PUT", PATH, &play(&v, 1).to_string()).body;
        assert_eq!(reply["STATUS"]["RESULT"], "FAILURE");
        assert!(reply.get("ITEM").is_none());
    }
    assert_eq!(panel.borrow().jobs.len(), 1);
}

#[test]
fn wifi_art_only_even_after_a_pending_result_and_after_revocation() {
    let (mut lab, panel) = open("art-budget");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    assert_eq!(
        radio(&mut lab, "PUT", PATH, &art(&v, 1))["ITEM"],
        status(1, "UNAVAILABLE")
    );
    assert!(panel.borrow().jobs.is_empty());
    let req = art(&v, 2);
    assert_eq!(
        lab.ask("PUT", PATH, &req).body["ITEM"],
        status(2, "PENDING")
    );
    let bytes = format!("/9j/{}", "AAAB".repeat(8191));
    panel.borrow_mut().result = Some(json!({"STATE":"ART","JPEG":bytes}));
    assert_eq!(
        radio(&mut lab, "GET", &poll(&v, 2), "")["ITEM"],
        status(2, "UNAVAILABLE")
    );
    let reply = lab.get(&poll(&v, 2));
    assert_eq!(reply["ITEM"]["JPEG"], bytes);
    assert!(reply.to_string().len() <= 34 * 1024);
    assert_eq!(
        radio(&mut lab, "PUT", PATH, &req)["ITEM"],
        status(2, "UNAVAILABLE")
    );
    panel.borrow_mut().result = None;
    lab.ask("PUT", PATH, &art(&v, 3));
    decision(&mut lab, Choice::Switch(false));
    panel.borrow_mut().result = Some(json!({"STATE":"ART","JPEG":bytes}));
    assert_eq!(lab.get(&poll(&v, 3))["ITEM"], status(3, ALLOW));
    assert_eq!(panel.borrow().canceled, 1);
}

#[test]
fn art_cannot_contain_unbounded_text_or_noncanonical_padding() {
    let (mut lab, panel) = open("art-malformed");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    for bad in [
        "/9j/AB==".into(),
        "/9j/ABA!".into(),
        "file:///".into(),
        "/9j/".repeat(8193),
    ] {
        panel.borrow_mut().result = Some(json!({"STATE":"ART","JPEG":bad}));
        let reply = lab.ask("PUT", PATH, &art(&v, 1)).body;
        assert_eq!(reply["STATUS"]["RESULT"], "FAILURE");
        assert!(reply.get("ITEM").is_none());
    }
    assert_eq!(panel.borrow().jobs.len(), 1);
}

#[test]
fn a_definite_busy_finishes_the_sequence_but_does_not_block_a_new_selection() {
    let (mut lab, panel) = open("play-busy");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    panel.borrow_mut().result = Some(json!({"STATE":"BUSY"}));
    let play1 = play(&v, 1).to_string();
    for _ in 0..2 {
        let answer = lab.ask("PUT", PATH, &play1).body;
        assert_eq!(answer["STATUS"]["RESULT"], "SUCCESS");
        assert_eq!(answer["ITEM"], status(1, "BUSY"));
        panel.borrow_mut().result = None;
        assert_eq!(lab.get(&poll(&v, 1))["ITEM"], status(1, "BUSY"));
    }
    assert_eq!(panel.borrow().jobs.len(), 1);
    panel.borrow_mut().result = None;
    assert_eq!(
        lab.ask("PUT", PATH, &play(&v, 2).to_string()).body["ITEM"],
        status(2, "PENDING")
    );
    panel.borrow_mut().result = Some(json!({"STATE":"STARTED","ID":"17.8.4"}));
    // Reconnect directly to the next operation without polling sequence two.
    assert_eq!(
        lab.ask("PUT", PATH, &play(&v, 3).to_string()).body["ITEM"]["STATE"],
        "STARTED"
    );
    assert_eq!(panel.borrow().jobs.len(), 3);
}

#[test]
fn removing_the_controller_cancels_an_accepted_play_without_waiting_for_a_poll() {
    let (mut lab, panel) = open("play-unpair");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    assert_eq!(
        lab.ask("PUT", PATH, &play(&v, 1).to_string()).body["ITEM"],
        status(1, "PENDING")
    );
    let folder = "/menu_native/dynamic/tv_settings/system/mobile_devices";
    let hash = lab.get(folder)["ITEMS"][1]["HASHVAL"].clone();
    let body = json!({"REQUEST":"ACTION", "HASHVAL":hash, "VALUE":"phone-1"});
    let reply = lab.ask(
        "PUT",
        &format!("{folder}/delete_paired_device"),
        &body.to_string(),
    );
    assert_eq!(reply.body["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(panel.borrow().canceled, 1);
}

#[test]
fn lost_library_replies_are_pending_until_a_poll_resolves_the_reserved_sequence() {
    let (mut lab, panel) = open("reserved");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    for (at, op) in ["LIST", "SEARCH", "TITLE", "ART", "PLAY"]
        .iter()
        .enumerate()
    {
        let seq = at as u32 + 1;
        let mut body = json!({"VERSION":1,"VISIT":v["VISIT"],"SEQ":seq,"OP":op,"REF":REF});
        match *op {
            "SEARCH" | "LIST" => {
                body["OFFSET"] = 0.into();
                body["LIMIT"] = 8.into();
                if *op == "SEARCH" {
                    body["QUERY"] = "jetty".into();
                }
            }
            "PLAY" => body = play(&v, seq),
            _ => {}
        }
        panel.borrow_mut().lost = true;
        let first = lab.ask("PUT", PATH, &body.to_string()).body;
        assert_eq!(first["STATUS"]["RESULT"], "SUCCESS");
        assert_eq!(first["ITEM"], status(seq, "PENDING"));
        panel.borrow_mut().failed = true;
        assert_eq!(lab.get(&poll(&v, seq))["ITEM"], status(seq, "PENDING"));
        panel.borrow_mut().no_ticket = true;
        assert_eq!(lab.get(&poll(&v, seq))["ITEM"], status(seq, "PENDING"));
        panel.borrow_mut().result = Some(json!({"STATE":"BUSY"}));
        let refused = lab.get(&poll(&v, seq));
        assert_eq!(refused["STATUS"]["RESULT"], "SUCCESS");
        assert_eq!(refused["ITEM"], status(seq, "BUSY"));
        panel.borrow_mut().result = None;
        assert_eq!(lab.get(&poll(&v, seq))["ITEM"], status(seq, "BUSY"));
        assert_eq!(panel.borrow().jobs.len(), at + 1);
    }
}

#[test]
fn a_busy_error_does_not_consume_a_sequence_or_start_a_second_job() {
    let (mut lab, panel) = open("not-accepted");
    decision(&mut lab, Choice::Switch(true));
    let v = lab.get(PATH)["ITEM"].clone();
    assert_eq!(
        lab.ask("PUT", PATH, &play(&v, 1).to_string()).body["ITEM"],
        status(1, "PENDING")
    );
    let refused = lab.ask("PUT", PATH, &play(&v, 2).to_string()).body;
    assert_eq!(refused["STATUS"]["RESULT"], "BUSY");
    assert!(refused.get("ITEM").is_none());
    assert_eq!(lab.get(&poll(&v, 2))["ITEM"], status(2, "STALE"));
    assert_eq!(lab.get(PATH)["ITEM"]["NEXT"], 2);
    assert_eq!(panel.borrow().jobs.len(), 1);
}
