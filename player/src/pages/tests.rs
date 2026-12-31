// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::library::{Moment, Wish};
use crate::sample::{CODE, LOOKS, Sample, USER};
use lumo_line::hub;
use std::time::Duration;
mod songs;
mod special;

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
fn a_library_keeps_the_order_that_somebody_chose() {
    let room = crate::logins::tests::Room::new("sorting");
    let mut s = Sample::default();
    let open_it = |s: &mut Sample| {
        let mut visit = Visit::new(8).with_access(room.access());
        let home = read(&mut visit, s, "home");
        let films = read(&mut visit, s, &open(&home, "Films"));
        (visit, films)
    };
    let (mut visit, films) = open_it(&mut s);
    let button = films.rows.last().unwrap();
    let choices = read(&mut visit, &mut s, &target(button));
    // Films have no newest episode. All fits on one page.
    let ids: Vec<_> = choices.rows.iter().map(|row| row.id.as_str()).collect();
    let by = [
        "by.name",
        "by.added",
        "by.released",
        "by.rating",
        "by.played",
    ];
    assert_eq!(ids, by);
    action(&mut visit, &mut s, "by.added");
    let list = visit.visible.as_ref().unwrap().0.clone();
    let films = read(&mut visit, &mut s, &list);
    let chosen = "Sort: Date Added, Newest First";
    assert_eq!(films.rows.last().unwrap().title, chosen);
    visit.leave(&mut s);
    assert_eq!(open_it(&mut s).1.rows.last().unwrap().title, chosen);
}

#[test]
fn all_films_and_a_search_hit_are_reachable() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let home = read(&mut v, &mut s, "home");
    let films = read(&mut v, &mut s, &open(&home, "Films"));
    // One list, with the button for its order after the last film.
    assert_eq!(films.rows.len(), 84);
    assert_eq!(films.rows.last().unwrap().title, "Sort: Name, A to Z");
    let posters = &films.rows[..83];
    assert!(posters.iter().all(|r| target(r).starts_with("title.")));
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
fn a_list_keeps_its_name_on_the_way_back() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let home = read(&mut v, &mut s, "home");
    let shows = open(&home, "Shows");
    let show = open(&read(&mut v, &mut s, &shows), "Low Tide Radio");
    let season = target(&read(&mut v, &mut s, &show).rows[1]);
    let episode = target(&read(&mut v, &mut s, &season).rows[3]);
    read(&mut v, &mut s, &episode);
    let id = episode.strip_prefix("title.").unwrap();
    v.stopped(id, Duration::from_secs(63), false);
    for (list, name) in [
        (&season, "Season 2"),
        (&show, "Low Tide Radio"),
        (&shows, "Shows"),
    ] {
        assert_eq!(read(&mut v, &mut s, list).title, name);
    }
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
fn a_watched_film_that_does_not_start_stays_watched() {
    use crate::controller::Controller;
    use crate::playback::{Event, Playback};
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    read(&mut v, &mut s, "home");
    let words = choose("home", "search", Choice::Text("First Light".into()));
    let (list, _) = ask_page(&mut v, &mut s, &words, false);
    let Value::Page { summary, .. } = &list.rows[0].value else {
        panic!()
    };
    assert_eq!(summary, "Watched");
    let name = open(&list, "First Light");
    read(&mut v, &mut s, &name);
    let order = choose(&name, "play", Choice::Action);
    let (_, Effect::Play(start)) = ask_page(&mut v, &mut s, &order, false) else {
        panic!()
    };
    let mut film = Controller::new(*start, 1, 0, std::time::Instant::now());
    film.fail("The film did not start.");
    let mut events = std::iter::from_fn(|| film.next_event());
    let over = events.find_map(|event| match event {
        Event::Save(..) => panic!("nothing was shown"),
        Event::Over {
            id,
            position,
            finished,
        } => Some((id, position, finished)),
        _ => None,
    });
    let (id, position, finished) = over.unwrap();
    assert_eq!((position, finished), (Duration::ZERO, false));
    v.stopped(&id, position, finished);
    assert_eq!(read(&mut v, &mut s, "found"), list);
    // Once there was a picture, the new place counts.
    v.stopped(&id, Duration::from_secs(63), false);
    assert_ne!(read(&mut v, &mut s, "found"), list);
}

#[test]
fn a_finished_film_leaves_continue_watching_with_the_next_home() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    read(&mut v, &mut s, "home");
    let name = open(&read(&mut v, &mut s, "begun"), "Blue Hour");
    read(&mut v, &mut s, &name);
    let wish = Wish {
        video_only: false,
        id: name.strip_prefix("title.").unwrap().into(),
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    s.open(&wish).unwrap();
    s.report(Moment::Begins, Duration::ZERO).unwrap();
    s.report(Moment::Ends, Duration::from_secs(5520)).unwrap();
    v.stopped(&wish.id, Duration::from_secs(5520), true);
    // Back first returns to the same row of the same list.
    assert_eq!(read(&mut v, &mut s, "begun").rows[0].title, "Blue Hour");
    let home = read(&mut v, &mut s, "home");
    let Value::Page { summary, .. } = &home.rows[0].value else {
        panic!()
    };
    assert_eq!(summary, "Part 4");
    let begun = read(&mut v, &mut s, "begun");
    let titles: Vec<_> = begun.rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["S2 E4 · Part 4"]);
}

#[test]
fn new_films_and_shows_are_together_until_somebody_has_seen_them() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let home = read(&mut v, &mut s, "home");
    let row = home.rows.iter().find(|row| row.id == "added").unwrap();
    let Value::Page { summary, .. } = &row.value else {
        panic!()
    };
    let says = (&*row.title, &**summary, &*row.help);
    assert_eq!(says, ("Recently Added", "Paper Planets", "Show · 2026"));
    let titles =
        |page: &Page| -> Vec<String> { page.rows.iter().map(|row| row.title.clone()).collect() };
    let list = read(&mut v, &mut s, "added");
    assert_eq!(list.title, "Recently Added");
    assert_eq!(
        titles(&list),
        ["Paper Planets", "Blue Hour", "Night Flight"]
    );
    assert_eq!(
        titles(&read(&mut v, &mut s, &target(&list.rows[0]))),
        ["S1 · Season 1"]
    );
    // On the way back it is as it was, and the next first page has a new one.
    let night = open(&read(&mut v, &mut s, "added"), "Night Flight");
    read(&mut v, &mut s, &night);
    ask_page(
        &mut v,
        &mut s,
        &choose(&night, "mark", Choice::Action),
        false,
    );
    assert_eq!(titles(&read(&mut v, &mut s, "added")).len(), 3);
    read(&mut v, &mut s, "home");
    assert_eq!(
        titles(&read(&mut v, &mut s, "added")),
        ["Paper Planets", "Blue Hour"]
    );
}

#[test]
fn a_chapter_starts_the_film_there_and_leads_back_into_it() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    read(&mut v, &mut s, "home");
    let words = choose("home", "search", Choice::Text("Night".into()));
    let (list, _) = ask_page(&mut v, &mut s, &words, false);
    let name = open(&list, "Night Flight");
    let list = open(&read(&mut v, &mut s, &name), "Chapters");
    let chosen = |page: &Page| -> Vec<bool> {
        let is_it = |row: &Row| matches!(row.value, Value::Pick { chosen: true, .. });
        page.rows.iter().map(is_it).collect()
    };
    let page = read(&mut v, &mut s, &list);
    let Value::Pick { note, .. } = &page.rows[2].value else {
        panic!()
    };
    assert_eq!(
        (&*page.rows[2].title, &**note),
        ("The Wrong Voice", "1:05:00")
    );
    // Nobody has begun, so no chapter is the current one.
    assert_eq!(chosen(&page), [false; 4]);
    let order = choose(&list, "chapter.2", Choice::Action);
    let (page, effect) = ask_page(&mut v, &mut s, &order, false);
    let Effect::Play(start) = effect else {
        panic!()
    };
    assert_eq!(start.from, Duration::from_secs(3900));
    assert_eq!((page.title.as_str(), page.rows.len()), ("Chapters", 4));
    // While it plays, the list knows the place. A choice there ends in the film.
    v.position = Some(Duration::from_secs(1259));
    let (over, _) = ask_page(&mut v, &mut s, &Order::Page(address("tracks")), true);
    assert_eq!(over.title, "Playback");
    assert_eq!(open(&over, "Chapters"), list);
    for (position, at) in [(1259, 0), (1260, 1), (7000, 3)] {
        v.position = Some(Duration::from_secs(position));
        let (page, _) = ask_page(&mut v, &mut s, &Order::Page(address(&list)), true);
        assert_eq!(chosen(&page).iter().position(|is_it| *is_it), Some(at));
    }
    let order = choose(&list, "chapter.1", Choice::Action);
    let reply = v.request(&mut s, &order, true).unwrap();
    assert_eq!(reply.effect, Effect::Jump(Duration::from_secs(1260)));
    let go = page::Answer::read(&reply.lines).go;
    assert_eq!(go.as_deref(), Some(player::FILM));
    // Later the saved place counts.
    let id = name.strip_prefix("title.").unwrap();
    v.stopped(id, Duration::from_secs(4000), false);
    let page = read(&mut v, &mut s, &list);
    assert_eq!(chosen(&page), [false, false, true, false]);
    // A page of another film, a chapter that is not there, and a film without any.
    let other = format!("chapters.{}", "f".repeat(32));
    assert!(
        v.request(&mut s, &Order::Page(address(&other)), false)
            .is_err()
    );
    let order = choose(&list, "chapter.4", Choice::Action);
    assert!(v.request(&mut s, &order, false).is_err());
    read(&mut v, &mut s, "home");
    let blue = open(&read(&mut v, &mut s, "begun"), "Blue Hour");
    let page = read(&mut v, &mut s, &blue);
    assert!(page.rows.iter().all(|row| row.title != "Chapters"));
}

/// The words of the last row, which is the one with the mark.
fn mark_of(page: &Page) -> &str {
    let row = page.rows.last().unwrap();
    assert_eq!((&*row.id, &row.value), (details::MARK, &Value::Action));
    &row.title
}

#[test]
fn a_mark_ends_a_film_that_nobody_wants_to_finish() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let first = |page: &Page| page.rows[0].id.clone();
    read(&mut v, &mut s, "home");
    let name = open(&read(&mut v, &mut s, "begun"), "Blue Hour");
    let page = read(&mut v, &mut s, &name);
    assert_eq!(
        (&*first(&page), mark_of(&page)),
        ("resume", "Mark as Watched")
    );
    // The same page again, without a place to go on at.
    let page = action(&mut v, &mut s, details::MARK);
    assert_eq!(
        (&*first(&page), mark_of(&page)),
        ("play", "Mark as Not Watched")
    );
    let list = read(&mut v, &mut s, "begun");
    let Value::Page { summary, .. } = &list.rows[0].value else {
        panic!()
    };
    assert_eq!((&*list.rows[0].title, &**summary), ("Blue Hour", "Watched"));
    read(&mut v, &mut s, "home");
    let begun = read(&mut v, &mut s, "begun");
    assert!(begun.rows.iter().all(|row| row.title != "Blue Hour"));
    // Somebody was wrong.
    read(&mut v, &mut s, &name);
    let page = action(&mut v, &mut s, details::MARK);
    assert_eq!(
        (&*first(&page), mark_of(&page)),
        ("play", "Mark as Watched")
    );
    let id = name.strip_prefix("title.").unwrap();
    assert!(!s.title(id).unwrap().item.is_seen);
    // Not while it plays.
    let order = choose(&name, details::MARK, Choice::Action);
    assert!(v.request(&mut s, &order, true).is_err());
}

#[test]
fn a_mark_is_for_all_files_of_a_film() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let first = s.search("Clock").unwrap().remove(0).id;
    let parts = s.title(&first).unwrap().parts;
    let mut ids = vec![first];
    ids.extend(parts.into_iter().map(|part| part.id));
    assert_eq!(ids.len(), 3);
    read(&mut v, &mut s, "home");
    for id in &ids[..2] {
        read(&mut v, &mut s, &format!("title.{id}"));
    }
    // Two of them are over, one after the other.
    v.stopped(&ids[1], Duration::ZERO, true);
    v.stopped(&ids[0], Duration::ZERO, true);
    let middle = format!("title.{}", ids[1]);
    let page = read(&mut v, &mut s, &middle);
    assert_eq!(mark_of(&page), "Mark as Watched");
    v.stopped(&ids[2], Duration::ZERO, true);
    let page = read(&mut v, &mut s, &middle);
    assert_eq!(mark_of(&page), "Mark as Not Watched");
    for (word, count) in [("Mark as Watched", 0), ("Mark as Not Watched", 3)] {
        let page = action(&mut v, &mut s, details::MARK);
        let is_seen = |id: &&String| s.item(id).unwrap().is_seen;
        assert_eq!(
            (mark_of(&page), ids.iter().filter(is_seen).count()),
            (word, count)
        );
    }
}

#[test]
fn a_film_in_three_files_goes_on_with_the_next_one() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    read(&mut v, &mut s, "home");
    let words = choose("home", "search", Choice::Text("Clock".into()));
    let (list, _) = ask_page(&mut v, &mut s, &words, false);
    assert_eq!(list.rows.len(), 1);
    let titles =
        |page: &Page| -> Vec<String> { page.rows.iter().map(|row| row.title.clone()).collect() };
    let first = target(&list.rows[0]);
    let page = read(&mut v, &mut s, &first);
    assert_eq!(page.about, "2023 · 47 min · Part 1 of 3");
    let mark = "Mark as Watched";
    assert_eq!(titles(&page), ["Play", "Part 2", "Part 3", "Sound", mark]);
    let Value::Page { summary, .. } = &page.rows[1].value else {
        panic!()
    };
    assert_eq!(summary, "52 min");
    let second = open(&page, "Part 2");
    let page = read(&mut v, &mut s, &second);
    assert_eq!(page.about, "2023 · 52 min · Part 2 of 3");
    assert_eq!(titles(&page), ["Play", "Part 3", "Sound", mark]);
    let order = choose(&second, "play", Choice::Action);
    let (_, Effect::Play(start)) = ask_page(&mut v, &mut s, &order, false) else {
        panic!()
    };
    assert_eq!(second.strip_prefix("title."), Some(&*start.wish().id));
    let third = open(&page, "Part 3");
    let page = read(&mut v, &mut s, &third);
    assert_eq!(page.about, "2023 · 42 min · Part 3 of 3");
    assert_eq!(titles(&page), ["Play", "Sound", mark]);
    // Back leads through the same pages.
    for (name, about) in [(&second, "Part 2 of 3"), (&first, "Part 1 of 3")] {
        assert!(read(&mut v, &mut s, name).about.ends_with(about), "{about}");
    }
    // Another film is not a part of this one.
    read(&mut v, &mut s, "home");
    let blue = open(&read(&mut v, &mut s, "begun"), "Blue Hour");
    assert!(!read(&mut v, &mut s, &blue).about.contains("Part"));
}

#[test]
fn subtitles_of_a_disc_are_only_on_after_a_choice() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let id = s.search("Blue").unwrap().remove(0).id;
    let name = format!("title.{id}");
    let subs = format!("subtitles.{id}");
    let off = |page: &Page| {
        let row = page.rows.iter().find(|row| row.title == "Subtitles");
        matches!(&row.unwrap().value, Value::Page { summary, .. } if summary == "Off")
    };
    read(&mut v, &mut s, "home");
    read(&mut v, &mut s, "begun");
    // The file says that they are on.
    let title = read(&mut v, &mut s, &name);
    assert!(off(&title) && title.summary.ends_with("Plays as it is"));
    let page = read(&mut v, &mut s, &subs);
    let row = page.rows.last().unwrap();
    assert!(
        row.help
            .starts_with("The server converts this 4K HDR10 picture")
    );
    assert!(matches!(&row.value, Value::Pick { chosen: false, note } if note == "Pictures"));
    let title = action(&mut v, &mut s, "pick.5");
    assert!(
        !off(&title)
            && title
                .summary
                .ends_with("The server converts this 4K HDR10 picture")
    );
    let order = choose(&name, "play", Choice::Action);
    let (_, Effect::Play(start)) = ask_page(&mut v, &mut s, &order, false) else {
        panic!()
    };
    assert_eq!(start.wish().drawn, Some(5));
    // The next film of this visit may have them, too. Text in this language still comes first.
    let mut film = s.title(&id).unwrap();
    let chosen = |v: &Visit, film: &Title| {
        details::Details::new(film.clone(), &v.languages)
            .selected
            .subtitles
    };
    assert_eq!(chosen(&v, &film), Some(3));
    film.tracks.remove(2);
    assert_eq!(chosen(&v, &film), Some(5));
    film.tracks[3].language = Some("spa".into());
    assert_eq!(chosen(&v, &film), None);
    // After a choice of text, only text.
    read(&mut v, &mut s, &subs);
    action(&mut v, &mut s, "pick.3");
    film.tracks[3].language = Some("eng".into());
    assert_eq!(chosen(&v, &film), None);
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
fn failed_selection_keeps_all_results_until_a_new_search_or_sign_in() {
    let mut v = Visit::new(8);
    let mut s = Sample::without_account();
    let picker = read(&mut v, &mut s, "home");
    assert!(!picker.rows.iter().any(|r| r.id == "last-search"));
    action(&mut v, &mut s, "discover");
    // A second result makes a new broadcast distinguishable from
    // returning to the old list. The sample answers with one server.
    v.setup.servers.insert(
        0,
        Server {
            name: "Closed".into(),
            address: "192.168.8.2:8097".into(),
            review: false,
        },
    );
    let first = read(&mut v, &mut s, "servers");
    let failed = action(&mut v, &mut s, "server.0");
    assert_eq!(failed.rows[0].id, "reconnect");
    assert_eq!(failed.rows[2].id, "last-search");
    assert_eq!(failed.rows[3].id, "discover");
    let list = read(&mut v, &mut s, &open(&failed, "Last Search"));
    assert_eq!(list.rows[..2], first.rows[..2]);
    assert!(
        matches!(&list.rows.last().unwrap().value, Value::Text(q) if q.text == "192.168.8.2:8097")
    );
    assert_eq!(s.identity(), Account::Nobody);
    let code = action(&mut v, &mut s, "server.1");
    assert_eq!(code.rows[0].value, Value::Fact(CODE.into()));
    assert!(
        v.request(&mut s, &Order::Page(address("servers")), false)
            .is_err()
    );
    assert_eq!(action(&mut v, &mut s, "cancel"), picker);
    assert!(v.setup.servers.is_empty());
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

#[test]
fn an_episode_leads_to_the_next_one() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let home = read(&mut v, &mut s, "home");
    let shows = read(&mut v, &mut s, &open(&home, "Shows"));
    let show = read(&mut v, &mut s, &open(&shows, "Low Tide Radio"));
    let season = read(&mut v, &mut s, &target(&show.rows[0]));
    // The seventh of eight, then the first of the next season.
    let mut name = target(&season.rows[6]);
    for (about, next) in [
        ("Season 1, episode 7", Some("S1 E8 · Part 8")),
        ("Season 1, episode 8", Some("S2 E1 · Part 1")),
        ("Season 2, episode 1", Some("S2 E2 · Part 2")),
    ] {
        let page = read(&mut v, &mut s, &name);
        assert!(page.about.contains(about), "{}", page.about);
        let row = page.rows.iter().find(|row| row.title == "Next Episode");
        let summary = row.map(|row| match &row.value {
            Value::Page { summary, .. } => summary.as_str(),
            _ => panic!(),
        });
        assert_eq!(summary, next);
        name = target(row.unwrap());
    }
    let season = target(&show.rows[1]);
    let last = target(read(&mut v, &mut s, &season).rows.last().unwrap());
    let has_next = |page: Page| page.rows.iter().any(|row| row.id == "next");
    assert!(!has_next(read(&mut v, &mut s, &last)));
    read(&mut v, &mut s, "home");
    let film = open(&read(&mut v, &mut s, "begun"), "Blue Hour");
    assert!(!has_next(read(&mut v, &mut s, &film)));
}

#[test]
fn resume_cards_keep_the_first_titles_place_on_home_and_individual_places_on_the_shelf() {
    let mut visit = Visit::new(8);
    let mut sample = Sample::default();
    let home = read(&mut visit, &mut sample, "home");
    let first = &home.rows[0];
    assert_eq!(first.id, "begun");
    assert!(first.help.starts_with("49 min left · "));
    assert_eq!(first.progress, Some(46));
    assert!(home.rows[1..].iter().all(|row| row.progress.is_none()));
    let shelf = read(&mut visit, &mut sample, &target(first));
    assert_eq!(shelf.rows[0].progress, first.progress);
    assert!(shelf.rows[1].progress.is_some());
    assert_ne!(shelf.rows[1].progress, first.progress);
    let movie = open(&shelf, "Blue Hour");
    read(&mut visit, &mut sample, &movie);
    action(&mut visit, &mut sample, details::MARK);
    let home = read(&mut visit, &mut sample, "home");
    assert_eq!(home.rows[0].progress, shelf.rows[1].progress);
}

#[test]
fn only_a_known_unfinished_title_gets_a_progress_bar() {
    use crate::library::{Item, Kind};
    let mut film = Item::new("a".into(), Kind::Film, "Film".into());
    film.length = Duration::MAX;
    let card = |entry: &Item| {
        let shelf = shelves::Shelf::new("list.a".into(), "Movies".into(), vec![entry.clone()]);
        shelf.page().unwrap().rows[0].progress
    };
    assert_eq!(card(&film), None);
    film.position = Duration::from_nanos(1);
    assert_eq!(card(&film), Some(1));
    film.position = film.length - film.position;
    assert_eq!(card(&film), Some(99));
    film.position = film.length;
    assert_eq!(card(&film), None);
    film.length = Duration::ZERO;
    assert_eq!(card(&film), None);
    film.position = Duration::from_secs(20);
    film.length = Duration::from_secs(80);
    film.kind = Kind::Folder;
    assert_eq!(card(&film), None);
    film.kind = Kind::Video;
    assert_eq!(card(&film), Some(25));
}

#[test]
fn assistant_access_survives_visits_but_needs_a_signed_in_network_page() {
    use std::os::unix::fs::MetadataExt;
    let room = crate::logins::tests::Room::new("assistant-access");
    let mut sample = Sample::default().with_music();
    let path = room.0.join("access.json");
    let open = || Visit::new(8).with_access(room.access());
    let mut visit = open();
    let page = read(&mut visit, &mut sample, "access");
    assert_eq!(visit.access(), Access::Off);
    assert_eq!(page.about, "Stays on until you turn it off");
    assert!(!path.exists());
    for (id, expected, text) in [
        ("read", Access::Read, "\"Library\""),
        ("control", Access::Control, "\"Playback\""),
        ("off", Access::Off, "\"Off\""),
    ] {
        action(&mut visit, &mut sample, id);
        assert_eq!(visit.access(), expected);
        visit.leave(&mut sample);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert_eq!(path.metadata().unwrap().mode() & 0o7777, 0o600);
        assert!(!room.0.join("access.new").exists());

        let mut offline = Visit::new(8).local_only(true).with_access(room.access());
        // The synthetic library has no USB drive, so this picker is empty.
        offline
            .request(&mut sample, &Order::Page(address("home")), false)
            .unwrap();
        assert_eq!(offline.access(), Access::Off);
        drop(offline);
        let mut signed_out = open();
        read(&mut signed_out, &mut Sample::without_account(), "home");
        assert_eq!(signed_out.access(), Access::Off);
        drop(signed_out);

        visit = open();
        let page = read(&mut visit, &mut sample, "access");
        assert_eq!(visit.access(), expected);
        let choice = page.rows.iter().find(|row| row.id == id).unwrap();
        assert!(matches!(choice.value, Value::Pick { chosen: true, .. }));
    }
}

#[test]
fn unreadable_assistant_access_warns_and_a_failed_save_revokes() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let room = crate::logins::tests::Room::new("assistant-bad");
    let mut sample = Sample::default().with_music();
    let path = room.0.join("access.json");
    let open = || Visit::new(8).with_access(room.access());
    for (contents, mode) in [
        ("\"unknown\"", 0o600),
        ("\"Play", 0o600),
        ("\"Playback\"", 0o644),
    ] {
        fs::write(&path, contents).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        let mut visit = open();
        let page = read(&mut visit, &mut sample, "home");
        assert!(page.about.contains("Access is off"));
        assert_eq!(visit.access(), Access::Off);
        let settings = read(&mut visit, &mut sample, "access");
        assert_eq!(settings.about, page.about);
        action(&mut visit, &mut sample, "control");
        assert_eq!(visit.access(), Access::Control);
    }
    let mut visit = open();
    read(&mut visit, &mut sample, "access");
    assert_eq!(visit.access(), Access::Control);
    fs::create_dir(room.0.join("access.new")).unwrap();
    let failed = action(&mut visit, &mut sample, "off");
    assert!(failed.about.contains("Could not save"));
    assert_eq!(visit.access(), Access::Off);
    assert!(!path.exists());
    drop(visit);
    fs::remove_dir(room.0.join("access.new")).unwrap();
    let mut visit = open();
    read(&mut visit, &mut sample, "home");
    assert_eq!(visit.access(), Access::Off);
}
