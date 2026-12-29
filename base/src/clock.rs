// SPDX-License-Identifier: GPL-2.0-or-later
//! What the clocks of a place show at any moment.
//!
//! The TV counts the seconds since the beginning of 1970 in UTC, which is the same time
//! everywhere. A person wants to see the day and the time of the place where the TV is. A
//! `Rule` says how far the clocks there are ahead of UTC and when they change, and `Local`
//! is what they show. `zones` has the rules of all places.
//!
//! This only calculates. The clock that knows the time is in `kernel`.
use std::ops::Range;
use std::time::Duration;

pub mod kernel;
pub mod zones;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// The years that can be the present one. Lumo is not older, and the system cannot count
/// further than to January 2038, because it has 32 bits for the seconds.
pub const YEARS: Range<i64> = 2026..2038;

/// Whether this can be the present time, counted from the beginning of 1970. It is New Year
/// up to a day earlier or later than in UTC, depending on the place.
pub fn is_possible(time: Duration) -> bool {
    let [start, end] = [YEARS.start, YEARS.end].map(|year| days(year, 1, 1) * DAY);
    (start - DAY..end + DAY).contains(&(time.as_secs() as i64))
}

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// A day and a time as a clock shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub year: i64,
    /// 1 to 12.
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl Local {
    /// What a clock shows this many seconds after the beginning of 1970.
    pub fn at(seconds: i64) -> Self {
        let (days, rest) = (seconds.div_euclid(DAY), seconds.rem_euclid(DAY));
        let (year, month, day) = date(days);
        Self {
            year,
            month,
            day,
            hour: rest / HOUR,
            minute: rest % HOUR / MINUTE,
            second: rest % MINUTE,
        }
    }

    /// The seconds from the beginning of 1970 to it, on the same clock.
    pub fn seconds(&self) -> i64 {
        let days = days(self.year, self.month, self.day);
        days * DAY + self.hour * HOUR + self.minute * MINUTE + self.second
    }

    /// `7:25 AM`, or `07:25` with 24 hours. The 0 shows that no AM is missing.
    pub fn time(&self, is_24: bool) -> String {
        let Self { hour, minute, .. } = *self;
        if is_24 {
            return format!("{hour:02}:{minute:02}");
        }
        let (hour, half) = of_12(hour);
        format!("{hour}:{minute:02} {half}")
    }

    /// `Thursday, December 24, 2026`
    pub fn date(&self) -> String {
        let Self { year, day, .. } = self;
        let (weekday, month) = self.names();
        format!("{weekday}, {month} {day}, {year}")
    }

    /// `Thu, 24 Dec 2026 07:25:31 -0800`, the form of e-mails (RFC 2822), on a clock that is
    /// this many seconds ahead of UTC.
    pub fn stamp(&self, ahead: i64) -> String {
        let Self { year, day, .. } = self;
        let (weekday, month) = self.names();
        let (time, second) = (self.time(true), self.second);
        let sign = if ahead < 0 { '-' } else { '+' };
        let minutes = ahead.abs() / MINUTE;
        let (hours, minutes) = (minutes / 60, minutes % 60);
        let [weekday, month] = [weekday, month].map(|name| &name[..3]);
        format!(
            "{weekday}, {day:02} {month} {year} {time}:{second:02} {sign}{hours:02}{minutes:02}"
        )
    }

    /// The English names of the day of the week and of the month.
    pub fn names(&self) -> (&'static str, &'static str) {
        let weekday = weekday(days(self.year, self.month, self.day));
        (WEEKDAYS[weekday as usize], MONTHS[self.month as usize - 1])
    }
}

/// Only the hour: `7 AM`, or `07` with 24 hours.
pub fn hour(hour: i64, is_24: bool) -> String {
    if is_24 {
        return format!("{hour:02}");
    }
    let (hour, half) = of_12(hour);
    format!("{hour} {half}")
}

/// An hour of the day as one of 12, and the half of the day.
fn of_12(hour: i64) -> (i64, &'static str) {
    let half = if hour < 12 { "AM" } else { "PM" };
    ((hour + 11) % 12 + 1, half)
}

/// How many days a month has.
pub fn length(year: i64, month: i64) -> i64 {
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        2 if is_leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The days from the beginning of 1970 to this one.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let leap_days = |year: i64| year / 4 - year / 100 + year / 400;
    let leap_days = leap_days(year - 1) - leap_days(1969);
    let months: i64 = (1..month).map(|month| length(year, month)).sum();
    365 * (year - 1970) + leap_days + months + day - 1
}

/// The year, the month and the day after this many days.
fn date(count: i64) -> (i64, i64, i64) {
    // No year is shorter than 365 days, so this is the right one or a later one.
    let mut year = 1970 + count.div_euclid(365);
    while days(year, 1, 1) > count {
        year -= 1;
    }
    let mut month = 12;
    while days(year, month, 1) > count {
        month -= 1;
    }
    (year, month, count - days(year, month, 1) + 1)
}

/// The day of the week from 0 for Sunday. The first day of 1970 was a Thursday.
fn weekday(days: i64) -> i64 {
    (days + 4).rem_euclid(7)
}

/// Whether the clocks follow the rule of their place when summer comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Daylight {
    Auto,
    /// It is always summer, or never.
    On,
    Off,
}

/// How far the clocks of a place are ahead of UTC, in seconds, and when they change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    standard: i64,
    summer: Option<Summer>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Summer {
    ahead: i64,
    begins: Change,
    ends: Change,
}

/// A day such as the second Sunday of March, and the seconds from its beginning until the
/// clocks change. They count on the clock as it was before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    month: i64,
    /// 5 stands for the last one.
    week: i64,
    weekday: i64,
    seconds: i64,
}

impl Rule {
    /// Read a line of the zone database, such as `PST8PDT,M3.2.0,M11.1.0`. It has the form
    /// that POSIX has for the variable TZ, where a time behind UTC has no sign and one
    /// ahead of it a minus.
    pub fn read(line: &str) -> Option<Self> {
        let (times, changes) = line.split_once(',').unwrap_or((line, ""));
        let times = after_name(times);
        let next = times.find(|c: char| c == '<' || c.is_ascii_alphabetic());
        let (standard, summer) = times.split_at(next.unwrap_or(times.len()));
        let standard = -seconds(standard)?;
        if summer.is_empty() {
            return Some(Self {
                standard,
                summer: None,
            });
        }
        let ahead = match after_name(summer) {
            "" => standard + HOUR,
            own => -seconds(own)?,
        };
        let (begins, ends) = changes.split_once(',')?;
        let summer = Summer {
            ahead,
            begins: Change::read(begins)?,
            ends: Change::read(ends)?,
        };
        Some(Self {
            standard,
            summer: Some(summer),
        })
    }

    /// Whether the clocks change during the year.
    pub fn has_summer(&self) -> bool {
        self.summer.is_some()
    }

    /// How far the clocks are ahead of UTC at this moment, in seconds.
    pub fn ahead(&self, time: i64, daylight: Daylight) -> i64 {
        let summer = self.summer.map_or(self.standard + HOUR, |s| s.ahead);
        let is_summer = match daylight {
            Daylight::Auto => self.summer.is_some_and(|s| s.contains(time, self.standard)),
            Daylight::On => true,
            Daylight::Off => false,
        };
        if is_summer { summer } else { self.standard }
    }

    /// The moment at which the clocks show this, in seconds of UTC. If they show it twice,
    /// it is the first time. If they leave it out, they show an hour more at that moment.
    pub fn moment(&self, shown: &Local, daylight: Daylight) -> i64 {
        let shown = shown.seconds();
        let summer = self.summer.map_or(self.standard + HOUR, |s| s.ahead);
        let fits = |ahead: &i64| self.ahead(shown - ahead, daylight) == *ahead;
        let ahead = [summer, self.standard].into_iter().find(fits);
        shown - ahead.unwrap_or(self.standard)
    }
}

impl Summer {
    fn contains(&self, time: i64, standard: i64) -> bool {
        // No place changes its clocks so close to New Year that the year could be a
        // wrong one.
        let year = Local::at(time + standard).year;
        let begin = self.begins.in_year(year) - standard;
        let end = self.ends.in_year(year) - self.ahead;
        if begin < end {
            (begin..end).contains(&time)
        } else {
            // South of the equator the summer goes over New Year.
            !(end..begin).contains(&time)
        }
    }
}

impl Change {
    /// Read a change such as `M3.2.0/26`: month, week, weekday, and the hour if it is not 2.
    fn read(text: &str) -> Option<Self> {
        let (day, time) = text.split_once('/').unwrap_or((text, "2"));
        let mut numbers = day.strip_prefix('M')?.split('.').map(|n| n.parse().ok());
        Some(Self {
            month: numbers.next()??,
            week: numbers.next()??,
            weekday: numbers.next()??,
            seconds: seconds(time)?,
        })
    }

    /// The seconds from the beginning of 1970 to it.
    fn in_year(&self, year: i64) -> i64 {
        let first = days(year, self.month, 1);
        let mut day = first + (self.weekday - weekday(first)).rem_euclid(7);
        day += 7 * (self.week - 1);
        if day >= first + length(year, self.month) {
            day -= 7;
        }
        day * DAY + self.seconds
    }
}

/// What comes after the short name of a time. That has only letters, or it is between two
/// brackets.
fn after_name(text: &str) -> &str {
    match text.strip_prefix('<') {
        Some(text) => text.split_once('>').map_or("", |(_, rest)| rest),
        None => text.trim_start_matches(|c: char| c.is_ascii_alphabetic()),
    }
}

/// Read a time such as `-12:45`.
fn seconds(text: &str) -> Option<i64> {
    let (sign, text) = match text.strip_prefix('-') {
        Some(text) => (-1, text),
        None => (1, text),
    };
    let (hours, minutes) = text.split_once(':').unwrap_or((text, "0"));
    let [hours, minutes] = [hours, minutes].map(|n| n.parse::<u16>().ok().map(i64::from));
    Some(sign * (hours? * HOUR + minutes? * MINUTE))
}

#[cfg(test)]
mod tests;
