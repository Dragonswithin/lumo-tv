// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::sample::{CODE, LOOKS, Sample, USER};
use lumo_line::hub;
use std::time::Duration;

fn address(name: &str) -> String {
    player::address(8, name)
}
fn choose(name: &str, row: &str, choice: Choice) -> Order {
    Order::Choose {
        page: address(name),
        row: row.into(),
        choice,
    }
}
fn ask_page(
    visit: &mut Visit,
    sample: &mut Sample,
    order: &Order,
    playing: bool,
) -> (Page, Effect) {
    let reply = visit.request(sample, order, playing).unwrap();
    let name = match order {
        Order::Page(name) | Order::Choose { page: name, .. } => name,
    };
    let page = Page::read(&reply.lines, name).unwrap();
    let (current, sent) = visit.visible.as_ref().unwrap();
    let result = page::Answer::read(&reply.lines);
    assert_eq!(
        result
            .go
            .as_deref()
            .unwrap_or_else(|| player::read_address(name).unwrap().1),
        current
    );
    assert_eq!(&page, sent);
    assert!(!page.rows.is_empty());
    for row in &page.rows {
        assert!(hub::valid(&row.id), "{}", row.id);
        if let Value::Page { id, .. } = &row.value {
            assert!(hub::valid(id));
        }
    }
    (page, reply.effect)
}
fn read(visit: &mut Visit, sample: &mut Sample, name: &str) -> Page {
    ask_page(visit, sample, &Order::Page(address(name)), false).0
}
fn action(visit: &mut Visit, sample: &mut Sample, row: &str) -> Page {
    let page = visit.visible.as_ref().unwrap().0.clone();
    ask_page(visit, sample, &choose(&page, row, Choice::Action), false).0
}
fn target(row: &Row) -> String {
    let Value::Page { id, .. } = &row.value else {
        panic!()
    };
    id.clone()
}
fn open(page: &Page, label: &str) -> String {
    target(page.rows.iter().find(|row| row.title == label).unwrap())
}

#[test]
fn only_an_explicit_search_discovers_and_only_a_confirmed_code_opens_the_library() {
    let mut visit = Visit::new(8);
    let mut s = Sample::without_account();
    let picker = read(&mut visit, &mut s, "home");
    assert_eq!(picker.rows[0].id, "discover");
    assert_eq!(picker.rows[1].id, "address");
    assert!(picker.about.contains("1 of 2"));
    assert!(visit.setup.servers.is_empty());
    assert!(
        visit
            .request(&mut s, &Order::Page(address("list.1")), false)
            .is_err()
    );
    let servers = action(&mut visit, &mut s, "discover");
    assert_eq!(servers.rows[0].id, "server.0");
    assert_eq!(servers.rows[1].id, "discover");
    assert_eq!(servers.rows[2].id, "address");
    assert!(servers.rows[0].help.contains(crate::sample::ADDRESS));
    assert!(matches!(s.identity(), Account::Nobody));
    let waiting = action(&mut visit, &mut s, "server.0");
    assert!(waiting.about.contains("2 of 2"));
    assert_eq!(waiting.rows[0].value, Value::Fact(CODE.into()));
    for _ in 0..LOOKS {
        assert_eq!(read(&mut visit, &mut s, "home").title, "Quick Connect");
    }
    assert_eq!(read(&mut visit, &mut s, "home").rows[0].id, "refresh");
    let home = read(&mut visit, &mut s, "home");
    assert_eq!(home.rows[0].id, "begun");
    assert!(!home.title.contains(USER));
    let settings = read(&mut visit, &mut s, "settings");
    assert_eq!(settings.rows[0].value, Value::Fact(USER.into()));
    assert_eq!(visit.access(), Access::Off);
    read(&mut visit, &mut s, "access");
    action(&mut visit, &mut s, "control");
    assert_eq!(visit.access(), Access::Control);
    assert!(
        visit
            .request(&mut s, &choose("logout", "confirm", Choice::Action), false)
            .is_err()
    );
    let logout = read(&mut visit, &mut s, "logout");
    assert!(matches!(logout.rows[0].value, Value::Leave));
    let page = action(&mut visit, &mut s, "confirm");
    assert_eq!(picker, page);
    assert_eq!(visit.access(), Access::Off);
    assert!(visit.details.is_none() && visit.shelf.is_none() && visit.setup.servers.is_empty());
    assert!(matches!(s.identity(), Account::Nobody));
}

#[test]
fn a_hidden_code_an_old_ticket_and_an_old_row_cannot_do_anything() {
    let mut v = Visit::new(8);
    let mut s = Sample::without_account();
    read(&mut v, &mut s, "home");
    for text in [" ", "x\n"] {
        assert!(
            v.request(
                &mut s,
                &choose("home", "address", Choice::Text(text.into())),
                false
            )
            .is_err()
        );
    }
    let order = choose(
        "home",
        "address",
        Choice::Text(crate::sample::ADDRESS.into()),
    );
    assert!(v.request(&mut s, &order, false).is_ok());
    assert!(v.request(&mut s, &order, false).is_err());
    action(&mut v, &mut s, "cancel");
    assert!(
        v.request(&mut s, &Order::Page(player::address(7, "home")), false)
            .is_err()
    );
    assert!(v.request(&mut s, &order, false).is_ok());
    v.leave(&mut s);
    assert_eq!(s.identity(), Account::Nobody);
}

#[test]
fn all_films_and_a_search_hit_are_reachable() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let home = read(&mut v, &mut s, "home");
    let films = read(&mut v, &mut s, &open(&home, "Films"));
    assert_eq!(films.rows.len(), 2);
    let mut total = 0;
    for row in &films.rows {
        let page = read(&mut v, &mut s, &target(row));
        total += page.rows.len();
        assert!(page.rows.iter().all(|r| target(r).starts_with("title.")));
    }
    assert_eq!(total, 83);
    read(&mut v, &mut s, "home");
    for (query, expected) in [("Über", "Überfahrt nach Süden"), ("absent name", "Back")] {
        let (found, _) = ask_page(
            &mut v,
            &mut s,
            &choose("home", "search", Choice::Text(query.into())),
            false,
        );
        assert_eq!(found.rows.len(), 1);
        assert_eq!(found.rows[0].title, expected);
        read(&mut v, &mut s, "home");
    }
    let shows = read(&mut v, &mut s, &open(&home, "Shows"));
    let show = read(&mut v, &mut s, &open(&shows, "Low Tide Radio"));
    let season = read(&mut v, &mut s, &target(&show.rows[1]));
    let title = read(&mut v, &mut s, &target(&season.rows[3]));
    assert!(title.about.contains("Season 2, episode 4"));
}

#[test]
fn resume_restart_track_choice_and_position_after_a_return() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    read(&mut v, &mut s, "home");
    let begun = read(&mut v, &mut s, "begun");
    let name = open(&begun, "Blue Hour");
    let title = read(&mut v, &mut s, &name);
    assert_eq!(title.rows[0].title, "Resume at 43:00");
    let subs = open(&title, "Subtitles");
    read(&mut v, &mut s, &subs);
    action(&mut v, &mut s, "pick.3");
    let play = |v: &mut Visit, s: &mut Sample, row: &str| {
        let (_, Effect::Play(start)) = ask_page(v, s, &choose(&name, row, Choice::Action), false)
        else {
            panic!()
        };
        start
    };
    let start = play(&mut v, &mut s, "resume");
    assert_eq!(start.wish().from, Duration::from_secs(2580));
    assert_eq!(start.selected.subtitles, Some(3));
    assert_eq!(play(&mut v, &mut s, "play").from, Duration::ZERO);
    assert!(
        v.request(&mut s, &choose(&name, "play", Choice::Action), true)
            .is_err()
    );
    ask_page(&mut v, &mut s, &Order::Page(address("tracks")), true);
    ask_page(&mut v, &mut s, &Order::Page(address(&subs)), true);
    let (_, Effect::Select(pick)) =
        ask_page(&mut v, &mut s, &choose(&subs, "off", Choice::Action), true)
    else {
        panic!()
    };
    assert_eq!(pick.subtitles, None);
    v.stopped(&start.title.item.id, Duration::from_secs(63), false);
    assert_eq!(read(&mut v, &mut s, &name).rows[0].title, "Resume at 1:03");
    v.stopped(&start.title.item.id, Duration::ZERO, true);
    assert_eq!(read(&mut v, &mut s, &name).rows[0].id, "play");
}

#[test]
fn failed_setup_keeps_only_an_editable_address_during_this_visit() {
    let mut visit = Visit::new(8);
    let mut s = Sample::without_account();
    read(&mut visit, &mut s, "home");
    let submit = |text: &str| choose("home", "address", Choice::Text(text.into()));
    let (failed, _) = ask_page(
        &mut visit,
        &mut s,
        &submit("  Https://cinema.example/Films/web/index.html#!/home  "),
        false,
    );
    assert_eq!(failed.rows[0].id, "reconnect");
    assert_eq!(failed.rows[1].id, "address");
    assert_eq!(failed.rows[2].id, "discover");
    let Value::Text(q) = &failed.rows[1].value else {
        panic!()
    };
    assert_eq!(q.text, "Https://cinema.example/Films");
    assert!(failed.rows[0].help.contains(&q.text));
    assert_eq!(action(&mut visit, &mut s, "reconnect"), failed);
    for unsafe_text in [
        "https://user:pass@cinema.example",
        "cinema.example/?draft=private",
        "cinema.example/path#fragment",
    ] {
        let (failure, _) = ask_page(&mut visit, &mut s, &submit(unsafe_text), false);
        assert_eq!(failure.rows[0].id, "address");
        assert!(!format!("{failure:?}").contains(unsafe_text));
        let Value::Text(q) = &failure.rows[0].value else {
            panic!()
        };
        assert!(q.text.is_empty());
        assert!(
            visit
                .request(&mut s, &choose("home", "reconnect", Choice::Action), false)
                .is_err()
        );
    }
    let (code, _) = ask_page(
        &mut visit,
        &mut s,
        &submit(&format!("{}/web/#/home", crate::sample::ADDRESS)),
        false,
    );
    assert_eq!(code.title, "Quick Connect");
    assert!(
        visit
            .request(&mut s, &Order::Page(address("servers")), false)
            .is_err()
    );
    let picker = action(&mut visit, &mut s, "cancel");
    assert!(matches!(&picker.rows[1].value, Value::Text(q) if q.text.is_empty()));
    assert_eq!(s.identity(), Account::Nobody);
}

#[test]
fn a_review_row_needs_the_viewer_to_submit_an_address() {
    let mut visit = Visit::new(8);
    let mut sample = Sample::without_account();
    let draft = "https://192.168.8.2:8920/TV";
    visit.setup.servers.push(Server {
        name: "Library".into(),
        address: draft.into(),
        review: true,
    });
    let page = read(&mut visit, &mut sample, "servers");
    let row = &page.rows[0];
    assert_eq!(row.id, "server.0");
    assert!(row.title.contains("Library") && row.help.contains("HTTPS"));
    assert!(matches!(&row.value, Value::Text(q) if q.text == draft));
    let select = |choice| choose("servers", "server.0", choice);
    assert!(
        visit
            .request(&mut sample, &select(Choice::Action), false)
            .is_err()
    );
    assert_eq!(sample.identity(), Account::Nobody);
    let edited = format!("{}/web/index.html#!/home", crate::sample::ADDRESS);
    let (code, _) = ask_page(
        &mut visit,
        &mut sample,
        &select(Choice::Text(edited)),
        false,
    );
    assert_eq!(code.rows[0].value, Value::Fact(CODE.into()));
    assert!(
        visit
            .request(&mut sample, &select(Choice::Text(draft.into())), false)
            .is_err()
    );
}

#[test]
fn no_answers_leave_both_retry_and_manual_entry_on_screen() {
    let visit = Visit::new(8);
    let empty = visit.setup.found();
    assert_eq!(empty.title, "No Servers Found");
    assert_eq!(empty.rows[0].id, "discover");
    assert!(empty.rows[0].help.contains("same network"));
    assert_eq!(empty.rows[1].id, "address");
    assert!(empty.rows[1].help.contains("8096"));
}

#[test]
fn a_lost_login_clears_the_former_visitors_access() {
    let mut visit = Visit::new(8);
    let mut s = Sample::default();
    read(&mut visit, &mut s, "home");
    read(&mut visit, &mut s, "access");
    action(&mut visit, &mut s, "control");
    s.sign_out().unwrap();
    assert_eq!(read(&mut visit, &mut s, "home").rows[0].id, "discover");
    assert_eq!(visit.access(), Access::Off);
    assert!(visit.home.is_none());
}
