// SPDX-License-Identifier: GPL-2.0-or-later
//! The photos of lab/immich.py: the sign-in, every list, the pictures in both sizes and the end of the key.
//!
//! The password comes in a pipe. Each picture is yellow above and black below, so its colors show whether
//! it is upright.
use super::listen::names;
use lumo_player::{
    immich::Immich,
    jellyfin::Jellyfin,
    library::{Account, Item, Kind, Library, Login, Special},
    servers::Servers,
    subsonic::Subsonic,
};
use std::sync::Arc;
use std::time::Instant;

const YELLOW: [u8; 3] = [255, 255, 0];
const BLACK: [u8; 3] = [0; 3];

/// Fails if there is another picture under this name. The two places are in hundredths of its size.
fn is_painted(
    library: &Servers,
    name: &str,
    size: [u16; 2],
    yellow: [usize; 2],
    black: [usize; 2],
) {
    let begin = Instant::now();
    let pictures = library.pictures().expect("signed in");
    let art = pictures.picture(name).expect("a picture");
    println!("{:?} in {} ms", art.size, begin.elapsed().as_millis());
    assert_eq!(art.size, size, "{name}");
    let [width, height] = size.map(usize::from);
    for ([x, y], color) in [(yellow, YELLOW), (black, BLACK)] {
        let at = 3 * (height * y / 100 * width + width * x / 100);
        let near = |(is, should): (&u8, &u8)| is.abs_diff(*should) <= 8;
        let found = &art.colors[at..at + 3];
        assert!(found.iter().zip(&color).all(near), "{name}: {found:?}");
    }
}

pub fn check() {
    let mut password = String::new();
    std::io::stdin().read_line(&mut password).expect("password");
    let roots = Arc::new(rustls::RootCertStore::empty());
    let mut library = Servers::new(
        Jellyfin::new("lumo-test".into(), roots.clone()),
        Subsonic::new(roots.clone()),
        Immich::new(roots),
    );
    let mut login = Login {
        address: "127.0.0.1".into(),
        name: "ada@example.org".into(),
        password: "wrong".into(),
    };
    let wrong = "The server refused this e-mail address or password.";
    assert_eq!(library.sign_in_special(Special::Photos, &login), Err(wrong));
    login.password = password.trim_end_matches('\n').into();
    let nobody = Login {
        name: "Ada".into(),
        ..login.clone()
    };
    assert_eq!(
        library.sign_in_special(Special::Photos, &nobody),
        Err(wrong)
    );
    library
        .sign_in_special(Special::Photos, &login)
        .expect("sign in");
    let ada = Account::SignedIn {
        server: "Immich".into(),
        user: "Ada".into(),
    };
    assert_eq!(library.identity(), ada);

    let tops = library.home().expect("home").folders;
    let mut top = |name: &str| {
        let item = tops.iter().find(|item| item.name == name).expect(name);
        library.list(&item.id).expect(name)
    };
    let all = [
        "June 2, 2024, 10:05",
        "June 1, 2024, 10:00",
        "May 31, 2024, 12:00",
        "December 29, 2022, 8:30",
    ];
    assert_eq!(names(&top("Recent Photos")), all);
    assert_eq!(names(&top("Favorites")), all[..1]);
    assert!(top("People").is_empty());
    let months = top("All Photos by Month");
    assert_eq!(names(&months), ["June 2024", "May 2024", "December 2022"]);
    let albums = top("Albums");
    assert_eq!(names(&albums), ["Harbor", "Winter"]);
    assert_eq!((albums[0].year, albums[1].year), (Some(2024), Some(2022)));

    // The first one first, with what is in the archive and without the film and the trash.
    let harbor = library.list(&albums[0].id).expect("album");
    assert_eq!(
        names(&harbor),
        [all[2], all[1], all[0], "June 3, 2024, 10:00"]
    );
    let is_photo = |item: &Item| item.kind == Kind::Photo && item.art.is_some();
    assert!(harbor.iter().all(is_photo));
    assert_eq!(harbor[1].note.as_deref(), Some("At the pier"));
    let june = library.list(&months[0].id).expect("month");
    assert_eq!(names(&june), [all[1], all[0]]);

    let [long, wide, turned] = [&harbor[0], &harbor[1], &harbor[2]];
    let (above, below) = ([50, 20], [50, 80]);
    let small = |item: &Item| item.art.clone().expect("a name");
    is_painted(&library, &small(wide), [660, 440], above, below);
    is_painted(&library, &wide.id, [1620, 1080], above, below);
    is_painted(&library, &long.id, [1920, 320], above, below);
    // It lies on its side in the file.
    is_painted(&library, &turned.id, [720, 1080], [80, 50], [20, 50]);
    let winter = library.list(&albums[1].id).expect("album");
    is_painted(&library, &winter[0].id, [300, 200], above, below);
    let pictures = library.pictures().expect("signed in");
    assert!(
        pictures
            .picture("pi-00000000-0000-4000-8000-000000000000")
            .is_none()
    );

    // This server has no machine learning.
    assert_eq!(names(&library.search("harb").expect("search")), ["Harbor"]);
    let gone = "pa-00000000-0000-4000-8000-000000000000";
    assert_eq!(library.list(gone), Err("This item is no longer available."));
    let old = library.pictures().expect("signed in");
    library.sign_out_special(Special::Photos).expect("sign out");
    assert_eq!(library.identity(), Account::Nobody);
    // Another photo than those that are still here. The key is worth nothing any more.
    assert!(old.picture(&small(&harbor[3])).is_none());
    println!(
        "Player signed in to Immich, found every list and showed five photos upright, and its key ended with the sign-out."
    );
}
