// SPDX-License-Identifier: GPL-2.0-or-later
use super::super::super::launch::beside;
use super::*;

const FILM: &str = "title.phone-18f022112233445566778899aabbccdd";
const LIST: &str = "list.phone-18f022112233445566778899aabbccdd";

fn play(ticket: u64, mode: &str) -> Json {
    play_from(ticket, FIRST, mode)
}

fn play_from(ticket: u64, visit: &str, mode: &str) -> Json {
    let mut call = poll(ticket, visit, 1);
    call["body"] = json!({"VERSION":1,"VISIT":visit,"SEQ":1,"OP":"PLAY","LIST":SECOND,"REF":THIRD,"MODE":mode}).to_string().into();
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
    (tv, poll(ticket, FIRST, 1))
}

#[test]
fn library_launch_cancellation_during_the_page_read_retains_original_view() {
    let now = Instant::now();
    let (mut tv, read) = request(now, FILM, "START");
    let before = tv.hub_frame().unwrap().page;
    let ask = tv.ask_hub().unwrap();
    let cancel = json!({"order":"library-job","ticket":read["ticket"],"visit":FIRST});
    assert_eq!(check(&mut tv, &cancel, now)["STATE"], "CLOSED");
    send(&mut tv, ask, FILM, rows("start"), now);
    tv.presented(&scene(&tv, false));
    tv.pass(now);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "STALE");
    assert_eq!(before, tv.hub_frame().unwrap().page);
    assert!(tv.asks().is_empty());
}

fn rows(id: &str) -> Vec<Row> {
    vec![leave(), Row::new(id, "A choice", Value::Action)]
}

// The requested page has arrived but the screen has acknowledged only
// the older frame. Neither a stale frame nor a poll may choose a row.
fn arrive(now: Instant, page: &str, action: &str, items: Vec<Row>) -> (Tv, Json) {
    let (mut tv, read) = request(now, page, action);
    let earlier = scene(&tv, false);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    answer(&mut tv, page, items, now);
    tv.presented(&earlier);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    assert!(tv.asks().is_empty());
    (tv, read)
}

fn show(now: Instant, page: &str, action: &str, items: Vec<Row>) -> (Tv, Json) {
    let (mut tv, read) = arrive(now, page, action, items);
    tv.presented(&scene(&tv, false));
    tv.pass(now);
    (tv, read)
}

#[test]
fn library_launch_without_poll_starts_once_after_the_put_connection_closes() {
    let now = Instant::now();
    let mut tv = setup(now);
    tv.presented(&scene(&tv, false));
    let owner = tv.player_visit().unwrap();
    let ticket = tv.library_ticket().unwrap();
    let put = play(ticket, "START");
    // The authorized PUT got through. Its caller disconnected before
    // reading the reply and sends no more requests until playback.
    drop(tv.answer(&put.to_string(), now));
    let ask = next(&mut tv);
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"OPEN","PAGE":FILM,"ROW":1,"ACTION":"START"}),
        now,
    );
    let [page]: [Ask; 1] = tv.asks().try_into().unwrap();
    assert!(
        matches!(&page.order, Request::Page(id) if player::read_address(id)==Some((owner, FILM)))
    );
    send(&mut tv, page, FILM, rows("start"), now);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    assert!(tv.asks().is_empty() && tv.player_order().is_none());
    let frame = scene(&tv, false);
    tv.presented(&frame);
    tv.presented(&frame);
    tv.pass(now);
    let [action]: [Ask; 1] = tv.asks().try_into().unwrap();
    assert!(
        matches!(&action.order, Request::Choose {page,row,choice:Choice::Action}
        if player::read_address(page)==Some((owner,FILM)) && row=="start")
    );
    send(&mut tv, action, FILM, rows("start"), now);
    assert!(tv.player_link(owner));
    tv.player_news(owner, report(State::Opening, 0, 0), now);
    tv.player_news(owner, report(State::Plays, 1, 0), now);
    tv.pass(now);
    assert!(tv.asks().is_empty() && tv.player_order().is_none());
    let started = json!({"STATE":"STARTED","ID":format!("{owner}.1.1")});
    assert_eq!(check(&mut tv, &poll(ticket, FIRST, 1), now), started);
    assert_eq!(check(&mut tv, &put, now), started);
    assert!(tv.asks().is_empty() && tv.player_order().is_none());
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

fn photo_request(now: Instant) -> (Tv, Json) {
    let row = Row::new(
        "item",
        "Selected",
        Value::Photo(page::Photo {
            name: "whole1".into(),
            number: 1,
            count: 1,
        }),
    );
    show(now, LIST, "PHOTO", vec![leave(), row])
}

fn launch_photo(now: Instant, missing: bool) -> (Tv, Json) {
    let (mut tv, read) = photo_request(now);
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
    let before = scene(&tv, false);
    tv.player_art(tv.player_visit().unwrap(), art);
    tv.pass(now);
    if !missing {
        tv.presented(&before);
        tv.pass(now);
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    }
    tv.presented(&scene(&tv, false));
    tv.pass(now);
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
        let (mut tv, read) = arrive(now, FILM, "START", rows("start"));
        let ticket = tv.library_ticket().unwrap();
        tv.presented(&scene(&tv, false));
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
                tv.press(Key::Up, now);
                tv.release();
                tv.press(Key::Down, now);
                tv.release();
            }
            3 => tv.player_news(ticket, News::LibraryChanged, now),
            4 => {
                tv.press(Key::Menu, now);
            }
            _ => {
                check(&mut tv, &search(ticket, FIRST, 2), now);
                next(&mut tv);
            }
        }
        tv.presented(&scene(&tv, false));
        tv.pass(now);
        assert_eq!(check(&mut tv, &read, now)["STATE"], *expected);
        assert!(tv.ask_hub().is_none() && !tv.player_has_media());
    }
}

#[test]
fn library_launch_rejects_unbound_pages_and_wrong_rows() {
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
    tv.pass(now);
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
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
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    let second = play_from(ticket, SECOND, "START");
    assert_eq!(check(&mut tv, &second, now)["STATE"], "BUSY");
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    assert!(tv.asks().is_empty());
    assert!(
        matches!(&ask.order, Request::Page(id) if id.starts_with(&format!("library {owner} 0 ")))
    );
    finish(
        &mut tv,
        ask,
        &json!({"STATE":"OPEN","PAGE":LIST,"ROW":0,"ACTION":"START"}),
        now,
    );
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
    let [ask]: [Ask; 1] = tv.asks().try_into().unwrap();
    assert_eq!(check(&mut tv, &second, now)["STATE"], "BUSY");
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
    // Polling after presentation still does not advance the launch.
    // A duplicate PUT and a lost poll reply cannot choose the row.
    drop(tv.answer(&read.to_string(), now));
    assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
    assert!(tv.asks().is_empty());
    tv.pass(now);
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
fn library_launch_prompts_block_activation() {
    let now = Instant::now();
    for cover in ["pairing", "pin", "library"] {
        let (mut tv, read) = arrive(now, FILM, "START", rows("start"));
        tv.presented(&scene(&tv, false));
        match cover {
            "pairing" => {
                tv.answer(r#"{"order":"pin","pin":"1234"}"#, now);
                assert!(tv.pin().is_some());
            }
            "pin" => {
                tv.set_pin(Some("4711")).unwrap();
                tv.ask_for_pin(crate::tv::Goal::Locks, now);
            }
            _ => assert!(tv.ask_library(SECOND, "Another phone", now)),
        }
        tv.pass(now);
        assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
        assert!(tv.asks().is_empty() && !tv.player_has_media());
    }
}

#[test]
fn library_launch_queued_ok_cancels_without_choosing_the_new_row() {
    let now = Instant::now();
    let (mut tv, read) = arrive(now, FILM, "START", rows("start"));
    tv.presented(&scene(&tv, false));
    tv.physical_press(Key::Ok, now);
    tv.release();
    tv.pass(now);
    assert!(tv.asks().is_empty() && !tv.player_has_media());
    assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
}

#[test]
fn library_launch_deadline_after_choose_prevents_late_playback() {
    let now = Instant::now();
    let end = now + Duration::from_secs(10);
    for opening in [false, true] {
        let (mut tv, read) = show(now, FILM, "START", rows("start"));
        let owner = tv.player_visit().unwrap();
        answer(&mut tv, FILM, rows("start"), now);
        if opening {
            assert!(tv.player_link(owner));
            tv.player_news(owner, report(State::Opening, 0, 0), now);
        }
        tv.pass(end);
        assert_eq!(check(&mut tv, &read, end)["STATE"], "UNAVAILABLE");
        if opening {
            assert_eq!(tv.player_order(), Some(Control::Stop));
        } else {
            assert!(!tv.player_link(owner));
        }
        assert!(tv.player_order().is_none());
    }
}

#[test]
fn library_launch_deadline_after_photo_open_restores_the_list() {
    let now = Instant::now();
    let (mut tv, read) = photo_request(now);
    let end = now + Duration::from_secs(10);
    tv.pass(end);
    assert_eq!(check(&mut tv, &read, end)["STATE"], "UNAVAILABLE");
    let visit = tv.hub.as_ref().unwrap().player.as_ref().unwrap();
    assert!(visit.photo.is_none());
    assert_eq!(visit.name, LIST);
    assert!(tv.asks().is_empty() && !tv.player_has_media());
}

#[test]
fn library_launch_deadline_is_ten_seconds_even_with_a_live_cursor() {
    let now = Instant::now();
    let (mut tv, read) = arrive(now, FILM, "START", rows("start"));
    let ticket = tv.library_ticket().unwrap();
    let touch =
        json!({"order":"library-job","ticket":ticket.to_string(),"visit":FIRST,"touch":true});
    let end = now + Duration::from_secs(10);
    let before = end - Duration::from_millis(1);
    tv.pass(before);
    assert_eq!(check(&mut tv, &touch, before)["STATE"], "READY");
    assert_eq!(check(&mut tv, &read, before)["STATE"], "PENDING");
    assert_eq!(
        check(&mut tv, &play(ticket, "START"), before)["STATE"],
        "PENDING"
    );
    assert!(tv.next().is_some_and(|next| next <= end));
    tv.presented(&scene(&tv, false));
    tv.pass(end);
    assert_eq!(check(&mut tv, &read, end)["STATE"], "UNAVAILABLE");
    assert_eq!(
        check(&mut tv, &play(ticket, "START"), end)["STATE"],
        "UNAVAILABLE"
    );
    for i in 3..=6 {
        let at = now + Duration::from_secs(i * 5);
        assert_eq!(check(&mut tv, &touch, at)["STATE"], "READY");
        tv.pass(at);
        assert!(tv.asks().is_empty() && !tv.player_has_media());
    }
    assert_eq!(
        check(&mut tv, &read, now + Duration::from_secs(30))["STATE"],
        "STALE"
    );
}

#[test]
fn library_launch_refuses_ambiguous_actions_and_unrelated_adjacent_photo_groups() {
    let now = Instant::now();
    let (mut tv, read) = request(now, FILM, "START");
    check(&mut tv, &read, now);
    let action = Row::new("start", "Start", Value::Action);
    answer(&mut tv, FILM, vec![action.clone(), action], now);
    tv.presented(&scene(&tv, false));
    tv.pass(now);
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

fn watch(now: Instant) -> (Tv, u64) {
    let (mut tv, owner) = playing(now);
    tv.found(vec![
        &HUB,
        &NETWORK,
        &PLAYER,
        &crate::settings::general::PHONE_CONTROL,
    ]);
    (tv, owner)
}

fn replace(now: Instant) -> (Tv, u64, Ask) {
    let (mut tv, owner) = watch(now);
    assert_eq!(
        check(&mut tv, &play(owner, "START"), now)["STATE"],
        "PENDING"
    );
    let ask = next(&mut tv);
    assert!(tv.player_order().is_none());
    (tv, owner, ask)
}

#[test]
fn library_launch_is_busy_while_opening_seeking_or_changing_items() {
    let now = Instant::now();
    for state in [State::Opening, State::Waits] {
        let (mut tv, owner) = watch(now);
        tv.player_news(owner, report(state, 20, 0), now);
        assert_eq!(check(&mut tv, &play(owner, "START"), now)["STATE"], "BUSY");
        assert!(tv.asks().is_empty() && tv.player_order().is_none());
    }
    for (key, order) in [
        (Key::Right, Control::Seek(Duration::from_secs(30))),
        (Key::Pause, Control::Pause),
        (Key::Back, Control::Stop),
    ] {
        let (mut tv, owner) = watch(now);
        press(&mut tv, key, now);
        let put = play(owner, "START");
        assert_eq!(check(&mut tv, &put, now)["STATE"], "BUSY");
        assert_eq!(tv.player_order(), Some(order));
        // Already sent but still awaiting the matching report.
        assert_eq!(check(&mut tv, &put, now)["STATE"], "BUSY");
        assert!(tv.asks().is_empty() && tv.player_order().is_none());
    }
}

#[test]
fn library_launch_volume_and_mute_keep_the_draw_and_opening_media_live() {
    let now = Instant::now();
    let (mut tv, read) = arrive(now, FILM, "START", rows("start"));
    let owner = tv.player_visit().unwrap();
    let level = tv.volume();
    tv.presented(&scene(&tv, false));
    tv.physical_press(Key::Louder, now);
    tv.release();
    assert_eq!(tv.volume(), level + 1);
    tv.answer(r#"{"order":"press","key":"quieter"}"#, now);
    assert_eq!(tv.volume(), level);
    let at = lumo_line::controller_time().unwrap();
    let mute = format!(r#"{{"order":"press","key":"mute","controller_at":"{at}"}}"#);
    tv.answer(&mute, now);
    assert!(tv.muted());
    tv.pass(now);
    let [choice]: [Ask; 1] = tv.asks().try_into().unwrap();
    assert!(matches!(&choice.order, Request::Choose { row, .. } if row == "start"));
    send(&mut tv, choice, FILM, rows("start"), now);
    assert!(tv.player_link(owner));
    tv.player_news(owner, report(State::Opening, 0, 0), now);
    let mut then = now;
    for (name, after) in [("louder", level + 2), ("quieter", level)] {
        let hold = format!(r#"{{"order":"hold","key":"{name}"}}"#);
        tv.answer(&hold, then);
        assert_eq!(tv.volume(), level + 1);
        then += crate::tv::FIRST_REPEAT;
        tv.answer(&hold, then);
        tv.pass(then);
        assert_eq!(tv.volume(), after);
        tv.answer(&format!(r#"{{"order":"release","key":"{name}"}}"#), then);
        assert!(tv.asks().is_empty() && tv.player_order().is_none());
    }
    assert!(!tv.muted());
    tv.physical_press(Key::Mute, then);
    tv.release();
    tv.player_news(owner, report(State::Plays, 1, 0), then);
    assert_eq!(check(&mut tv, &read, then)["STATE"], "STARTED");
    assert_eq!((tv.volume(), tv.muted()), (level, true));
    assert!(tv.asks().is_empty() && tv.player_order().is_none());
}

#[test]
fn library_launch_rear_volume_buttons_used_as_arrows_still_cancel() {
    let now = Instant::now();
    for button in [Button::Louder, Button::Quieter] {
        let (mut tv, read) = arrive(now, FILM, "START", rows("start"));
        let level = tv.volume();
        tv.presented(&scene(&tv, false));
        tv.physical_press(Key::Button(button), now);
        tv.release();
        assert_eq!(check(&mut tv, &read, now)["STATE"], "UNAVAILABLE");
        tv.pass(now);
        assert_eq!(tv.volume(), level);
        assert!(tv.asks().is_empty() && !tv.player_has_media());
    }
}

#[test]
fn library_launch_a_key_or_expiry_before_the_reply_preserves_the_running_film() {
    let now = Instant::now();
    for expired in [false, true] {
        let (mut tv, owner, ask) = replace(now);
        let then = if expired {
            now + Duration::from_secs(10)
        } else {
            tv.physical_press(Key::Info, now);
            tv.release();
            now
        };
        tv.player_news(owner, report(State::Plays, 30, 0), then);
        tv.pass(then);
        finish(
            &mut tv,
            ask,
            &json!({"STATE":"OPEN","PAGE":FILM,"ROW":1,"ACTION":"START"}),
            then,
        );
        assert!(tv.player_order().is_none() && tv.asks().is_empty());
        assert_eq!(
            transport(&mut tv, then, json!({})).unwrap()["state"],
            "plays"
        );
        assert_eq!(
            check(&mut tv, &poll(owner, FIRST, 1), then)["STATE"],
            "UNAVAILABLE"
        );
    }
}

#[test]
fn library_launch_revoke_or_remote_key_after_back_prevents_the_choice() {
    let now = Instant::now();
    for revoke in [false, true] {
        let (mut tv, owner, ask) = replace(now);
        finish(
            &mut tv,
            ask,
            &json!({"STATE":"OPEN","PAGE":FILM,"ROW":1,"ACTION":"START"}),
            now,
        );
        let put = play(owner, "START");
        let read = poll(owner, FIRST, 1);
        assert_eq!(tv.player_order(), Some(Control::Stop));
        assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        assert!(tv.player_order().is_none() && tv.asks().is_empty());
        tv.player_news(owner, News::Nothing(None), now);
        tv.film(false);
        answer(&mut tv, "title.0", rows("resume"), now);
        tv.presented(&scene(&tv, false));
        assert_eq!(check(&mut tv, &read, now)["STATE"], "PENDING");
        assert!(tv.asks().is_empty());
        tv.pass(now);
        answer(&mut tv, FILM, rows("start"), now);
        tv.presented(&scene(&tv, false));
        let expected = if revoke {
            let cancel = json!({"order":"library-job","ticket":owner.to_string(),"visit":FIRST});
            assert_eq!(check(&mut tv, &cancel, now)["STATE"], "CLOSED");
            "STALE"
        } else {
            // Info leaves both focus and the page untouched. It still
            // supersedes a pending launch, even after the frame arrives.
            let at = lumo_line::controller_time().unwrap();
            let line = format!(r#"{{"order":"press","key":"info","controller_at":"{at}"}}"#);
            assert_eq!(tv.answer(&line, now).0, [r#"{"done":"press"}"#]);
            assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
            "UNAVAILABLE"
        };
        tv.pass(now);
        tv.presented(&scene(&tv, false));
        tv.pass(now);
        assert_eq!(check(&mut tv, &read, now)["STATE"], expected);
        assert!(tv.player_order().is_none() && tv.asks().is_empty() && !tv.player_has_media());
    }
}

#[test]
fn library_launch_without_poll_replaces_playing_and_paused_films_with_one_stop_and_reload() {
    let now = Instant::now();
    for paused in [false, true] {
        let (mut tv, owner) = watch(now);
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
        let put = play(owner, "START");
        assert_eq!(check(&mut tv, &put, now)["STATE"], "PENDING");
        let ask = next(&mut tv);
        // The film may advance during Player's live recheck.
        if !paused {
            tv.player_news(owner, report(State::Plays, 42, taken), now);
        }
        let player = tv.hub.as_ref().unwrap().player.as_ref().unwrap();
        assert_eq!(
            player.movie.film().unwrap().position,
            Duration::from_secs(if paused { 41 } else { 42 })
        );
        assert!(tv.player_order().is_none());
        finish(
            &mut tv,
            ask,
            &json!({"STATE":"OPEN","PAGE":LIST,"ROW":0,"ACTION":"START"}),
            now,
        );
        // Base sends the ordinary Back/Stop exactly once. Player saves
        // before reloading the old page, then the replacement may open.
        assert_eq!(tv.player_order(), Some(Control::Stop));
        taken += 1;
        tv.pass(now);
        assert!(tv.player_order().is_none() && tv.asks().is_empty());
        tv.player_news(owner, News::Nothing(None), now);
        tv.film(false);
        let [old]: [Ask; 1] = tv.asks().try_into().unwrap();
        assert!(
            matches!(&old.order,Request::Page(id) if player::read_address(id)==Some((owner,"title.0")))
        );
        send(&mut tv, old, "title.0", rows("resume"), now);
        assert!(tv.asks().is_empty() && tv.player_order().is_none());
        tv.presented(&scene(&tv, false));
        tv.pass(now);
        let [page]: [Ask; 1] = tv.asks().try_into().unwrap();
        assert!(
            matches!(&page.order,Request::Page(id) if player::read_address(id)==Some((owner, LIST)))
        );
        send(
            &mut tv,
            page,
            LIST,
            vec![Row::new("start", "Play song", Value::Action)],
            now,
        );
        assert!(tv.asks().is_empty() && tv.player_order().is_none());
        tv.presented(&scene(&tv, false));
        tv.pass(now);
        let [action]: [Ask; 1] = tv.asks().try_into().unwrap();
        assert!(
            matches!(&action.order, Request::Choose {page,row,choice:Choice::Action}
            if player::read_address(page)==Some((owner,LIST)) && row=="start")
        );
        send(&mut tv, action, LIST, vec![leave()], now);
        assert!(tv.player_link(owner));
        let News::Film(mut song) = report(State::Plays, 0, taken) else {
            panic!()
        };
        song.kind = player::Content::Song;
        tv.player_news(owner, News::Film(song), now);
        assert!(tv.player_order().is_none() && tv.asks().is_empty());
        let started = json!({"STATE":"STARTED","ID":format!("{owner}.2.1")});
        assert_eq!(check(&mut tv, &poll(owner, FIRST, 1), now), started);
        assert_eq!(check(&mut tv, &put, now), started);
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
    tv.pass(now);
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
        tv.pass(now);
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
