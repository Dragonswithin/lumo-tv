// SPDX-License-Identifier: GPL-2.0-or-later
//! Signing in to a music server, with and without Jellyfin.
use super::*;
use crate::library::Home;
use crate::sample::{ADDRESS, MUSIC, PASSWORD};

fn type_in(visit: &mut Visit, sample: &mut Sample, row: &str, text: &str) -> Page {
    let name = visit.visible.as_ref().unwrap().0.clone();
    let order = choose(&name, row, Choice::Text(text.into()));
    ask_page(visit, sample, &order, false).0
}

fn is_signed_in(sample: &Sample) -> bool {
    matches!(sample.music_account(), Some(Account::SignedIn { .. }))
}

fn row<'a>(page: &'a Page, id: &str) -> &'a Row {
    page.rows.iter().find(|row| row.id == id).unwrap()
}

#[test]
fn three_texts_open_the_music_without_jellyfin() {
    let mut visit = Visit::new(8);
    let mut s = Sample::without_account().with_music();
    let setup = read(&mut visit, &mut s, "home");
    assert_eq!(setup.rows[0].id, "discover");
    let page = read(&mut visit, &mut s, &open(&setup, "Music Server"));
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
    assert!(visit.login.is_forgotten() && !is_signed_in(&s));

    type_in(&mut visit, &mut s, "password", PASSWORD);
    assert!(is_signed_in(&s) && visit.login.is_forgotten());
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
    assert_eq!(home.rows[0].id, "begun");
    // Another visit knows nothing of it.
    s.sign_out_music().unwrap();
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
    s.sign_in_music(&login).unwrap();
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
