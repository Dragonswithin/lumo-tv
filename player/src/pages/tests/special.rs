// SPDX-License-Identifier: GPL-2.0-or-later
//! Signing in to a music and a photo server, with and without Jellyfin, and the rows of photos.
use super::*;
use crate::library::{Home, Item, Kind, Special};
use crate::sample::{ADDRESS, COUNT, MUSIC, PASSWORD, PHOTOS};

fn type_in(visit: &mut Visit, sample: &mut Sample, row: &str, text: &str) -> Page {
    let name = visit.visible.as_ref().unwrap().0.clone();
    let order = choose(&name, row, Choice::Text(text.into()));
    ask_page(visit, sample, &order, false).0
}

fn is_signed_in(sample: &Sample) -> bool {
    matches!(
        sample.special_account(Special::Music),
        Some(Account::SignedIn { .. })
    )
}

fn row<'a>(page: &'a Page, id: &str) -> &'a Row {
    page.rows.iter().find(|row| row.id == id).unwrap()
}

#[test]
fn three_texts_open_the_music_without_jellyfin() {
    let mut visit = Visit::new(8);
    let mut s = Sample::without_account().with_music();
    let setup = read(&mut visit, &mut s, "home");
    assert_eq!(open(&setup, "Jellyfin"), "setup");
    let page = read(&mut visit, &mut s, &open(&setup, "Navidrome"));
    assert!(!row(&page, "password").obstacle.is_empty());
    let early = choose("music", "password", Choice::Text("x".into()));
    assert!(visit.request(&mut s, &early, false).is_err());

    // From the address line of a browser.
    let address = format!("{ADDRESS}/app/#/login");
    type_in(&mut visit, &mut s, "address", &address);
    let page = type_in(&mut visit, &mut s, "name", USER);
    let typed = row(&page, "address");
    assert_eq!(typed.title, "Edit Address");
    assert!(typed.help.starts_with(ADDRESS), "{}", typed.help);
    let Value::Text(question) = &row(&page, "password").value else {
        panic!()
    };
    assert!(question.secret && question.text.is_empty());

    let page = type_in(&mut visit, &mut s, "password", "wrong");
    assert_eq!(page.title, "Could Not Sign In");
    assert_eq!(page.rows[0].id, "password");
    assert_eq!(page.rows[0].help, crate::subsonic::WRONG);
    assert!(visit.logins.are_forgotten() && !is_signed_in(&s));

    type_in(&mut visit, &mut s, "password", PASSWORD);
    assert!(is_signed_in(&s) && visit.logins.are_forgotten());
    let settings = read(&mut visit, &mut s, "settings");
    assert_eq!(row(&settings, "main").title, "Jellyfin");
    assert!(settings.rows.iter().all(|row| row.id != "logout"));
    let music = read(&mut visit, &mut s, &open(&settings, "Music Server"));
    assert_eq!(music.about, MUSIC);
    let question = read(&mut visit, &mut s, &open(&music, "Sign Out"));
    assert_eq!(question.title, "Sign out of Sample Music?");
    assert_eq!(action(&mut visit, &mut s, "confirm"), setup);
}

#[test]
fn a_wrong_address_keeps_the_password_for_another_try_and_shows_it_nowhere() {
    let mut visit = Visit::new(8);
    let mut s = Sample::default().with_music();
    read(&mut visit, &mut s, "music");
    type_in(&mut visit, &mut s, "address", "tv.lan");
    type_in(&mut visit, &mut s, "name", USER);
    let page = type_in(&mut visit, &mut s, "password", PASSWORD);
    assert_eq!(page.rows[0].id, "retry");
    assert!(!page.lines(&address("music")).concat().contains(PASSWORD));
    assert_eq!(action(&mut visit, &mut s, "retry").rows[0].id, "retry");
    let home = type_in(&mut visit, &mut s, "address", ADDRESS);
    assert!(is_signed_in(&s));
    assert_eq!(open(&home, "Navidrome"), Source::Music.page());
    // Another visit knows nothing of it.
    s.sign_out_special(Special::Music).unwrap();
    let page = read(&mut Visit::new(8), &mut s, "music");
    assert!(!row(&page, "password").obstacle.is_empty());
}

#[test]
fn somebody_with_music_can_add_jellyfin_and_change_their_mind() {
    let mut visit = Visit::new(8);
    let mut s = Sample::without_account().with_music();
    let login = crate::library::Login {
        address: ADDRESS.into(),
        name: USER.into(),
        password: PASSWORD.into(),
    };
    s.sign_in_special(Special::Music, &login).unwrap();
    let home = read(&mut visit, &mut s, "home");
    let settings = read(&mut visit, &mut s, "settings");
    let setup = read(&mut visit, &mut s, &open(&settings, "Jellyfin"));
    assert_eq!(setup.title, "Set Up Jellyfin");
    // The reason has to stay on the screen, although there is a first page with music.
    let failed = type_in(&mut visit, &mut s, "address", "elsewhere");
    assert_eq!(failed.title, "Could Not Connect");
    let code = type_in(&mut visit, &mut s, "address", ADDRESS);
    assert_eq!(code.rows[0].value, Value::Fact(CODE.into()));
    assert_eq!(action(&mut visit, &mut s, "cancel"), home);
    assert!(is_signed_in(&s));

    read(&mut visit, &mut s, "setup");
    type_in(&mut visit, &mut s, "address", ADDRESS);
    while read(&mut visit, &mut s, "home").rows[0].id == "code" {}
    let settings = read(&mut visit, &mut s, "settings");
    assert_eq!(settings.rows[0].value, Value::Fact(USER.into()));
    assert!(
        visit
            .request(&mut s, &Order::Page(address("setup")), false)
            .is_err()
    );
    read(&mut visit, &mut s, "logout");
    assert_eq!(action(&mut visit, &mut s, "confirm"), home);
}

#[test]
fn a_silent_server_has_a_row_on_the_first_page() {
    let home = Home {
        silent: Some(("Navidrome".into(), "Why.")),
        ..Home::default()
    };
    let page = shelves::home(&home, "Films");
    let silent = row(&page, "retry");
    assert_eq!(silent.title, "Connect to Navidrome Again");
    assert_eq!(silent.help, "Why.");
}

#[test]
fn a_video_says_what_it_is_among_photos() {
    let video = Item {
        length: Duration::from_millis(72_500),
        note: Some("At the pier".into()),
        ..Item::new("pv-1".into(), Kind::Video, "June 2, 2024, 10:05".into())
    };
    let home = Home {
        folders: vec![video],
        ..Home::default()
    };
    let page = shelves::home(&home, "Immich");
    let video = row(&page, "pv-1");
    assert_eq!(target(video), "title.pv-1");
    assert_eq!(video.help, "Video · 1:12 · At the pier");
}

/// Signed in with three texts, from the page before.
fn sign_in_to_photos(visit: &mut Visit, s: &mut Sample) -> Page {
    let page = read(visit, s, "photos");
    assert_eq!((&*page.title, &*page.about), ("Photo Server", "Immich"));
    // From the address line of a browser.
    type_in(
        visit,
        s,
        "address",
        &format!("{ADDRESS}/auth/login?continue=%2Fphotos"),
    );
    let page = type_in(visit, s, "name", USER);
    assert!(
        row(&page, "address")
            .help
            .starts_with(&format!("{ADDRESS}  "))
    );
    assert_eq!(row(&page, "name").title, "Edit E-Mail Address");
    type_in(visit, s, "password", PASSWORD)
}

#[test]
fn an_album_has_rows_that_only_the_base_opens() {
    let mut visit = Visit::new(8);
    let mut s = Sample::without_account().with_photos();
    let setup = read(&mut visit, &mut s, "home");
    let ids: Vec<_> = setup.rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["source-jellyfin", "source-immich", "source-music"]);
    assert_eq!(open(&setup, "Immich"), "photos");
    let home = sign_in_to_photos(&mut visit, &mut s);
    let folder = read(&mut visit, &mut s, &open(&home, "Immich"));
    assert_eq!(folder.about, PHOTOS);
    assert_eq!(folder.rows[0].help, "2024");
    let album = open(&folder, "Harbor");
    let groups = read(&mut visit, &mut s, &album);
    assert_eq!(groups.rows.len(), COUNT.div_ceil(56));
    let photos = read(&mut visit, &mut s, &target(&groups.rows[0]));
    let first = &photos.rows[0];
    let photo = |row: &Row| match &row.value {
        Value::Photo(photo) => photo.clone(),
        _ => panic!("{row:?}"),
    };
    let whole = &photo(first).name;
    assert_eq!(first.help, "At the pier · Lisbon, Portugal");
    assert!(photos.rows[1].help.is_empty());
    // One name for the place beside the list and one for the whole screen.
    let pictures = s.pictures().unwrap();
    let size = |name: &String| pictures.picture(name).unwrap().size;
    assert_eq!(size(whole), [1620, 1080]);
    assert_eq!(size(&first.art), [660, 440]);
    // The parts lead to each other, and each photo has its number in all of them.
    let number = |row: &Row| [photo(row).number, photo(row).count];
    assert_eq!(
        [number(first), number(&photos.rows[55])],
        [[1, 60], [56, 60]]
    );
    let ends = |page: &Page| -> Vec<String> {
        page.rows
            .iter()
            .filter(|row| row.id.starts_with("photos."))
            .map(target)
            .collect()
    };
    assert_eq!(ends(&photos), [target(&groups.rows[1])]);
    let last = read(&mut visit, &mut s, &ends(&photos)[0]);
    assert_eq!(
        [number(&last.rows[0]), number(&last.rows[3])],
        [[57, 60], [60, 60]]
    );
    assert_eq!(ends(&last), [target(&groups.rows[0])]);
    // Nothing on the TV asks for that.
    let name = visit.visible.as_ref().unwrap().0.clone();
    let order = choose(&name, &first.id, Choice::Action);
    assert!(visit.request(&mut s, &order, false).is_err());
    assert!(visit.offer().is_none());
}

#[test]
fn each_special_server_leaves_alone() {
    let mut visit = Visit::new(8);
    let mut s = Sample::default().with_photos();
    let home = sign_in_to_photos(&mut visit, &mut s);
    assert_eq!(home.rows[0].id, "source-jellyfin");
    let settings = read(&mut visit, &mut s, "settings");
    assert_eq!(target(row(&settings, "music")), "music");
    let Value::Page { summary, .. } = &row(&settings, "photos").value else {
        panic!()
    };
    assert_eq!(summary, PHOTOS);
    let photos = read(&mut visit, &mut s, &open(&settings, "Photo Server"));
    let question = read(&mut visit, &mut s, &open(&photos, "Sign Out"));
    assert_eq!(question.title, "Sign out of Sample Photos?");
    assert!(row(&question, "confirm").help.contains("photos stay"));
    action(&mut visit, &mut s, "confirm");
    assert_eq!(s.special_account(Special::Photos), Some(Account::Nobody));
    assert!(matches!(s.main_account(), Account::SignedIn { .. }));
    assert!(s.search("June 2").unwrap().is_empty());
}

#[test]
fn missing_servers_still_offer_setup_beside_signed_in_cards() {
    let mut jellyfin = Sample::default().with_photos();
    let mut immich = Sample::without_account().with_photos();
    sign_in_to_photos(&mut Visit::new(8), &mut immich);
    for (sample, source, setup, title) in [
        (&mut jellyfin, Source::Immich, "photos", "Photo Server"),
        (&mut immich, Source::Jellyfin, "setup", "Set Up Jellyfin"),
    ] {
        let mut visit = Visit::new(8);
        let home = read(&mut visit, sample, "home");
        assert_eq!(target(row(&home, "settings")), "settings");
        for (source, setup, title) in [
            (source, setup, title),
            (Source::Music, "music", "Music Server"),
        ] {
            let Value::Page { id, summary } = &row(&home, source.page()).value else {
                panic!()
            };
            assert_eq!((id.as_str(), summary.as_str()), (setup, "Set up"));
            let opened = read(&mut visit, sample, &open(&home, source.name()));
            assert_eq!(opened.title, title);
            assert_eq!(read(&mut visit, sample, "home"), home);
        }
    }
}

#[test]
fn choose_between_signed_in_sources_without_showing_either_catalog() {
    let mut visit = Visit::new(8);
    let mut s = Sample::default().with_photos();
    let sources = sign_in_to_photos(&mut visit, &mut s);
    assert_eq!(sources.summary, "Sources");
    assert_eq!(sources.rows.len(), 4);
    assert!(visit.home.is_none() && visit.shelf.is_none());
    assert!(sources.rows.iter().all(|row| row.art.is_empty()));
    let library = read(&mut visit, &mut s, &open(&sources, "Jellyfin"));
    assert_eq!(library.rows[0].id, "begun");
    assert!(library.rows.iter().all(|row| row.title != PHOTOS));
    let found = type_in(&mut visit, &mut s, "search", "June 2");
    assert_eq!(found.rows[0].id, "back");
    assert_eq!(read(&mut visit, &mut s, "home"), sources);
    assert!(visit.source.is_none() && visit.home.is_none() && visit.search.is_empty());
    let library = read(&mut visit, &mut s, &open(&sources, "Immich"));
    assert_eq!(library.rows[0].title, "Harbor");
    let found = type_in(&mut visit, &mut s, "search", "June 2");
    assert_eq!(found.rows.len(), COUNT.div_ceil(56));
    assert_eq!(read(&mut visit, &mut s, "home"), sources);
    let hidden = Order::Page(address(Source::Music.page()));
    assert!(visit.request(&mut s, &hidden, false).is_err());
}

#[test]
fn initial_setup_can_fail_cancel_and_start_again_from_sources() {
    let mut visit = Visit::new(8);
    let mut s = Sample::without_account().with_photos();
    let sources = read(&mut visit, &mut s, "home");
    let setup = read(&mut visit, &mut s, &open(&sources, "Jellyfin"));
    assert_eq!(setup.rows[0].id, "discover");
    let failed = type_in(&mut visit, &mut s, "address", "elsewhere");
    assert_eq!(failed.title, "Could Not Connect");
    let waiting = type_in(&mut visit, &mut s, "address", ADDRESS);
    assert_eq!(waiting.rows[0].id, "code");
    assert_eq!(action(&mut visit, &mut s, "cancel"), sources);
    assert_eq!(s.identity(), Account::Nobody);
}

#[test]
fn only_a_home_video_offers_the_picture_alone() {
    let mut s = Sample::default();
    let id = s.home().unwrap().begun.remove(0).id;
    let mut title = s.title(&id).unwrap();
    let mut visit = Visit::new(8);
    let page = format!("title.{id}");
    let film = read(&mut visit, &mut s, &page);
    assert!(!film.rows.iter().any(|row| row.id == "silent"));
    let quiet = choose(&page, "silent", Choice::Action);
    assert!(visit.request(&mut s, &quiet, false).is_err());
    title.item.kind = Kind::Video;
    title.item.position = Duration::ZERO;
    title.tracks.clear();
    visit.details = Some(details::Details::after(title, &visit.languages, None));
    let video = read(&mut visit, &mut s, &page);
    assert_eq!(row(&video, "silent").title, "Play Without Sound");
    for (action, video_only) in [("silent", true), ("play", false)] {
        let order = choose(&page, action, Choice::Action);
        let (_, Effect::Play(start)) = ask_page(&mut visit, &mut s, &order, false) else {
            panic!()
        };
        assert_eq!(start.wish().video_only, video_only);
    }
}

#[test]
fn only_picture_suppresses_play_and_survives_a_second_start() {
    let mut s = Sample::default();
    let id = s.home().unwrap().begun.remove(0).id;
    let mut title = s.title(&id).unwrap();
    title.item.kind = Kind::Video;
    title.item.position = Duration::ZERO;
    title.tracks.clear();
    title.only_picture = true;
    let mut visit = Visit::new(8);
    let page = format!("title.{id}");
    visit.details = Some(details::Details::new(title, &visit.languages));
    let shown = read(&mut visit, &mut s, &page);
    assert_eq!(shown.rows[0].id, "silent");
    assert!(shown.rows[0].help.contains("cannot play the sound"));
    assert!(
        visit
            .request(&mut s, &choose(&page, "play", Choice::Action), false)
            .is_err()
    );
    let (_, Effect::Play(start)) = ask_page(
        &mut visit,
        &mut s,
        &choose(&page, "silent", Choice::Action),
        false,
    ) else {
        panic!()
    };
    assert!(start.wish().video_only);
    let Some(Program::Film(again)) = visit.offer() else {
        panic!()
    };
    assert!(again.wish().video_only);
}

#[test]
fn a_missing_home_video_keeps_an_explanation_and_no_previous_play_action() {
    let mut visit = Visit::new(8);
    let mut s = Sample::default().with_photos();
    let sources = sign_in_to_photos(&mut visit, &mut s);
    read(&mut visit, &mut s, &open(&sources, "Immich"));
    let id = s.home().unwrap().begun.remove(0).id;
    read(&mut visit, &mut s, &format!("title.{id}"));
    assert!(visit.offer().is_some());
    visit.shelf = Some(shelves::Shelf {
        name: "list.pm-short".into(),
        title: "Short Videos".into(),
        items: vec![Item::new(
            "pv-missing".into(),
            Kind::Video,
            "A video".into(),
        )],
    });
    let page = read(&mut visit, &mut s, "title.pv-missing");
    assert_eq!(page.rows[0].value, Value::Leave);
    assert_eq!(page.rows[1].id, "retry");
    assert!(!page.rows[0].help.is_empty());
    assert!(visit.offer().is_none() && visit.details.is_none());
    assert_eq!(action(&mut visit, &mut s, "retry"), page);
}
