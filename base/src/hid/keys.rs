// SPDX-License-Identifier: GPL-2.0-or-later
//! Linux input event codes. Every device starts with all controls up.
//! A repeat without the original press is ignored, including after a
//! disconnect or a lost report.
use super::{Button, Event, Key, Local, Press};
use lumo_line::hid::Input;

#[derive(Default)]
pub(super) struct Keys {
    down: [u64; 5],
    caps: bool,
}

impl Keys {
    /// Map reports from a single device. Controllers have to be taken
    /// explicitly by a foreground app and cannot steer TV settings.
    /// A press or a release that means nothing to the TV can still be one
    /// for the desktop, which has shortcuts and layouts of its own.
    pub(super) fn accept(&mut self, report: Input) -> Option<Local> {
        match report {
            Input::Key { code, value } => {
                let press = self.change(code.into(), value)?;
                let event = self.meaning(code.into(), press);
                (event.is_some() || press != Press::Held).then_some(Local { report, event })
            }
            Input::Controller { .. } => None,
            Input::Cancel => {
                *self = Self::default();
                Some(report.into())
            }
            Input::Motion { .. } | Input::Wheel { .. } => Some(report.into()),
        }
    }

    fn held(&self, code: usize) -> bool {
        self.down[code / 64] & (1 << (code % 64)) != 0
    }

    pub(super) fn active(&self) -> bool {
        self.down != [0; 5]
    }

    /// What a key means to the TV alone.
    #[cfg(test)]
    pub(super) fn key(&mut self, code: u16, value: i32) -> Option<Event> {
        self.accept(Input::Key { code, value })?.event
    }

    /// No accessory switches the TV off, so its keys for that never count.
    fn change(&mut self, code: usize, value: i32) -> Option<Press> {
        if matches!(code, 116 | 142 | 143 | 205) {
            return None;
        }
        let word = self.down.get_mut(code / 64)?;
        let bit = 1 << (code % 64);
        let was = *word & bit != 0;
        match (value, was) {
            (1, false) => {
                *word |= bit;
                Some(Press::Down)
            }
            (0, true) => {
                *word &= !bit;
                Some(Press::Up)
            }
            (2, true) => Some(Press::Held),
            _ => None,
        }
    }

    fn meaning(&mut self, code: usize, press: Press) -> Option<Event> {
        let either = |codes: [usize; 2]| codes.iter().any(|&code| self.held(code));
        // Ctrl+Alt+Home is the way to the Hub on a keyboard without a key for it,
        // also from a desktop that takes every other key or doesn't answer.
        if code == 102 && either([29, 97]) && either([56, 100]) {
            return (press != Press::Held).then_some(Event::Key(Key::Home, press));
        }
        // Only arrows and text editing repeat. In particular the receiver
        // must never turn a held volume button into a stream of changes.
        if let Some(key) = match code {
            103 => Some(Key::Up),
            105 => Some(Key::Left),
            106 => Some(Key::Right),
            108 => Some(Key::Down),
            _ => None,
        } {
            return Some(Event::Key(key, press));
        }
        if press != Press::Held {
            let key = match code {
                1 | 158 => Some(Key::Back),
                28 | 96 => Some(Key::Ok),
                172 => Some(Key::Home),
                139 => Some(Key::Menu),
                113 => Some(Key::Mute),
                114 => Some(Key::Quieter),
                115 => Some(Key::Louder),
                164 => Some(Key::PlayPause),
                166 => Some(Key::Stop),
                168 => Some(Key::Rewind),
                200 | 207 => Some(Key::Play),
                201 => Some(Key::Pause),
                208 => Some(Key::Forward),
                _ => None,
            };
            if let Some(key) = key {
                return Some(Event::Key(key, press));
            }
            let button = match code {
                272 => Some(Button::Left),
                273 => Some(Button::Right),
                274 => Some(Button::Middle),
                275 | 278 => Some(Button::Back),
                276 | 277 => Some(Button::Forward),
                _ => None,
            };
            if let Some(button) = button {
                return Some(Event::Button(button, press));
            }
        }
        if press == Press::Down {
            match code {
                58 => self.caps = !self.caps,
                163 => return Some(Event::Next),
                165 => return Some(Event::Previous),
                _ => {}
            }
        }
        // Never interpret a control chord as text or as a deletion.
        if press == Press::Up || [29, 97, 56, 100, 125, 126].iter().any(|&n| self.held(n)) {
            return None;
        }
        let shift = self.held(42) || self.held(54);
        match code {
            102 | 107 if press == Press::Down => Some(Event::Boundary { end: code == 107 }),
            14 => Some(Event::Backspace),
            15 => Some(Event::Tab { reverse: shift }),
            111 => Some(Event::Delete),
            _ => text(code, shift, self.caps).map(Event::Text),
        }
    }
}

/// English (US). One printable character for an editor or a page shortcut,
/// never an additional remote action for the same press.
fn text(code: usize, shift: bool, caps: bool) -> Option<char> {
    let (start, plain, upper): (usize, &[u8], &[u8]) = match code {
        2..=13 => (2, b"1234567890-=", b"!@#$%^&*()_+"),
        16..=27 => (16, b"qwertyuiop[]", b"QWERTYUIOP{}"),
        30..=41 => (30, b"asdfghjkl;'`", b"ASDFGHJKL:\"~"),
        43..=53 => (43, b"\\zxcvbnm,./", b"|ZXCVBNM<>?"),
        55 => return Some('*'),
        57 => return Some(' '),
        71..=83 => return Some(b"789-456+1230."[code - 71] as char),
        98 => return Some('/'),
        _ => return None,
    };
    let lower = plain[code - start];
    let raised = shift ^ (caps && lower.is_ascii_alphabetic());
    Some(if raised { upper[code - start] } else { lower } as char)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_home_and_end_are_distinct_from_the_hub_key() {
        let mut keys = Keys::default();
        assert!(keys.key(102, 1) == Some(Event::Boundary { end: false }));
        assert!(keys.key(107, 1) == Some(Event::Boundary { end: true }));
        assert!(keys.key(172, 1) == Some(Event::Key(Key::Home, Press::Down)));
    }

    #[test]
    fn control_and_alt_make_home_the_hub_key() {
        let mut keys = Keys::default();
        for code in [97, 56] {
            assert!(keys.key(102, 1) != Some(Event::Key(Key::Home, Press::Down)));
            assert!(keys.key(102, 0).is_none());
            assert!(keys.key(code, 1).is_none());
        }
        assert!(keys.key(102, 1) == Some(Event::Key(Key::Home, Press::Down)));
        assert!(keys.key(102, 2).is_none());
        assert!(keys.key(102, 0) == Some(Event::Key(Key::Home, Press::Up)));
    }

    #[test]
    fn a_key_without_a_meaning_for_the_tv_is_still_reported_once() {
        let mut keys = Keys::default();
        let mut reported = |code, value| keys.accept(Input::Key { code, value });
        for (code, value, counts) in [
            (29, 1, true),
            (29, 2, false),
            (46, 1, true),
            (46, 1, false),
            (46, 0, true),
            (29, 0, true),
            (29, 0, false),
            (116, 1, false),
            (400, 1, false),
        ] {
            let local = reported(code, value);
            assert_eq!(local.is_some(), counts);
            assert!(local.is_none_or(|local| {
                local.event.is_none() && local.report == Input::Key { code, value }
            }));
        }
    }

    #[test]
    fn editing_is_distinct_from_remote_actions() {
        let mut keys = Keys::default();
        let mut synthetic = Vec::new();
        for (code, value) in [
            (42, 1),
            (15, 1),
            (15, 0),
            (2, 1),
            (2, 2),
            (2, 0),
            (40, 1),
            (40, 0),
            (30, 1),
            (30, 0),
            (42, 0),
            (58, 1),
            (58, 0),
            (57, 1),
            (57, 0),
            (30, 1),
            (30, 0),
            (2, 1),
            (2, 0),
            (54, 1),
            (30, 1),
            (30, 0),
            (54, 0),
            (14, 1),
            (14, 0),
            (111, 1),
            (111, 0),
            (29, 1),
            (56, 1),
            (111, 1),
            (30, 1),
        ] {
            synthetic.extend(keys.key(code, value));
        }
        assert!(
            synthetic
                == [
                    Event::Tab { reverse: true },
                    Event::Text('!'),
                    Event::Text('!'),
                    Event::Text('"'),
                    Event::Text('A'),
                    Event::Text(' '),
                    Event::Text('A'),
                    Event::Text('1'),
                    Event::Text('a'),
                    Event::Backspace,
                    Event::Delete,
                ]
        );
    }

    #[test]
    fn system_controls_are_ignored_and_repeats_need_a_fresh_press() {
        let mut keys = Keys::default();
        for code in [99, 116, 142, 143, 205, 356, 408] {
            for value in [1, 2, 0] {
                assert!(keys.key(code, value).is_none());
            }
        }
        let mut events = Vec::new();
        for code in [103, 28, 1, 113, 164, 163, 165] {
            for value in [2, 1, 1, 2, 0, 2, 0] {
                events.extend(keys.key(code, value));
            }
        }
        assert!(
            events
                == [
                    Event::Key(Key::Up, Press::Down),
                    Event::Key(Key::Up, Press::Held),
                    Event::Key(Key::Up, Press::Up),
                    Event::Key(Key::Ok, Press::Down),
                    Event::Key(Key::Ok, Press::Up),
                    Event::Key(Key::Back, Press::Down),
                    Event::Key(Key::Back, Press::Up),
                    Event::Key(Key::Mute, Press::Down),
                    Event::Key(Key::Mute, Press::Up),
                    Event::Key(Key::PlayPause, Press::Down),
                    Event::Key(Key::PlayPause, Press::Up),
                    Event::Next,
                    Event::Previous,
                ]
        );
    }
}
