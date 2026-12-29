// SPDX-License-Identifier: GPL-2.0-or-later
//! The lines about the PIN of `lock` and the inputs behind it.
//!
//! They are no `Setting`, so no phone can read or change them. `tv::locks` has the rules.
use super::{Settings, folder};
use crate::input::Input;
use crate::lock::Kept;

const PIN: &str = "lock.pin";
/// How many wrong ones there were since the last right one.
const WRONG: &str = "lock.wrong";
const APP: &str = "lock.app.";
const LOCKED: &str = "Locked";

fn line(input: Input) -> String {
    format!("{}.lock", folder(input))
}

impl Settings {
    /// `None` if nobody has chosen a PIN, or if the line is damaged. Then nothing is locked.
    pub fn kept_pin(&self) -> Option<Kept> {
        self.lines.get(PIN).and_then(|line| Kept::read(line))
    }

    /// Keep another PIN. Without one, all locks go as well.
    pub fn keep_pin(&mut self, pin: Option<&Kept>) {
        self.lines.remove(WRONG);
        match pin {
            Some(pin) => {
                self.lines.insert(PIN.into(), pin.to_string());
            }
            None => {
                self.lines.remove(PIN);
                self.lines.retain(|key, _| !key.starts_with(APP));
                let inputs = Input::ALL.into_iter().chain([Input::CAST]);
                inputs.for_each(|input| self.lock(input, false));
            }
        }
    }

    pub fn wrong_pins(&self) -> u32 {
        let wrong = self.lines.get(WRONG);
        wrong.and_then(|count| count.parse().ok()).unwrap_or(0)
    }

    /// Remember a PIN that was wrong, or that one was right.
    pub fn note_pin(&mut self, right: bool) {
        match right {
            true => self.lines.remove(WRONG),
            false => {
                let wrong = self.wrong_pins().saturating_add(1);
                self.lines.insert(WRONG.into(), wrong.to_string())
            }
        };
    }

    // Only Base chooses these keys. Use stable application ids, never
    // display names, menu positions or a server's page titles.
    pub(crate) fn app_locked(&self, key: &str) -> bool {
        self.lines
            .get(&format!("{APP}{key}"))
            .is_some_and(|word| word == LOCKED)
            && self.kept_pin().is_some()
    }

    pub(crate) fn lock_app(&mut self, key: &str, locked: bool) {
        if !lumo_line::hub::valid(key) {
            return;
        }
        let line = format!("{APP}{key}");
        if locked && self.kept_pin().is_some() {
            self.lines.insert(line, LOCKED.into());
        } else {
            self.lines.remove(&line);
        }
    }

    /// Whether an input needs the PIN.
    pub fn is_locked(&self, input: Input) -> bool {
        let is_marked = self
            .lines
            .get(&line(input))
            .is_some_and(|word| word == LOCKED);
        is_marked && self.kept_pin().is_some()
    }

    pub fn lock(&mut self, input: Input, locked: bool) {
        match locked {
            true => self.lines.insert(line(input), LOCKED.into()),
            false => self.lines.remove(&line(input)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locks_outlive_a_restart_and_go_with_the_pin() {
        let hdmi_3 = Input::hdmi(3).unwrap();
        let mut settings = Settings::default();
        settings.lock(hdmi_3, true);
        assert!(
            !settings.is_locked(hdmi_3),
            "without a PIN nobody could open it"
        );
        settings.keep_pin(Some(&Kept::new("4711").unwrap()));
        settings.lock(Input::CAST, true);
        settings.lock_app("hub", true);
        settings.lock_app("hub\nlock.pin = anything", true);
        settings.note_pin(false);
        settings.note_pin(false);
        let mut again = Settings::read(&settings.text());
        assert!(again.kept_pin().unwrap().is("4711"));
        assert_eq!(again.wrong_pins(), 2);
        assert!(again.app_locked("hub"));
        assert!(again.is_locked(hdmi_3) && again.is_locked(Input::CAST));
        assert!(!again.is_locked(Input::HDMI_1));
        again.note_pin(true);
        assert_eq!(again.wrong_pins(), 0);
        again.keep_pin(None);
        assert_eq!(again.text(), "");
    }

    #[test]
    fn a_damaged_pin_locks_nobody_out() {
        let settings = Settings::read("lock.pin = 12\nhdmi3.lock = Locked\n");
        assert!(!settings.is_locked(Input::hdmi(3).unwrap()));
    }
}
