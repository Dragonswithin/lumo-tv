// SPDX-License-Identifier: GPL-2.0-or-later
//! Setting the clock by hand.
use super::*;
use crate::clock::is_possible;
use crate::settings::time::AUTOMATIC_TIME;

/// Thursday, December 24, 2026, 15:25:31 in UTC.
const TIME: Option<Duration> = Some(Duration::from_secs(1_798_125_931));
const BY_HAND: &str = "automatic_time = Disabled\ntimezone = Pacific Time\n";

/// Somebody who has gone to the row that sets the clock.
fn person(settings: &str, time: Option<Duration>) -> Person {
    let mut person = Person::new(1);
    person.tv = Tv::new(Settings::read(settings), person.now);
    person.tv.tell_time(time, person.now);
    person
        .press(&[Key::Menu])
        .open(&["System", "Time & Language"]);
    person.go_to("Set the Clock");
    person
}

/// What the page says about each part of the date and the time.
fn draft(person: &Person) -> [String; 5] {
    let rows = person.page().rows;
    [0, 1, 2, 3, 4].map(|row| match &rows[row].value {
        Value::Choice { name, .. } => name.clone(),
        value => panic!("{value:?}"),
    })
}

/// The time in the only order so far.
fn ordered(person: &Person) -> u64 {
    match person.orders[..] {
        [Order::Clock(time)] => time.as_secs(),
        ref orders => panic!("{orders:?}"),
    }
}

#[test]
fn only_a_person_who_wants_to_can_set_the_clock() {
    let network = "The network sets the clock as long as Automatic Time is enabled.";
    for (settings, why) in [
        ("timezone = Pacific Time\n", network),
        (
            "automatic_time = Disabled\n",
            "The time zone has to be set first.",
        ),
    ] {
        for time in [None, TIME] {
            let mut person = person(settings, time);
            assert!(!person.row().works);
            assert_eq!(person.page().help, why);
            assert_eq!(
                person.press(&[Key::Ok, Key::Right]).page().title,
                "Time & Language"
            );
        }
    }
    // A phone can end it while the page is open.
    let mut person = person(BY_HAND, TIME);
    person.press(&[Key::Ok]).go_to("Set This Time");
    assert!(person.row().works);
    person.tv.change(&AUTOMATIC_TIME, 0, person.now);
    assert!(!person.row().works);
    assert!(person.press(&[Key::Ok]).orders.is_empty());
}

#[test]
fn the_clock_changes_only_when_all_of_it_is_confirmed() {
    let mut person = person(BY_HAND, TIME);
    person.press(&[Key::Ok]);
    assert_eq!(draft(&person), ["2026", "December", "24", "7 AM", "25"]);
    assert_eq!(person.page().about, "Thursday, December 24, 2026");
    person.press(&[Key::Right]);
    person.go_to("Hour").press(&[Key::Left; 8]);
    person.go_to("Minute").press(&[Key::Right]);
    assert_eq!(draft(&person), ["2027", "December", "24", "11 PM", "26"]);
    assert_eq!(person.page().about, "Friday, December 24, 2027");
    assert_eq!(person.page().clock, "7:25 AM");
    // Whoever leaves the page changes nothing, and begins again at the present time.
    person.press(&[Key::Back]);
    person.wait(29_000).press(&[Key::Ok]);
    assert_eq!(draft(&person), ["2026", "December", "24", "7 AM", "26"]);
    assert!(person.orders.is_empty());
    person.go_to("Hour").press(&[Key::Right]);
    person.go_to("Set This Time");
    let help = "Choose this when another clock changes to 8:26 AM.";
    assert_eq!(person.page().help, help);
    person.press(&[Key::Ok]);
    // 8:26 in the morning is 16:26 in UTC.
    assert_eq!(ordered(&person), 1_798_129_560);
    assert_eq!(person.row().title, "Set the Clock");
}

#[test]
fn there_is_no_february_30() {
    let settings = BY_HAND.replace("Pacific Time", "London, Dublin");
    // Saturday, January 31, 2026, 12:00.
    let mut person = person(&settings, Some(Duration::from_secs(1_769_860_800)));
    person.press(&[Key::Ok]).go_to("Month").press(&[Key::Right]);
    assert_eq!(draft(&person)[..3], ["2026", "February", "28"]);
    // The wish for the last day comes back with a longer month.
    person.press(&[Key::Right]);
    assert_eq!(draft(&person)[..3], ["2026", "March", "31"]);
    person.press(&[Key::Right]);
    assert_eq!(draft(&person)[..3], ["2026", "April", "30"]);
    person.press(&[Key::Left, Key::Left]);
    person.press(&[Key::Up]).press(&[Key::Right, Key::Right]);
    assert_eq!(draft(&person)[..3], ["2028", "February", "29"]);
    // The next day after the last one is the first.
    person.go_to("Day").press(&[Key::Right]);
    assert_eq!(draft(&person)[2], "1");
    person.press(&[Key::Left, Key::Ok]);
    assert_eq!(person.page().rows.len(), 29);
    person.press(&[Key::Back]).open(&["Set This Time"]);
    assert_eq!(ordered(&person), 1_835_438_400);
}

#[test]
fn the_buttons_on_the_tv_are_enough() {
    let settings = format!("{BY_HAND}time_format = 24 hour\n");
    let mut person = person(&settings, TIME);
    person.press(&[Key::Ok, DOWN, Key::Ok]);
    assert_eq!(
        (person.page().title.as_str(), person.page().rows.len()),
        ("Month", 12)
    );
    assert_eq!(person.row().title, "December");
    // OK goes back at once, because there is nothing to compare.
    person.press(&[UP, Key::Ok]);
    assert_eq!(person.page().title, "Set the Clock");
    person.press(&[DOWN, DOWN, Key::Ok]);
    assert_eq!(person.row().title, "07");
    person.press(&[DOWN, Key::Ok]);
    assert_eq!(draft(&person), ["2026", "November", "24", "08", "25"]);
    person.press(&[DOWN, DOWN, Key::Ok]);
    // 8:25 in the morning is 16:25 in UTC.
    assert_eq!(ordered(&person), 1_795_537_500);
}

#[test]
fn a_held_key_stops_at_the_last_value() {
    let mut person = person(BY_HAND, TIME);
    person.press(&[Key::Ok]).go_to("Minute");
    person.tv.press(Key::Right, person.now);
    for _ in 0..100 {
        person.wait(100);
        person.tv.hold(person.now);
    }
    person.tv.release();
    assert_eq!(draft(&person)[4], "59");
    person.press(&[Key::Right]);
    assert_eq!(draft(&person)[4], "00");
}

#[test]
fn after_a_power_cut_the_noted_time_is_where_a_person_begins() {
    let mut first = person(BY_HAND, TIME);
    first.press(&[Key::Power]);
    let noted = first.tv.settings().text();
    assert!(noted.contains("last_time = 1798125931\n"), "{noted}");
    let mut later = person(&noted, None);
    assert_eq!(later.page().about, "The TV does not know the time.");
    later.press(&[Key::Ok]);
    assert_eq!(draft(&later), ["2026", "December", "24", "7 AM", "25"]);
    // The time that a person sets is noted, too.
    later.go_to("Day").press(&[Key::Right]);
    later.open(&["Set This Time"]);
    assert_eq!(ordered(&later), 1_798_212_300);
    let noted = later.tv.settings().text();
    assert!(noted.contains("last_time = 1798212300\n"), "{noted}");
    // Without any note, it is the first day that the clock can have.
    let mut new = person(BY_HAND, None);
    new.press(&[Key::Ok]);
    assert_eq!(draft(&new), ["2026", "January", "1", "12 AM", "00"]);
    // While the network sets the clock, nobody needs a note.
    let mut other = person("timezone = Pacific Time\n", TIME);
    other.press(&[Key::Power]);
    assert!(!other.tv.settings().text().contains("last_time"));
}

#[test]
fn every_time_on_the_page_can_be_set() {
    // The places where New Year comes first and last.
    for zone in ["Kiritimati", "Hawaii"] {
        let settings = BY_HAND.replace("Pacific Time", zone);
        for (year, month, day) in [("2026", "January", "1"), ("2037", "December", "31")] {
            let mut person = person(&settings, None);
            person.press(&[Key::Ok]);
            for (row, value) in [("Year", year), ("Month", month), ("Day", day)] {
                person.open(&[row, value]);
            }
            person.open(&["Set This Time"]);
            let time = Duration::from_secs(ordered(&person));
            person
                .tv
                .tell_time(is_possible(time).then_some(time), person.now);
            assert_eq!(draft(person.press(&[Key::Ok]))[..3], [year, month, day]);
        }
    }
}
