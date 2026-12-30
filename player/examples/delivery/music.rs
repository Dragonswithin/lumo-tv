// SPDX-License-Identifier: GPL-2.0-or-later
//! The songs of lab/player_music.py: every list of them, one album from its first sound to the end
//! and a jump into its last song.
//!
//! lab/player_music.py listens to the files that `listen::play` leaves.
use super::listen::{names, play};
use lumo_player::{jellyfin::Jellyfin, library::Library, pages::Queue};
use std::time::Duration;

pub fn check(library: &mut Jellyfin) {
    let folders = library.home().expect("home").folders;
    let music = folders.iter().find(|folder| folder.name == "Music");
    let lists = library.list(&music.expect("music").id).expect("lists");
    assert_eq!(names(&lists), ["Artists", "Albums", "Songs"]);
    let mut list = |id: &str| library.list(id).expect("list");
    let [artists, albums, songs] = [0, 1, 2].map(|at| list(&lists[at].id));
    // The server sorts without the article.
    assert_eq!(names(&artists), ["The Lanterns", "Nora Vale"]);
    assert_eq!(names(&albums), ["Paper Maps", "The Tides"]);
    assert_eq!(albums[1].artist.as_deref(), Some("The Lanterns"));
    assert_eq!(songs.len(), 7);
    assert!(songs.iter().any(|song| song.name == "Street"));
    let band = list(&artists[0].id);
    assert_eq!(names(&band), ["The Tides", "Songs"]);
    // Their part in a song of somebody else counts too.
    let of_band = list(&band[1].id);
    assert_eq!(
        names(&of_band),
        ["Unfolded", "Low", "Broken", "Middle", "High"]
    );
    // Two discs, and between them a file that got lost after the server had read it.
    let tides = list(&albums[1].id);
    assert_eq!(names(&tides), ["Low", "Broken", "Middle", "High"]);
    let seconds: Vec<_> = tides.iter().map(|song| song.length.as_secs()).collect();
    assert_eq!(seconds, [8, 3, 7, 9]);
    assert_eq!(tides[0].album.as_deref(), Some("The Tides"));
    let evening = folders.iter().find(|folder| folder.name == "Playlists");
    let evening = list(&evening.expect("playlists").id);
    assert_eq!(names(&list(&evening[0].id)), ["High", "Unfolded"]);
    let found = library.search("tides").expect("search");
    assert_eq!(names(&found), ["The Tides"]);

    let queue = |at| Queue {
        at,
        ..Queue::new(&tides, None).expect("songs")
    };
    let titles = play(library, queue(0), Duration::ZERO, "album", |_| false);
    assert_eq!(titles, ["Low", "Middle", "High"]);
    // The server begins five seconds before the end at the latest. Nobody may hear that.
    let titles = play(
        library,
        queue(3),
        Duration::from_millis(6500),
        "jump",
        |_| false,
    );
    assert_eq!(titles, ["High"]);
    let after = library.list(&albums[1].id).expect("list again");
    let heard: Vec<_> = after.iter().map(|song| song.is_seen).collect();
    assert_eq!(heard, [true, false, true, true]);
    assert!(library.home().expect("home").begun.is_empty());
    for (kind, title) in [("flac", "Low"), ("mp3", "Middle"), ("m4a", "Unfolded")] {
        let song = songs.iter().find(|s| s.name == title).unwrap();
        let one = Queue::new(std::slice::from_ref(song), None).expect("song");
        let got = play(library, one, Duration::from_millis(1500), kind, |_| false);
        assert_eq!(got, [title]);
    }
    library.sign_out().expect("sign out");
}
