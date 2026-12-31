// SPDX-License-Identifier: GPL-2.0-or-later
//! The desktop's card and its state through a day on the TV. No program runs here.
use super::super::{Page, ROOT, Visit};
use super::*;
use crate::screen::scene;
use crate::settings::Settings;
use crate::settings::general::PLAYER;
use lumo_line::web::{HEIGHT, MAGIC, WIDTH};
use std::io::Read;

fn frame() -> Frame {
    let black = std::io::repeat(0).take((WIDTH * HEIGHT * 4) as u64);
    Frame::read(MAGIC.as_slice().chain(black)).unwrap()
}

fn row(id: &str, target: &str) -> Row {
    let value = Value::Page {
        id: target.into(),
        summary: String::new(),
    };
    Row::new(id, id, value)
}

/// The Hub's first page, as it is after a visit to another input too.
pub(super) fn show_hub(tv: &mut Tv, name: &str, now: Instant) {
    tv.hub = None;
    tv.select_hub(now);
    tv.hub = Some(Box::new(Visit {
        name: name.into(),
        page: Page {
            title: "Apps and inputs".into(),
            rows: vec![
                row("store", "store"),
                row("inputs", "devices"),
                row("settings", "tools"),
            ],
            ..Page::default()
        },
        read_web: true,
        visible: true,
        ..Visit::default()
    }));
    tv.desktop_found(Found::ALL);
    tv.web_offers(None);
    let rows = &tv.hub.as_ref().unwrap().page.rows;
    let place = rows.iter().position(|row| row.id == CARD).unwrap();
    tv.hub.as_mut().unwrap().focus = Some(place);
    draw(tv);
}

pub(super) fn draw(tv: &mut Tv) {
    let scene = scene(tv, false);
    tv.presented(&scene);
}

pub(super) fn tv(now: Instant) -> Tv {
    let mut tv = Tv::new(Settings::default(), now);
    tv.found(vec![&HUB, &PLAYER]);
    tv.wired_controls(true);
    show_hub(&mut tv, ROOT, now);
    tv
}

pub(super) fn opened(now: Instant) -> (Tv, u64) {
    let mut tv = tv(now);
    tv.act_in_hub(Key::Ok, false, now);
    let ticket = tv.desktop_wish().unwrap().ticket;
    draw(&mut tv);
    tv.desktop_picture(ticket, frame());
    draw(&mut tv);
    (tv, ticket)
}

fn note(tv: &Tv) -> String {
    let page = tv.hub_frame().unwrap().page;
    let row = page.rows.into_iter().find(|row| row.id == CARD).unwrap();
    match row.value {
        Value::Page { summary, .. } => summary,
        _ => panic!("the card leads nowhere"),
    }
}

/// Without a word about the keys, which `controls` has tests for.
fn wished(tv: &mut Tv) -> Option<(u64, bool)> {
    tv.desktop_wish().map(|wish| (wish.ticket, wish.is_visible))
}

fn wish(ticket: u64, is_visible: bool) -> Option<(u64, bool)> {
    Some((ticket, is_visible))
}

#[test]
fn only_an_installed_desktop_has_a_card() {
    let now = Instant::now();
    for name in [ROOT, "apps"] {
        let mut tv = tv(now);
        show_hub(&mut tv, name, now);
        assert_eq!(note(&tv), "Ready");
        tv.desktop_found(Found::default());
        tv.hub.as_mut().unwrap().read_web = true;
        tv.web_offers(Some(&[]));
        let rows = &tv.hub.as_ref().unwrap().page.rows;
        assert!(rows.iter().all(|row| row.id != CARD), "{name}");
    }
}

#[test]
fn the_cards_keep_their_order_below_the_desktop() {
    let now = Instant::now();
    let ids = |tv: &Tv| {
        let rows = &tv.hub.as_ref().unwrap().page.rows;
        rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>()
    };
    // Both pages give the Hub's page back in the same step that opens the desktop.
    let ways: [fn(Instant) -> Tv; 2] = [
        |now| {
            let mut tv = tv(now);
            tv.wired_controls(false);
            tv.act_in_hub(Key::Ok, false, now);
            draw(&mut tv);
            tv.wired_controls(true);
            tv.await_controls(now);
            tv
        },
        |now| {
            let (mut tv, ticket) = opened(now);
            tv.desktop_wants_internet(ticket, now);
            draw(&mut tv);
            tv.act_in_hub(Key::Back, false, now);
            tv
        },
    ];
    let expected = ids(&tv(now));
    for open in ways {
        let mut tv = open(now);
        assert!(tv.desktop_shown() && tv.needs_web_offers());
        // The main loop reads the inventory now, with the desktop on the screen.
        tv.web_offers(Some(&[]));
        let ticket = tv.desktop_wish().unwrap().ticket;
        tv.desktop_ended(ticket, None, now);
        assert_eq!(ids(&tv), expected);
        let visit = tv.hub.as_ref().unwrap();
        assert_eq!(visit.row().unwrap().id, CARD);
    }
}

#[test]
fn the_hubs_own_process_cannot_send_the_card() {
    let mut page = Page {
        title: "Apps".into(),
        rows: vec![row("store", "store")],
        ..Page::default()
    };
    assert!(super::super::valid_page("apps", &page));
    page.rows.push(card());
    assert!(!super::super::valid_page("apps", &page));
}

#[test]
fn the_picture_fills_the_screen_after_it_has_come() {
    let now = Instant::now();
    let mut tv = tv(now);
    assert_eq!(tv.desktop_wish(), None);
    tv.act_in_hub(Key::Ok, false, now);
    let ticket = tv.desktop_wish().unwrap().ticket;
    assert_eq!(wished(&mut tv), wish(ticket, true));
    assert_eq!(tv.hub_frame().unwrap().web, Some(WebView::Opening));
    tv.desktop_picture(ticket + 1, frame());
    assert_eq!(tv.hub_frame().unwrap().web, Some(WebView::Opening));
    // Phones hear its name when the picture is on the screen, not before.
    draw(&mut tv);
    assert_eq!(tv.foreground(), None);
    let first = frame();
    tv.desktop_picture(ticket, first.clone());
    assert_eq!(tv.hub_frame().unwrap().web, Some(WebView::Ready(first)));
    assert_eq!(tv.foreground(), None);
    draw(&mut tv);
    assert_eq!(tv.foreground().as_deref(), Some(CARD));
    // After that there is no limit any more.
    tv.check_hub_time(now + 2 * LIMIT);
    assert_eq!(wished(&mut tv), wish(ticket, true));
}

#[test]
fn leaving_before_the_first_picture_ends_it() {
    let now = Instant::now();
    for key in [Key::Back, Key::Exit] {
        let mut tv = tv(now);
        tv.act_in_hub(Key::Ok, false, now);
        assert!(tv.desktop_wish().is_some());
        tv.act_in_hub(key, false, now);
        assert_eq!(tv.desktop_wish(), None);
    }
}

#[test]
fn every_way_out_pauses_it_and_the_card_brings_it_back() {
    let now = Instant::now();
    let ways: [fn(&mut Tv, Instant); 5] = [
        |tv, now| _ = tv.act_in_hub(Key::Back, false, now),
        |tv, now| _ = tv.act_in_hub(Key::Exit, false, now),
        |tv, now| _ = tv.show_open(Input::ALL[0], now),
        |tv, now| _ = tv.switch_off(now),
        |tv, now| {
            tv.switch_off(now);
            tv.wake(None, now);
        },
    ];
    for (i, leave) in ways.into_iter().enumerate() {
        let (mut tv, ticket) = opened(now);
        assert_eq!(wished(&mut tv), wish(ticket, true), "{i}");
        leave(&mut tv, now);
        assert_eq!(wished(&mut tv), wish(ticket, false), "{i}");
        assert_ne!(tv.foreground().as_deref(), Some(CARD), "{i}");
        // It crossed with the pause and is the newest one.
        let last = frame();
        tv.desktop_picture(ticket, last.clone());
        if tv.is_asleep() {
            continue;
        }
        show_hub(&mut tv, ROOT, now);
        assert_eq!(note(&tv), "Paused", "{i}");
        tv.act_in_hub(Key::Ok, false, now);
        assert_eq!(wished(&mut tv), wish(ticket, true), "{i}");
        assert_eq!(tv.hub_frame().unwrap().web, Some(WebView::Ready(last)));
    }
}

#[test]
fn a_menu_covers_it_without_a_pause() {
    let now = Instant::now();
    let (mut tv, ticket) = opened(now);
    tv.press(Key::Menu, now);
    assert!(tv.menu().is_some());
    assert!(tv.hub_frame().unwrap().covered);
    assert_eq!(wished(&mut tv), wish(ticket, true));
    assert_eq!(tv.foreground(), None);
}

#[test]
fn it_ends_with_the_hubs_switch_and_not_with_its_process() {
    let now = Instant::now();
    let (mut tv, ticket) = opened(now);
    tv.hub_running(false, now);
    assert_eq!(wished(&mut tv), wish(ticket, false));
    tv.hub_running(true, now);
    tv.settings.set(&HUB, Input::APP, 0);
    assert_eq!(tv.desktop_wish(), None);
}

#[test]
fn an_end_leads_back_to_the_card_with_the_reason() {
    let now = Instant::now();
    let (mut tv, ticket) = opened(now);
    tv.desktop_ended(ticket + 1, Some(Why::Crashed), now);
    assert!(tv.desktop_shown());
    tv.desktop_ended(ticket, Some(Why::Crashed), now);
    assert!(!tv.desktop_shown());
    assert_eq!(tv.desktop_wish(), None);
    assert_eq!(note(&tv), "Ready");
    let said = |tv: &Tv| tv.notice.as_ref().map(|(text, _)| text.clone());
    assert_eq!(said(&tv).unwrap(), "Desktop closed unexpectedly.");

    // Somebody has closed it.
    let (mut tv, ticket) = opened(now);
    tv.desktop_ended(ticket, None, now);
    assert!(!tv.desktop_shown());
    assert_eq!(said(&tv), None);

    // Nobody who watches something else has to know.
    let (mut tv, ticket) = opened(now);
    tv.show_open(Input::ALL[0], now);
    tv.desktop_ended(ticket, Some(Why::Crashed), now);
    assert_eq!(said(&tv), None);
}

#[test]
fn a_program_that_hangs_is_given_up() {
    let now = Instant::now();
    let mut tv = tv(now);
    tv.act_in_hub(Key::Ok, false, now);
    assert_eq!(tv.hub_deadline(), Some(now + LIMIT));
    tv.check_hub_time(now + LIMIT);
    assert_eq!(tv.desktop_wish(), None);
    let (text, _) = tv.notice.as_ref().unwrap();
    assert_eq!(text, "Desktop didn’t start. Try opening it again.");
}

#[test]
fn a_long_way_back_from_the_storage_shows_the_page_for_opening() {
    let now = Instant::now();
    let shown = |tv: &Tv| tv.hub_frame().unwrap().web.unwrap();
    type News = fn(&mut Tv, u64);
    let ends: [News; 2] = [
        |tv, ticket| tv.desktop_is_back(ticket),
        |tv, ticket| tv.desktop_picture(ticket, frame()),
    ];
    for end in ends {
        let (mut tv, ticket) = opened(now);
        tv.act_in_hub(Key::Back, false, now);
        draw(&mut tv);
        assert_eq!(note(&tv), "Paused");
        tv.act_in_hub(Key::Ok, false, now);
        draw(&mut tv);
        tv.desktop_comes_back(ticket, now);
        assert_eq!(tv.hub_deadline(), Some(now + PATIENCE));
        assert!(matches!(shown(&tv), WebView::Ready(_)), "its last picture");
        tv.check_hub_time(now + PATIENCE);
        assert_eq!(shown(&tv), WebView::Opening);
        assert_eq!(tv.hub_deadline(), None, "it is never given up");
        assert_eq!(wished(&mut tv), wish(ticket, true));
        end(&mut tv, ticket);
        assert!(matches!(shown(&tv), WebView::Ready(_)));
    }
    // One that is back in time never shows it.
    let (mut tv, ticket) = opened(now);
    tv.desktop_comes_back(ticket, now);
    tv.desktop_is_back(ticket);
    assert_eq!(tv.hub_deadline(), None);
}

#[test]
fn unsaved_work_is_on_the_card_until_somebody_looks() {
    let now = Instant::now();
    let (mut tv, ticket) = opened(now);
    tv.act_in_hub(Key::Back, false, now);
    draw(&mut tv);
    tv.desktop_unsaved(ticket);
    assert_eq!(note(&tv), "Unsaved changes");
    tv.act_in_hub(Key::Ok, false, now);
    assert_eq!(wished(&mut tv), wish(ticket, true));
    tv.act_in_hub(Key::Back, false, now);
    assert_eq!(note(&tv), "Paused");
}

#[test]
fn the_browser_entry_has_an_answer_for_whoever_chose_it() {
    let now = Instant::now();
    let (mut tv, ticket) = opened(now);
    tv.desktop_no_browser(ticket + 1, now);
    assert!(tv.notice.is_none());
    tv.desktop_no_browser(ticket, now);
    assert_eq!(tv.notice.take().unwrap().0, NO_BROWSER);
    assert!(tv.desktop_shown());
    // It can cross with the way out.
    tv.act_in_hub(Key::Back, false, now);
    tv.desktop_no_browser(ticket, now);
    assert!(tv.notice.is_none());
}

#[test]
fn a_locked_desktop_asks_for_the_pin_every_time() {
    let now = Instant::now();
    let mut tv = tv(now);
    tv.set_pin(Some("4711")).unwrap();
    tv.settings.lock_app(CARD, true);
    let mut ticket = None;
    for _ in 0..2 {
        show_hub(&mut tv, ROOT, now);
        assert_eq!(note(&tv), "PIN required");
        tv.act_in_hub(Key::Ok, false, now);
        assert!(!tv.desktop_shown());
        assert!(tv.keyboard().unwrap().is_pin());
        tv.answer(r#"{"order":"type","text":"4711"}"#, now);
        tv.press(Key::Ok, now);
        assert!(tv.desktop_shown());
        let wish = tv.desktop_wish().unwrap();
        assert_eq!(wish.ticket, *ticket.get_or_insert(wish.ticket));
        tv.desktop_picture(wish.ticket, frame());
        draw(&mut tv);
        tv.release();
        tv.act_in_hub(Key::Back, false, now);
    }
}

#[test]
fn every_reason_has_words_in_every_language() {
    use crate::language::{Language, check, speak, tell};
    for text in Why::ALL.map(words).into_iter().chain([
        NAME,
        HELP,
        NO_BROWSER,
        "Unsaved changes",
        "Ready",
        "Paused",
    ]) {
        speak(Language::Spanish, || tell(text));
        speak(Language::French, || tell(text));
    }
    assert_eq!(check::missing(), Vec::<String>::new());
}
