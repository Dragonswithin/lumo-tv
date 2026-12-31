// SPDX-License-Identifier: GPL-2.0-or-later
//! The rows themselves. `database` compares them with all places of the world.
use super::*;
use std::collections::BTreeSet;

mod database;

#[test]
fn every_row_can_be_chosen_and_read() {
    let mut names = BTreeSet::new();
    let mut next = 1;
    for part in &PARTS {
        let values = part.values();
        assert_eq!(values.start, next, "{}", part.name);
        for value in values.clone() {
            let zone = find(value).unwrap();
            assert_eq!(NAMES[value as usize], zone.name);
            assert!(zone.rule().is_some(), "{}", zone.name);
            // The file and the phone's table have signs for other things.
            assert!(!zone.name.contains(['/', '=', '\n']), "{}", zone.name);
            // `web/runtime/launch.c` takes no other signs, and only a name with a `/`.
            let is_plain = |sign: char| sign.is_ascii_alphanumeric() || "/_+-".contains(sign);
            assert!(zone.id().contains('/') && zone.id().chars().all(is_plain));
            assert!(names.insert(zone.name), "{}", zone.name);
        }
        next = values.end;
    }
    assert_eq!(
        (NAMES.len(), names.len()),
        (next as usize, next as usize - 1)
    );
    assert!(find(0).is_none() && find(next).is_none() && find(-1).is_none());
}

#[test]
fn the_help_tells_apart_what_shows_the_same_time_in_winter() {
    let about = |name| {
        let value = NAMES.iter().position(|known| *known == name).unwrap();
        find(value as i16).unwrap().about()
    };
    assert_eq!(
        about("Arizona"),
        "Phoenix, Tucson. Has no daylight saving time."
    );
    assert!(about("Mountain Time").ends_with(". Has daylight saving time."));
    assert_eq!(about("Eucla"), "Has no daylight saving time.");
}
