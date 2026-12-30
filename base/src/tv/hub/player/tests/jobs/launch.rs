// SPDX-License-Identifier: GPL-2.0-or-later
use super::super::super::launch::beside;
use super::*;

const FILM: &str = "title.phone-18f022112233445566778899aabbccdd";
const LIST: &str = "list.phone-18f022112233445566778899aabbccdd";

fn play(ticket: u64, mode: &str) -> Json {
    let mut call = poll(ticket, FIRST, 1);
    call["body"] = json!({"VERSION":1,"VISIT":FIRST,"SEQ":1,"OP":"PLAY","LIST":SECOND,"REF":THIRD,"MODE":mode}).to_string().into();
    call["radio"] = false.into();
    call
}

fn request(now: Instant, page: &str, action: &str) -> (Tv, Json) {
    let mut tv = setup(now);
    tv.presented(&scene(&tv, false));
    let ticket = tv.library_ticket().unwrap();
    let put = play(
        ticket,
        if action == "RESUME" {
            "RESUME"
        } else {
            "START"
        },
    );
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    let ask = next(&mut tv);
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"OPEN","PAGE":page,"ROW":1,"ACTION":action}),
        now,
    );
    // No launch on a worker result or a duplicate submission.
    assert!(tv.asks().is_empty());
    let _ = check(&mut tv, &put, now);
    assert!(tv.asks().is_empty());
    (tv, poll(ticket, FIRST, 1))
}

#[test]
fn library_launch_cancellation_during_the_page_read_retains_original_view() {
    let now = Instant::now();
    let (mut tv, read) = request(now, FILM, "START");
    let before = tv.hub_frame().unwrap().page;
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    let ask = tv.ask_hub().unwrap();
    let cancel = json!({"order":"library-job","ticket":read["ticket"],"visit":FIRST});
    assert_eq!(check(&mut tv, &cancel, now)["STATE"], "CLOSED");
    send(&mut tv, ask, FILM, rows("start"), now);
    tv.presented(&scene(&tv, false));
    assert_eq!(check(&mut tv, &read, now)["STATE"], "STALE");
    assert_eq!(before, tv.hub_frame().unwrap().page);
    assert!(tv.asks().is_empty());
}

fn rows(id: &str) -> Vec<Row> {
    vec![leave(), Row::new(id, "A choice", Value::Action)]
}

fn show(now: Instant, page: &str, action: &str, items: Vec<Row>) -> (Tv, Json) {
    let (mut tv, read) = request(now, page, action);
    let earlier = scene(&tv, false);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    answer(&mut tv, page, items, now);
    tv.presented(&earlier);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    tv.presented(&scene(&tv, false));
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    assert!(tv.asks().is_empty());
    (tv, read)
}

#[test]
fn library_launch_uses_exact_presented_action_and_real_transport_id() {
    let now = Instant::now();
    for (page, action, id) in [(FILM, "RESUME", "resume"), (LIST, "START", "start")] {
        let (mut tv, read) = show(now, page, action, rows(id));
        let ticket = tv.player_visit().unwrap();
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        let ask = tv.ask_hub().unwrap();
        assert!(
            matches!(&ask.order, Request::Choose {page:address,row,choice:Choice::Action}
            if player::read_address(address)==Some((ticket,page)) && row==id)
        );
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        assert!(tv.asks().is_empty());
        assert!(tv.player_link(ticket));
        tv.player_news(ticket, report(State::Opening, 0, 0), now);
        send(&mut tv, ask, page, rows(id), now);
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        tv.player_news(ticket, report(State::Plays, 2, 0), now);
        let id = transport(&mut tv, now, json!({})).unwrap()["id"].clone();
        let expected = json!({"STATE":"STARTED","ID":id});
        assert_eq!(check(&mut tv, &read, now), expected);
        assert_eq!(check(&mut tv, &read, now), expected);
        assert!(tv.asks().is_empty());
        assert!(tv.unfinished.is_none());
        tv.player_news(ticket, News::Nothing(None), now);
        answer(&mut tv, page, rows("start"), now);
        press(&mut tv, Key::Back, now);
        assert!(
            matches!(tv.ask_hub().unwrap().order,Request::Page(id) if player::read_address(&id)==Some((ticket,ROOT)))
        );
    }
}

fn launch_photo(now: Instant, missing: bool) -> (Tv, Json) {
    let row = Row::new(
        "item",
        "Selected",
        Value::Photo(page::Photo {
            name: "whole1".into(),
            number: 1,
            count: 1,
        }),
    );
    let (mut tv, read) = show(now, LIST, "PHOTO", vec![leave(), row]);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    let name = tv.player_look(now).unwrap();
    let art = if missing {
        player::art::Art::none(&name)
    } else {
        player::art::Art {
            name,
            size: [2, 2],
            colors: vec![0; 12],
        }
    };
    tv.player_art(tv.player_visit().unwrap(), art);
    tv.pass(now);
    tv.presented(&scene(&tv, false));
    (tv, read)
}

#[test]
fn library_launch_opens_only_the_confirmed_photo_in_the_existing_viewer() {
    let now = Instant::now();
    let (mut tv, read) = launch_photo(now, true);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
    assert!(tv.notice().is_some());
    let (mut tv, read) = launch_photo(now, false);
    let started = json!({"STATE":"STARTED","ID":null});
    assert_eq!(check(&mut tv, &read, now), started);
    assert!(
        tv.hub
            .as_ref()
            .unwrap()
            .player
            .as_ref()
            .unwrap()
            .photo
            .is_some()
    );
    assert!(!tv.player_has_media());
    press(&mut tv, Key::Back, now);
    assert_eq!(check(&mut tv, &read, now), started);
    assert!(
        tv.hub
            .as_ref()
            .unwrap()
            .player
            .as_ref()
            .unwrap()
            .photo
            .is_none()
    );
}

#[test]
fn library_launch_cannot_activate_after_cancel_lock_focus_or_source_change() {
    let now = Instant::now();
    for (i, expected) in [
        "STALE",
        "CLOSED",
        "UNAVAILABLE",
        "STALE",
        "UNAVAILABLE",
        "STALE",
    ]
    .iter()
    .enumerate()
    {
        let (mut tv, read) = show(now, FILM, "START", rows("start"));
        let ticket = tv.library_ticket().unwrap();
        match i {
            0 => {
                check(
                    &mut tv,
                    &json!({"order":"library-job","ticket":ticket.to_string(),"visit":FIRST}),
                    now,
                );
            }
            1 => {
                tv.set_pin(Some("4711")).unwrap();
                tv.settings.lock_app("player", true);
            }
            2 => {
                press(&mut tv, Key::Up, now);
                press(&mut tv, Key::Down, now);
                tv.presented(&scene(&tv, false));
            }
            3 => tv.player_news(ticket, News::LibraryChanged, now),
            4 => press(&mut tv, Key::Menu, now),
            _ => {
                check(&mut tv, &search(ticket, FIRST, 2), now);
                next(&mut tv);
            }
        }
        assert_eq!(check(&mut tv, &read, now)["STATE"], *expected);
        assert!(tv.ask_hub().is_none() && !tv.player_has_media());
    }
}

#[test]
fn library_launch_rejects_unbound_pages_wrong_rows_and_unconfirmed_playback() {
    let now = Instant::now();
    for (page, action) in [("settings", "START"), (FILM, "PHOTO"), (FILM, "OTHER")] {
        let (mut tv, read) = request(now, page, action);
        assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
        assert!(tv.asks().is_empty());
    }
    let (mut tv, read) = request(now, FILM, "START");
    check(&mut tv, &read, now);
    answer(&mut tv, FILM, rows("logout"), now);
    tv.presented(&scene(&tv, false));
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
    assert!(tv.asks().is_empty());

    let (mut tv, ticket) = playing(now);
    tv.found(vec![
        &HUB,
        &NETWORK,
        &PLAYER,
        &crate::settings::general::PHONE_CONTROL,
    ]);
    tv.player_news(ticket, report(State::Opening, 0, 0), now);
    assert_eq!(
        check(&mut tv, &play(ticket, "START"), now)["STATE"],
        "UNAVAILABLE"
    );
    assert!(tv.asks().is_empty());
}

#[test]
fn library_launch_rejects_open_on_reads_and_art_over_bluetooth() {
    let now = Instant::now();
    let mut tv = setup(now);
    let ticket = tv.library_ticket().unwrap();
    let mut call = poll(ticket, FIRST, 1);
    call["body"] = json!({"VERSION":1,"VISIT":FIRST,"SEQ":1,"OP":"ART","REF":SECOND})
        .to_string()
        .into();
    call["radio"] = true.into();
    assert!(tv.answer(&call.to_string(), now).0[0].contains("failed"));
    assert!(tv.asks().is_empty());
    call["radio"] = false.into();
    assert_eq!(check(&mut tv, &call, now)["STATE"], "PENDING");
    let ask = next(&mut tv);
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"OPEN","PAGE":FILM,"ROW":1,"ACTION":"START"}),
        now,
    );
    assert_eq!(
        check(&mut tv, &poll(ticket, FIRST, 1), now),
        json!({"STATE":"UNAVAILABLE"})
    );
    assert!(tv.asks().is_empty());
}

#[test]
fn library_launch_has_one_start_even_if_the_first_answer_is_lost() {
    let now = Instant::now();
    let mut tv = setup(now);
    let owner = tv.player_visit().unwrap();
    tv.player_news(owner, News::LibraryChanged, now);
    tv.presented(&scene(&tv, false));
    let ticket = tv.library_ticket().unwrap();
    assert_ne!(owner, ticket);
    tv.press(Key::Mute, now);
    let sound = (tv.volume(), tv.muted());
    let put = play(ticket, "START");
    let read = poll(ticket, FIRST, 1);
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    let ask = next(&mut tv);
    assert!(
        matches!(&ask.order, Request::Page(id) if id.starts_with(&format!("library {owner} 0 ")))
    );
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"OPEN","PAGE":LIST,"ROW":0,"ACTION":"START"}),
        now,
    );
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    let [ask]: [Ask; 1] = tv.asks().try_into().unwrap();
    send(
        &mut tv,
        ask,
        LIST,
        vec![Row::new("start", "Play song", Value::Action)],
        now,
    );
    tv.presented(&scene(&tv, false));
    for wrong in [
        poll(ticket, SECOND, 1),
        poll(ticket, FIRST, 2),
        poll(owner, FIRST, 1),
    ] {
        assert_eq!(check(&mut tv, &wrong, now)["STATE"], "STALE");
        assert!(tv.asks().is_empty());
    }
    // The activation poll was delivered, but its reply was lost.
    drop(tv.answer(&read.to_string(), now));
    let [action]: [Ask; 1] = tv.asks().try_into().unwrap();
    assert!(
        matches!(&action.order, Request::Choose {page,row,choice:Choice::Action}
        if row=="start" && player::read_address(page)==Some((owner,LIST)))
    );
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    assert!(tv.asks().is_empty());
    send(&mut tv, action, LIST, vec![leave()], now);
    assert!(!tv.player_link(ticket));
    assert!(tv.player_link(owner));
    let News::Film(mut song) = report(State::Plays, 1, 0) else {
        panic!()
    };
    song.kind = player::Content::Song;
    song.item = 4;
    tv.player_news(owner, News::Film(song), now);
    let started = json!({"STATE":"STARTED","ID":format!("{owner}.1.4")});
    assert_eq!(check(&mut tv, &read, now), started);
    assert_eq!(check(&mut tv, &put, now), started);
    assert_eq!(
        transport(&mut tv, now, json!({})).unwrap()["id"],
        started["ID"]
    );
    assert_eq!((tv.volume(), tv.muted()), sound);
    assert!(tv.asks().is_empty());
}

#[test]
fn library_launch_prompt_or_expired_operation_blocks_activation_even_with_a_live_cursor() {
    let now = Instant::now();
    for cover in ["pairing", "pin", "library", "expired"] {
        let (mut tv, read) = show(now, FILM, "START", rows("start"));
        let t = tv.library_ticket().unwrap();
        let mut poll_at = now;
        match cover {
            "pairing" => {
                tv.answer(r#"{"order":"pin","pin":"1234"}"#, now);
                assert!(tv.pin().is_some());
            }
            "pin" => {
                tv.set_pin(Some("4711")).unwrap();
                tv.ask_for_pin(crate::tv::Goal::Locks, now);
            }
            "library" => assert!(tv.ask_library(SECOND, "Another phone", now)),
            _ => {
                for i in 1..=6 {
                    poll_at = now + Duration::from_secs(i * 5);
                    let touch = json!({"order":"library-job","ticket":t.to_string(),"visit":FIRST,"touch":true});
                    assert_eq!(check(&mut tv, &touch, poll_at)["STATE"], "READY");
                    assert!(tv.asks().is_empty());
                }
            }
        }
        let outcome = check(&mut tv, &read, poll_at);
        assert_eq!(
            outcome["STATE"],
            if cover == "expired" {
                "STALE"
            } else {
                "UNAVAILABLE"
            }
        );
        assert!(tv.asks().is_empty() && !tv.player_has_media());
    }
}

#[test]
fn library_launch_refuses_ambiguous_actions_and_unrelated_adjacent_photo_groups() {
    let now = Instant::now();
    let (mut tv, read) = request(now, FILM, "START");
    check(&mut tv, &read, now);
    let action = Row::new("start", "Start", Value::Action);
    answer(&mut tv, FILM, vec![action.clone(), action], now);
    tv.presented(&scene(&tv, false));
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
    assert!(tv.asks().is_empty());
    assert!(beside(LIST, &format!("{LIST}.1")));
    assert!(beside(&format!("{LIST}.2"), &format!("{LIST}.1")));
    for other in [
        format!("{LIST}.01"),
        format!("list.phone-{SECOND}.2"),
        "settings".into(),
    ] {
        assert!(!beside(LIST, &other));
    }
}

fn replace(now: Instant) -> (Tv, u64, Ask) {
    let (mut tv, owner) = playing(now);
    tv.found(vec![
        &HUB,
        &NETWORK,
        &PLAYER,
        &crate::settings::general::PHONE_CONTROL,
    ]);
    assert_eq!(
        check(&mut tv, &play(owner, "START"), now)["STATE"],
        "PENDING"
    );
    let ask = next(&mut tv);
    assert!(tv.player_order().is_none());
    (tv, owner, ask)
}

#[test]
fn library_launch_replaces_playing_and_paused_films_after_back_saves_the_latest_position() {
    let now = Instant::now();
    for paused in [false, true] {
        let (mut tv, owner, ask) = replace(now);
        let id = transport(&mut tv, now, json!({})).unwrap()["id"].clone();
        let mut taken = 1;
        assert!(
            transport(
                &mut tv,
                now,
                json!({"action":"seek","id":id,"position_ms":41000})
            )
            .is_some()
        );
        assert_eq!(
            tv.player_order(),
            Some(Control::Seek(Duration::from_secs(41)))
        );
        tv.player_news(owner, report(State::Plays, 41, taken), now);
        if paused {
            press(&mut tv, Key::Pause, now);
            assert_eq!(tv.player_order(), Some(Control::Pause));
            taken += 1;
            tv.player_news(owner, report(State::Paused, 41, taken), now);
        }
        finish(
            &mut tv,
            ask,
            &json!({"STATE":"OPEN","PAGE":LIST,"ROW":0,"ACTION":"START"}),
            now,
        );
        assert_eq!(
            transport(&mut tv, now, json!({})).unwrap()["position_ms"],
            41000
        );
        assert!(tv.player_order().is_none());
        let read = poll(owner, FIRST, 1);
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        assert_eq!(tv.player_order(), Some(Control::Stop));
        taken += 1;
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        assert!(tv.player_order().is_none() && tv.asks().is_empty());
        tv.player_news(owner, News::Nothing(None), now);
        tv.film(false);
        let old = tv.ask_hub().unwrap();
        assert!(
            matches!(&old.order,Request::Page(id) if player::read_address(id)==Some((owner,"title.0")))
        );
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        send(&mut tv, old, "title.0", rows("resume"), now);
        tv.presented(&scene(&tv, false));
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        answer(
            &mut tv,
            LIST,
            vec![Row::new("start", "Play song", Value::Action)],
            now,
        );
        tv.presented(&scene(&tv, false));
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        let action = tv.ask_hub().unwrap();
        assert!(matches!(&action.order,Request::Choose {row,..} if row=="start"));
        send(&mut tv, action, LIST, vec![leave()], now);
        assert!(tv.player_link(owner));
        let News::Film(mut song) = report(State::Plays, 0, taken) else {
            panic!()
        };
        song.kind = player::Content::Song;
        tv.player_news(owner, News::Film(song), now);
        let started = json!({"STATE":"STARTED","ID":format!("{owner}.2.1")});
        assert_eq!(check(&mut tv, &read, now), started);
        assert_eq!(check(&mut tv, &play(owner, "START"), now), started);
        assert!(tv.player_order().is_none() && tv.asks().is_empty());
    }
}

#[test]
fn library_launch_stale_or_refused_requests_leave_the_film_playing() {
    let now = Instant::now();
    for state in ["STALE", "UNAVAILABLE"] {
        let (mut tv, owner, ask) = replace(now);
        let before = transport(&mut tv, now, json!({})).unwrap();
        finish(&mut tv, ask, &json!({"STATE":state}), now);
        assert_eq!(check(&mut tv, &poll(owner, FIRST, 1), now)["STATE"], state);
        assert_eq!(transport(&mut tv, now, json!({})).unwrap(), before);
        assert!(tv.player_order().is_none() && tv.asks().is_empty());
    }
}

#[test]
fn library_launch_failed_stop_cannot_start_the_replacement() {
    let now = Instant::now();
    let (mut tv, owner, ask) = replace(now);
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"OPEN","PAGE":LIST,"ROW":0,"ACTION":"START"}),
        now,
    );
    let read = poll(owner, FIRST, 1);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    assert_eq!(tv.player_order(), Some(Control::Stop));
    tv.player_news(owner, News::Nothing(Some("Failed".into())), now);
    assert_eq!(tv.notice(), Some("Failed"));
    answer(&mut tv, "title.0", rows("resume"), now);
    tv.presented(&scene(&tv, false));
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
    assert!(tv.player_order().is_none() && tv.asks().is_empty());
}

#[test]
fn library_launch_retains_owner_on_phone_title_reload_or_photo_back() {
    let now = Instant::now();
    for photo in [false, true] {
        let (mut tv, first) = if photo {
            launch_photo(now, false)
        } else {
            let (mut tv, read) = show(now, FILM, "START", rows("start"));
            assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
            answer(&mut tv, FILM, vec![leave()], now);
            let owner = tv.player_visit().unwrap();
            assert!(tv.player_link(owner));
            tv.player_news(owner, report(State::Plays, 4, 0), now);
            tv.film(true);
            tv.pass(now);
            tv.presented(&scene(&tv, false));
            (tv, read)
        };
        assert_eq!(check(&mut tv, &first, now)["STATE"], "STARTED");
        let owner = tv.player_visit().unwrap();
        let ticket = tv.library_ticket().unwrap();
        let read = poll(ticket, FIRST, 2);
        let mut put = read.clone();
        put["body"]=json!({"VERSION":1,"VISIT":FIRST,"SEQ":2,"OP":"PLAY","LIST":THIRD,"REF":SECOND,"MODE":"START"}).to_string().into();
        put["radio"] = true.into();
        assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
        let ask = next(&mut tv);
        let page = format!("title.phone-{SECOND}");
        finish(
            &mut tv,
            ask,
            &json!({"STATE":"OPEN","PAGE":page,"ROW":0,"ACTION":"START"}),
            now,
        );
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        if photo {
            assert!(tv.player_order().is_none());
            assert!(tv.hub_frame().unwrap().photo.is_none());
        } else {
            assert_eq!(tv.player_order(), Some(Control::Stop));
            tv.player_news(owner, News::Nothing(None), now);
            tv.film(false);
            answer(&mut tv, FILM, vec![leave()], now);
        }
        tv.presented(&scene(&tv, false));
        assert_eq!(tv.player_visit(), Some(owner));
        assert_eq!(tv.library_ticket(), Some(ticket));
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        assert!(
            matches!(tv.ask_hub().unwrap().order,Request::Page(id) if player::read_address(&id)==Some((owner,page.as_str())))
        );
    }
}

#[test]
fn library_launch_failed_new_open_is_unavailable_with_the_usual_message() {
    let now = Instant::now();
    let (mut tv, read) = show(now, FILM, "START", rows("start"));
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    answer(&mut tv, FILM, vec![leave()], now);
    let owner = tv.player_visit().unwrap();
    assert!(tv.player_link(owner));
    tv.player_news(owner, report(State::Opening, 0, 0), now);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    tv.player_news(owner, News::Nothing(Some("Could not open".into())), now);
    assert_eq!(tv.notice(), Some("Could not open"));
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
    answer(&mut tv, FILM, vec![leave()], now);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
    assert!(tv.player_order().is_none() && tv.asks().is_empty());
}
