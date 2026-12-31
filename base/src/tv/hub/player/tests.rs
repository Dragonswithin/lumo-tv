// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::guest::Ask;
use crate::screen::scene;
use crate::settings::{
    Settings,
    general::{HUB, NETWORK},
};
use lumo_line::page::{self, Question};
mod info;
mod jobs;
mod library;
mod photos;
mod posters;
mod skip;
mod songs;
mod unfinished;

pub(super) fn apps(now: Instant, locked: bool) -> Tv {
    let mut tv = Tv::new(Settings::default(), now);
    tv.found(vec![&HUB, &NETWORK, &PLAYER]);
    tv.select_hub(now);
    if locked {
        tv.set_pin(Some("4711")).unwrap();
        tv.settings.lock_app("player", true);
    }
    tv.hub = Some(Box::new(super::super::Visit {
        page: Page {
            title: "Apps".into(),
            ..Page::default()
        },
        name: "apps".into(),
        read_web: true,
        focus: Some(0),
        ..Default::default()
    }));
    tv.web_offers(None);
    assert_eq!(tv.hub.as_ref().unwrap().row().unwrap().id, LINK);
    tv
}

pub(super) fn press(tv: &mut Tv, key: Key, now: Instant) {
    tv.presented(&scene(tv, false));
    tv.press(key, now);
    tv.release();
}

pub(super) fn open(now: Instant) -> Tv {
    let mut tv = apps(now, false);
    press(&mut tv, Key::Ok, now);
    let ticket = tv.player_visit().unwrap();
    assert!(tv.ask_hub().is_none());
    tv.player_ready(ticket, now);
    tv
}

fn send(tv: &mut Tv, ask: Ask, page: &str, rows: Vec<Row>, now: Instant) {
    send_page(tv, ask, page, rows, "", now)
}

fn send_page(tv: &mut Tv, ask: Ask, page: &str, rows: Vec<Row>, summary: &str, now: Instant) {
    assert!(ask.part == &PLAYER);
    let address = match &ask.order {
        Request::Page(id) | Request::Choose { page: id, .. } => id,
    };
    let (_, name) = player::read_address(address).unwrap();
    let mut lines = Page {
        title: page.into(),
        summary: summary.into(),
        rows,
        ..Page::default()
    }
    .lines(address);
    if page != name {
        lines.push(page::go(page));
    }
    let lines = Some(ask.order.answer(Ok(lines)));
    tv.hear_guest(&Reply { ask, lines }, now);
}

pub(super) fn answer(tv: &mut Tv, page: &str, rows: Vec<Row>, now: Instant) {
    let ask = tv.ask_hub().expect("a request for Player");
    send(tv, ask, page, rows, now);
}

pub(super) fn links() -> Vec<Row> {
    (0..18)
        .map(|i| {
            Row::new(
                &format!("item{i}"),
                "A film",
                Value::Page {
                    id: format!("title.{i}"),
                    summary: String::new(),
                },
            )
        })
        .collect()
}

fn leave() -> Row {
    Row::new("back", "Back", Value::Leave)
}

#[test]
fn foreground_player_requires_presentation_and_hides_private_pages() {
    let now = Instant::now();
    let mut tv = apps(now, true);
    assert_eq!(tv.foreground(), None);
    tv.presented(&scene(&tv, false));
    assert_eq!(tv.foreground().as_deref(), Some("lumohub"));
    assert!(tv.pointer_available());
    press(&mut tv, Key::Ok, now);
    assert_eq!(tv.foreground(), None);
    let mut tv = open(now);
    assert_eq!(tv.foreground(), None);
    answer(&mut tv, ROOT, vec![leave()], now);
    assert_eq!(tv.foreground(), None);
    tv.presented(&scene(&tv, false));
    assert_eq!(tv.foreground().as_deref(), Some("lumoplayer"));
    assert!(!tv.pointer_available());
    press(&mut tv, Key::Menu, now);
    assert_eq!(tv.foreground(), None);
    tv.hub_running(false, now);
    assert_ne!(tv.foreground().as_deref(), Some("lumoplayer"));
}

#[test]
fn a_pin_precedes_the_connection_and_standby_ends_it() {
    let now = Instant::now();
    let mut tv = apps(now, true);
    press(&mut tv, Key::Ok, now);
    assert!(tv.player_visit().is_none() && tv.keyboard().unwrap().is_pin());
    tv.answer(r#"{"order":"type","text":"4711"}"#, now);
    press(&mut tv, Key::Ok, now);
    assert!(tv.player_visit().is_some());
    press(&mut tv, Key::Power, now);
    assert!(tv.player_visit().is_none() && tv.is_asleep());
}

#[test]
fn shelves_return_to_the_same_row_and_sign_out_clears_the_stack() {
    let now = Instant::now();
    let mut tv = open(now);
    answer(&mut tv, ROOT, links(), now);
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Ok, now);
    let query = tv.ask_hub().unwrap();
    assert!(matches!(&query.order,Request::Page(a) if a.ends_with("/title.8")));
    send(&mut tv, query, "title.8", vec![leave()], now);
    press(&mut tv, Key::Back, now);
    answer(&mut tv, ROOT, links(), now);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(8));
    press(&mut tv, Key::Ok, now);
    answer(
        &mut tv,
        "title.8",
        vec![Row::new("confirm", "Sign Out", Value::Action)],
        now,
    );
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, ROOT, vec![leave()], now);
    press(&mut tv, Key::Back, now);
    let page = tv.hub_frame().unwrap();
    assert_eq!((page.page.title.as_str(), page.focus), ("Apps", Some(0)));
    assert!(tv.player_visit().is_none());
}

#[test]
fn text_cancel_phone_entry_and_polling_stop_after_a_code() {
    let now = Instant::now();
    let mut tv = open(now);
    let question = Question {
        title: "Search".into(),
        text: String::new(),
        secret: false,
        shortest: 1,
        longest: 64,
    };
    answer(
        &mut tv,
        ROOT,
        vec![Row::new("search", "Search", Value::Text(question))],
        now,
    );
    press(&mut tv, Key::Ok, now);
    assert!(tv.keyboard().is_some());
    press(&mut tv, Key::Back, now);
    assert!(tv.keyboard().is_none() && tv.ask_hub().is_none());
    press(&mut tv, Key::Ok, now);
    tv.answer(r#"{"order":"type","text":"birds"}"#, now);
    press(&mut tv, Key::Ok, now);
    let ask = tv.ask_hub().unwrap();
    assert!(
        matches!(&ask.order,Request::Choose{row,choice:Choice::Text(text),..} if row=="search" && text=="birds")
    );
    send(
        &mut tv,
        ask,
        ROOT,
        vec![Row::new("code", "Code", Value::Fact("000000".into()))],
        now,
    );
    tv.pass(now + Duration::from_secs(1));
    assert!(tv.ask_hub().is_none());
    let then = now + LOGIN;
    tv.pass(then);
    answer(
        &mut tv,
        ROOT,
        vec![Row::new("refresh", "Opening", Value::Action)],
        then,
    );
    tv.pass(then);
    answer(&mut tv, ROOT, links(), then);
    tv.pass(then + LOGIN);
    assert!(tv.ask_hub().is_none());
    assert!(
        !tv.answer(r#"{"order":"screen"}"#, then)
            .0
            .concat()
            .contains("000000")
    );
}

#[test]
fn general_screen_reads_do_not_browse_a_player_visit() {
    let now = Instant::now();
    let mut tv = open(now);
    let code = "998811";
    answer(
        &mut tv,
        ROOT,
        vec![Row::new("code", "Code", Value::Fact(code.into()))],
        now,
    );
    assert!(
        !tv.answer(r#"{"order":"screen"}"#, now)
            .0
            .concat()
            .contains(code)
    );

    // The TV still has the real text. A screen read keeps the fact
    // that the keyboard is open and the standard action name.
    let mut tv = open(now);
    let ask = Question {
        title: "Server Address".into(),
        text: String::new(),
        secret: false,
        shortest: 1,
        longest: 64,
    };
    answer(
        &mut tv,
        ROOT,
        vec![Row::new("address", "Server Address", Value::Text(ask))],
        now,
    );
    press(&mut tv, Key::Ok, now);
    tv.answer(r#"{"order":"type","text":"account.invalid"}"#, now);
    let text: String = tv.keyboard().unwrap().text().iter().collect();
    assert_eq!(text, "account.invalid");
    let read = tv.answer(r#"{"order":"screen"}"#, now).0.concat();
    assert!(!read.contains(&text));
    assert!(read.contains("address") && read.contains("Server Address"));
    press(&mut tv, Key::Back, now);
    assert_eq!(tv.keyboard().unwrap().text().len() + 1, text.len());

    let mut tv = open(now);
    answer(&mut tv, ROOT, links(), now);
    let visit = tv.hub.as_mut().unwrap();
    visit.page.title = "An owner collection".into();
    visit.page.rows[0].id = "bed75393aa".into();
    let page = scene(&tv, false).hub.unwrap().page;
    assert_eq!(page.title, "An owner collection");
    assert_eq!(page.rows[0].id, "bed75393aa");
    let read = tv.answer(r#"{"order":"screen"}"#, now).0.concat();
    assert!(read.contains("Lumo Player") && read.contains(r#""focus":"row.0""#));
    for line in [read, tv.answer(r#"{"order":"web"}"#, now).0.concat()] {
        assert!(!line.contains(&page.title) && !line.contains(&page.rows[0].id));
    }
    press(&mut tv, Key::Down, now);
    assert!(
        tv.answer(r#"{"order":"screen"}"#, now)
            .0
            .concat()
            .contains(r#""focus":"row.1""#)
    );
}

#[test]
fn sharing_a_page_name_cannot_share_a_visit() {
    let now = Instant::now();
    let mut tv = open(now);
    let first = tv.player_visit().unwrap();
    let late = tv.ask_hub().unwrap();
    press(&mut tv, Key::Back, now);
    tv.web_offers(None);
    press(&mut tv, Key::Ok, now);
    let next = tv.player_visit().unwrap();
    assert_ne!(first, next);
    tv.player_ready(next, now);
    tv.player_failed(first, now);
    send(&mut tv, late, ROOT, links(), now);
    assert!(tv.hub_frame().unwrap().pending);
    answer(&mut tv, ROOT, vec![leave()], now);
    assert_eq!(tv.hub_frame().unwrap().page.rows, [leave()]);
    tv.change(&NETWORK, 0, now);
    assert!(tv.player_visit().is_none() && tv.needs_web_offers());
    tv.web_offers(None);
    assert_eq!(tv.hub_frame().unwrap().page.rows[0].id, LINK);
    press(&mut tv, Key::Ok, now);
    assert!(tv.player_visit().is_some() && !tv.player_online());
}

#[test]
fn opening_player_from_the_card_row_keeps_list_navigation_and_back() {
    let now = Instant::now();
    let mut tv = apps(now, false);
    let visit = tv.hub.as_mut().unwrap();
    visit.name = lumo_line::hub::ROOT.into();
    visit.cards = Default::default();
    press(&mut tv, Key::Ok, now);
    tv.player_ready(tv.player_visit().unwrap(), now);
    answer(&mut tv, ROOT, links(), now);
    press(&mut tv, Key::Down, now);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    press(&mut tv, Key::Back, now);
    tv.web_offers(None);
    tv.presented(&scene(&tv, false));
    assert_eq!(tv.hub_position(), ("watch", Some(0), Some(LINK.into())));
}

#[test]
fn a_missing_player_or_page_returns_to_apps() {
    let now = Instant::now();
    for connected in [false, true] {
        let mut tv = apps(now, false);
        press(&mut tv, Key::Ok, now);
        if connected {
            tv.player_ready(tv.player_visit().unwrap(), now);
        }
        tv.pass(now + PAGE);
        assert!(tv.player_visit().is_none());
        assert_eq!(tv.hub_frame().unwrap().page.title, "Apps");
        assert_eq!(tv.notice(), Some(UNAVAILABLE));
    }
}

#[test]
fn a_late_connection_cannot_beat_the_clock_or_open_another_visit() {
    let now = Instant::now();
    let mut tv = apps(now, false);
    press(&mut tv, Key::Ok, now);
    let old = tv.player_visit().unwrap();
    tv.player_ready(old, now + super::super::PATIENCE);
    assert!(tv.player_visit().is_none());
    tv.web_offers(None);
    press(&mut tv, Key::Ok, now + PAGE);
    tv.player_ready(old, now + PAGE);
    assert!(tv.player_visit().is_some() && tv.ask_hub().is_none());
}

use lumo_line::player::{Film, News, Order as Control, State};

fn report(state: State, seconds: u64, taken: u64) -> News {
    News::Film(Film {
        state,
        title: "Night".into(),
        about: "".into(),
        position: Duration::from_secs(seconds),
        length: Some(Duration::from_secs(100)),
        taken,
        item: 1,
        video: false,
        seekable: true,
        captions: None,
        kind: Default::default(),
        next: None,
        art: String::new(),
        skips: Vec::new(),
        format: None,
    })
}

fn playing(now: Instant) -> (Tv, u64) {
    let mut tv = open(now);
    let ticket = tv.player_visit().unwrap();
    answer(&mut tv, ROOT, links(), now);
    assert!(!tv.player_link(ticket));
    press(&mut tv, Key::Ok, now);
    answer(
        &mut tv,
        "title.0",
        vec![Row::new("play", "Play", Value::Action)],
        now,
    );
    assert!(!tv.player_link(ticket));
    tv.presented(&scene(&tv, false));
    assert!(!tv.player_link(ticket + 1));
    assert!(tv.player_link(ticket));
    assert!(!tv.player_link(ticket));
    tv.player_news(ticket, report(State::Opening, 0, 0), now);
    assert!(!tv.player_picture().unwrap().visible);
    tv.film(true);
    tv.pass(now);
    assert!(!tv.player_picture().unwrap().visible);
    tv.player_news(ticket, report(State::Plays, 20, 0), now);
    assert!(tv.player_picture().unwrap().visible);
    (tv, ticket)
}

/// Read or send a phone command over the same line as Phone Control.
/// A refused command must not return any information about the new title.
fn transport(
    tv: &mut Tv,
    now: Instant,
    mut fields: serde_json::Value,
) -> Option<serde_json::Value> {
    use serde_json::{Value as Json, json};
    let read = fields.as_object().unwrap().is_empty();
    fields["order"] = json!("transport");
    let line = fields.to_string();
    assert_eq!(crate::tv::only_asks(&line), read);
    let (rows, action) = tv.answer(&line, now);
    assert!(action.is_none());
    let parse = |s: &str| serde_json::from_str::<Json>(s).unwrap();
    match rows.as_slice() {
        [item, done] => {
            assert_eq!(parse(done), json!({"done":"transport"}));
            Some(parse(item)["transport"].take())
        }
        [failed] => {
            assert_eq!(parse(failed)["failed"], "transport");
            None
        }
        _ => panic!(),
    }
}

#[test]
fn transport_reads_a_hidden_bar_and_uses_the_same_controls_as_the_keys() {
    use serde_json::json;
    let start = Instant::now();
    let (mut tv, ticket) = playing(start);
    let now = start + Duration::from_millis(5200);
    tv.pass(now);
    assert!(tv.player_picture().unwrap().bar.is_none());
    let item = transport(&mut tv, now, json!({})).unwrap();
    let id = &item["id"];
    assert_eq!(
        item,
        json!({
            "id":id, "state":"plays", "kind":"film", "title":"Night", "about":"",
            "position_ms":25200, "length_ms":100000, "seekable":true,
            "previous":false, "next":false,
        })
    );
    assert!(tv.player_picture().unwrap().bar.is_none());
    assert!(
        !tv.answer(r#"{"order":"state"}"#, now)
            .0
            .concat()
            .contains("Night")
    );
    for bad in [
        json!({"action":"pause"}),
        json!({"action":"next","id":id}),
        json!({"action":"previous","id":id}),
        json!({"action":"play","id":id,"position_ms":0}),
        json!({"action":"seek","id":id}),
        json!({"action":"seek","id":id,"position_ms":-1}),
        json!({"action":"seek","id":id,"position_ms":100001}),
        json!({"action":"seek","id":id,"position_ms":"0"}),
    ] {
        assert!(transport(&mut tv, now, bad).is_none());
        assert!(tv.player_order().is_none());
    }
    let paused = transport(&mut tv, now, json!({"action":"pause","id":id})).unwrap();
    assert_eq!(paused["state"], "paused");
    assert_eq!(tv.player_order(), Some(Control::Pause));
    tv.player_news(ticket, report(State::Paused, 25, 1), now);
    let seek = json!({"action":"seek","id":id,"position_ms":45678});
    let jump = transport(&mut tv, now, seek).unwrap();
    assert_eq!(jump["position_ms"], 45678);
    assert_eq!(jump["state"], "opening");
    assert_eq!(
        tv.player_order(),
        Some(Control::Seek(Duration::from_millis(45678)))
    );
    tv.player_news(ticket, report(State::Paused, 46, 2), now);
    let play = transport(&mut tv, now, json!({"action":"play","id":id})).unwrap();
    assert_eq!(play["state"], "waits");
    assert_eq!(tv.player_order(), Some(Control::Play));
    let stop = transport(&mut tv, now, json!({"action":"stop","id":id}));
    assert_eq!(stop, Some(json!({"state":"idle"})));
    assert_eq!(tv.player_order(), Some(Control::Stop));
}

#[test]
fn transport_refuses_stale_or_covered_items_and_non_seekable_videos() {
    use serde_json::json;
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    let first = transport(&mut tv, now, json!({})).unwrap();
    tv.player_news(ticket, News::Nothing(None), now);
    assert_eq!(
        transport(&mut tv, now, json!({})),
        Some(json!({"state":"idle"}))
    );
    answer(
        &mut tv,
        "title.0",
        vec![Row::new("play", "Play", Value::Action)],
        now,
    );
    tv.presented(&scene(&tv, false));
    assert!(tv.player_link(ticket));
    let News::Film(mut film) = report(State::Opening, 0, 0) else {
        unreachable!()
    };
    film.video = true;
    film.seekable = false;
    tv.player_news(ticket, News::Film(film.clone()), now);
    let video = transport(&mut tv, now, json!({})).unwrap();
    assert_ne!(video["id"], first["id"]);
    assert_eq!(video["kind"], "video");
    assert_eq!(video["seekable"], false);
    let stop = json!({"action":"stop","id":first["id"]});
    assert!(transport(&mut tv, now, stop).is_none());
    let jump = json!({"action":"seek","id":video["id"],"position_ms":2});
    assert!(transport(&mut tv, now, jump.clone()).is_none());
    film.length = None;
    film.seekable = true;
    tv.player_news(ticket, News::Film(film), now);
    let live = transport(&mut tv, now, json!({})).unwrap();
    assert!(live["length_ms"].is_null());
    assert_eq!(live["seekable"], false);
    assert!(transport(&mut tv, now, jump).is_none());
    press(&mut tv, Key::Menu, now);
    assert_eq!(
        transport(&mut tv, now, json!({})),
        Some(json!({"state":"idle"}))
    );
    let pause = json!({"action":"pause","id":video["id"]});
    assert!(transport(&mut tv, now, pause).is_none());
    assert!(tv.player_order().is_none());
}

#[test]
fn returning_from_first_play_selects_resume_instead_of_starting_over() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    press(&mut tv, Key::Back, now);
    assert_eq!(tv.player_order(), Some(Control::Stop));
    tv.player_news(ticket, News::Nothing(None), now);
    tv.pass(now);
    answer(
        &mut tv,
        "title.0",
        vec![
            Row::new("resume", "Resume at 0:20", Value::Action),
            Row::new("play", "Play from Beginning", Value::Action),
        ],
        now,
    );
    press(&mut tv, Key::Ok, now);
    assert!(matches!(tv.ask_hub().unwrap().order, Request::Choose { row, .. } if row == "resume"));
}

#[test]
fn a_track_choice_keeps_focus_on_the_title_even_with_resume_available() {
    let now = Instant::now();
    let mut tv = open(now);
    answer(&mut tv, ROOT, links(), now);
    press(&mut tv, Key::Ok, now);
    let rows = || {
        vec![
            Row::new("resume", "Resume at 0:20", Value::Action),
            Row::new("play", "Play from Beginning", Value::Action),
            Row::new(
                "sound",
                "Sound",
                Value::Page {
                    id: "sound.0".into(),
                    summary: String::new(),
                },
            ),
        ]
    };
    answer(&mut tv, "title.0", rows(), now);
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, "sound.0", vec![leave()], now);
    press(&mut tv, Key::Back, now);
    answer(&mut tv, "title.0", rows(), now);
    assert_eq!(tv.hub.as_ref().unwrap().row().unwrap().id, "sound");
}

#[test]
fn movie_controls_handle_late_seek_status_captions_and_relock() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    let then = now + Duration::from_secs(5);
    tv.pass(then);
    assert!(tv.player_picture().unwrap().bar.is_none());
    let text = News::Subtitle(vec!["Moon".into()]);
    tv.player_news(ticket + 1, text.clone(), then);
    assert!(tv.player_picture().unwrap().words.is_empty());
    tv.player_news(ticket, text, then);
    assert_eq!(tv.player_picture().unwrap().words, ["Moon"]);
    press(&mut tv, Key::Ok, then);
    assert_eq!(tv.player_order(), Some(Control::Pause));
    assert_eq!(tv.player_order(), None);
    tv.player_news(ticket, report(State::Paused, 25, 1), then);
    press(&mut tv, Key::Left, then);
    assert_eq!(
        tv.player_order(),
        Some(Control::Seek(Duration::from_secs(15)))
    );
    tv.player_news(ticket, report(State::Paused, 25, 1), then);
    let p = tv.player_picture().unwrap();
    assert!(!p.visible && p.words.is_empty());
    assert_eq!(p.bar.unwrap().position, Duration::from_secs(15));
    tv.player_news(ticket, report(State::Paused, 15, 2), then);
    assert!(tv.player_picture().unwrap().visible);
    press(&mut tv, Key::PlayPause, then);
    assert_eq!(tv.player_order(), Some(Control::Play));
    press(&mut tv, Key::Back, then);
    assert_eq!(tv.player_order(), Some(Control::Stop));
    tv.player_news(ticket, News::Nothing(None), then);
    tv.pass(then);
    assert!(tv.player_picture().is_none());
    assert!(!tv.player_link(ticket));
    assert_eq!(tv.shown(), tv.input());
    let ask = tv.ask_hub().unwrap();
    assert!(matches!(&ask.order,Request::Page(id) if id.ends_with("/title.0")));
    send(
        &mut tv,
        ask,
        "title.0",
        vec![Row::new("resume", "Resume", Value::Action)],
        then,
    );
    press(&mut tv, Key::Exit, then);
    assert!(tv.player_visit().is_none() && !tv.player_link(ticket));
}

#[test]
fn movie_track_sheet_dismissal_and_end_while_waiting_for_tracks() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    press(&mut tv, Key::Down, now);
    answer(&mut tv, player::TRACKS, vec![leave()], now);
    assert!(tv.player_picture().is_none());
    press(&mut tv, Key::Ok, now);
    assert!(tv.player_picture().is_some() && tv.ask_hub().is_none());
    press(&mut tv, Key::Up, now);
    let ask = tv.ask_hub().unwrap();
    tv.player_news(ticket, News::Nothing(None), now);
    assert!(tv.ask_hub().is_none());
    send(&mut tv, ask, player::TRACKS, vec![leave()], now);
    answer(&mut tv, "title.0", vec![leave()], now);
    assert_eq!(tv.hub_frame().unwrap().name, "player.title.0");
    assert!(tv.player_picture().is_none());
    press(&mut tv, Key::Back, now);
    answer(&mut tv, ROOT, links(), now);
    assert_eq!(tv.hub_frame().unwrap().name, "player.home");
}

#[test]
fn a_chapter_leads_back_into_the_film_and_can_start_one() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    let list = "chapters.0";
    let link = Value::Page {
        id: list.into(),
        summary: String::new(),
    };
    let over = vec![Row::new("chapters", "Chapters", link)];
    let chapters = || {
        let row = |at: usize| Row::new(&format!("chapter.{at}"), "A chapter", Value::Action);
        (0..3).map(row).collect::<Vec<_>>()
    };
    press(&mut tv, Key::Down, now);
    answer(&mut tv, player::TRACKS, over.clone(), now);
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, list, chapters(), now);
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Ok, now);
    // The film is at the new place before the answer is here.
    tv.player_news(ticket, report(State::Opening, 60, 0), now);
    assert!(tv.player_picture().is_none());
    answer(&mut tv, player::FILM, over.clone(), now);
    assert!(tv.player_picture().is_some() && tv.ask_hub().is_none());
    // The keys belong to the film again, and the choices open as before.
    tv.player_news(ticket, report(State::Plays, 60, 0), now);
    press(&mut tv, Key::Right, now);
    let to = Duration::from_secs(70);
    assert_eq!(tv.player_order(), Some(Control::Seek(to)));
    tv.player_news(ticket, report(State::Plays, 70, 1), now);
    press(&mut tv, Key::Down, now);
    answer(&mut tv, player::TRACKS, over, now);
    press(&mut tv, Key::Back, now);
    assert!(tv.player_picture().is_some());
    // After the end, the page of the film is there. One of its chapters starts it again.
    tv.player_news(ticket, News::Nothing(None), now);
    answer(&mut tv, "title.0", chapters(), now);
    assert_eq!(tv.hub_frame().unwrap().name, "player.title.0");
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, list, chapters(), now);
    tv.presented(&scene(&tv, false));
    assert!(tv.player_link(ticket));
    tv.player_news(ticket, News::Nothing(None), now);
    answer(&mut tv, list, chapters(), now);
    assert_eq!(tv.hub_frame().unwrap().name, "player.chapters.0");
}

#[test]
fn movie_timeout_returns_to_apps_but_pause_has_no_deadline() {
    let now = Instant::now();
    for paused in [false, true] {
        let (mut tv, ticket) = playing(now);
        if paused {
            tv.player_news(ticket, report(State::Paused, 20, 0), now);
        }
        tv.pass(now + Duration::from_secs(41));
        assert_eq!(tv.player_visit().is_some(), paused);
        if !paused {
            assert_eq!(tv.hub_frame().unwrap().page.title, "Apps");
        }
    }
}

#[test]
fn a_failed_subtitle_is_a_notice_and_expires() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    tv.player_news(
        ticket,
        News::Notice("Subtitles are unavailable.".into()),
        now,
    );
    assert_eq!(tv.notice(), Some("Subtitles are unavailable."));
    tv.pass(now + Duration::from_secs(5));
    assert!(tv.notice().is_none());
    assert!(tv.player_picture().unwrap().words.is_empty());
}

fn caption_report(on: Option<bool>, taken: u64) -> News {
    let News::Film(mut film) = report(State::Paused, 20, taken) else {
        unreachable!()
    };
    film.captions = on;
    News::Film(film)
}

fn caption_row(t: &mut Tv, now: Instant) -> Option<serde_json::Value> {
    let lines = t.answer(r#"{"order":"state"}"#, now).0;
    let reading: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    reading["state"]["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["path"] == player::CAPTIONS)
        .cloned()
}

#[test]
fn caption_setting_only_follows_this_movie_and_confirmed_text() {
    use serde_json::json;
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    assert_eq!(caption_row(&mut tv, now), None);
    tv.player_news(ticket, caption_report(Some(false), 0), now);
    let item = caption_row(&mut tv, now).unwrap();
    let movie = item["movie"].as_str().unwrap();
    assert_eq!(
        item,
        json!({"path":player::CAPTIONS,"movie":movie,"value":"Off"})
    );
    let set = |tv: &mut Tv, movie: &str, from: &str, to: &str| {
        let body =
            json!({"order":"set","path":player::CAPTIONS,"value":to,"movie":movie,"from":from});
        let (lines, order) = tv.answer(&body.to_string(), now);
        assert!(order.is_none());
        lines.last().unwrap().contains("\"done\"")
    };
    assert!(!set(&mut tv, "stale", "Off", "On"));
    assert!(!set(&mut tv, movie, "On", "Off"));
    assert!(!set(&mut tv, movie, "Off", "Yes"));
    assert!(set(&mut tv, movie, "Off", "Off"));
    assert_eq!(tv.player_order(), None);
    assert!(set(&mut tv, movie, "Off", "On"));
    assert_eq!(tv.player_order(), Some(Control::Captions(true)));
    assert_eq!(caption_row(&mut tv, now), None);
    tv.player_news(ticket, caption_report(Some(true), 0), now);
    assert_eq!(caption_row(&mut tv, now), None);
    tv.player_news(ticket, caption_report(None, 1), now);
    assert_eq!(caption_row(&mut tv, now), None);
    tv.player_news(ticket, caption_report(Some(true), 1), now);
    tv.player_news(ticket, News::Subtitle(vec!["Night".into()]), now);
    assert_eq!(caption_row(&mut tv, now).unwrap()["value"], "On");
    assert_eq!(tv.player_picture().unwrap().words, ["Night"]);
    assert!(set(&mut tv, movie, "On", "Off"));
    assert!(tv.player_picture().unwrap().words.is_empty());
    assert_eq!(tv.player_order(), Some(Control::Captions(false)));
    tv.player_news(ticket, caption_report(Some(false), 2), now);
    tv.player_news(ticket, News::Subtitle(vec!["Too late".into()]), now);
    assert!(tv.player_picture().unwrap().words.is_empty());
    assert_eq!(caption_row(&mut tv, now), Some(item.clone()));

    tv.player_news(ticket, News::Nothing(None), now);
    assert_eq!(caption_row(&mut tv, now), None);
    answer(
        &mut tv,
        "title.0",
        vec![Row::new("resume", "Resume", Value::Action)],
        now,
    );
    tv.presented(&scene(&tv, false));
    assert!(tv.player_link(ticket));
    tv.player_news(ticket, caption_report(Some(false), 2), now);
    let second = caption_row(&mut tv, now).unwrap();
    assert_ne!(item["movie"], second["movie"]);
    assert!(!set(&mut tv, movie, "Off", "On"));
    assert!(tv.player_order().is_none());
    press(&mut tv, Key::Off, now);
    assert_eq!(caption_row(&mut tv, now), None);
}

#[test]
fn caption_chooser_uses_the_same_visible_tracks_page() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    tv.player_news(ticket, caption_report(Some(false), 0), now);
    let (movie, _) = tv.caption_setting().unwrap();
    let action = |id: &str| {
        serde_json::json!({"order":"do","path":player::CHOOSE_CAPTIONS,"value":id}).to_string()
    };
    tv.answer(&action("other"), now);
    assert!(tv.ask_hub().is_none());
    tv.answer(&action(&movie), now);
    answer(&mut tv, player::TRACKS, vec![leave()], now);
    assert_eq!(tv.hub_frame().unwrap().name, "player.tracks");
    assert_eq!(tv.caption_setting(), None);
    press(&mut tv, Key::Ok, now);
    tv.presented(&scene(&tv, false));
    assert_eq!(tv.caption_setting(), Some((movie, "Off")));
}

#[test]
fn spinning_wheel_discards_even_partial_steps_between_movie_jumps() {
    let now = Instant::now();
    let (mut tv, _) = playing(now);
    for ms in (0..1000).step_by(10) {
        let y = if ms % 250 == 240 { -119 } else { -120 };
        tv.hid(
            crate::hid::Event::Wheel { x: 0, y },
            now + Duration::from_millis(ms),
        );
    }
    tv.hid(
        crate::hid::Event::Wheel { x: 0, y: -1 },
        now + Duration::from_secs(1),
    );
    assert_eq!(
        tv.player_order(),
        Some(Control::Seek(Duration::from_secs(60)))
    );
}

#[test]
fn held_skips_accumulate_until_the_display_confirms_the_previous_jump() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    let seek = |n| Some(Control::Seek(Duration::from_secs(n)));
    press(&mut tv, Key::Right, now);
    assert_eq!(tv.player_order(), seek(30));
    for (index, key) in [
        Key::Right,
        Key::Right,
        Key::Left,
        Key::Forward,
        Key::Forward,
        Key::Rewind,
    ]
    .into_iter()
    .enumerate()
    {
        let at = now + Duration::from_millis((index as u64 + 1) * 90);
        press(&mut tv, key, at);
        assert_eq!(tv.player_order(), None);
        tv.player_news(ticket, report(State::Plays, 21, 0), at);
    }
    let later = now + Duration::from_secs(1);
    let screen = tv.player_picture().unwrap();
    assert!(!screen.visible);
    assert_eq!(screen.bar.unwrap().position, Duration::from_secs(50));
    tv.player_news(ticket, report(State::Plays, 30, 1), later);
    assert_eq!(tv.player_order(), seek(50));
    tv.player_news(ticket, report(State::Plays, 31, 1), later);
    tv.player_news(ticket, News::Subtitle(vec!["old".into()]), later);
    assert!(!tv.player_picture().unwrap().visible);
    assert!(tv.player_picture().unwrap().words.is_empty());
    tv.player_news(ticket, report(State::Plays, 50, 2), later);
    assert!(tv.player_picture().unwrap().visible);
    assert_eq!(tv.player_order(), None);
}

#[test]
fn unsent_skips_merge_and_stop_cancels_a_queued_target() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    for _ in 0..15 {
        press(&mut tv, Key::Right, now);
    }
    assert_eq!(
        tv.player_order(),
        Some(Control::Seek(Duration::from_secs(99)))
    );
    for _ in 0..14 {
        press(&mut tv, Key::Left, now);
    }
    assert_eq!(tv.player_order(), None);
    press(&mut tv, Key::Stop, now);
    assert_eq!(tv.player_order(), Some(Control::Stop));
    tv.player_news(ticket, report(State::Plays, 99, 1), now);
    assert_eq!(tv.player_order(), None);
    tv.player_news(ticket, News::Nothing(None), now);
    assert!(tv.player_picture().is_none());
}

#[test]
fn pausing_during_repeated_jumps_preserves_the_target() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    press(&mut tv, Key::Left, now);
    assert_eq!(
        tv.player_order(),
        Some(Control::Seek(Duration::from_secs(10)))
    );
    press(&mut tv, Key::Left, now);
    press(&mut tv, Key::Pause, now);
    assert_eq!(tv.player_order(), Some(Control::Pause));
    tv.player_news(ticket, report(State::Plays, 10, 1), now);
    assert_eq!(tv.player_order(), None);
    tv.player_news(ticket, report(State::Paused, 10, 2), now);
    assert_eq!(tv.player_order(), Some(Control::Seek(Duration::ZERO)));
    tv.player_news(ticket, report(State::Paused, 0, 3), now);
    assert_eq!(
        tv.player_picture().unwrap().bar.unwrap().state,
        State::Paused
    );
}

#[test]
fn returning_to_the_issued_target_needs_no_second_jump() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    press(&mut tv, Key::Right, now);
    assert_eq!(
        tv.player_order(),
        Some(Control::Seek(Duration::from_secs(30)))
    );
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Left, now);
    let News::Film(mut film) = report(State::Plays, 30, 1) else {
        unreachable!()
    };
    // The first playing report usually arrives after the target.
    film.position += Duration::from_millis(55);
    tv.player_news(ticket, News::Film(film), now);
    assert_eq!(tv.player_order(), None);
    assert!(tv.player_picture().unwrap().visible);
}

#[test]
fn a_title_ending_before_the_jump_was_sent_keeps_the_order_count() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    press(&mut tv, Key::Right, now);
    tv.player_news(ticket, News::Nothing(None), now);
    assert_eq!(tv.player_order(), None);
    answer(
        &mut tv,
        "title.0",
        vec![Row::new("play", "Play", Value::Action)],
        now,
    );
    tv.presented(&scene(&tv, false));
    assert!(tv.player_link(ticket));
    tv.player_news(ticket, report(State::Opening, 0, 0), now);
    assert!(tv.player_picture().is_some());
}

#[test]
fn pause_and_stop_can_overtake_an_unsent_jump() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Pause, now);
    assert_eq!(tv.player_order(), Some(Control::Pause));
    tv.player_news(ticket, report(State::Paused, 20, 1), now);
    assert_eq!(
        tv.player_picture().unwrap().bar.unwrap().position,
        Duration::from_secs(30)
    );
    press(&mut tv, Key::Stop, now);
    assert_eq!(tv.player_order(), Some(Control::Stop));
    tv.player_news(ticket, News::Nothing(None), now);
    assert_eq!(tv.player_order(), None);
}

#[test]
fn local_focus_waits_for_the_presented_visit_and_never_returns_its_text() {
    use serde_json::json;
    let now = Instant::now();
    let read = |tv: &Tv| {
        let value: serde_json::Value = serde_json::from_str(&tv.focus().to_string()).unwrap();
        (
            value["page"].clone(),
            value["row"].clone(),
            value["opens"].clone(),
        )
    };
    let hidden = (json!("other"), json!(null), json!(null));
    let mut tv = apps(now, true);
    assert_eq!(read(&tv), hidden);
    tv.presented(&scene(&tv, false));
    assert_eq!(read(&tv), (json!("apps"), json!(0), json!("tv.player")));
    press(&mut tv, Key::Ok, now);
    assert_eq!(read(&tv), (json!("keyboard"), json!(null), json!(null)));

    let mut tv = open(now);
    answer(
        &mut tv,
        ROOT,
        vec![Row::new("code", "Code", Value::Fact("123456".into()))],
        now,
    );
    assert_eq!(read(&tv), hidden);
    tv.presented(&scene(&tv, false));
    assert_eq!(read(&tv), (json!("player"), json!(0), json!("code")));
    assert!(!tv.focus().to_string().contains("123456"));

    let mut tv = open(now);
    answer(&mut tv, ROOT, links(), now);
    tv.presented(&scene(&tv, false));
    assert_eq!(read(&tv), (json!("player"), json!(0), json!("row.0")));
    press(&mut tv, Key::Down, now);
    assert_eq!(read(&tv), hidden);
    tv.presented(&scene(&tv, false));
    assert_eq!(read(&tv), (json!("player"), json!(1), json!("row.1")));
    let (mut tv, _) = playing(now);
    tv.presented(&scene(&tv, false));
    assert_eq!(read(&tv), (json!("movie"), json!(null), json!(null)));
}

#[test]
fn jellyfin_setup_from_settings_focuses_the_retry_after_a_failed_edit() {
    let now = Instant::now();
    let mut tv = open(now);
    let link = |id: &str| {
        Row::new(
            id,
            id,
            Value::Page {
                id: id.into(),
                summary: String::new(),
            },
        )
    };
    answer(&mut tv, ROOT, vec![link("settings")], now);
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, "settings", vec![link("setup")], now);
    press(&mut tv, Key::Ok, now);
    let address = Row::new(
        "address",
        "Server Address",
        Value::Text(Question {
            title: "Server Address".into(),
            text: String::new(),
            shortest: 1,
            longest: 128,
            secret: false,
        }),
    );
    let find = Row::new("discover", "Find Servers", Value::Action);
    answer(&mut tv, "setup", vec![find.clone(), address.clone()], now);
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Ok, now);
    tv.answer(r#"{"order":"type","text":"cinema.invalid"}"#, now);
    press(&mut tv, Key::Ok, now);
    let again = Row::new("reconnect", "Try Again", Value::Action);
    answer(&mut tv, "setup", vec![again, address, find], now);
    let frame = tv.hub_frame().unwrap();
    assert_eq!(frame.name, "player.setup");
    assert_eq!(frame.focus, Some(0));
    press(&mut tv, Key::Ok, now);
    let request = tv.ask_hub().unwrap();
    assert!(
        matches!(&request.order, Request::Choose {row,choice:Choice::Action,..} if row=="reconnect")
    );
}

fn checking_quick_connect(now: Instant) -> Tv {
    let mut tv = open(now);
    answer(
        &mut tv,
        ROOT,
        vec![
            Row::new("code", "Your code", Value::Fact("001209".into())),
            Row::new("cancel", "Change Server", Value::Action),
        ],
        now,
    );
    tv.presented(&scene(&tv, false));
    tv.pass(now + LOGIN);
    tv
}

#[test]
fn quick_connect_can_be_cancelled_during_a_poll() {
    let start = Instant::now();
    let now = start + LOGIN;
    for sent in [false, true] {
        for back in [false, true] {
            let mut tv = checking_quick_connect(start);
            let ticket = tv.player_visit().unwrap();
            let old = sent.then(|| tv.ask_hub().unwrap());
            if back {
                press(&mut tv, Key::Back, now);
            } else {
                press(&mut tv, Key::Down, now);
                assert_eq!(tv.hub.as_ref().unwrap().row().unwrap().id, "cancel");
                // The new selection still needs a frame.
                tv.press(Key::Ok, now);
                tv.release();
                assert_eq!(tv.hub.as_ref().unwrap().row().unwrap().id, "cancel");
                press(&mut tv, Key::Ok, now);
            }
            assert_eq!(tv.player_visit(), Some(ticket));
            let cancel = tv.ask_hub().unwrap();
            assert!(
                matches!(&cancel.order, Request::Choose { row, choice: Choice::Action, .. } if row == "cancel")
            );
            if let Some(old) = old {
                send(&mut tv, old, ROOT, links(), now);
                assert_eq!(tv.hub.as_ref().unwrap().page.rows[0].id, "code");
            }
            send(
                &mut tv,
                cancel,
                ROOT,
                vec![Row::new("discover", "Find servers", Value::Action)],
                now,
            );
            tv.pass(now + LOGIN);
            assert!(tv.ask_hub().is_none());
            assert_eq!(tv.hub.as_ref().unwrap().row().unwrap().id, "discover");
        }
    }
}

#[test]
fn quick_connect_approval_that_beats_cancel_refreshes_the_account() {
    let start = Instant::now();
    let mut tv = checking_quick_connect(start);
    let now = start + LOGIN;
    let poll = tv.ask_hub().unwrap();
    press(&mut tv, Key::Back, now);
    let cancel = tv.ask_hub().unwrap();
    send(&mut tv, poll, ROOT, links(), now);
    let lines = Some(cancel.order.answer(Err("Open this page again.")));
    tv.hear_guest(&Reply { ask: cancel, lines }, now);
    let refresh = tv.ask_hub().unwrap();
    assert!(matches!(&refresh.order, Request::Page(_)));
    send(&mut tv, refresh, ROOT, links(), now);
    assert_eq!(tv.hub.as_ref().unwrap().page.rows[0].id, "item0");
    tv.pass(now + LOGIN);
    assert!(tv.ask_hub().is_none());
}

#[test]
fn setup_focuses_the_answer_and_back_cancels_only_the_pending_code() {
    let now = Instant::now();
    let mut tv = open(now);
    let focus = |tv: &Tv| tv.hub.as_ref().unwrap().row().unwrap().id.clone();
    let action = |id: &str| Row::new(id, id, Value::Action);
    let address = || {
        Row::new(
            "address",
            "Server Address",
            Value::Text(Question {
                title: "Server Address".into(),
                text: String::new(),
                shortest: 1,
                longest: 128,
                secret: false,
            }),
        )
    };
    let picker = || vec![action("discover"), address()];
    answer(&mut tv, ROOT, picker(), now);
    assert_eq!(focus(&tv), "discover");
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, "servers", picker(), now);
    press(&mut tv, Key::Ok, now);
    let mut results = picker();
    results.insert(0, action("server.0"));
    answer(&mut tv, "servers", results, now);
    assert_eq!(focus(&tv), "server.0");
    press(&mut tv, Key::Ok, now);
    answer(
        &mut tv,
        ROOT,
        vec![
            Row::new("code", "Your code", Value::Fact("001209".into())),
            action("cancel"),
        ],
        now,
    );
    assert_eq!(focus(&tv), "code");
    press(&mut tv, Key::Back, now);
    let ask = tv.ask_hub().unwrap();
    assert!(matches!(&ask.order, Request::Choose{row,choice:Choice::Action,..} if row=="cancel"));
    send(&mut tv, ask, ROOT, picker(), now);
    tv.pass(now + LOGIN);
    assert!(tv.ask_hub().is_none());
    assert_eq!(focus(&tv), "discover");
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Ok, now);
    tv.answer(r#"{"order":"type","text":"cinema.invalid"}"#, now);
    press(&mut tv, Key::Ok, now);
    answer(
        &mut tv,
        ROOT,
        vec![action("reconnect"), address(), action("discover")],
        now,
    );
    assert_eq!(focus(&tv), "reconnect");
    press(&mut tv, Key::Back, now);
    assert!(tv.player_visit().is_none());
}

#[test]
fn confirm_a_suggested_address_with_one_new_ok_after_seeing_it() {
    let now = Instant::now();
    let draft = "http://192.168.8.4:8096";
    let review = || {
        let mut tv = open(now);
        answer(
            &mut tv,
            ROOT,
            vec![Row::new("discover", "Find Servers", Value::Action)],
            now,
        );
        press(&mut tv, Key::Ok, now);
        answer(
            &mut tv,
            "servers",
            vec![Row::new(
                "server.0",
                "Check address",
                Value::Text(Question {
                    title: "Check Server Address".into(),
                    text: draft.into(),
                    shortest: 1,
                    longest: 128,
                    secret: false,
                }),
            )],
            now,
        );
        press(&mut tv, Key::Ok, now);
        tv
    };
    let mut tv = review();
    assert!(tv.keyboard().is_some() && tv.ask_hub().is_none());
    // A second command in the same batch cannot submit an unseen address.
    tv.press(Key::Ok, now);
    tv.release();
    assert_eq!(
        tv.keyboard().unwrap().text().iter().collect::<String>(),
        draft
    );
    // Draw the editor exactly as Screen does. Its Hub stays covered
    // even after the last step of the keyboard animation.
    let draw = |tv: &mut Tv| {
        let frame = scene(tv, false);
        let keyboard = tv.keyboard().cloned().unwrap();
        let mut canvas = crate::canvas::Canvas::new();
        let mut view = crate::view::View::new();
        // As on the set, the server list was already in place before OK.
        view.draw(&mut canvas, &frame, now);
        let now = now + Duration::from_secs(1);
        view.draw(&mut canvas, &frame, now);
        assert!(view.hub_uncovered());
        view.draw_with(&mut canvas, &frame, Some(&keyboard), now);
        assert!(!view.hub_keyboard_shown());
        crate::screen::acknowledge(tv, &view, &frame, Some(&keyboard));
        tv.press(Key::Ok, now);
        tv.release();
        assert!(tv.keyboard().is_some() && tv.ask_hub().is_none());
        view.draw_with(
            &mut canvas,
            &frame,
            Some(&keyboard),
            now + Duration::from_secs(1),
        );
        assert!(view.hub_keyboard_shown() && !view.hub_uncovered());
        let mut stale = frame.clone();
        stale.hub.as_mut().unwrap().ticket = stale.hub.as_ref().unwrap().ticket.wrapping_add(1);
        crate::screen::acknowledge(tv, &view, &stale, Some(&keyboard));
        tv.press(Key::Ok, now);
        tv.release();
        assert!(tv.keyboard().is_some() && tv.ask_hub().is_none());
        crate::screen::acknowledge(tv, &view, &frame, Some(&keyboard));
        assert!(!tv.hub.as_ref().unwrap().presented);
    };
    draw(&mut tv);
    assert!(tv.player_typing_key(Key::Ok, Some(Duration::from_millis(600)), now));
    assert!(tv.keyboard().is_some() && tv.ask_hub().is_none());
    tv.press(Key::Ok, now);
    tv.release();
    assert!(
        matches!(tv.ask_hub().map(|ask| ask.order),Some(Request::Choose{row,choice:Choice::Text(address),..}) if row=="server.0" && address==draft)
    );
    let mut tv = review();
    draw(&mut tv);
    tv.press(Key::Back, now);
    tv.release();
    tv.answer(r#"{"order":"type","text":"7"}"#, now);
    tv.press(Key::Button(Button::Input), now);
    tv.release();
    assert!(
        matches!(tv.ask_hub().map(|ask| ask.order),Some(Request::Choose{row,choice:Choice::Text(address),..}) if row=="server.0" && address.ends_with(":8097"))
    );

    let mut tv = review();
    draw(&mut tv);
    press(&mut tv, Key::Left, now);
    press(&mut tv, Key::Ok, now);
    assert!(tv.keyboard().unwrap().text().is_empty());
    assert!(tv.ask_hub().is_none());
    // Lumo Remote sends no more than sixteen letters in a batch.
    let replacement = "https://films.example/library/web/index.html#!/home";
    for letters in replacement.as_bytes().chunks(16) {
        let text = std::str::from_utf8(letters).unwrap();
        tv.answer(
            &serde_json::json!({"order":"type","text":text}).to_string(),
            now,
        );
        assert!(tv.ask_hub().is_none());
    }
    press(&mut tv, Key::Ok, now);
    assert!(
        matches!(tv.ask_hub().map(|ask| ask.order),Some(Request::Choose{row,choice:Choice::Text(address),..}) if row=="server.0" && address==replacement)
    );

    let mut tv = review();
    draw(&mut tv);
    for key in [Key::Left, Key::Ok, Key::Back] {
        press(&mut tv, key, now);
    }
    assert!(tv.keyboard().is_none() && tv.ask_hub().is_none());
    press(&mut tv, Key::Ok, now);
    assert_eq!(
        tv.keyboard().unwrap().text().iter().collect::<String>(),
        draft
    );
}

#[test]
fn the_local_owner_can_link_only_the_presented_jellyfin_page() {
    let now = Instant::now();
    let digits = "003509";
    let show = |page: &str, code: &str| {
        let mut tv = open(now);
        answer(
            &mut tv,
            page,
            vec![
                Row::new("code", "Your code", Value::Fact(code.into())),
                Row::new("cancel", "Change Server", Value::Action),
            ],
            now,
        );
        assert_eq!(tv.quick_connect_code(), None);
        tv.presented(&scene(&tv, false));
        tv
    };
    let mut tv = show(ROOT, digits);
    let ask = |tv: &mut Tv| {
        let (rows, action) = tv.answer(r#"{"order":"quick-connect"}"#, now);
        assert!(action.is_none());
        assert_eq!(rows.len(), 2);
        let reply: serde_json::Value = serde_json::from_str(&rows[0]).unwrap();
        reply["quick-connect"]["code"].clone()
    };
    assert_eq!(ask(&mut tv), digits);
    for read in ["screen", "focus", "state"] {
        let (rows, _) = tv.answer(&format!(r#"{{"order":"{read}"}}"#), now);
        assert!(!rows.join("").contains(digits));
    }
    tv.set_pin(Some("4711")).unwrap();
    for lock in ["player", "hub"] {
        tv.settings.lock_app(lock, true);
        assert!(ask(&mut tv).is_null());
        tv.settings.lock_app(lock, false);
    }
    press(&mut tv, Key::Back, now);
    assert!(ask(&mut tv).is_null());
    let mut tv = show(ROOT, digits);
    press(&mut tv, Key::Menu, now);
    assert!(ask(&mut tv).is_null());
    for (page, value) in [
        ("settings", digits),
        (ROOT, "00350"),
        (ROOT, "0035ab"),
        (ROOT, "0035092"),
    ] {
        assert!(ask(&mut show(page, value)).is_null());
    }
}

fn sources(tv: &mut Tv, now: Instant) {
    use lumo_line::player::browse::Source;
    let rows = [Source::Jellyfin, Source::Immich].map(|s| {
        Row::new(
            s.page(),
            s.name(),
            Value::Page {
                id: s.page().into(),
                summary: "Signed in".into(),
            },
        )
    });
    let ask = tv.ask_hub().expect("the first page");
    send_page(tv, ask, ROOT, Vec::from(rows), "Sources", now);
}

#[test]
fn a_new_drive_selects_the_first_folder_instead_of_check_again() {
    let now = Instant::now();
    let mut tv = open(now);
    let usb = "source-usb";
    let link = |id: &str| {
        Row::new(
            id,
            id,
            Value::Page {
                id: id.into(),
                summary: String::new(),
            },
        )
    };
    let refresh = || Row::new("retry", "Check Again", Value::Action);
    let ask = tv.ask_hub().unwrap();
    send_page(&mut tv, ask, ROOT, vec![link(usb)], "Sources", now);
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, usb, vec![refresh(), leave()], now);
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, usb, vec![link("u-a"), refresh()], now);
    assert_eq!(tv.hub.as_ref().unwrap().row().unwrap().id, "u-a");
}

#[test]
fn gallery_keys_restore_the_library_and_the_selected_source() {
    let now = Instant::now();
    let mut tv = open(now);
    sources(&mut tv, now);
    let at = |tv: &Tv| tv.hub.as_ref().unwrap().focus.unwrap();
    press(&mut tv, Key::Right, now);
    assert_eq!(at(&tv), 1);
    press(&mut tv, Key::Ok, now);
    let mut rows = links();
    rows.truncate(8);
    rows.extend(["search", "settings"].map(|key| Row::new(key, key, Value::Action)));
    answer(&mut tv, "source-immich", rows.clone(), now);
    for (key, index) in [
        (Key::Up, 8),
        (Key::Right, 9),
        (Key::Down, 1),
        (Key::Down, 5),
        (Key::Right, 6),
    ] {
        press(&mut tv, key, now);
        assert_eq!(at(&tv), index);
    }
    press(&mut tv, Key::Ok, now);
    let ask = tv.ask_hub().unwrap();
    send_page(&mut tv, ask, "list.photos", links(), "Photos", now);
    press(&mut tv, Key::Down, now);
    assert_eq!(at(&tv), 4);
    press(&mut tv, Key::Back, now);
    answer(&mut tv, "source-immich", rows, now);
    assert_eq!(at(&tv), 6);
    press(&mut tv, Key::Back, now);
    sources(&mut tv, now);
    assert_eq!(at(&tv), 1);
    press(&mut tv, Key::Back, now);
    assert_eq!(tv.player_visit(), None);
}
