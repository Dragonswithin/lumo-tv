// SPDX-License-Identifier: GPL-2.0-or-later
//! The page that says what would look better. What is on it is up to `tv::advice`.
use super::*;

fn titles(person: &Person) -> Vec<String> {
    let rows = person.page().rows.into_iter();
    rows.map(|row| row.title).collect()
}

#[test]
fn the_tips_come_with_a_device_that_can_do_better_and_go_when_it_does() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).go_to("Picture");
    assert_eq!(person.row().value, Value::Page(String::new()));
    let usual = titles(person.open(&["Picture"]));
    assert!(!usual.contains(&"Better Picture".into()));
    person.go_to("Sharpness");

    // Somebody names the input on a phone while the page is open. The focus stays where it is.
    person.tv.name_input(person.tv.input(), "PS5");
    person.pass();
    assert_eq!(person.row().title, "Sharpness");
    let more = titles(&person);
    assert_eq!(more[..usual.len()], usual);
    assert_eq!(more[usual.len()..], ["Better Picture"]);
    person.press(&[Key::Back]);
    assert_eq!(person.row().value, Value::Page("Tips".into()));
    person.press(&[Key::Ok, Key::Up]);
    assert_eq!(person.row().value, Value::Page("1".into()));
    person.press(&[Key::Ok]);
    assert_eq!(titles(&person), ["Choose 4K on the Console"]);
    assert!(person.page().help.contains("video settings"));
    assert_eq!(person.page().about, "PS5 \u{b7} 1080p 60");
    // There is nothing to choose here.
    person.orders.clear();
    person.press(&[Key::Ok, Key::Right, Key::Left]);
    assert_eq!((person.page().depth, person.orders.len()), (2, 0));

    // The person follows it, and the page is still open.
    let better = person.tv.signal().map(|signal| Signal {
        width: 3840,
        height: 2160,
        ..signal
    });
    person.tv.picture(better, person.now);
    assert_eq!(titles(&person), ["Nothing to Improve"]);
    person.press(&[Key::Back]);
    assert_eq!(titles(&person), usual);
}
