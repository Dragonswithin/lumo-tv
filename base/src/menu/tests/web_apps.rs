// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages about web apps, from the empty TV to the last removed app.
use super::*;
use crate::language::{Language, check, speak};
use crate::tv::package_tests::{about, package};
use crate::tv::{Job, Package, PackageEnd as End};
use lumo_line::desktop::Outcome;

const SITE: &str = r#""online":true,"remember":"https://home.example.test/films","#;
const START: [&str; 2] = ["Install From the Internet", "Install From USB"];
const SERVICE: &str = r#""online":true,"opens":"https://tv.example.test/live","#;

fn on_page(installed: Vec<Package>) -> Person {
    offered(installed, vec![package("weather", "3")])
}

/// With this in the kept list.
fn offered(installed: Vec<Package>, online: Vec<Package>) -> Person {
    let mut p = Person::new(1);
    p.tv.packages_online(online);
    p.tv.packages_found(Some(installed));
    p.press(&[Key::Menu]).open(&["System", "Apps", "Web Apps"]);
    p
}

fn titles(p: &Person) -> Vec<String> {
    p.page().rows.into_iter().map(|row| row.title).collect()
}

fn facts(p: &Person) -> Vec<(String, String)> {
    let rows = p.page().rows.into_iter();
    rows.filter_map(|row| match row.value {
        Value::Fact(value) => Some((row.title, value)),
        _ => None,
    })
    .collect()
}

/// What the program has to do, and how it ends.
fn work(p: &mut Person, words: &[&str], end: End, installed: Vec<Package>) {
    let (ticket, job) = p.tv.package_job().unwrap();
    assert_eq!(job, words);
    assert_eq!(p.tv.package_job(), None, "only once");
    p.tv.packages_found(Some(installed));
    p.tv.package_done(ticket, &end, p.now);
}

fn found(id: &str, version: &str, more: &str) -> End {
    End::Good(format!("{version}\n{}\n", about(id, version, more)))
}

#[test]
fn without_web_engine_there_is_no_page() {
    let mut p = Person::new(1);
    p.tv.packages_found(None);
    p.press(&[Key::Menu]).open(&["System"]);
    assert!(titles(&p).iter().all(|title| title != "Apps"));
}

#[test]
fn an_app_is_read_about_first_and_installed_second() {
    let mut p = on_page(vec![]);
    assert_eq!(titles(&p), START);
    p.open(&["Install From USB"]);
    assert_eq!(titles(&p), ["Reading the USB Drive"]);
    let more = format!(r#"{SITE}"experimental":true,"#);
    work(
        &mut p,
        &["usb-look"],
        found("litefin", "1.0", &more),
        vec![],
    );
    assert_eq!(p.page().title, "Install Weather?");
    let expected = [
        ("Publisher", "Somebody"),
        ("Version", "1.0"),
        ("Size", "2 MB"),
        ("May Reach", "home.example.test"),
        ("Experimental", ""),
    ];
    assert_eq!(facts(&p), expected.map(|(a, b)| (a.into(), b.into())));
    assert_eq!(p.tv.package_job(), None, "nobody has agreed yet");

    p.go_to("Install").press(&[Key::Ok]);
    assert_eq!(p.page().title, "Web Apps");
    assert_eq!(titles(&p), ["Installing"]);
    let end = End::Because(Outcome::Installed);
    work(
        &mut p,
        &["usb-install", "1.0"],
        end,
        vec![package("litefin", "1.0")],
    );
    assert_eq!(titles(&p), ["Weather", START[0], START[1]]);
    assert_eq!(p.page().rows[0].value, Value::Page("1.0".into()));
}

#[test]
fn the_website_of_a_service_is_there_before_the_installation() {
    let mut p = on_page(vec![]);
    p.open(&["Install From USB"]);
    work(&mut p, &["usb-look"], found("tele", "1", SERVICE), vec![]);
    let expected = [("Opens", "tv.example.test"), ("May Reach", "Everything")];
    assert_eq!(facts(&p)[3..], expected.map(|(a, b)| (a.into(), b.into())));
}

#[test]
fn why_there_is_nothing_to_install_stays_on_the_page() {
    let mut p = on_page(vec![package("weather", "1.0")]);
    p.open(&["Install From USB"]);
    for (end, why) in [
        (
            End::Because(Outcome::NoDrive),
            "Put a USB drive with lumo-app.bin into the TV.",
        ),
        (
            found("weather", "1.0", ""),
            "The version on the USB drive is already installed.",
        ),
        (
            End::Good("nonsense".into()),
            "That did not work. Restart the TV and try again.",
        ),
    ] {
        work(&mut p, &["usb-look"], end, vec![package("weather", "1.0")]);
        assert_eq!(
            (titles(&p), p.page().help.as_str()),
            (vec!["Try Again".into()], why)
        );
        p.press(&[Key::Ok]);
    }
}

/// The list as `net-look` prints it.
fn list(apps: &[(&str, &str)]) -> End {
    let open = r#""online":true,"license":"MPL-2.0","source":"https://git.example.test/a/b","#;
    let line = |(id, version): &(&str, &str)| format!("{version}\n{}\n", about(id, version, open));
    End::Good(apps.iter().map(line).collect())
}

#[test]
fn an_app_from_the_internet_is_chosen_read_about_and_installed() {
    let old = Package {
        has_login: true,
        ..package("rain", "1")
    };
    let mut p = on_page(vec![old.clone(), package("snow", "1")]);
    assert_eq!(p.tv.package_job(), None, "nobody has asked for the list");
    p.open(&["Install From the Internet"]);
    assert_eq!(titles(&p), ["Getting the List"]);
    let apps = list(&[("weather", "3"), ("rain", "2"), ("snow", "1")]);
    let here = vec![old, package("snow", "1")];
    work(&mut p, &["net-look"], apps, here.clone());
    let notes: Vec<_> = p.page().rows.into_iter().map(|row| row.value).collect();
    assert_eq!(
        notes,
        ["3", "Update", "Installed"].map(|note| Value::Page(note.into()))
    );

    p.press(&[Key::Down, Key::Ok]);
    assert_eq!(p.page().title, "Update Weather?");
    p.go_to("Update");
    assert_eq!(
        p.page().help,
        "Replaces the version on this TV and deletes its sign-in."
    );
    p.press(&[Key::Back, Key::Up, Key::Ok]);
    assert_eq!(p.page().title, "Install Weather?");
    let expected = [
        ("May Reach", "Everything"),
        ("License", "MPL-2.0"),
        ("Source", "git.example.test"),
    ];
    assert_eq!(facts(&p)[3..], expected.map(|(a, b)| (a.into(), b.into())));
    p.go_to("Install").press(&[Key::Ok]);
    assert_eq!(p.page().title, "Web Apps");
    let full = End::Because(Outcome::NoSpace);
    work(&mut p, &["net-install", "3"], full, here);
    assert_eq!(titles(&p)[2..], START);
}

#[test]
fn while_the_list_has_nothing_no_row_leads_to_it() {
    let mut p = offered(vec![package("weather", "1.0")], vec![]);
    assert_eq!(titles(&p), ["Weather", START[1]]);
    p.press(&[Key::Ok]);
    assert_eq!(titles(&p)[0], "Update From USB");

    let mut p = offered(vec![package("snow", "1.0")], vec![package("weather", "3")]);
    p.press(&[Key::Ok]);
    assert_eq!(titles(&p)[0], "Update From USB", "the list has another app");
    p.press(&[Key::Back]).open(&["Install From the Internet"]);
    // An app that only a later version understands.
    let later = End::Good("abc\n{\"id\":\"Later App\"}\n".into());
    work(&mut p, &["net-look"], later, vec![package("snow", "1.0")]);
    let nothing = "There are no web apps for this TV at the moment.";
    assert_eq!(titles(&p), ["Try Again"]);
    assert_eq!(p.page().help, nothing);
    p.press(&[Key::Back]);
    assert_eq!(titles(&p), ["Weather", START[1]]);
}

#[test]
fn the_app_store_of_hub_leads_to_the_list() {
    let mut p = on_page(vec![package("weather", "1.0")]);
    let mut menu = Menu::online_apps(&mut p.tv, p.now);
    assert_eq!(p.tv.package_job().unwrap().1, ["net-look"]);
    let page = menu.page(&p.tv);
    assert_eq!(page.rows[0].title, "Getting the List");
    menu.press(Key::Back, None, false, &mut p.tv, p.now);
    assert_eq!(menu.page(&p.tv).title, "Web Apps");
    menu.press(Key::Back, None, false, &mut p.tv, p.now);
    let page = menu.page(&p.tv);
    assert_eq!(page.rows[page.focus.unwrap()].title, "Web Apps");
}

#[test]
fn a_list_that_the_store_has_just_got_is_shown_at_once() {
    let mut p = on_page(vec![]);
    p.tv.begin_package_work(Job::List);
    work(&mut p, &["net-look"], list(&[("rain", "2")]), vec![]);
    let menu = Menu::online_apps(&mut p.tv, p.now);
    assert_eq!(p.tv.package_job(), None, "not asked again");
    assert_eq!(menu.page(&p.tv).rows[0].value, Value::Page("2".into()));
}

#[test]
fn why_there_is_no_list_stays_on_the_page() {
    let mut p = on_page(vec![]);
    p.open(&["Install From the Internet"]);
    for (end, why) in [
        (
            Outcome::DriveFailed,
            "The apps can’t be reached. Check the Internet connection and try again.",
        ),
        (
            Outcome::NotOwners,
            "The list of apps is damaged, not signed by Lumo TV or older than the last one.",
        ),
    ] {
        work(&mut p, &["net-look"], End::Because(end), vec![]);
        assert_eq!(
            (titles(&p), p.page().help.as_str()),
            (vec!["Try Again".into()], why)
        );
        p.press(&[Key::Ok]);
    }
}

#[test]
fn an_installed_app_can_be_updated_turned_off_and_removed() {
    let mut p = on_page(vec![package("rain", "3"), package("weather", "1.0")]);
    p.press(&[Key::Down, Key::Ok]);
    let actions = ["Update From USB", "Turn Off", "Remove", "Publisher"];
    assert_eq!(titles(&p)[0], "Update From the Internet");
    assert_eq!(titles(&p)[1..5], actions);
    p.go_to("Turn Off").press(&[Key::Ok]);
    let off = Package {
        is_on: false,
        ..package("weather", "1.0")
    };
    let now = vec![package("rain", "3"), off];
    work(
        &mut p,
        &["disable", "weather"],
        End::Good(String::new()),
        now.clone(),
    );
    assert_eq!(p.row().title, "Turn On");

    p.open(&["Update From USB"]);
    work(
        &mut p,
        &["usb-look"],
        found("weather", "1.1", ""),
        now.clone(),
    );
    assert_eq!(p.page().title, "Update Weather?");
    assert_eq!(facts(&p)[2], ("On This TV".into(), "1.0".into()));
    p.go_to("Update").press(&[Key::Ok]);
    let end = End::Because(Outcome::NotOwners);
    work(&mut p, &["usb-install", "1.1"], end, now);
    assert_eq!(p.page().title, "Web Apps");

    p.press(&[Key::Down, Key::Ok]).open(&["Remove"]);
    assert_eq!(p.row().title, "Cancel");
    p.open(&["Remove"]);
    let now = vec![package("rain", "3")];
    work(
        &mut p,
        &["remove", "weather"],
        End::Good(String::new()),
        now,
    );
    assert_eq!(titles(&p), ["Weather", START[0], START[1]]);
}

#[test]
fn removing_an_app_needs_the_pin() {
    let mut p = Person::new(1);
    p.tv.packages_found(Some(vec![package("weather", "1.0")]));
    let page = ["Inputs", "Locked Inputs", "Choose a PIN"];
    p.press(&[Key::Menu]).open(&page).type_text("4711");
    p.press(&[Key::Back, Key::Back]);
    p.open(&["System", "Apps", "Web Apps", "Weather", "Remove", "Remove"]);
    p.type_text("0000");
    assert_eq!(p.tv.package_job(), None);
    p.type_text("4711");
    assert_eq!(p.tv.package_job().unwrap().1, ["remove", "weather"]);
    assert_eq!(titles(&p), ["Weather", "Removing"]);
}

#[test]
fn a_ninth_app_waits_for_room_and_an_update_does_not() {
    let full: Vec<_> = (0..8).map(|n| package(&format!("app-{n}"), "1")).collect();
    let mut p = on_page(full.clone());
    p.open(&["Install From USB"]);
    work(
        &mut p,
        &["usb-look"],
        found("weather", "1", ""),
        full.clone(),
    );
    p.go_to("Install").press(&[Key::Ok]);
    assert!(!p.row().works);
    assert_eq!(p.tv.package_job(), None);
    p.press(&[Key::Back]).open(&["Install From USB"]);
    work(&mut p, &["usb-look"], found("app-3", "2", ""), full);
    p.go_to("Update").press(&[Key::Ok]);
    assert_eq!(p.tv.package_job().unwrap().1, ["usb-install", "2"]);
}

#[test]
fn all_pages_have_words_in_all_languages() {
    let mut p = on_page(vec![package("weather", "1.0")]);
    let look = |p: &mut Person| {
        for language in [Language::Spanish, Language::French] {
            speak(language, || {
                for _ in 0..p.page().rows.len() {
                    p.page();
                    p.press(&[Key::Down]);
                }
            });
        }
    };
    look(&mut p);
    p.open(&["Weather"]);
    look(&mut p);
    p.open(&["Remove"]);
    look(&mut p);
    p.press(&[Key::Back]).open(&["Update From USB"]);
    look(&mut p);
    let more = &format!(r#"{SERVICE}"experimental":true,"#);
    let installed = vec![package("weather", "1.0")];
    work(
        &mut p,
        &["usb-look"],
        found("weather", "1.1", more),
        installed.clone(),
    );
    look(&mut p);
    p.press(&[Key::Back]).open(&["Update From USB"]);
    work(
        &mut p,
        &["usb-look"],
        found("litefin", "1.1", SITE),
        installed,
    );
    look(&mut p);
    p.press(&[Key::Back; 2])
        .open(&["Install From the Internet"]);
    look(&mut p);
    let apps = list(&[("weather", "1.1"), ("rain", "2")]);
    work(&mut p, &["net-look"], apps, vec![package("weather", "1.0")]);
    look(&mut p);
    p.open(&["Weather"]);
    look(&mut p);
    let names = ["Weather", "Somebody"];
    let missing: Vec<_> = check::missing()
        .into_iter()
        .filter(|text| !names.contains(&text.as_str()))
        .collect();
    assert_eq!(missing, Vec::<String>::new());
}
