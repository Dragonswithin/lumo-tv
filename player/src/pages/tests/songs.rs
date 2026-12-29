// SPDX-License-Identifier: GPL-2.0-or-later
//! The way from the first page to a song, and the list over the music.
use super::*;
use crate::library::Kind;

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
    assert_eq!(about("Low Tide Radio"), "2025");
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
