// SPDX-License-Identifier: GPL-2.0-or-later
//! Back on the row of the picture mode, while Lumo chooses the mode and while a person does.
use super::*;
use crate::settings::picture::{AUTOMATIC_MODE, PICTURE_MODE};

/// Whether Lumo chooses the mode, and the one that counts now.
fn choice(person: &Person) -> (bool, Mode) {
    let automatic = person.tv.value(&AUTOMATIC_MODE) != 0;
    (automatic, person.tv.settings().mode(person.tv.input()))
}

#[test]
fn back_leaves_the_choice_of_the_mode_to_lumo() {
    // Only a look at the present mode, and a look at the next one.
    for keys in [&[][..], &[Key::PictureMode], &[Key::Right, Key::Left]] {
        let mut person = Person::new(1);
        person.press(&[Key::PictureMode]).press(keys);
        person.press(&[Key::Back]);
        assert!(person.tv.menu().is_none());
        assert_eq!(choice(&person), (true, Mode::Standard), "{keys:?}");
        // So a film still gets its own mode.
        let film = person.tv.signal().map(|s| Signal { rate: 24, ..s });
        person.tv.picture(film, person.now);
        assert_eq!(choice(&person), (true, Mode::Calibrated), "{keys:?}");
    }
}

#[test]
fn back_brings_a_mode_back_that_a_person_has_chosen() {
    let mut person = Person::new(1);
    person.tv.change(&PICTURE_MODE, 3, person.now);
    person.press(&[Key::Menu]).open(&["Picture"]);
    person.go_to("Automatic Mode").press(&[Key::Right]);
    assert_eq!(choice(&person), (true, Mode::Standard));
    person.press(&[Key::Back]);
    assert_eq!(choice(&person), (false, Mode::Vivid));
}
