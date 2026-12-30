// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;

const PAGE: &str = "title.phone-18f022112233445566778899aabbccdd";

fn choose(ticket: u64, seq: u32) -> Json {
    let mut call = poll(ticket, FIRST, seq);
    call["body"] = json!({"VERSION":1,"VISIT":FIRST,"SEQ":seq,"OP":"PLAY","LIST":SECOND,"REF":THIRD,"MODE":"START"}).to_string().into();
    call["radio"] = false.into();
    call
}

fn open_page(usb: bool) -> Json {
    let mut target = json!({"STATE":"OPEN","PAGE":PAGE,"ROW":0,"ACTION":"START"});
    if usb {
        target["USB"] = true.into();
    }
    target
}

#[test]
fn usb_removal_stales_only_drive_data_including_an_answer_in_flight() {
    let now = Instant::now();
    for kind in ["PAGE", "TITLE", "ART"] {
        let mut tv = setup(now);
        let ticket = tv.library_ticket().unwrap();
        let put = search(ticket, FIRST, 1);
        let data = json!({"STATE":kind, "USB":true});
        check(&mut tv, &put, now);
        let ask = next(&mut tv);
        finish(&mut tv, ask, &data, now);
        assert_eq!(check(&mut tv, &put, now), json!({"STATE":kind}));
        let other = search(ticket, SECOND, 1);
        check(&mut tv, &other, now);
        let ask = next(&mut tv);
        tv.player_news(ticket, News::UsbRemoved, now);
        finish(&mut tv, ask, &json!({"STATE":kind}), now);
        assert_eq!(check(&mut tv, &put, now)["STATE"], "STALE");
        assert_eq!(check(&mut tv, &other, now)["STATE"], kind);
        let put = search(ticket, FIRST, 2);
        check(&mut tv, &put, now);
        let ask = next(&mut tv);
        tv.player_news(ticket, News::UsbRemoved, now);
        finish(&mut tv, ask, &data, now);
        assert_eq!(check(&mut tv, &put, now)["STATE"], "STALE");
        assert_eq!(check(&mut tv, &other, now)["STATE"], kind);
        assert_eq!(tv.library_ticket(), Some(ticket));
    }
}

fn selected(now: Instant, usb: bool) -> (Tv, u64) {
    let mut tv = setup(now);
    let ticket = tv.library_ticket().unwrap();
    tv.presented(&scene(&tv, false));
    assert_eq!(check(&mut tv, &choose(ticket, 1), now)["STATE"], "PENDING");
    let ask = next(&mut tv);
    finish(&mut tv, ask, &open_page(usb), now);
    answer(
        &mut tv,
        PAGE,
        vec![Row::new("start", "Play", Value::Action)],
        now,
    );
    tv.presented(&scene(&tv, false));
    (tv, ticket)
}

#[test]
fn usb_removal_between_page_and_choice_leaves_a_server_launch_alone() {
    let now = Instant::now();
    for usb in [false, true] {
        let (mut tv, ticket) = selected(now, usb);
        tv.player_news(ticket, News::UsbRemoved, now);
        tv.pass(now);
        let read = poll(ticket, FIRST, 1);
        let ask = tv.ask_hub().unwrap();
        if usb {
            assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
            assert!(
                matches!(ask.order, Request::Page(id) if player::read_address(&id) == Some((ticket, ROOT)))
            );
        } else {
            assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
            assert!(matches!(ask.order, Request::Choose { row, .. } if row == "start"));
        }
        assert!(tv.asks().is_empty());
    }
}

#[test]
fn removing_a_displayed_usb_photo_forgets_the_image_and_ignores_late_art() {
    let now = Instant::now();
    let mut tv = setup(now);
    let owner = tv.player_visit().unwrap();
    let list = format!("list.phone-{SECOND}");
    tv.presented(&scene(&tv, false));
    check(&mut tv, &choose(owner, 1), now);
    let ask = next(&mut tv);
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"OPEN","PAGE":list,"ROW":0,"ACTION":"PHOTO","USB":true}),
        now,
    );
    let photo = page::Photo {
        name: "one".into(),
        number: 1,
        count: 1,
    };
    answer(
        &mut tv,
        &list,
        vec![Row::new("photo", "Photo", Value::Photo(photo))],
        now,
    );
    tv.presented(&scene(&tv, false));
    tv.pass(now);
    let name = tv.player_look(now).unwrap();
    let art = || player::art::Art {
        name: name.clone(),
        size: [2, 2],
        colors: vec![0; 12],
    };
    tv.player_art(owner, art());
    tv.pass(now);
    tv.presented(&scene(&tv, false));
    tv.pass(now);
    assert!(tv.hub_frame().unwrap().photo.is_some());
    tv.player_news(owner, News::UsbRemoved, now);
    tv.player_art(owner, art());
    assert!(tv.hub_frame().unwrap().photo.is_none());
    let p = tv.hub.as_ref().unwrap().player.as_ref().unwrap();
    assert!(p.posters.get(&name).is_none());
    assert!(
        matches!(tv.ask_hub().unwrap().order, Request::Page(id) if player::read_address(&id) == Some((owner, ROOT)))
    );
}

#[test]
fn usb_removal_during_a_recheck_preserves_the_playing_item_and_refuses_a_lost_target() {
    let now = Instant::now();
    for (current, target) in [(false, false), (false, true), (true, false)] {
        let (mut tv, owner) = selected(now, current);
        tv.pass(now);
        answer(&mut tv, PAGE, vec![leave()], now);
        assert!(tv.player_link(owner));
        tv.player_news(owner, report(State::Plays, 5, 0), now);
        tv.presented(&scene(&tv, false));
        let read = poll(owner, FIRST, 2);
        assert_eq!(check(&mut tv, &choose(owner, 2), now)["STATE"], "PENDING");
        let ask = next(&mut tv);
        tv.player_news(owner, News::UsbRemoved, now);
        assert!(tv.player_has_media() && tv.player_order().is_none());
        finish(&mut tv, ask, &open_page(target), now);
        if current || target {
            assert_eq!(
                check(&mut tv, &read, now)["STATE"],
                if current { "UNAVAILABLE" } else { "STALE" }
            );
            assert!(tv.player_order().is_none() && tv.player_has_media());
        } else {
            assert_eq!(tv.player_order(), Some(Control::Stop));
        }
    }
}
