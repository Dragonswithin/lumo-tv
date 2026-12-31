// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages about the optional desktop: what it may reach, and what installs or deletes it.
use super::*;
use crate::settings::desktop::{HOME_NETWORK, INTERNET};
use lumo_line::desktop::{Found, Job, Outcome};

fn on_page(found: Found) -> Person {
    let mut p = Person::new(1);
    p.tv.desktop_found(found);
    p.press(&[Key::Menu]).open(&["System", "Apps", "Desktop"]);
    p
}

fn titles(p: &Person) -> Vec<String> {
    p.page().rows.into_iter().map(|row| row.title).collect()
}

#[test]
fn without_its_program_there_is_no_page_and_both_switches_start_off() {
    let mut p = Person::new(1);
    p.press(&[Key::Menu]).open(&["System"]);
    assert!(p.page().rows.iter().all(|row| row.title != "Apps"));
    p.tv.desktop_found(Found::ALL);
    p.open(&["Apps", "Desktop"]);
    assert_eq!(p.row().title, INTERNET.title);
    assert_eq!(p.row().value, Value::Switch(false));
    p.press(&[Key::Down]);
    assert_eq!(p.row().title, HOME_NETWORK.title);
    assert!(!p.row().works);
    p.press(&[Key::Right]);
    assert_eq!(p.tv.value(&HOME_NETWORK), 0);

    p.press(&[Key::Up, Key::Right, Key::Down, Key::Right]);
    let saved = Settings::read(&p.tv.settings().text());
    for setting in [&INTERNET, &HOME_NETWORK] {
        assert_eq!(saved.value(setting, p.tv.input()), 1, "{}", setting.path);
    }
    // The home network never outlives the Internet.
    p.press(&[Key::Up, Key::Left, Key::Right]);
    assert_eq!((p.tv.value(&INTERNET), p.tv.value(&HOME_NETWORK)), (1, 0));
}

#[test]
fn the_first_installation_shows_how_far_it_is() {
    let mut p = on_page(Found {
        has_program: true,
        ..Found::default()
    });
    assert_eq!(titles(&p), ["Install From USB"]);
    p.press(&[Key::Ok]);
    let (ticket, job) = p.tv.desktop_job().unwrap();
    assert_eq!(job, Job::Install);
    p.tv.desktop_progress(ticket, 42);
    assert_eq!(titles(&p), ["Installing Desktop"]);
    assert_eq!(p.row().value, Value::Fact("42%".into()));
    p.press(&[Key::Ok]);
    assert_eq!(p.tv.desktop_job(), None);

    p.tv.desktop_found(Found {
        has_files: false,
        ..Found::ALL
    });
    p.tv.desktop_done(ticket, Some(Outcome::Installed), p.now);
    let expected = [
        INTERNET.title,
        HOME_NETWORK.title,
        "Update From USB",
        "Remove Desktop",
    ];
    assert_eq!(titles(&p), expected);
}

#[test]
fn every_way_to_delete_asks_first() {
    for (row, down, job) in [
        ("Remove Desktop", 1, Job::Remove),
        ("Remove Desktop", 2, Job::RemoveAll),
        ("Delete Files of Desktop", 1, Job::DeleteFiles),
    ] {
        let mut p = on_page(Found::ALL);
        p.open(&[row]);
        assert_eq!(p.row().title, "Cancel");
        p.press(&[Key::Ok]);
        assert_eq!(p.page().title, "Desktop");
        assert_eq!(p.tv.desktop_job(), None);
        p.open(&[row]);
        p.press(&vec![Key::Down; down]);
        p.press(&[Key::Ok]);
        assert_eq!(p.tv.desktop_job().unwrap().1, job);
        assert_eq!(p.page().title, "Desktop");
        assert!(titles(&p).contains(&"Working on Desktop".to_owned()));
    }
    // What was kept can still go without the desktop, and there is nothing else to remove.
    let p = on_page(Found {
        is_installed: false,
        ..Found::ALL
    });
    assert_eq!(titles(&p), ["Install From USB", "Delete Files of Desktop"]);
}

#[test]
fn deleting_what_somebody_keeps_needs_the_pin() {
    let on_page = || {
        let mut p = Person::new(1);
        p.tv.desktop_found(Found::ALL);
        let page = ["Inputs", "Locked Inputs", "Choose a PIN"];
        p.press(&[Key::Menu]).open(&page).type_text("4711");
        p.press(&[Key::Back, Key::Back]);
        p.open(&["System", "Apps", "Desktop"]);
        p
    };
    let mut p = on_page();
    p.open(&["Remove Desktop", "Remove and Keep Files"]);
    assert_eq!(
        p.tv.desktop_job().unwrap().1,
        Job::Remove,
        "nothing is lost"
    );

    let mut p = on_page();
    p.open(&["Delete Files of Desktop", "Delete"]);
    for (pin, job) in [("0000", None), ("4711", Some(Job::DeleteFiles))] {
        assert!(p.tv.keyboard().unwrap().is_pin());
        p.type_text(pin);
        assert_eq!(p.tv.desktop_job().map(|(_, job)| job), job);
    }
    assert_eq!(p.page().title, "Desktop");
}
