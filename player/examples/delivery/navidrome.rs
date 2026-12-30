// SPDX-License-Identifier: GPL-2.0-or-later
//! The music of lab/navidrome.py: the sign-in, every list, an album from its first sound to the end, and
//! then the same server beside the stand-in for Jellyfin.
//!
//! The password comes in a pipe. lab/navidrome.py listens to the files that `listen::play` leaves.
use super::listen::{names, play};
use lumo_player::{
    immich::Immich,
    jellyfin::Jellyfin,
    library::{Account, Item, Kind, Library, Login, Special},
    pages::Queue,
    servers::Servers,
    subsonic::Subsonic,
};
use std::sync::Arc;
use std::time::Duration;

fn queue(items: &[Item], at: usize) -> Queue {
    Queue {
        at,
        ..Queue::new(items, None).expect("songs")
    }
}

/// Yellow above and black below, in the size of the screen.
fn has_cover(library: &Servers, item: &Item) {
    let pictures = library.pictures().expect("signed in");
    let art = pictures.picture(item.art.as_ref().expect("a name"));
    let art = art.expect("a cover");
    assert_eq!(art.size, [440, 440]);
    for (row, color) in [(20, [255, 255, 0]), (420, [0; 3])] {
        let at = 3 * (row * 440 + 220);
        let near = |(is, should): (&u8, &u8)| is.abs_diff(*should) <= 8;
        assert!(art.colors[at..at + 3].iter().zip(&color).all(near));
    }
}

pub fn check() {
    let mut password = String::new();
    std::io::stdin().read_line(&mut password).expect("password");
    let roots = Arc::new(rustls::RootCertStore::empty());
    let jellyfin = Jellyfin::new("lumo-test".into(), roots.clone());
    let mut library = Servers::new(jellyfin, Subsonic::new(roots.clone()), Immich::new(roots));
    let mut login = Login {
        address: "127.0.0.1".into(),
        name: "admin".into(),
        password: "wrong".into(),
    };
    let refused = library.sign_in_special(Special::Music, &login).unwrap_err();
    assert_eq!(refused, "The server refused this name or password.");
    login.password = password.trim_end_matches('\n').into();
    let other = Login {
        address: "127.0.0.1:8096".into(),
        ..login.clone()
    };
    let refused = library.sign_in_special(Special::Music, &other).unwrap_err();
    assert!(refused.contains("opens Navidrome"), "{refused}");
    library
        .sign_in_special(Special::Music, &login)
        .expect("sign in");
    let server = Account::SignedIn {
        server: "Navidrome".into(),
        user: "admin".into(),
    };
    assert_eq!(library.identity(), server);

    let tops = library.home().expect("home").folders;
    let mut top = |name: &str| {
        let item = tops.iter().find(|item| item.name == name).expect(name);
        library.list(&item.id).expect(name)
    };
    assert_eq!(names(&top("Artists"))[..2], ["The Lanterns", "Nora Vale"]);
    let albums = top("Albums");
    let of_tags = albums
        .iter()
        .filter(|album| !album.name.contains("Unknown"));
    let of_tags: Vec<_> = of_tags.map(|album| album.name.as_str()).collect();
    assert_eq!(of_tags, ["Paper Maps", "The Tides"]);
    assert_eq!(top("Recently Added").len(), albums.len());
    assert!(top("Recently Played").is_empty());
    assert_eq!(names(&top("Favorites")), ["Street"]);
    assert_eq!(top("Random Mix").len(), 7);
    let songs = top("Songs");
    let in_order = [
        "Broken", "Folded", "High", "Low", "Middle", "Street", "Unfolded",
    ];
    assert_eq!(names(&songs), in_order);
    let artists = top("Artists");
    let evening = top("Playlists").remove(0);

    let mut list = |id: &str| library.list(id).expect("list");
    assert_eq!(names(&list(&evening.id)), ["High", "Unfolded"]);
    let band = list(&artists[0].id);
    assert_eq!(names(&band), ["The Tides", "Songs"]);
    let tides = list(&band[0].id);
    assert_eq!(names(&tides), ["Low", "Broken", "Middle", "High"]);
    assert_eq!(list(&band[1].id), tides);
    let seconds: Vec<_> = tides.iter().map(|song| song.length.as_secs()).collect();
    assert_eq!(seconds, [8, 3, 7, 9]);
    assert_eq!(tides[0].album.as_deref(), Some("The Tides"));
    assert_eq!(tides[0].artist.as_deref(), Some("The Lanterns"));
    has_cover(&library, &band[0]);
    has_cover(&library, &tides[3]);
    let found = library.search("tides").expect("search");
    assert_eq!(found[0], band[0]);
    let found = library.search("even").expect("search");
    assert_eq!((found[0].kind, &*found[0].name), (Kind::Folder, "Evening"));

    let titles = play(
        &mut library,
        queue(&tides, 0),
        Duration::ZERO,
        "album",
        |_| false,
    );
    assert_eq!(titles, ["Low", "Middle", "High"]);
    let to = Duration::from_millis(6500);
    let titles = play(&mut library, queue(&tides, 3), to, "jump", |_| false);
    assert_eq!(titles, ["High"]);
    // The server has heard of it.
    assert_eq!(library.list("sm-recent").expect("recent")[0], band[0]);
    for (kind, title) in [("flac", "Low"), ("mp3", "Middle"), ("m4a", "Unfolded")] {
        let song = songs.iter().find(|s| s.name == title).unwrap();
        let queue = queue(std::slice::from_ref(song), 0);
        let got = play(
            &mut library,
            queue,
            Duration::from_millis(1500),
            kind,
            |_| false,
        );
        assert_eq!(got, [title]);
    }
    beside_jellyfin(&mut library, &tides);
}

fn beside_jellyfin(library: &mut Servers, tides: &[Item]) {
    library.sign_in("127.0.0.1").expect("a code");
    while matches!(library.account().expect("account"), Account::Code { .. }) {}
    let home = library.home().expect("home");
    assert_eq!(home.silent, None);
    let last = home.folders.last().expect("folders");
    assert_eq!(last.name, "Navidrome");
    assert_eq!(library.list(&last.id).expect("its lists").len(), 8);
    // A song of each server. The name of the first one says nothing here, and it is silent.
    let music = home.folders.iter().find(|folder| folder.name == "Music");
    let lists = library.list(&music.expect("music").id).expect("lists");
    let songs = library.list(&lists[2].id).expect("songs");
    let short = songs.iter().min_by_key(|song| song.length).expect("a song");
    let mixed = [tides[2].clone(), short.clone(), tides[0].clone()];
    let titles = play(library, queue(&mixed, 0), Duration::ZERO, "mixed", |_| {
        false
    });
    assert_eq!(titles, [&*tides[2].name, &*short.name, &*tides[0].name]);
    // Navidrome compares the beginnings of words.
    let found = library.search("low").expect("both");
    assert!(found.contains(&tides[0]));
    assert!(found.iter().any(|item| item.name == "Low Tide Radio"));
    library.sign_out().expect("jellyfin");
    assert!(
        matches!(library.identity(), Account::SignedIn { server, .. } if server == "Navidrome")
    );
    library.sign_out_special(Special::Music).expect("navidrome");
    assert_eq!(library.identity(), Account::Nobody);
    assert!(library.pictures().is_none());
}
