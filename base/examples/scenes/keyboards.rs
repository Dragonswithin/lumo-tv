// SPDX-License-Identifier: GPL-2.0-or-later
//! Keyboards for the examples, as if somebody had typed some letters on them.
use lumo_base::keyboard::{Cap, Focus, Keyboard};
use lumo_base::keys::{Button, Key};
use std::time::Instant;

const PASSWORD: &str = "blue7River_Fox%20 to the mountains and back again, 3 times";
const DIGITS: &str = "80714365";
const NAME: &str = "Living Room PlayStation";

/// Go to a key and press it.
fn choose(keyboard: &mut Keyboard, cap: Cap) {
    let now = Instant::now();
    let is_there = |keyboard: &Keyboard| keyboard.keys().iter().any(|key| key.cap == cap);
    while !is_there(keyboard) {
        keyboard.press(Key::Menu, None, now);
    }
    let is_on = |keyboard: &Keyboard| match keyboard.focus() {
        Focus::Key(key) => keyboard.keys()[key].cap == cap,
        _ => false,
    };
    while !is_on(keyboard) {
        keyboard.press(Key::Button(Button::Quieter), None, now);
    }
    keyboard.press(Key::Ok, None, now);
}

/// A keyboard for a `password`, a `name`, a `pin` or a `newpin` with this many letters, and with something that
/// was done after that.
pub fn find(kind: &str, count: usize, after: Option<&str>) -> Option<Keyboard> {
    let (mut keyboard, text) = match kind {
        "password" => (
            Keyboard::new("Password for Home 5G", true, 8..=63),
            PASSWORD,
        ),
        "name" => (Keyboard::new("Name for HDMI-1", false, 1..=24), NAME),
        "pin" => (Keyboard::pin("PIN for HDMI-3", false), DIGITS),
        "newpin" => (Keyboard::pin("New PIN", true), DIGITS),
        _ => return None,
    };
    for letter in text.chars().take(count) {
        choose(&mut keyboard, Cap::Letter(letter));
    }
    match after {
        None => {}
        Some("large") => choose(&mut keyboard, Cap::Shift),
        Some("capitals") => {
            choose(&mut keyboard, Cap::Shift);
            choose(&mut keyboard, Cap::Shift);
        }
        Some("signs") => choose(&mut keyboard, Cap::Signs),
        Some("show") => choose(&mut keyboard, Cap::Show),
        Some("text") => {
            // Up from the digits, and to the middle of the text.
            choose(&mut keyboard, Cap::Letter('7'));
            for key in [Key::Back, Key::Up].into_iter().chain([Key::Left; 3]) {
                keyboard.press(key, None, Instant::now());
            }
        }
        Some("title") => {
            choose(&mut keyboard, Cap::Letter('1'));
            keyboard.press(Key::Button(Button::Louder), None, Instant::now());
        }
        _ => return None,
    }
    Some(keyboard)
}
