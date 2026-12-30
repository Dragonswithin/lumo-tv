// SPDX-License-Identifier: GPL-2.0-or-later
//! Which picture the base asks for, and where the answer can be seen.
use super::*;
use lumo_line::player::{Content, art::Art};

fn art(name: &str) -> Art {
    Art {
        size: [1, 1],
        colors: vec![1, 2, 3],
        ..Art::none(name)
    }
}

/// Six films with a poster. The first two share one, like two episodes.
fn shelf(tv: &mut Tv, now: Instant) {
    let mut rows = links();
    for (row, art) in rows.iter_mut().zip(["a", "a", "b", "c", "d", "e"]) {
        row.art = art.into();
    }
    answer(tv, ROOT, rows, now);
}

fn shown(tv: &Tv) -> Option<String> {
    let art = tv.hub_frame().unwrap().art?;
    Some(art.name.clone())
}

#[test]
fn the_row_with_the_focus_comes_first_and_then_its_neighbors() {
    let now = Instant::now();
    let mut tv = open(now);
    let ticket = tv.player_visit().unwrap();
    // The first page is still open.
    assert_eq!(tv.player_look(now), None);
    shelf(&mut tv, now);
    assert_eq!(tv.player_look(now).as_deref(), Some("a"));
    assert_eq!(tv.player_look(now), None);
    assert_eq!(shown(&tv), None);
    // An answer of another visit is not for this one.
    tv.player_art(ticket + 1, art("a"));
    assert_eq!(shown(&tv), None);
    tv.player_art(ticket, art("a"));
    assert_eq!(shown(&tv).as_deref(), Some("a"));
    assert_eq!(tv.player_look(now).as_deref(), Some("b"));
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Down, now);
    // The answer for a row that somebody has left is kept for the way back.
    tv.player_art(ticket, art("b"));
    assert_eq!(shown(&tv), None);
    for name in ["c", "d", "e"] {
        assert_eq!(tv.player_look(now).as_deref(), Some(name));
        tv.player_art(ticket, art(name));
    }
    assert_eq!(tv.player_look(now), None);
    assert_eq!(shown(&tv).as_deref(), Some("c"));
    press(&mut tv, Key::Up, now);
    assert_eq!(shown(&tv).as_deref(), Some("b"));
}

#[test]
fn a_film_is_alone_and_a_song_has_its_cover() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    for row in &mut tv.hub.as_mut().unwrap().page.rows {
        row.art = "a".into();
    }
    assert_eq!(tv.player_look(now), None);
    let News::Film(film) = report(State::Plays, 21, 0) else {
        unreachable!()
    };
    let film = Film {
        kind: Content::Song,
        art: "cover".into(),
        ..film
    };
    tv.player_news(ticket, News::Film(film), now);
    assert_eq!(tv.player_look(now).as_deref(), Some("cover"));
    assert!(tv.player_picture().unwrap().art.is_none());
    tv.player_art(ticket, art("cover"));
    assert_eq!(tv.player_picture().unwrap().art.unwrap().name, "cover");
    // All of them go with the visit.
    tv.player_failed(ticket, now);
    assert_eq!(tv.player_look(now), None);
}

#[test]
fn only_the_visible_album_covers_are_requested_with_the_focus_first() {
    let now = Instant::now();
    let mut tv = open(now);
    let ticket = tv.player_visit().unwrap();
    let mut rows = links();
    for (at, row) in rows.iter_mut().enumerate() {
        row.art = format!("art{at}");
    }
    let ask = tv.ask_hub().unwrap();
    send_page(&mut tv, ask, "list.albums", rows, "Albums", now);
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Right, now);
    for at in [7, 0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11] {
        let name = tv.player_look(now).unwrap();
        assert_eq!(name, format!("art{at}"));
        tv.player_art(ticket, art(&name));
    }
    assert!(tv.player_look(now).is_none());
    assert_eq!(tv.hub_frame().unwrap().covers.len(), 12);
    press(&mut tv, Key::Down, now);
    assert_eq!(tv.player_look(now).as_deref(), Some("art13"));
    assert_eq!(tv.hub_frame().unwrap().covers.len(), 6);
}
