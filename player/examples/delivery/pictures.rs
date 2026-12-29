// SPDX-License-Identifier: GPL-2.0-or-later
//! The posters and covers of lab/player_pictures.py: which entry has which one, and whether it comes in
//! the size and the colors that it should have. The time of the slowest one stays in a file.
use lumo_player::{
    jellyfin::Jellyfin,
    library::{Item, Library},
};
use std::time::Instant;

pub fn check(library: &mut Jellyfin) {
    let pictures = library.pictures().expect("signed in");
    let mut find = |name: &str| -> Item {
        let found = library.search(name).expect("search");
        let item = found.into_iter().find(|item| item.name == name);
        item.unwrap_or_else(|| panic!("no {name}"))
    };
    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255; 3];
    const GREEN: [u8; 3] = [0, 255, 0];
    const YELLOW: [u8; 3] = [255, 255, 0];
    let mut longest = 0;
    for (name, size, above, below) in [
        ("Fog", [293, 440], RED, BLUE),
        ("Rain", [782, 440], WHITE, GREEN),
        ("The Tides", [440, 440], YELLOW, [0; 3]),
        // It has none of its own.
        ("Middle", [440, 440], YELLOW, [0; 3]),
    ] {
        let art = find(name)
            .art
            .unwrap_or_else(|| panic!("no name for {name}"));
        let start = Instant::now();
        let art = pictures.picture(&art).unwrap_or_else(|| panic!("{name}"));
        longest = longest.max(start.elapsed().as_millis());
        // The server may round the shorter side either way.
        assert!(
            art.size[0].abs_diff(size[0]) <= 1 && art.size[1] == size[1],
            "{name}: {:?}",
            art.size
        );
        let width = usize::from(art.size[0]);
        for (row, color) in [(20, above), (420, below)] {
            let at = 3 * (row * width + width / 2);
            let is = &art.colors[at..at + 3];
            let near = |(is, should): (&u8, &u8)| is.abs_diff(*should) <= 8;
            assert!(is.iter().zip(&color).all(near), "{name}: {is:?} in {row}");
        }
    }
    // Without a cover: one album, its songs, and an entry that is not there.
    assert_eq!(find("Paper Maps").art, None);
    assert_eq!(find("Folded").art, None);
    assert!(pictures.picture(&"0".repeat(32)).is_none());
    std::fs::write("slowest", longest.to_string()).expect("note");
    library.sign_out().expect("sign out");
    assert!(library.pictures().is_none());
}
