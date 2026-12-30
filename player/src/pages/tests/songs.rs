// SPDX-License-Identifier: GPL-2.0-or-later
//! The way from the first page to a song, and the list over the music.
use super::*;
use crate::library::{Kind, Moment};

fn titles(page: &Page) -> Vec<&str> {
    page.rows.iter().map(|row| row.title.as_str()).collect()
}

fn notes(page: &Page) -> Vec<(bool, &str)> {
    let note = |row| match row {
        &Row {
            value: Value::Pick { chosen, ref note },
            ..
        } => Some((chosen, note.as_str())),
        _ => None,
    };
    page.rows.iter().filter_map(note).collect()
}

#[test]
fn an_album_plays_from_any_of_its_songs() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let music = open(&read(&mut v, &mut s, "home"), "Music");
    let lists = read(&mut v, &mut s, &music);
    assert_eq!(titles(&lists), ["Artists", "Albums", "Songs"]);
    let artists = read(&mut v, &mut s, &open(&lists, "Artists"));
    let band = read(&mut v, &mut s, &open(&artists, "The Lanterns"));
    assert_eq!(titles(&band), ["Low Water", "Second Wind", "Songs"]);
    assert_eq!(band.rows[0].help, "The Lanterns · 2023");
    let name = open(&band, "Low Water");
    let album = read(&mut v, &mut s, &name);
    assert_eq!(titles(&album)[..3], ["Play", "Shuffle", "Morning Ferry"]);
    assert_eq!(album.rows[0].help, "4 songs · 17 min");
    assert_eq!(album.rows[2].help, "The Lanterns · Low Water · 2023");
    let all = [
        (false, "3:41"),
        (false, "4:12"),
        (false, "2:58"),
        (false, "5:20"),
    ];
    assert_eq!(notes(&album), all);

    let mut start = |row: &str| {
        let order = choose(&name, row, Choice::Action);
        let (page, effect) = ask_page(&mut v, &mut s, &order, false);
        assert_eq!(page, album);
        let Effect::Music(queue) = effect else {
            panic!()
        };
        queue
    };
    assert_eq!((start("play").at, start("play").songs.len()), (0, 4));
    assert_eq!(start(&album.rows[4].id).at, 2);
    // Every song is there once, and sooner or later another one is the first.
    let mut firsts = std::iter::repeat_with(|| start("shuffle")).map(|queue| {
        let mut ids: Vec<_> = queue.songs.iter().map(|song| &*song.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!((ids.len(), queue.at), (4, 0));
        queue.songs[0].name.clone()
    });
    assert!(
        firsts
            .by_ref()
            .take(200)
            .any(|first| first != "Morning Ferry")
    );
}

#[test]
fn the_list_over_the_music_chooses_another_song() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let music = open(&read(&mut v, &mut s, "home"), "Music");
    let songs = open(&read(&mut v, &mut s, &music), "Songs");
    let list = read(&mut v, &mut s, &songs);
    let order = choose(&songs, &list.rows[3].id, Choice::Action);
    assert!(matches!(ask_page(&mut v, &mut s, &order, false).1, Effect::Music(q) if q.at == 1));
    v.song = Some(1);
    let tracks = Order::Page(address(player::TRACKS));
    let (page, _) = ask_page(&mut v, &mut s, &tracks, true);
    assert_eq!((&*page.title, &*page.about), ("Songs", "2 of 9"));
    assert_eq!(notes(&page).iter().position(|(chosen, _)| *chosen), Some(1));
    let order = choose(player::TRACKS, "song.5", Choice::Action);
    let (page, effect) = ask_page(&mut v, &mut s, &order, true);
    assert_eq!(effect, Effect::Song(5));
    assert_eq!(page.about, "6 of 9");
    // The other pages wait for the end, and the list goes with the music.
    assert!(
        v.request(&mut s, &Order::Page(address(&songs)), true)
            .is_err()
    );
    v.stopped(&list.rows[2].id, Duration::from_secs(9), false);
    assert!(v.request(&mut s, &tracks, false).is_err());
    assert_eq!(read(&mut v, &mut s, &songs).rows, list.rows);
}

#[test]
fn a_search_finds_music_and_says_what_it_is() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    read(&mut v, &mut s, "home");
    let words = choose("home", "search", Choice::Text("low".into()));
    let (found, _) = ask_page(&mut v, &mut s, &words, false);
    let about = |title: &str| {
        let row = found.rows.iter().find(|row| row.title == title);
        row.unwrap().help.clone()
    };
    assert_eq!(about("Low Water"), "Album · The Lanterns · 2023");
    assert_eq!(about("Low Tide Radio"), "Show · 2025");
    // The show and the album are more likely than one of their songs.
    let place = |title: &str| titles(&found).iter().position(|row| *row == title);
    assert!(place("Low Tide Radio") < place("Low Water"));
    assert!(!titles(&found).contains(&"Play"));
}

#[test]
fn a_long_list_shows_the_songs_around_the_one_that_plays() {
    let mut s = Sample::default();
    let song = s.search("Upstairs").unwrap().remove(0);
    assert_eq!(song.kind, Kind::Song);
    let songs = vec![song; 5000];
    let mut queue = Queue::new(&songs, None).unwrap();
    for (at, first, chosen) in [(0, 0, 0), (12, 0, 12), (700, 688, 12), (4999, 4904, 95)] {
        queue.at = at;
        let page = queue.page(at);
        assert_eq!(page.rows.len(), 96);
        assert_eq!(page.rows[0].id, format!("song.{first}"));
        let is_chosen = |(chosen, _): &(bool, &str)| *chosen;
        assert_eq!(notes(&page).iter().position(is_chosen), Some(chosen));
        let lines = page.lines("test");
        assert_eq!(Page::read(&lines, "test").as_ref(), Some(&page));
    }
    // Two groups of songs do not hide the way to play all of them.
    let shelf = shelves::Shelf {
        name: "list.a".into(),
        title: "Songs".into(),
        items: songs[..80].to_vec(),
    };
    let page = shelf.page(None).unwrap();
    assert_eq!(titles(&page)[..2], ["Play", "Shuffle"]);
    assert_eq!(page.rows.len(), 4);
}

#[test]
fn a_book_goes_on_where_somebody_has_stopped() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let books = open(&read(&mut v, &mut s, "home"), "Books");
    let name = open(&read(&mut v, &mut s, &books), "The Salt Road");
    let page = read(&mut v, &mut s, &name);
    assert_eq!(titles(&page)[..2], ["Play from Beginning", "Cast Off"]);
    assert_eq!(page.rows[0].help, "Ines Hart · 3 chapters · 2 h 1 min");
    assert_eq!(page.rows[1].help, "Ines Hart · The Salt Road");
    let times = [(false, "30:30"), (false, "39:30"), (false, "51:00")];
    assert_eq!(notes(&page), times);

    let mut start = |v: &mut Visit, row: &str| {
        let order = choose(&name, row, Choice::Action);
        let Effect::Music(queue) = ask_page(v, &mut s, &order, false).1 else {
            panic!()
        };
        (queue.at, queue.from.as_secs(), queue.is_begun())
    };
    assert_eq!(start(&mut v, "play"), (0, 0, false));
    // Somebody has given up before anything was heard.
    v.stopped("", Duration::ZERO, false);
    let landfall = page.rows[3].id.clone();
    assert_eq!(start(&mut v, &landfall), (2, 0, true));
    v.stopped(&landfall, Duration::from_secs(65), false);
    let page = read(&mut v, &mut s, &name);
    assert_eq!(titles(&page)[..2], ["Resume", "Play from Beginning"]);
    assert_eq!(page.rows[0].help, "Landfall · 1:05 · 50 min left");
    let heard = [(false, "Heard"), (false, "Heard"), (false, "50 min left")];
    assert_eq!(notes(&page), heard);
    let offer = v.offer();
    assert!(matches!(offer, Some(Program::Music(q)) if (q.at, q.from.as_secs()) == (2, 65)));
    let mut start = |row: &str| {
        let order = choose(&name, row, Choice::Action);
        let (_, effect) = ask_page(&mut v, &mut s, &order, false);
        matches!(effect, Effect::Music(q) if (q.at, q.from.as_secs()) == (2, 65))
    };
    // The row of the chapter is its beginning.
    assert!(start("resume") && !start(&landfall));
    v.stopped(&landfall, Duration::from_secs(3060), true);
    let page = read(&mut v, &mut s, &name);
    assert_eq!(titles(&page)[0], "Play from Beginning");
    assert_eq!(notes(&page)[2], (false, "Heard"));
}

#[test]
fn a_book_that_somebody_has_begun_is_on_the_first_page() {
    let mut v = Visit::new(8);
    let mut s = Sample::default();
    let files = s.search("salt").unwrap();
    s.song(&files[0].id, Duration::ZERO).unwrap();
    s.report(Moment::Begins, Duration::from_secs(1_900))
        .unwrap();
    let home = read(&mut v, &mut s, "home");
    assert_eq!(
        titles(&home)[..2],
        ["Continue Watching", "Continue Listening"]
    );
    let watching = read(&mut v, &mut s, &open(&home, "Continue Watching"));
    assert!(!titles(&watching).contains(&"The Salt Road"));
    let list = read(&mut v, &mut s, &open(&home, "Continue Listening"));
    assert_eq!(titles(&list), ["The Salt Road"]);
    assert_eq!(home.rows[1].progress, Some(26));
    assert_eq!(list.rows[0].progress, home.rows[1].progress);
    assert!(home.rows[1].help.starts_with("1 h 30 min left"));
    // The list goes with its first page, also if it was the last one open.
    v.stopped("", Duration::ZERO, false);
    s.report(Moment::Ends, Duration::from_secs(7_260)).unwrap();
    read(&mut v, &mut s, "home");
    let none = read(&mut v, &mut s, "heard");
    assert_eq!(titles(&none), ["Back"]);
    s.song(&files[0].id, Duration::ZERO).unwrap();
    s.report(Moment::Begins, Duration::from_secs(1_900))
        .unwrap();
    v.stopped("", Duration::ZERO, false);
    read(&mut v, &mut s, "home");
    let list = read(&mut v, &mut s, "heard");
    let book = read(&mut v, &mut s, &open(&list, "The Salt Road"));
    assert_eq!(
        (&*book.title, &*book.rows[0].title),
        ("The Salt Road", "Resume")
    );
    // While it plays, the list over it has the chapters.
    let order = choose(&open(&list, "The Salt Road"), "resume", Choice::Action);
    ask_page(&mut v, &mut s, &order, false);
    v.song = Some(1);
    let tracks = Order::Page(address(player::TRACKS));
    let (page, _) = ask_page(&mut v, &mut s, &tracks, true);
    assert_eq!((&*page.title, &*page.about), ("Chapters", "2 of 3"));
    // A search has only books that are one file, and says what they are.
    let words = choose("home", "search", Choice::Text("salt".into()));
    v.song = None;
    read(&mut v, &mut s, "home");
    let (found, _) = ask_page(&mut v, &mut s, &words, false);
    assert_eq!(found.rows[0].help, "Audiobook · Ines Hart · 2 h 1 min");
}

#[test]
fn a_usb_album_can_have_other_folders_beside_its_tracks() {
    use crate::library::Item;
    use player::browse::Section;

    let mut shelf = shelves::Shelf {
        name: "list.u-a".into(),
        title: "Concert".into(),
        items: vec![
            Item::new("u-b".into(), Kind::Folder, "Extras".into()),
            Item::new("u-c".into(), Kind::Song, "2.mp3".into()),
            Item::new("u-d".into(), Kind::Song, "10.mp3".into()),
        ],
    };
    let album = shelf.page(None).unwrap();
    assert_eq!(
        titles(&album),
        ["Play", "Shuffle", "Extras", "2.mp3", "10.mp3"]
    );
    assert_eq!(album.summary, Section::Tracks.label());
    assert_eq!(album.rows[0].help, "2 songs");
    assert_eq!(album.rows[2].help, "Folder");
    assert_eq!(target(&album.rows[2]), "list.u-b");
    for command in ["play", "shuffle"] {
        let q = super::super::songs::chosen(&shelf.items, command).unwrap();
        assert_eq!(q.songs.len(), 2);
        assert_eq!(q.find("u-b"), None);
        assert_ne!(q.find("u-c"), q.find("u-d"));
    }

    shelf
        .items
        .push(Item::new("u-e".into(), Kind::Video, "Show.mp4".into()));
    let mixed = shelf.page(None).unwrap();
    assert_eq!(mixed.summary, Section::Library.label());
    assert_eq!(titles(&mixed), ["Extras", "2.mp3", "10.mp3", "Show.mp4"]);
    shelf.items.truncate(1);
    let folders = shelf.page(None).unwrap();
    assert_eq!(folders.summary, Section::Collections.label());
    assert_eq!(titles(&folders), ["Extras"]);
}

#[test]
fn a_grouped_usb_album_keeps_the_whole_queue_on_its_index() {
    use crate::library::Item;
    let mut items = vec![Item::new("u-a".into(), Kind::Folder, "Booklet".into())];
    items.extend((1..=120).map(|i| Item::new(format!("u-{i:x}"), Kind::Song, format!("{i}.mp3"))));
    let shelf = shelves::Shelf {
        name: "list.u-0".into(),
        title: "Box set".into(),
        items,
    };
    let index = shelf.page(None).unwrap();
    assert_eq!(titles(&index)[..2], ["Play", "Shuffle"]);
    assert_eq!(index.rows[0].help, "120 songs");
    let first = shelf.page(Some(0)).unwrap();
    assert_eq!(first.rows[0].help, "Folder");
    let last = shelf.page(Some(index.rows.len() - 3)).unwrap();
    let end = last.rows.last().unwrap();
    assert_eq!(end.title, "120.mp3");
    let q = super::super::songs::chosen(&shelf.items, &end.id).unwrap();
    assert_eq!((q.at, q.songs.len()), (119, 120));
}
