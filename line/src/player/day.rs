// SPDX-License-Identifier: GPL-2.0-or-later
//! The day at the place of the TV.
//!
//! Only the base knows in which time zone the TV is. Player has the same clock, but in UTC, and there the
//! next day has often begun in the evening. So the base says at the start of a visit which day it is, in
//! the form `2026-12-29`. A `Day` is always one that the calendar has.
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    year: u16,
    month: u8,
    day: u8,
}

impl Day {
    /// `None` if there is no such day. The month and the day count from one.
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let is_leap = year.is_multiple_of(if year.is_multiple_of(100) { 400 } else { 4 });
        let last = match month {
            2 if is_leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        let is_there = (1..=9999).contains(&year) && (1..=last).contains(&day);
        is_there.then_some(Self { year, month, day })
    }

    /// The first ten letters of a date have to be all of it.
    pub fn read(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let has_form = bytes.len() == 10
            && bytes.iter().enumerate().all(|(at, byte)| match at {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            });
        if !has_form {
            return None;
        }
        Self::new(
            text[..4].parse().ok()?,
            text[5..7].parse().ok()?,
            text[8..].parse().ok()?,
        )
    }

    pub fn year(self) -> u16 {
        self.year
    }

    /// The same day in another year. Only a leap year has February 29.
    pub fn of_year(self, year: u16) -> Option<Self> {
        Self::new(year, self.month, self.day)
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { year, month, day } = self;
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_day_of_the_calendar_is_one() {
        for text in ["2026-12-29", "2024-02-29", "2000-02-29", "0001-01-01"] {
            assert_eq!(Day::read(text).unwrap().to_string(), text);
        }
        for text in [
            "",
            "2026-02-29",
            "1900-02-29",
            "2026-13-01",
            "2026-00-01",
            "2026-04-31",
            "2026-01-00",
            "0000-01-01",
            "2026-1-01",
            "2026-12-29T",
            "2026/12/29",
            "+026-12-29",
            "2026-12-2é",
        ] {
            assert_eq!(Day::read(text), None, "{text}");
        }
        let leap = Day::read("2024-02-29").unwrap();
        assert_eq!(leap.of_year(2023), None);
        assert_eq!(leap.of_year(2020), Day::read("2020-02-29"));
    }
}
