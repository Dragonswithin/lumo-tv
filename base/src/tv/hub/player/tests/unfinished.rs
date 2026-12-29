// SPDX-License-Identifier: GPL-2.0-or-later
//! Another input in the middle of a film, and what Player shows when somebody comes back.
use super::*;

const HOUR: Duration = Duration::from_secs(3600);

/// The first page of somebody who is signed in, or not.
fn first(is_signed_in: bool) -> Vec<Row> {
    let mut rows = links();
    let id = if is_signed_in { "search" } else { "discover" };
    rows.push(Row::new(id, "Search", Value::Action));
    rows
}

/// Leave Player and open it again until its first page has come.
fn again(tv: &mut Tv, is_signed_in: bool, now: Instant) {
    press(tv, Key::Exit, now);
    assert!(tv.player_visit().is_none());
    let another = apps(now, false);
    tv.hub = another.hub;
    press(tv, Key::Ok, now);
    let ticket = tv.player_visit().unwrap();
    tv.player_ready(ticket, now);
    answer(tv, ROOT, first(is_signed_in), now);
}

fn asked(tv: &mut Tv) -> Option<String> {
    let Request::Page(address) = tv.ask_hub()?.order else {
        panic!()
    };
    let (_, name) = player::read_address(&address).unwrap();
    Some(name.into())
}

#[test]
fn a_film_that_was_cut_off_comes_back_with_resume_first() {
    let now = Instant::now();
    let (mut tv, _) = playing(now);
    again(&mut tv, true, now + HOUR);
    let resume = Row::new("resume", "Resume at 0:20", Value::Action);
    let play = Row::new("play", "Play from Beginning", Value::Action);
    answer(&mut tv, "title.0", vec![resume, play], now + HOUR);
    let visit = tv.hub.as_ref().unwrap();
    assert_eq!(visit.row().unwrap().id, "resume");
    // Back leads to the first page, and nothing brings the film back again.
    press(&mut tv, Key::Back, now + HOUR);
    assert_eq!(asked(&mut tv).as_deref(), Some(ROOT));
    again(&mut tv, true, now + 2 * HOUR);
    assert_eq!(asked(&mut tv), None);
}

#[test]
fn only_a_film_that_nobody_has_ended_comes_back() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    tv.player_news(ticket, News::Nothing(None), now);
    again(&mut tv, true, now);
    assert_eq!(asked(&mut tv), None);
    // Too long ago, or somebody has signed out in the meantime.
    let (mut tv, _) = playing(now);
    again(&mut tv, true, now + 4 * HOUR);
    assert_eq!(asked(&mut tv), None);
    let (mut tv, _) = playing(now);
    again(&mut tv, false, now);
    assert_eq!(asked(&mut tv), None);
}

#[test]
fn a_page_leads_to_its_film_and_a_list_of_songs_does_not() {
    let now = Instant::now();
    let News::Film(film) = report(State::Plays, 20, 0) else {
        unreachable!()
    };
    let song = Film {
        kind: lumo_line::player::Content::Song,
        ..film.clone()
    };
    let page = |film: &Film, page| Unfinished::of(film, page, now)?.page(now);
    assert_eq!(page(&film, Some("title.a1")).as_deref(), Some("title.a1"));
    assert_eq!(
        page(&film, Some("chapters.a1")).as_deref(),
        Some("title.a1")
    );
    for other in [Some("list.a1"), Some("found"), None] {
        assert_eq!(page(&film, other), None);
    }
    assert_eq!(page(&song, Some("title.a1")), None);
}
