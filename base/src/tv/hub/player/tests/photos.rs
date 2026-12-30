// SPDX-License-Identifier: GPL-2.0-or-later
//! Photos on the whole screen: which one is there, what the keys do, and the slide show.
use super::*;
use lumo_line::player::art::{Art, MOST, WHOLE};

const STAY: Duration = Duration::from_secs(8);

fn art(name: &str, size: [u16; 2]) -> Art {
    let points = usize::from(size[0]) * usize::from(size[1]);
    Art {
        name: name.into(),
        size,
        colors: vec![7; 3 * points],
    }
}

/// One of five.
fn photo(number: usize) -> Row {
    photo_of(number, 5)
}

fn photo_of(number: usize, count: usize) -> Row {
    let name = format!("small{number}");
    Row::new(
        &format!("photo{number}"),
        &format!("Photo {number}"),
        Value::Photo(page::Photo {
            name: format!("whole{number}"),
            number,
            count,
        }),
    )
    .with_art(Some(&name))
}

/// An album with a folder before its five photos and a folder in the middle of them.
fn album(tv: &mut Tv, now: Instant) {
    let mut rows: Vec<_> = (1..=5).map(photo).collect();
    let mut folders = links().into_iter();
    rows.insert(3, folders.next().unwrap());
    rows.insert(0, folders.next().unwrap());
    answer(tv, "list.album", rows, now);
}

/// Bring what the base asks for, and return the names.
fn bring(tv: &mut Tv, now: Instant) -> Vec<String> {
    let mut names = Vec::new();
    while let Some(name) = tv.player_look(now) {
        let size = if name.starts_with("whole") {
            WHOLE
        } else {
            MOST
        };
        tv.player_art(tv.player_visit().unwrap(), art(&name, size));
        names.push(name);
        assert!(names.len() < 20, "{names:?}");
    }
    tv.pass(now);
    names
}

/// The photo on the screen, and the title and the number of the words over it.
fn shown(tv: &Tv) -> Option<(String, Option<(String, usize)>)> {
    let photo = tv.hub_frame()?.photo?;
    assert_eq!(photo.words.as_ref().map_or(5, |words| words.number[1]), 5);
    let words = photo.words.map(|words| (words.title, words.number[0]));
    Some((photo.art.name.clone(), words))
}

fn is(name: &str, title: &str, number: usize) -> Option<(String, Option<(String, usize)>)> {
    Some((name.into(), Some((title.into(), number))))
}

fn opened(now: Instant) -> Tv {
    let mut tv = open(now);
    album(&mut tv, now);
    press(&mut tv, Key::Down, now);
    bring(&mut tv, now);
    press(&mut tv, Key::Ok, now);
    tv
}

#[test]
fn a_photo_opens_when_it_is_here_and_leads_back_to_its_place() {
    let now = Instant::now();
    let mut tv = opened(now);
    // The list stays, and says after a while that something is opening.
    let frame = tv.hub_frame().unwrap();
    assert!(frame.photo.is_none() && frame.pending);
    let depth = frame.depth;
    // The next one is there before somebody wants it.
    assert_eq!(bring(&mut tv, now), ["whole1", "whole2"]);
    assert_eq!(shown(&tv), is("whole1", "Photo 1", 1));
    let frame = tv.hub_frame().unwrap();
    assert!(frame.depth == depth + 1 && !frame.pending);
    press(&mut tv, Key::Right, now);
    assert_eq!(shown(&tv), is("whole2", "Photo 2", 2));
    // On the way, the photo before stays. The folder between the photos is none of them.
    press(&mut tv, Key::Right, now);
    assert_eq!(shown(&tv), is("whole2", "Photo 3", 3));
    assert!(tv.hub_frame().unwrap().photo.unwrap().words.unwrap().waits);
    assert_eq!(bring(&mut tv, now), ["whole3", "whole4"]);
    assert_eq!(shown(&tv), is("whole3", "Photo 3", 3));
    press(&mut tv, Key::Right, now);
    assert_eq!(shown(&tv), is("whole4", "Photo 4", 4));
    // On the way back, the one before comes first, and those that are still here not at all.
    press(&mut tv, Key::Left, now);
    press(&mut tv, Key::Left, now);
    assert_eq!(shown(&tv), is("whole2", "Photo 2", 2));
    assert_eq!(bring(&mut tv, now), ["whole1"]);
    // The words go away by themselves, and a key brings them back.
    let later = now + Duration::from_secs(5);
    assert!(tv.next().unwrap() < later);
    tv.pass(later);
    assert_eq!(shown(&tv), Some(("whole2".into(), None)));
    press(&mut tv, Key::Info, later);
    assert_eq!(shown(&tv), is("whole2", "Photo 2", 2));
    press(&mut tv, Key::Back, later);
    let frame = tv.hub_frame().unwrap();
    assert!(frame.photo.is_none() && frame.name == "player.list.album");
    assert_eq!(frame.focus, Some(2));
    // The large ones are gone, and the server hears nothing of all this.
    assert!(tv.ask_hub().is_none());
    let posters = &tv.hub.as_ref().unwrap().player.as_ref().unwrap().posters;
    assert!(posters.get("whole2").is_none());
    press(&mut tv, Key::Ok, later);
    press(&mut tv, Key::Exit, later);
    assert!(tv.hub_selected() && tv.player_visit().is_none());
}

#[test]
fn a_slide_show_waits_for_the_next_photo_and_ends_at_the_last() {
    let mut now = Instant::now();
    let mut tv = opened(now);
    bring(&mut tv, now);
    press(&mut tv, Key::Ok, now);
    tv.pass(now);
    for (number, next) in [(2, "whole3"), (3, "whole4")] {
        now += STAY - Duration::from_millis(1);
        assert!(tv.next().unwrap() <= now + Duration::from_millis(1));
        tv.pass(now);
        assert_ne!(shown(&tv).unwrap().0, format!("whole{number}"));
        now += Duration::from_millis(1);
        tv.pass(now);
        assert_eq!(shown(&tv), Some((format!("whole{number}"), None)));
        assert_eq!(tv.player_look(now).as_deref(), Some(next));
        if number == 3 {
            break;
        }
        tv.player_art(tv.player_visit().unwrap(), art(next, WHOLE));
        tv.pass(now);
    }
    // The server is slow. The photo stays, and nothing runs in circles meanwhile.
    now += STAY;
    tv.pass(now);
    assert_eq!(shown(&tv).unwrap().0, "whole3");
    assert!(tv.next().is_none_or(|next| next > now));
    tv.player_art(tv.player_visit().unwrap(), art("whole4", WHOLE));
    tv.pass(now);
    assert_eq!(shown(&tv).unwrap().0, "whole4");
    bring(&mut tv, now);
    now += STAY;
    tv.pass(now);
    assert_eq!(shown(&tv).unwrap().0, "whole5");
    tv.pass(now);
    now += STAY;
    tv.pass(now);
    let words = || tv.hub_frame().unwrap().photo.unwrap().words;
    assert!(words().is_some_and(|words| !words.plays && words.number == [5, 5]));
    // Another OK begins at the first photo again, and a key for a pause stops it.
    press(&mut tv, Key::PlayPause, now);
    bring(&mut tv, now);
    assert_eq!(shown(&tv), is("whole1", "Photo 1", 1));
    press(&mut tv, Key::Pause, now);
    tv.pass(now + 2 * STAY);
    assert_eq!(shown(&tv).unwrap().0, "whole1");
}

#[test]
fn a_slide_show_keeps_the_tv_on_and_only_while_it_runs() {
    let start = Instant::now();
    let mut now = start;
    let mut tv = open(now);
    let rows = (1..=90).map(|number| photo_of(number, 90)).collect();
    answer(&mut tv, "list.album", rows, now);
    press(&mut tv, Key::Ok, now);
    bring(&mut tv, now);
    press(&mut tv, Key::Play, now);
    let minutes = |count: u64| Duration::from_secs(60 * count);
    while now < start + 90 * STAY {
        now += Duration::from_secs(1);
        assert_eq!(tv.pass(now), None);
        bring(&mut tv, now);
    }
    let words = tv.hub_frame().unwrap().photo.unwrap().words;
    assert!(words.is_some_and(|words| !words.plays && words.number == [90, 90]));
    // The input behind it has had no picture all the time.
    assert_eq!(tv.pass(now + minutes(9)), None);
    assert!(tv.pass(now + minutes(10)).is_some());
}

#[test]
fn a_photo_that_nobody_can_read_is_said_and_skipped() {
    let now = Instant::now();
    let mut tv = opened(now);
    let ticket = tv.player_visit().unwrap();
    assert_eq!(tv.player_look(now).as_deref(), Some("whole1"));
    tv.player_art(ticket, Art::none("whole1"));
    tv.pass(now);
    assert!(tv.hub_frame().unwrap().photo.is_none());
    assert_eq!(
        tv.notice(),
        Some("The server has no picture of this photo.")
    );
    // In the middle of others it has its place, and the arrows lead on.
    press(&mut tv, Key::Down, now);
    press(&mut tv, Key::Ok, now);
    bring(&mut tv, now);
    press(&mut tv, Key::Left, now);
    tv.pass(now);
    let photo = tv.hub_frame().unwrap().photo.unwrap();
    assert!(photo.art.is_none() && photo.words.unwrap().number == [1, 5]);
    press(&mut tv, Key::Right, now);
    assert_eq!(shown(&tv), is("whole2", "Photo 2", 2));
    // Neither a poster nor a cover can take the whole screen.
    press(&mut tv, Key::Back, now);
    for _ in 0..3 {
        press(&mut tv, Key::Down, now);
    }
    while let Some(name) = tv.player_look(now) {
        tv.player_art(ticket, art(&name, WHOLE));
    }
    assert!(tv.hub_frame().unwrap().art.is_some_and(|art| art.is_none()));
}

/// Its five photos come in two parts.
fn part(number: usize) -> (&'static str, Vec<Row>) {
    let way = |id: &str, page: &str| {
        let page = Value::Page {
            id: page.into(),
            summary: String::new(),
        };
        Row::new(id, "Photos", page)
    };
    match number {
        0 => {
            let mut rows: Vec<_> = (1..=3).map(photo).collect();
            rows.push(way(player::NEXT, "list.album.1"));
            ("list.album.0", rows)
        }
        1 => {
            let mut rows: Vec<_> = (4..=5).map(photo).collect();
            rows.push(way(player::BEFORE, "list.album.0"));
            ("list.album.1", rows)
        }
        _ => {
            let parts = ["list.album.0", "list.album.1"];
            ("list.album", parts.map(|part| way(part, part)).into())
        }
    }
}

fn give(tv: &mut Tv, number: usize, now: Instant) {
    let (name, rows) = part(number);
    let ask = tv.ask_hub().expect("a request");
    let address = player::address(tv.player_visit().unwrap(), name);
    assert_eq!(ask.order, Request::Page(address));
    send(tv, ask, name, rows, now);
    tv.pass(now);
}

/// With the last photo of the first part on the screen.
fn at_the_border(now: Instant) -> Tv {
    let mut tv = open(now);
    answer(&mut tv, ROOT, links(), now);
    tv.ask_player("list.album", None, now);
    give(&mut tv, 2, now);
    press(&mut tv, Key::Ok, now);
    give(&mut tv, 0, now);
    press(&mut tv, Key::Ok, now);
    for _ in 0..2 {
        bring(&mut tv, now);
        press(&mut tv, Key::Right, now);
    }
    assert_eq!(shown(&tv), is("whole3", "Photo 3", 3));
    tv
}

/// The page, the row with the focus, and whether there is a photo.
fn place(tv: &Tv) -> (String, Option<usize>, bool) {
    let frame = tv.hub_frame().unwrap();
    (frame.name, frame.focus, frame.photo.is_some())
}

#[test]
fn the_photos_go_on_in_the_next_part_of_the_list() {
    let now = Instant::now();
    let mut tv = at_the_border(now);
    press(&mut tv, Key::Right, now);
    // Another key does not ask again.
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Left, now);
    let words = || tv.hub_frame().unwrap().photo.unwrap().words.unwrap();
    assert!(words().waits && words().number == [3, 5]);
    give(&mut tv, 1, now);
    assert_eq!(shown(&tv), is("whole3", "Photo 4", 4));
    assert_eq!(bring(&mut tv, now), ["whole4", "whole5"]);
    assert_eq!(shown(&tv), is("whole4", "Photo 4", 4));
    // Back over the border, to the last one there.
    press(&mut tv, Key::Left, now);
    give(&mut tv, 0, now);
    assert_eq!(shown(&tv), is("whole3", "Photo 3", 3));
    press(&mut tv, Key::Left, now);
    bring(&mut tv, now);
    assert_eq!(shown(&tv), is("whole2", "Photo 2", 2));
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Right, now);
    give(&mut tv, 1, now);
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Right, now);
    assert!(tv.ask_hub().is_none());
    press(&mut tv, Key::Back, now);
    assert_eq!(place(&tv), ("player.list.album.1".into(), Some(1), false));
    // One step leads out of all parts, to the row of this one.
    press(&mut tv, Key::Back, now);
    give(&mut tv, 2, now);
    assert_eq!(place(&tv), ("player.list.album".into(), Some(1), false));
    press(&mut tv, Key::Back, now);
    answer(&mut tv, ROOT, links(), now);
    // The same way with the rows.
    tv.ask_player("list.album.0", None, now);
    give(&mut tv, 0, now);
    for _ in 0..3 {
        press(&mut tv, Key::Down, now);
    }
    press(&mut tv, Key::Ok, now);
    give(&mut tv, 1, now);
    assert_eq!(place(&tv), ("player.list.album.1".into(), Some(0), false));
    press(&mut tv, Key::Back, now);
    answer(&mut tv, ROOT, links(), now);
    assert_eq!(place(&tv).0, "player.home");
}

#[test]
fn a_slide_show_crosses_the_border_or_stops_at_it() {
    let start = Instant::now();
    for is_there in [true, false] {
        let mut now = start;
        let mut tv = at_the_border(now);
        press(&mut tv, Key::Play, now);
        now += STAY;
        tv.pass(now);
        // It says nothing while it waits, and does not run in circles.
        assert_eq!(shown(&tv), Some(("whole3".into(), None)));
        assert!(tv.next().is_none_or(|next| next > now));
        if is_there {
            give(&mut tv, 1, now);
            assert_eq!(shown(&tv), Some(("whole3".into(), None)));
            bring(&mut tv, now);
            assert_eq!(shown(&tv), Some(("whole4".into(), None)));
            now += STAY;
            tv.pass(now);
            assert_eq!(shown(&tv), Some(("whole5".into(), None)));
            continue;
        }
        let ask = tv.ask_hub().unwrap();
        let lines = Some(ask.order.answer(Err("The server is not answering.")));
        tv.hear_guest(&Reply { ask, lines }, now);
        tv.pass(now);
        assert_eq!(tv.notice(), Some("The server is not answering."));
        assert_eq!(place(&tv), ("player.list.album.0".into(), Some(2), true));
        tv.pass(now + 2 * STAY);
        assert!(tv.ask_hub().is_none(), "nobody has asked again");
        // Another try is one key away.
        press(&mut tv, Key::Right, now + 2 * STAY);
        give(&mut tv, 1, now + 2 * STAY);
    }
}

#[test]
fn back_ends_the_wait_for_the_next_part() {
    let now = Instant::now();
    let mut tv = at_the_border(now);
    press(&mut tv, Key::Right, now);
    let ask = tv.ask_hub().unwrap();
    press(&mut tv, Key::Back, now);
    let here = ("player.list.album.0".into(), Some(2), false);
    assert_eq!(place(&tv), here);
    // The answer comes too late.
    let (name, rows) = part(1);
    send(&mut tv, ask, name, rows, now);
    assert_eq!(place(&tv), here);
    // The large ones went with the photo, so it comes once more.
    press(&mut tv, Key::Ok, now);
    bring(&mut tv, now);
    assert_eq!(shown(&tv), is("whole3", "Photo 3", 3));
}

#[test]
fn local_focus_distinguishes_a_photo_from_a_link_and_a_previous_picture() {
    let now = Instant::now();
    let mut tv = open(now);
    album(&mut tv, now);
    let read = |tv: &mut Tv| {
        tv.presented(&scene(tv, false));
        let status = tv.focus().to_string();
        for hidden in ["whole", "small", "Photo ", "photo1", "list.album"] {
            assert!(!status.contains(hidden));
        }
        let status: serde_json::Value = serde_json::from_str(&status).unwrap();
        (status["page"].clone(), status["opens"].clone())
    };
    let is = |page, action| {
        (
            serde_json::Value::from(page),
            serde_json::Value::from(action),
        )
    };
    assert_eq!(read(&mut tv), is("player", "row.0"));
    press(&mut tv, Key::Down, now);
    assert_eq!(read(&mut tv), is("player", "photo"));
    bring(&mut tv, now);
    press(&mut tv, Key::Ok, now);
    assert_eq!(tv.hub.as_ref().unwrap().photo_action(), Some("waiting"));
    bring(&mut tv, now);
    assert_eq!(read(&mut tv), is("photo", "play"));
    press(&mut tv, Key::Ok, now);
    assert_eq!(read(&mut tv), is("photo", "pause"));
    press(&mut tv, Key::Right, now);
    press(&mut tv, Key::Right, now);
    assert_eq!(read(&mut tv), is("photo", "waiting"));
    bring(&mut tv, now);
    assert_eq!(read(&mut tv), is("photo", "pause"));
    press(&mut tv, Key::Back, now);
    assert_eq!(read(&mut tv), is("player", "photo"));
}
