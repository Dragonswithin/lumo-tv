// SPDX-License-Identifier: GPL-2.0-or-later
//! The PIN before a locked input: what is kept of it, and how long a wrong one costs.
//!
//! `settings::locks` has the lines of the file, `tv::locks` says what is locked, and the menu
//! asks for the PIN. The phones have another one, which only pairs them, see `Tv::pin`.
//!
//! The file has a slow sum of the PIN with random bytes before it. So nobody reads the PIN
//! there by chance, and two TVs with the same PIN have different lines. The sum cannot
//! protect so few digits from somebody who has the file and tries them all. Only root can
//! read it.
//!
//! Whoever guesses has to wait. The file has the number of wrong ones, and after a restart the
//! whole pause begins again. No clock is in this, because anybody can set that by hand.
//!
//! An owner who has forgotten the PIN puts an empty file `forget-pin` into the folder of the
//! base over the login, and restarts the TV.
use lumo_line::sum::{self, SUM};
use std::fmt::{self, Display, Formatter};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Result};
use std::ops::RangeInclusive;
use std::path::Path;
use std::time::Duration;

/// How many digits a PIN has. Fewer are found too soon. More are a password.
pub const LENGTH: RangeInclusive<usize> = 4..=8;
/// This many wrong ones cost nothing, because everybody misses a key.
const FREE: u32 = 2;
/// The next one costs this, and each one after it twice as much, up to the longest pause. A
/// PIN with four digits then takes months to find.
const FIRST_PAUSE: Duration = Duration::from_secs(30);
const LONGEST_PAUSE: Duration = Duration::from_secs(3600);
/// As many as nobody notices after OK. In the emulator the answer came within 0.2 s.
const ROUNDS: u32 = 10_000;
const SALT: usize = 16;
const FORGOTTEN: &str = "forget-pin";

/// What is kept of a PIN.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    salt: [u8; SALT],
    sum: [u8; SUM],
}

impl Kept {
    /// Keep a new PIN.
    pub fn new(pin: &str) -> Result<Self> {
        let mut salt = [0; SALT];
        File::open("/dev/urandom")?.read_exact(&mut salt)?;
        Ok(Self::with(pin, salt))
    }

    fn with(pin: &str, salt: [u8; SALT]) -> Self {
        let sum = sum::slow(pin.as_bytes(), &salt, ROUNDS);
        Self { salt, sum }
    }

    /// Read the form that `Display` writes.
    pub fn read(text: &str) -> Option<Self> {
        let (digits, rest) = text.as_bytes().as_chunks::<2>();
        let byte = |digits: &[u8; 2]| u8::from_str_radix(str::from_utf8(digits).ok()?, 16).ok();
        let bytes: Vec<u8> = digits.iter().map(byte).collect::<Option<_>>()?;
        let (salt, sum) = bytes.split_at_checked(SALT)?;
        rest.is_empty().then_some(())?;
        Some(Self {
            salt: salt.try_into().ok()?,
            sum: sum.try_into().ok()?,
        })
    }

    pub fn is(&self, pin: &str) -> bool {
        is_pin(pin) && *self == Self::with(pin, self.salt)
    }
}

impl Display for Kept {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let mut bytes = self.salt.iter().chain(&self.sum);
        bytes.try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// Whether a text can be a PIN.
pub fn is_pin(text: &str) -> bool {
    LENGTH.contains(&text.len()) && text.bytes().all(|digit| digit.is_ascii_digit())
}

/// How long nobody can try again after so many wrong ones.
pub fn pause(wrong: u32) -> Duration {
    match wrong.checked_sub(FREE + 1) {
        None => Duration::ZERO,
        Some(more) => LONGEST_PAUSE.min(FIRST_PAUSE * 2_u32.pow(more.min(10))),
    }
}

/// Whether the owner has forgotten the PIN and said so. The answer is only once yes. If the
/// file cannot go away, it does not count, or no later PIN would last.
pub fn is_forgotten(folder: &Path) -> Result<bool> {
    match fs::remove_file(folder.join(FORGOTTEN)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_pin_opens() {
        let kept = Kept::new("4711").unwrap();
        for (pin, opens) in [
            ("4711", true),
            ("4712", false),
            ("47110", false),
            ("", false),
        ] {
            assert_eq!(kept.is(pin), opens, "{pin}");
        }
        let line = kept.to_string();
        assert_eq!(Kept::read(&line), Some(kept));
        assert_ne!(
            Kept::new("4711").unwrap().to_string(),
            line,
            "each has its own bytes"
        );
    }

    #[test]
    fn a_damaged_line_is_no_pin() {
        let line = Kept::with("4711", [7; SALT]).to_string();
        for damaged in [
            "",
            "0",
            "4711",
            &line[2..],
            &line[1..],
            &format!("{line}00"),
            "\u{e4}\u{e4}",
        ] {
            assert_eq!(Kept::read(damaged), None, "{damaged}");
        }
    }

    #[test]
    fn a_pin_has_four_to_eight_digits() {
        for (text, is) in [
            ("0000", true),
            ("12345678", true),
            ("123", false),
            ("123456789", false),
            ("12a4", false),
            ("\u{661}\u{662}\u{663}\u{664}", false),
        ] {
            assert_eq!(is_pin(text), is, "{text}");
        }
    }

    #[test]
    fn each_wrong_one_costs_more() {
        let pauses = [0, 1, 2, 3, 4, 5, 9, 10, 1000].map(|wrong| pause(wrong).as_secs());
        assert_eq!(pauses, [0, 0, 0, 30, 60, 120, 1920, 3600, 3600]);
    }

    #[test]
    fn a_forgotten_pin_goes_once() {
        let folder = std::env::temp_dir().join(format!("lumo-lock-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert!(!is_forgotten(&folder).unwrap());
        fs::write(folder.join(FORGOTTEN), "").unwrap();
        assert!(is_forgotten(&folder).unwrap());
        assert!(!is_forgotten(&folder).unwrap());
        fs::remove_dir_all(&folder).unwrap();
    }
}
