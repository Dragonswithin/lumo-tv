// SPDX-License-Identifier: GPL-2.0-or-later
//! Posters beside a list of Lumo Player, the cover of what plays, and a photo on the whole screen.
use super::hub::every_picture_is_complete;
use super::*;
use crate::tv::{PhotoWords, PlayerPhoto, PlayerPicture};
use lumo_line::page::{Page as Content, Row as Item, Value as Kind};
use lumo_line::player::{Content as Medium, Film, State, art::Art};
use std::sync::Arc;

/// A picture in two colors that change with its name.
pub(super) fn art(name: &str, size: [u16; 2]) -> Arc<Art> {
    let color = name
        .bytes()
        .fold(0, |sum: u8, byte| sum.wrapping_add(byte.wrapping_mul(37)));
    let points = usize::from(size[0]) * usize::from(size[1]);
    let colors = (0..points).flat_map(|at| match at * 2 < points {
        true => [color, 90, 160],
        false => [200, color, 60],
    });
    Arc::new(Art {
        name: name.into(),
        size,
        colors: colors.collect(),
    })
}

/// Films with a poster, but the third has none on the server and the last names none.
pub(super) fn films(focus: usize, art: Option<Arc<Art>>) -> Hub {
    let film = |(at, name): (usize, &str)| {
        let page = Kind::Page {
            id: format!("title.{at}"),
            summary: "1 h 32 min".into(),
        };
        let art = (at < 4).then(|| at.to_string());
        Item::new(&format!("film{at}"), name, page)
            .with_help("The last ferry has left, and the island has one evening to find out who is still on it.")
            .with_art(art.as_deref())
    };
    let names = [
        "Blue Hour",
        "Überfahrt",
        LONG,
        "Night Flight",
        "First Light",
    ];
    Hub {
        player: None,
        photo: None,
        covers: Vec::new(),
        web: None,
        ticket: 1,
        covered: false,
        film: false,
        pending: false,
        name: "player.list.films".into(),
        depth: 4,
        page: Content {
            title: "Films".into(),
            rows: names.into_iter().enumerate().map(film).collect(),
            ..Content::default()
        },
        focus: Some(focus),
        clock: "21:04".into(),
        source: "HDMI-1".into(),
        signal: None,
        art,
    }
}

pub(super) fn at(hub: Hub) -> Scene {
    Scene {
        hub: Some(Box::new(hub)),
        ..Scene::default()
    }
}

/// A song with or without its cover.
pub(super) fn song(cover: Option<Arc<Art>>, seconds: u64) -> Scene {
    let mut hub = films(0, None);
    hub.player = Some(PlayerPicture {
        visible: false,
        first: false,
        words: Vec::new(),
        bar: Some(Film {
            state: State::Plays,
            title: "North of Here".into(),
            about: "Nora Vale · Paper Maps".into(),
            position: Duration::from_secs(seconds),
            length: Some(Duration::from_secs(264)),
            taken: 0,
            item: 1,
            video: false,
            seekable: true,
            captions: None,
            kind: Medium::Song,
            next: Some("Unfolded".into()),
            art: "cover".into(),
            skips: Vec::new(),
        }),
        art: cover,
        skip: None,
    });
    at(hub)
}

/// A photo with or without the words over it.
fn photo(art: &Arc<Art>, number: usize, has_words: bool) -> Scene {
    let mut hub = films(number, None);
    hub.depth += 1;
    hub.photo = Some(PlayerPhoto {
        art: art.clone(),
        words: has_words.then(|| PhotoWords {
            title: "June 2, 2024, 10:00".into(),
            about: "Lisbon, Portugal".into(),
            number: [number + 1, 56],
            plays: number > 1,
            waits: number == 1,
        }),
    });
    at(hub)
}

#[test]
fn every_photo_is_complete_at_any_pace() {
    let wide = art("wide", [1920, 1080]);
    let upright = art("upright", [810, 1080]);
    every_picture_is_complete(&[
        at(films(0, None)),
        photo(&wide, 0, true),
        photo(&wide, 0, false),
        photo(&wide, 1, true),
        photo(&upright, 1, true),
        photo(&art("small", [301, 199]), 2, true),
        photo(&Arc::new(Art::none("none")), 2, true),
        photo(&upright, 2, false),
        at(films(2, Some(art("2", [293, 440])))),
        photo(&wide, 2, false),
        Scene::default(),
    ]);
}

#[test]
fn a_photo_stands_in_the_middle_and_its_words_cost_only_their_panel() {
    let mut tv = Tv::new();
    let upright = art("upright", [810, 1080]);
    tv.rest(&photo(&upright, 0, false));
    let color = |at: usize| {
        u32::from_be_bytes([
            255,
            upright.colors[at],
            upright.colors[at + 1],
            upright.colors[at + 2],
        ])
    };
    assert_eq!(tv.part(Area::new(554, 0, 2, 1)), [0xff00_0000, color(0)]);
    assert_eq!(
        tv.part(Area::new(1364, 1079, 2, 1)),
        [color(3 * (810 * 1080 - 1)), 0xff00_0000]
    );
    tv.changed();
    tv.draw(&photo(&upright, 0, true));
    let written = tv.changed();
    assert!(written.height > 0 && written.height < 260, "{written:?}");
}

#[test]
fn every_picture_with_a_poster_is_complete_at_any_pace() {
    let poster = |name: &str| Some(art(name, [293, 440]));
    let mut covered = films(1, poster("1"));
    covered.covered = true;
    let mut bare = films(1, None);
    for row in &mut bare.page.rows {
        row.art.clear();
    }
    every_picture_is_complete(&[
        Scene::default(),
        // The poster comes later than the page.
        at(films(0, None)),
        at(films(0, poster("0"))),
        at(films(1, poster("1"))),
        at(films(2, Some(Arc::new(Art::none("2"))))),
        at(films(3, Some(art("3", [784, 300])))),
        at(films(4, None)),
        at(films(3, None)),
        at(films(1, poster("1"))),
        at(covered),
        at(bare),
        song(None, 1),
        song(Some(art("cover", [440, 440])), 1),
        song(Some(art("cover", [440, 440])), 2),
        song(Some(art("wide", [784, 440])), 3),
    ]);
}

#[test]
fn a_poster_stays_while_the_next_one_is_on_its_way() {
    let middle = Area::new(980, 400, 1, 1);
    let seen = |tv: &Tv| tv.part(middle)[0];
    let ink = crate::view::style::INK;
    let mut tv = Tv::new();
    tv.rest(&at(films(0, None)));
    assert_eq!(seen(&tv), ink);
    tv.rest(&at(films(0, Some(art("0", [293, 440])))));
    let first = seen(&tv);
    assert_ne!(first, ink);
    // It fades with the first picture of the movement, and the next one is there after it.
    tv.draw(&at(films(1, None)));
    assert!(seen(&tv) != first && seen(&tv) != ink);
    tv.rest(&at(films(1, None)));
    assert_eq!(seen(&tv), ink);
    tv.rest(&at(films(1, Some(art("1", [293, 440])))));
    assert!(seen(&tv) != ink && seen(&tv) != first);
}

#[test]
fn a_second_of_music_leaves_the_cover_alone() {
    let cover = art("cover", [440, 440]);
    let mut tv = Tv::new();
    tv.draw(&song(Some(cover.clone()), 1));
    tv.changed();
    tv.draw(&song(Some(cover), 2));
    let written = tv.changed();
    assert!(written.height > 0 && written.height < 100, "{written:?}");
}
