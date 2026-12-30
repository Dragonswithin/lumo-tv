// SPDX-License-Identifier: GPL-2.0-or-later
//! The screen of Lumo Player while music plays.
use super::*;
use crate::tv::PlayerPicture;
use lumo_line::player::{Content, Film, State};

fn playing(title: &str, seconds: u64) -> Scene {
    let film = Film {
        state: State::Plays,
        title: title.into(),
        about: "Nora Vale, The Lanterns · Paper Maps".into(),
        position: Duration::from_secs(seconds),
        length: Some(Duration::from_secs(264)),
        taken: seconds,
        item: 1,
        video: false,
        seekable: true,
        captions: None,
        kind: Content::Song,
        next: Some("Unfolded".into()),
        art: String::new(),
        skips: Vec::new(),
    };
    Scene {
        hub: Some(Box::new(Hub {
            photo: None,
            covers: Vec::new(),
            player: Some(PlayerPicture {
                visible: false,
                first: false,
                words: Vec::new(),
                bar: Some(film),
                art: None,
                skip: None,
            }),
            web: None,
            ticket: 1,
            covered: false,
            film: false,
            pending: false,
            name: "player.list.0".into(),
            depth: 3,
            page: Default::default(),
            focus: None,
            clock: "21:04".into(),
            source: String::new(),
            signal: None,
            art: None,
        })),
        ..Scene::default()
    }
}

#[test]
fn a_second_of_music_costs_only_the_line_with_the_time() {
    let mut tv = Tv::new();
    tv.draw(&playing("North of Here", 59));
    assert!(tv.is_complete());
    assert_eq!(tv.part(Area::new(0, 0, 1, 1)), [crate::view::style::INK]);
    tv.changed();
    tv.draw(&playing("North of Here", 60));
    let written = tv.changed();
    assert!(written.height > 0 && written.height < 100, "{written:?}");
    assert!(tv.is_complete());
    // A longer title takes two lines and no more, and leaves nothing behind.
    tv.draw(&playing(&LONG.repeat(3), 60));
    assert!(tv.is_complete());
    tv.draw(&playing("Unfolded", 1));
    assert!(tv.is_complete());
}
