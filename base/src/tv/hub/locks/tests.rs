// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::guest::Reply;
use crate::keys::Key;
use crate::screen::scene;
use crate::settings::{Settings, general::HUB};
use lumo_line::{
    page::{self, Order},
    web::App,
};

fn link(id: &str, target: &str) -> Row {
    Row::new(
        id,
        "Scores",
        Value::Page {
            id: target.into(),
            summary: String::new(),
        },
    )
}

fn tv(now: Instant, name: &str, row: Row) -> Tv {
    let mut t = Tv::new(Settings::default(), now);
    t.found(vec![&HUB]);
    t.select_hub(now);
    t.set_pin(Some("4711")).unwrap();
    t.hub = Some(Box::new(Visit {
        name: name.into(),
        page: Page {
            title: "Local".into(),
            rows: vec![row],
            ..Page::default()
        },
        focus: Some(0),
        read_web: name == "apps",
        ..Default::default()
    }));
    t
}

fn key(tv: &mut Tv, key: Key, now: Instant) {
    tv.presented(&scene(tv, false));
    tv.press(key, now);
    tv.release();
}

fn pin(tv: &mut Tv, pin: &str, now: Instant) {
    assert!(tv.keyboard().is_some_and(|k| k.is_pin()));
    let order = format!(r#"{{"order":"type","text":"{pin}"}}"#);
    tv.answer(&order, now);
    key(tv, Key::Ok, now);
}

fn apps(now: Instant) -> Tv {
    let mut t = tv(now, "apps", link("app.scores", "run.scores.0.0.0"));
    t.web_offers(Some(&[App {
        name: "Library".into(),
        id: "litefin".into(),
        enabled: true,
        online: true,
        saved_login: true,
    }]));
    t
}

fn choose(t: &mut Tv, id: &str, now: Instant) {
    let visit = t.hub.as_mut().unwrap();
    visit.focus = Some(visit.page.rows.iter().position(|r| r.id == id).unwrap());
    key(t, Key::Ok, now);
}

#[test]
fn foreground_reports_no_local_counters_or_destination_under_a_pin() {
    let now = Instant::now();
    let mut t = tv(now, "run.hdmi1.5.9.21", link("next", "run.hdmi1.6.9.22"));
    t.presented(&scene(&t, false));
    assert_eq!(t.foreground().as_deref(), Some("app.hdmi1"));
    assert!(!t.pointer_available());
    key(&mut t, Key::Ok, now);
    assert_eq!(t.foreground(), None);
    let mut t = apps(now);
    t.settings.lock_app("app.scores", true);
    choose(&mut t, "app.scores", now);
    assert!(t.keyboard().unwrap().is_pin());
    assert_eq!(t.foreground(), None);
}

#[test]
fn the_same_app_from_watch_details_or_apps_needs_the_pin() {
    let now = Instant::now();
    for (name, id) in [
        ("watch", "app.scores"),
        ("detail.scores", "open"),
        ("apps", "app.scores"),
    ] {
        let mut t = tv(now, name, link(id, "run.scores.0.0.0"));
        t.settings.lock_app("app.scores", true);
        key(&mut t, Key::Ok, now);
        assert!(t.ask_hub().is_none());
        pin(&mut t, "9401", now);
        assert!(t.ask_hub().is_none());
        pin(&mut t, "4711", now);
        let ask = t.ask_hub().unwrap();
        let Order::Page(address) = &ask.order else {
            panic!()
        };
        let page = Page {
            title: "Scores".into(),
            rows: vec![link("more", "run.scores.0.1.0")],
            ..Page::default()
        };
        let lines = Some(ask.order.answer(Ok(page.lines(address))));
        assert!(t.hear_hub(&Reply { ask, lines }, now));
        key(&mut t, Key::Ok, now);
        assert!(t.ask_hub().is_some() && t.keyboard().is_none(), "same game");
    }
}

#[test]
fn every_toggle_needs_the_pin_and_only_the_chosen_app_changes() {
    let now = Instant::now();
    let mut t = apps(now);
    choose(&mut t, LINK, now);
    let page = t.hub_frame().unwrap().page;
    assert_eq!(page.rows.len(), 3, "one row even with a saved sign-in");
    assert_eq!(page.title, TITLE);
    choose(&mut t, "app.scores", now);
    assert!(!t.settings.app_locked("app.scores"));
    pin(&mut t, "4711", now);
    assert!(t.settings.app_locked("app.scores"));
    assert!(!t.settings.app_locked("web.litefin"));
    choose(&mut t, "web.litefin", now);
    pin(&mut t, "4711", now);
    assert!(t.settings.app_locked("web.litefin"));
    choose(&mut t, "app.scores", now);
    key(&mut t, Key::Back, now);
    assert!(t.settings.app_locked("app.scores"));
    key(&mut t, Key::Back, now);
    assert_eq!(t.hub.as_ref().unwrap().row().unwrap().id, LINK);
    choose(&mut t, "web.litefin", now);
    assert!(t.web_visit().is_none());
    pin(&mut t, "4711", now);
    let ticket = t.web_visit().unwrap();
    t.web_stopped(ticket, now);
    choose(&mut t, "web.litefin", now);
    assert!(t.web_visit().is_none() && t.keyboard().is_some());
}

#[test]
fn neither_a_web_sign_in_nor_an_app_removal_bypasses_the_pin() {
    let now = Instant::now();
    let mut t = apps(now);
    t.settings.lock_app("web.litefin", true);
    choose(&mut t, "account.litefin", now);
    assert!(t.hub.as_ref().unwrap().account.is_none());
    pin(&mut t, "4711", now);
    assert!(t.hub.as_ref().unwrap().account.is_some());
    let mut t = tv(now, "remove.scores", link("remove", "do.9.remove.scores"));
    key(&mut t, Key::Ok, now);
    assert!(t.ask_hub().is_none());
    pin(&mut t, "4711", now);
    assert!(matches!(t.ask_hub().unwrap().order, Order::Choose{row,..} if row == "remove"));
}

#[test]
fn changed_selection_exit_and_late_pin_cannot_launch() {
    let now = Instant::now();
    let mut t = apps(now);
    t.settings.lock_app("web.litefin", true);
    choose(&mut t, "web.litefin", now);
    let ticket = t.hub_ticket;
    t.hub.as_mut().unwrap().focus = Some(0);
    pin(&mut t, "4711", now);
    assert!(t.web_visit().is_none() && t.ask_hub().is_none());
    choose(&mut t, "web.litefin", now);
    t.approve_app(ticket, now);
    assert!(t.web_visit().is_none());
    key(&mut t, Key::Exit, now);
    assert!(t.hub_selected() && t.keyboard().is_none() && t.web_visit().is_none());
}

#[test]
fn the_guest_cannot_redirect_a_read_into_a_running_app() {
    let now = Instant::now();
    let mut t = tv(now, "apps", link("store", "store"));
    key(&mut t, Key::Ok, now);
    let ask = t.ask_hub().unwrap();
    let Order::Page(address) = &ask.order else {
        panic!()
    };
    let page = Page {
        title: "Scores".into(),
        rows: vec![link("more", "run.scores.0.1.0")],
        ..Page::default()
    };
    let mut lines = page.lines(address);
    lines.insert(0, page::go("run.scores.0.0.0"));
    let lines = Some(ask.order.answer(Ok(lines)));
    t.hear_hub(&Reply { ask, lines }, now);
    assert!(t.hub.is_none());
}

#[test]
fn a_refused_or_malformed_app_leaves_its_launching_card_selected() {
    let now = Instant::now();
    for lines in [None, Some(vec!["bad page".into()])] {
        let mut t = tv(now, "apps", link("app.scores", "run.scores.0.0.0"));
        key(&mut t, Key::Ok, now);
        let ask = t.ask_hub().unwrap();
        t.hear_hub(&Reply { ask, lines }, now);
        t.presented(&scene(&t, false));
        assert!(t.hub_selected() && t.hub_ready());
        assert_eq!(t.hub.as_ref().unwrap().row().unwrap().id, "app.scores");
        assert!(t.choice().is_none());
    }
}
