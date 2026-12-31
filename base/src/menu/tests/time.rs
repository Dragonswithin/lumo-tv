// SPDX-License-Identifier: GPL-2.0-or-later
//! Finding the time zone, with and without the time.
use super::*;

/// Thursday, December 24, 2026, 15:25:31 in UTC.
const TIME: Option<Duration> = Some(Duration::from_secs(1_798_125_931));

/// Somebody who has opened the page about the time.
fn person(settings: &str, time: Option<Duration>) -> Person {
    let mut person = Person::new(1);
    person.tv = Tv::new(Settings::read(settings), person.now);
    person.tv.tell_time(time, person.now);
    person.press(&[Key::Menu]).open(&["System"]);
    person.open(&["Time & Language"]);
    person
}

/// What a page says beside each of its values, and which of them is the chosen one.
fn values(person: &Person) -> Vec<(String, String, bool)> {
    let rows = person.page().rows.into_iter();
    let value = |row: Row| match row.value {
        Value::Pick { chosen, note } => Some((row.title, note, chosen)),
        _ => None,
    };
    rows.filter_map(value).collect()
}

fn page(value: &str) -> Value {
    Value::Page(value.into())
}

#[test]
fn every_page_has_the_time_if_the_tv_knows_it() {
    let zone = "timezone = Pacific Time\n";
    for (settings, time, clock) in [
        ("", None, ""),
        ("", TIME, ""),
        (zone, None, ""),
        (zone, TIME, "7:25 AM"),
    ] {
        let mut person = person(settings, time);
        for _ in 0..3 {
            assert_eq!(person.page().clock, clock);
            let screen = person.tv.answer("{\"order\":\"screen\"}", person.now).0;
            let field = format!("\"clock\":\"{clock}\"");
            assert!(screen.concat().contains(&field), "{screen:?}");
            person.press(&[Key::Back]);
        }
        assert!(person.tv.menu().is_none());
    }
    // It goes on while somebody reads the page.
    let mut person = person(zone, TIME);
    person.wait(28_000);
    assert_eq!(person.page().clock, "7:25 AM");
    person.wait(1_000);
    assert_eq!(person.page().clock, "7:26 AM");
}

#[test]
fn a_zone_is_chosen_in_two_steps_by_its_time() {
    let mut person = person("", TIME);
    assert_eq!(person.page().about, "No time zone is set.");
    person.open(&["Time Zone"]);
    assert_eq!(person.page().rows.len(), 8);
    assert_eq!(person.row().title, "North America");
    assert!(person.page().help.starts_with("Canada, "));
    assert_eq!(values(&person), [("Not Set".into(), "".into(), true)]);
    person.press(&[Key::Ok]);
    let time = |person: &Person, name: &str| {
        let mut values = values(person).into_iter();
        let (_, time, chosen) = values.find(|(known, ..)| known == name).unwrap();
        (time, chosen)
    };
    for (name, there) in [
        ("Hawaii", "5:25 AM"),
        ("Pacific Time", "7:25 AM"),
        ("Newfoundland", "11:55 AM"),
        ("Greenland", "1:25 PM"),
    ] {
        assert_eq!(time(&person, name), (there.into(), false));
    }
    person.go_to("Arizona");
    let help = "Phoenix, Tucson. Has no daylight saving time.";
    assert_eq!(person.page().help, help);
    person.open(&["Pacific Time"]);
    assert_eq!(time(&person, "Pacific Time"), ("7:25 AM".into(), true));
    person.press(&[Key::Back]);
    assert_eq!(person.row().value, page("Chosen"));
    person.press(&[Key::Back]);
    assert_eq!(person.row().value, page("Pacific Time"));
    assert_eq!(person.page().about, "Thursday, December 24, 2026");
    person.press(&[Key::Back]);
    assert_eq!(person.row().value, page("English"), "the clock is above it");
    assert_eq!(person.page().clock, "7:25 AM");
    assert!(person.orders.is_empty());
}

#[test]
fn the_pages_begin_at_the_chosen_zone() {
    let mut person = person("timezone = Tokyo, Seoul\ntime_format = 24 hour\n", TIME);
    // It is the next day there.
    assert_eq!(person.page().about, "Friday, December 25, 2026");
    person.open(&["Time Zone"]);
    assert_eq!(person.row().title, "Asia");
    person.press(&[Key::Ok]);
    let value = Value::Pick {
        chosen: true,
        note: "00:25".into(),
    };
    let row = person.row();
    assert_eq!((row.title.as_str(), row.value), ("Tokyo, Seoul", value));
    // No clock is also a choice.
    person.press(&[Key::Back]).open(&["Not Set"]);
    person.press(&[Key::Back]);
    assert_eq!(person.row().value, page("Not Set"));
    assert_eq!(person.tv.settings().text(), "time_format = 24 hour\n");
}

#[test]
fn a_zone_can_be_chosen_before_the_tv_knows_the_time() {
    let mut person = person("", None);
    person.open(&["Time Zone", "Europe"]);
    assert!(values(&person).iter().all(|(_, time, _)| time.is_empty()));
    person.open(&["Paris, Berlin, Madrid"]);
    person.press(&[Key::Back, Key::Back]);
    assert_eq!(person.row().value, page("Paris, Berlin, Madrid"));
    assert_eq!(person.page().about, "The TV does not know the time.");
    person.press(&[Key::Back]);
    assert_eq!(person.row().value, page("English"));
}

#[test]
fn the_summer_needs_a_zone() {
    let mut person = person("", TIME);
    person.go_to("Daylight Savings Time").press(&[Key::Right]);
    assert!(!person.row().works);
    assert_eq!(person.page().help, "The time zone has to be set first.");
    person.open(&["Time Zone", "North America", "Eastern Time"]);
    person.press(&[Key::Back, Key::Back]);
    person.go_to("Daylight Savings Time").press(&[Key::Right]);
    let on = Value::Choice {
        name: "On".into(),
        place: 1,
        count: 3,
    };
    assert_eq!(person.row().value, on);
}
