// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages for somebody who tunes single colors.
use super::*;
use crate::look::tuner::Tuner;

/// What is behind the titles of the rows on the page.
fn summaries(person: &Person) -> Vec<String> {
    let summary = |row: Row| match row.value {
        Value::Page(summary) => summary,
        _ => panic!("{} opens no page", row.title),
    };
    person.page().rows.into_iter().map(summary).collect()
}

#[test]
fn a_color_has_a_page_with_its_three_settings() {
    let mut person = Person::new(1);
    let colors = ["Picture", "Colors", "Color Tuner"];
    person.press(&[Key::Menu]).open(&colors);
    assert_eq!(summaries(&person), [""; 6]);
    person.open(&["Cyan"]).press(&[Key::Right, Key::Right]);
    let page = person.page();
    assert!(page.alone, "the picture is free for a comparison");
    let titles = page.rows.iter().map(|row| row.title.as_str());
    let expected = ["Cyan Hue", "Cyan Saturation", "Cyan Brightness"];
    assert_eq!(titles.collect::<Vec<_>>(), expected);
    person.press(&[Key::Down, Key::Down, Key::Left]);
    let expected = Tuner {
        hue: [0, 0, 0, 2, 0, 0],
        brightness: [0, 0, 0, -1, 0, 0],
        ..Tuner::NEUTRAL
    };
    assert_eq!(person.tv.looks().usual.tuner, expected);
    person.wait(3000).press(&[Key::Back]);
    assert_eq!(summaries(&person), ["", "", "", "Changed", "", ""]);
}

#[test]
fn a_change_of_one_step_shows_on_every_page_above_it() {
    let mut person = Person::new(5);
    let steps = ["Picture", "Colors", "White in 11 Steps"];
    person.press(&[Key::Menu]).open(&steps).open(&["30%"]);
    person.go_to("Blue at 30%").press(&[Key::Left]);
    assert_eq!(person.tv.looks().usual.tuner.points[3], [0, 0, -1]);
    person.wait(3000).press(&[Key::Back]);
    let changed = summaries(&person);
    let changed = changed.iter().position(|summary| summary == "Changed");
    assert_eq!((changed, person.row().title.as_str()), (Some(3), "30%"));
    person.press(&[Key::Back]);
    let rows = person.page().rows;
    let changed = rows
        .iter()
        .filter(|row| row.value == Value::Page("Changed".into()));
    let changed: Vec<_> = changed.map(|row| row.title.as_str()).collect();
    assert_eq!(changed, ["White in 11 Steps"]);
}

#[test]
fn the_reset_of_the_colors_only_works_after_a_change() {
    const RESET: &str = "Reset White and Colors";
    let mut person = Person::new(1);
    let colors = ["Picture", "Colors"];
    person.press(&[Key::Menu]).open(&colors).go_to(RESET);
    assert!(!person.row().works);
    person.press(&[Key::Ok]);
    assert_eq!(person.orders, []);
    person.open(&["White Balance"]).go_to("Green Gain");
    person.press(&[Key::Right]).wait(3000).press(&[Key::Back]);
    person.go_to(RESET);
    assert!(person.row().works);
    assert_eq!(person.page().about, "HDMI-1 \u{b7} Standard*");
    person.press(&[Key::Ok]);
    assert_eq!(person.orders, [Order::Look; 2]);
    assert_eq!(person.tv.looks().usual, Look::STANDARD);
    assert!(!person.row().works);
}
