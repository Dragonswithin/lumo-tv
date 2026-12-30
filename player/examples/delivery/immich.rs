// SPDX-License-Identifier: GPL-2.0-or-later
//! The photos and videos of lab/immich.py: the sign-in, every list, the pictures in both sizes, the
//! videos that can play and those that cannot, and the end of the key.
//!
//! The password comes in a pipe. Each picture is yellow above and black below, so its colors show whether
//! it is upright.
use super::listen::names;
use lumo_line::{cast::media, player::day::Day};
use lumo_player::{
    feed::Feed,
    immich::Immich,
    jellyfin::Jellyfin,
    library::{Account, Item, Kind, Library, Login, Moment, Special, Wish},
    servers::Servers,
    subsonic::Subsonic,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// All pictures and frames of sound that the TV gets from now on.
fn heard_and_seen(feed: &mut Feed) -> [usize; 2] {
    let mut count = [0; 2];
    while let Some(message) = feed.message().expect("read") {
        match message.kind {
            media::Kind::Frame => count[0] += 1,
            media::Kind::Picture => count[1] += 1,
            _ => {}
        }
    }
    count
}

/// Play all of it, and then its last second. That takes so many pictures from the last key picture on.
fn plays(library: &mut Servers, item: &Item, size: [u32; 2], has_sound: bool, last: usize) {
    let title = library.title(&item.id).expect("a page");
    assert_eq!([title.picture.width, title.picture.height], size);
    assert_eq!(title.item, *item);
    let wish = Wish {
        video_only: false,
        id: item.id.clone(),
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    let mut feed = Feed::open(library, &wish, 3).expect("a video");
    assert!(feed.can_seek() && !feed.converted());
    library.report(Moment::Begins, Duration::ZERO).unwrap();
    let [sound, pictures] = heard_and_seen(&mut feed);
    println!("{sound} frames of sound, {pictures} pictures");
    assert_eq!((sound > 100, pictures), (has_sound, 75));
    feed.seek(4, Duration::from_secs(2)).expect("seek");
    let [_, pictures] = heard_and_seen(&mut feed);
    assert_eq!(pictures, last);
    library.report(Moment::Ends, Duration::ZERO).unwrap();
    if has_sound {
        let quiet = Wish {
            video_only: true,
            ..wish
        };
        let mut silent = Feed::open(library, &quiet, 5).expect("picture alone");
        assert_eq!(heard_and_seen(&mut silent), [0, 75]);
        silent.seek(6, Duration::from_secs(2)).expect("silent seek");
        assert_eq!(heard_and_seen(&mut silent), [0, last]);
        assert!(Feed::convert(library, &quiet, 7).is_err());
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

    let tops = library
        .source_home(lumo_player::library::Source::Immich)
        .expect("Immich")
        .folders;
    let mut top = |name: &str| {
        let item = tops.iter().find(|item| item.name == name).expect(name);
        library.list(&item.id).expect(name)
    };
    let all = [
        "June 5, 2024, 10:00",
        "June 2, 2024, 10:05",
        "June 1, 2024, 10:00",
        "May 31, 2024, 12:00",
        "December 29, 2022, 8:30",
        "February 3, 2021, 10:00",
        "February 2, 2021, 10:00",
        "February 1, 2021, 10:00",
    ];
    assert_eq!(names(&top("Recent Photos")), all);
    let clips = top("Short Videos");
    assert!(clips.iter().all(|item| item.kind == Kind::Video
        && !item.length.is_zero()
        && item.length <= Duration::from_secs(60)));
    assert!(clips.iter().any(|item| item.name == all[0]));
    assert!(top("Videos").len() >= clips.len());
    // The TV has not said which day it is.
    assert!(tops.iter().all(|top| top.name != "On This Day"));
    assert_eq!(names(&top("Favorites")), all[1..2]);
    assert!(top("People").is_empty());
    let months = top("All Photos by Month");
    let names_of_months = ["June 2024", "May 2024", "December 2022", "February 2021"];
    assert_eq!(names(&months), names_of_months);
    let albums = top("Albums");
    assert_eq!(names(&albums), ["Harbor", "Winter"]);
    assert_eq!((albums[0].year, albums[1].year), (Some(2024), Some(2022)));

    // The first one first, with what is in the archive and without the trash.
    let harbor = library.list(&albums[0].id).expect("album");
    assert_eq!(
        names(&harbor),
        [all[3], all[2], all[1], "June 3, 2024, 10:00", all[0]]
    );
    let is_photo = |item: &Item| item.kind == Kind::Photo && item.art.is_some();
    assert!(harbor[..4].iter().all(is_photo));
    let film = &harbor[4];
    assert_eq!(film.kind, Kind::Video);
    // The sound can be a little longer than the pictures.
    assert_eq!(film.length.as_millis() / 100, 30);
    assert_eq!(harbor[1].note.as_deref(), Some("At the pier"));
    let june = library.list(&months[0].id).expect("month");
    assert_eq!(names(&june), [all[2], all[1], all[0]]);
    let phones = library.list(&months[3].id).expect("month");
    let [other, h264, hevc] = &phones[..] else {
        panic!("{phones:?}")
    };
    plays(&mut library, film, [640, 360], true, 25);
    // The server has turned it. Its copy has one key picture in ten seconds.
    plays(&mut library, hevc, [360, 640], false, 75);
    let turn = "This TV cannot turn videos. Set Immich to transcode all of them.";
    assert_eq!(library.title(&h264.id), Err(turn));
    let form = "This TV cannot play the form in which the server has this video.";
    assert_eq!(library.title(&other.id), Err(form));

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

    for (today, found) in [
        ("2026-06-02", &all[1..2]),
        ("2026-06-04", &[]),
        ("2021-02-03", &[]),
        ("2022-02-03", &all[5..6]),
        // Most years do not have it.
        ("2028-02-29", &[]),
    ] {
        library.set_day(Day::read(today));
        let tops = library.home().expect("home").folders;
        let day = tops.iter().find(|top| top.name == "On This Day");
        let items = library.list(&day.expect("a list").id).expect(today);
        assert_eq!(names(&items), found, "{today}");
    }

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
        "Player signed in to Immich, found every list, showed five photos upright and played two videos, and its key ended with the sign-out."
    );
}
