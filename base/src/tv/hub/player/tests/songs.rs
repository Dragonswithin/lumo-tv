// SPDX-License-Identifier: GPL-2.0-or-later
//! Music from a list of songs to the end: what its keys mean, and what stays on the screen. A book
//! is the same with other arrows.
use super::*;
use lumo_line::player::Content;

const LIST: &str = "list.0-songs";
const NAMES: [&str; 3] = ["Morning", "Noon", "Evening"];

fn rows(prefix: &str, chosen: Option<usize>) -> Vec<Row> {
    let row = |(at, name): (usize, &&str)| {
        let value = Value::Pick {
            chosen: chosen == Some(at),
            note: "3:20".into(),
        };
        Row::new(&format!("{prefix}{at}"), name, value)
    };
    NAMES.iter().enumerate().map(row).collect()
}

fn news(at: usize, state: State, seconds: u64, taken: u64) -> News {
    News::Film(Film {
        state,
        title: NAMES[at].into(),
        about: "The Lanterns".into(),
        position: Duration::from_secs(seconds),
        length: Some(Duration::from_secs(200)),
        taken,
        item: at as u64 + 1,
        video: false,
        seekable: true,
        captions: None,
        kind: Content::Song,
        next: NAMES.get(at + 1).map(|name| (*name).into()),
        art: String::new(),
        skips: Vec::new(),
        format: None,
    })
}

/// The first song of the list plays.
fn hearing(now: Instant) -> (Tv, u64) {
    let mut tv = open(now);
    let ticket = tv.player_visit().unwrap();
    let list = Value::Page {
        id: LIST.into(),
        summary: String::new(),
    };
    answer(&mut tv, ROOT, vec![Row::new("music", "Music", list)], now);
    press(&mut tv, Key::Ok, now);
    answer(&mut tv, LIST, rows("", None), now);
    tv.presented(&scene(&tv, false));
    press(&mut tv, Key::Ok, now);
    let ask = tv.ask_hub().unwrap();
    assert!(matches!(&ask.order, Request::Choose { row, .. } if row == "0"));
    assert!(tv.player_link(ticket));
    send(&mut tv, ask, LIST, rows("", None), now);
    tv.player_news(ticket, news(0, State::Opening, 0, 0), now);
    // The list stays until there is something to hear.
    let frame = tv.hub_frame().unwrap();
    assert!(frame.player.is_none() && frame.pending);
    // The chips have sound from an app now, and see the page of the TV as their picture.
    tv.film(true);
    tv.pass(now);
    tv.picture(Some(crate::picture::OWN), now);
    tv.player_news(ticket, news(0, State::Plays, 0, 0), now);
    (tv, ticket)
}

/// The same as a chapter of a book.
fn chapter(at: usize, state: State, seconds: u64, taken: u64) -> News {
    let News::Film(mut film) = news(at, state, seconds, taken) else {
        unreachable!()
    };
    film.kind = Content::Chapter;
    News::Film(film)
}

#[test]
fn transport_cannot_skip_twice_or_target_the_next_song_with_the_same_name() {
    use serde_json::json;
    let now = Instant::now();
    let (mut tv, ticket) = hearing(now);
    let song = transport(&mut tv, now, json!({})).unwrap();
    assert_eq!(song["kind"], "song");
    assert_eq!(song["about"], "The Lanterns");
    assert_eq!(song["next"], true);
    let next = json!({"action":"next","id":song["id"]});
    let loading = transport(&mut tv, now, next.clone()).unwrap();
    assert_eq!(loading["state"], "opening");
    assert!(transport(&mut tv, now, next.clone()).is_none());
    assert_eq!(tv.player_order(), Some(Control::Next));
    assert!(transport(&mut tv, now, next.clone()).is_none());
    let News::Film(mut second) = news(1, State::Plays, 0, 1) else {
        unreachable!()
    };
    second.title = NAMES[0].into();
    tv.player_news(ticket, News::Film(second), now);
    let again = transport(&mut tv, now, json!({})).unwrap();
    assert_ne!(song["id"], again["id"]);
    assert_eq!(song["title"], again["title"]);
    assert!(transport(&mut tv, now, next).is_none());
    let previous = json!({"action":"previous","id":again["id"]});
    assert!(transport(&mut tv, now, previous).is_some());
    assert_eq!(tv.player_order(), Some(Control::Previous));
    tv.player_news(ticket, news(2, State::Plays, 0, 2), now);
    let last = transport(&mut tv, now, json!({})).unwrap();
    assert_eq!(last["next"], false);
    let next = json!({"action":"next","id":last["id"]});
    assert!(transport(&mut tv, now, next).is_none());
    assert!(tv.player_order().is_none());
}

#[test]
fn transport_chapter_start_stays_absolute_even_if_a_key_queues_it() {
    use serde_json::json;
    let now = Instant::now();
    let (mut tv, ticket) = hearing(now);
    tv.player_news(ticket, chapter(1, State::Plays, 4, 0), now);
    let book = transport(&mut tv, now, json!({})).unwrap();
    assert_eq!(book["kind"], "chapter");
    let jump = json!({"action":"seek","id":book["id"],"position_ms":0});
    assert!(transport(&mut tv, now, jump).is_some());
    press(&mut tv, Key::Pause, now);
    assert_eq!(tv.player_order(), Some(Control::Pause));
    tv.player_news(ticket, chapter(1, State::Paused, 4, 1), now);
    assert_eq!(tv.player_order(), Some(Control::SeekHere(Duration::ZERO)));
}

fn title(tv: &Tv) -> String {
    tv.player_picture().unwrap().bar.unwrap().title
}

#[test]
fn music_stays_on_the_screen_and_counts_the_seconds() {
    let now = Instant::now();
    let (mut tv, ticket) = hearing(now);
    for second in [1, 5, 30] {
        let then = now + Duration::from_secs(second);
        tv.pass(then);
        let picture = tv.player_picture().unwrap();
        assert!(!picture.visible);
        assert_eq!(picture.bar.unwrap().position.as_secs(), second);
        // A word from Player is due every ten seconds.
        tv.player_news(ticket, news(0, State::Plays, second, 0), then);
    }
    let then = now + Duration::from_secs(31);
    press(&mut tv, Key::Ok, then);
    assert_eq!(tv.player_order(), Some(Control::Pause));
    tv.player_news(ticket, news(0, State::Paused, 31, 1), then);
    // That the TV turns off without a picture is not for music.
    let later = then + Duration::from_secs(4000);
    tv.pass(later);
    assert!(!tv.is_asleep());
    let bar = tv.player_picture().unwrap().bar.unwrap();
    assert_eq!((bar.state, bar.position.as_secs()), (State::Paused, 31));
    // The way back is the list, on the row of the song.
    press(&mut tv, Key::Back, later);
    assert_eq!(tv.player_order(), Some(Control::Stop));
    tv.player_news(ticket, News::Nothing(None), later);
    let ask = tv.ask_hub().unwrap();
    assert!(matches!(&ask.order, Request::Page(name) if name.ends_with(LIST)));
    send(&mut tv, ask, LIST, rows("", None), later);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(0));
}

#[test]
fn the_arrows_change_the_song_and_the_other_keys_the_place() {
    let now = Instant::now();
    let (mut tv, ticket) = hearing(now);
    press(&mut tv, Key::Right, now);
    // Nobody knows yet what plays then.
    press(&mut tv, Key::Right, now);
    assert_eq!(tv.player_order(), Some(Control::Next));
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Left, now);
    assert_eq!(tv.player_order(), None);
    // What Player has said before it heard of the key does not count.
    tv.player_news(ticket, news(0, State::Plays, 1, 0), now);
    assert_eq!(
        tv.player_picture().unwrap().bar.unwrap().state,
        State::Opening
    );
    for (at, taken) in [(1, 1), (2, 2)] {
        tv.player_news(ticket, news(at, State::Opening, 0, taken), now);
        assert_eq!(title(&tv), NAMES[at]);
        press(&mut tv, Key::Right, now);
        let expected = (at < 2).then_some(Control::Next);
        assert_eq!(tv.player_order(), expected);
    }
    tv.player_news(ticket, news(2, State::Plays, 30, 2), now);
    press(&mut tv, Key::Forward, now);
    let to = Duration::from_secs(40);
    assert_eq!(tv.player_order(), Some(Control::Seek(to)));
    tv.player_news(ticket, news(2, State::Plays, 40, 3), now);
    press(&mut tv, Key::Left, now);
    assert_eq!(tv.player_order(), Some(Control::Previous));
}

#[test]
fn the_list_over_the_music_follows_it() {
    let now = Instant::now();
    let (mut tv, ticket) = hearing(now);
    press(&mut tv, Key::Down, now);
    answer(&mut tv, player::TRACKS, rows("song.", Some(0)), now);
    assert!(tv.player_picture().is_none());
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Down, now);
    tv.player_news(ticket, news(0, State::Plays, 190, 0), now);
    assert!(tv.ask_hub().is_none());
    // The next song has begun. The focus stays where a person has put it.
    tv.player_news(ticket, news(1, State::Plays, 0, 0), now);
    answer(&mut tv, player::TRACKS, rows("song.", Some(1)), now);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(2));
    press(&mut tv, Key::Ok, now);
    let ask = tv.ask_hub().unwrap();
    assert!(matches!(&ask.order, Request::Choose { row, .. } if row == "song.2"));
    tv.player_news(ticket, news(2, State::Opening, 0, 0), now);
    send(&mut tv, ask, player::TRACKS, rows("song.", Some(2)), now);
    assert!(tv.ask_hub().is_none());
    press(&mut tv, Key::Back, now);
    assert_eq!(title(&tv), "Evening");
}

#[test]
fn in_a_book_the_arrows_go_back_and_forth() {
    let now = Instant::now();
    let (mut tv, ticket) = hearing(now);
    let to = |seconds| Some(Control::Seek(Duration::from_secs(seconds)));
    tv.player_news(ticket, chapter(1, State::Plays, 30, 0), now);
    assert!(!tv.player_picture().unwrap().visible);
    press(&mut tv, Key::Right, now);
    assert_eq!(tv.player_order(), to(40));
    // Two more steps wait for the answer to the first one.
    press(&mut tv, Key::Left, now);
    press(&mut tv, Key::Left, now);
    assert_eq!(tv.player_order(), None);
    tv.player_news(ticket, chapter(1, State::Opening, 40, 1), now);
    assert_eq!(tv.player_order(), to(20));
    tv.player_news(ticket, chapter(1, State::Plays, 4, 2), now);
    press(&mut tv, Key::Left, now);
    assert_eq!(tv.player_order(), to(0));
    press(&mut tv, Key::Right, now);
    // That was in the chapter before. The step from here meant another place.
    tv.player_news(ticket, chapter(0, State::Opening, 194, 3), now);
    assert_eq!((title(&tv), tv.player_order()), ("Morning".into(), None));
    let bar = tv.player_picture().unwrap().bar.unwrap();
    assert_eq!(bar.position, Duration::from_secs(194));
}

fn return_after_list_play(book: bool, start: &str) -> String {
    let now = Instant::now();
    let mut tv = open(now);
    let ticket = tv.player_visit().unwrap();
    let list = Value::Page {
        id: LIST.into(),
        summary: String::new(),
    };
    answer(
        &mut tv,
        ROOT,
        vec![Row::new("library", "Library", list)],
        now,
    );
    press(&mut tv, Key::Ok, now);
    let items = |played: bool| {
        let mut all = vec![Row::new("play", "Play", Value::Action)];
        if book {
            if played {
                all.insert(0, Row::new("resume", "Resume", Value::Action));
            }
        } else {
            all.push(Row::new("shuffle", "Shuffle", Value::Action));
        }
        all.extend(rows("", None));
        all
    };
    answer(&mut tv, LIST, items(false), now);
    if start == "0" {
        press(&mut tv, Key::Down, now);
    }
    press(&mut tv, Key::Ok, now);
    let ask = tv.ask_hub().unwrap();
    assert!(matches!(&ask.order, Request::Choose { row, .. } if row == start));
    assert!(tv.player_link(ticket));
    send(&mut tv, ask, LIST, items(false), now);
    let report = if book { chapter } else { news };
    tv.player_news(ticket, report(0, State::Opening, 0, 0), now);
    tv.film(true);
    tv.pass(now);
    tv.picture(Some(crate::picture::OWN), now);
    tv.player_news(ticket, report(0, State::Plays, 1, 0), now);
    tv.player_news(ticket, report(2, State::Plays, 15, 0), now);
    press(&mut tv, Key::Back, now);
    assert_eq!(tv.player_order(), Some(Control::Stop));
    tv.player_news(ticket, News::Nothing(None), now);
    tv.pass(now);
    answer(&mut tv, LIST, items(true), now);
    press(&mut tv, Key::Ok, now);
    let Request::Choose { row, .. } = tv.ask_hub().unwrap().order else {
        panic!("No choice on the list");
    };
    row
}

#[test]
fn back_after_starting_an_album_restores_the_play_row() {
    assert_eq!(return_after_list_play(false, "play"), "play");
}

#[test]
fn back_after_starting_a_book_selects_resume_when_it_appears() {
    assert_eq!(return_after_list_play(true, "play"), "resume");
}

#[test]
fn returning_to_a_chapter_keeps_the_chapter_when_resume_appears() {
    assert_eq!(return_after_list_play(true, "0"), "0");
}
