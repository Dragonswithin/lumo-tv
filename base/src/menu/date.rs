// SPDX-License-Identifier: GPL-2.0-or-later
//! Setting the clock by hand.
//!
//! A page has one row for each part of the date and the time. Together they are a `Draft`,
//! which lives as long as the page. The clock changes only when a person chooses the last
//! row, so it is never half old and half new.
//!
//! What the clock is at this moment, and what the time zone makes of a draft, is the work
//! of `tv::clock`.
use super::pace;
use super::pages::Entry;
use crate::clock::{self, Local, MONTHS, YEARS};
use crate::language;
use crate::settings::time::{AUTOMATIC_TIME, DAYLIGHT_SAVINGS, TIME_FORMAT};
use crate::tv::Tv;
use crate::view::Value;
use std::ops::Range;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Unit {
    Year,
    Month,
    Day,
    Hour,
    Minute,
}

const UNITS: [Unit; 5] = [Unit::Year, Unit::Month, Unit::Day, Unit::Hour, Unit::Minute];

impl Unit {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Year => "Year",
            Self::Month => "Month",
            Self::Day => "Day",
            Self::Hour => "Hour",
            Self::Minute => "Minute",
        }
    }
}

/// What a person has chosen so far. The day stays as it was chosen, even if the month is
/// shorter, because the next choice can be another month.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Draft(Local);

impl Draft {
    /// The present time, or the best guess.
    pub(super) fn new(tv: &Tv) -> Self {
        Self(Local {
            second: 0,
            ..tv.last_time()
        })
    }

    /// The day and the time that this stands for. There is no February 30.
    pub(super) fn shown(self) -> Local {
        let Self(wish) = self;
        let day = wish.day.min(clock::length(wish.year, wish.month));
        Local { day, ..wish }
    }

    pub(super) fn values(self, unit: Unit) -> Range<i64> {
        match unit {
            Unit::Year => YEARS,
            Unit::Month => 1..MONTHS.len() as i64 + 1,
            Unit::Day => 1..clock::length(self.0.year, self.0.month) + 1,
            Unit::Hour => 0..24,
            Unit::Minute => 0..60,
        }
    }

    pub(super) fn value(self, unit: Unit) -> i64 {
        let Local {
            year,
            month,
            day,
            hour,
            minute,
            ..
        } = self.shown();
        match unit {
            Unit::Year => year,
            Unit::Month => month,
            Unit::Day => day,
            Unit::Hour => hour,
            Unit::Minute => minute,
        }
    }

    pub(super) fn with(self, unit: Unit, value: i64) -> Self {
        let Self(mut wish) = self;
        match unit {
            Unit::Year => wish.year = value,
            Unit::Month => wish.month = value,
            Unit::Day => wish.day = value,
            Unit::Hour => wish.hour = value,
            Unit::Minute => wish.minute = value,
        }
        Self(wish)
    }

    /// Go to the next value or back. A new press goes on at the other end.
    pub(super) fn turned(self, unit: Unit, by: i16, held: Option<Duration>) -> Self {
        let Range { start, end } = self.values(unit);
        let count = end - start;
        let step = by * pace(held, count as i16);
        let place = self.value(unit) - start + i64::from(step);
        let place = match held {
            Some(_) => place.clamp(0, count - 1),
            None => place.rem_euclid(count),
        };
        self.with(unit, start + place)
    }

    /// What a row says.
    pub(super) fn row(self, unit: Unit, tv: &Tv) -> Value {
        let Range { start, end } = self.values(unit);
        let value = self.value(unit);
        Value::Choice {
            name: name(unit, value, tv),
            place: value.clamp(start, end - 1).abs_diff(start) as usize,
            count: end.abs_diff(start) as usize,
        }
    }
}

/// How the TV writes a value.
pub(super) fn name(unit: Unit, value: i64, tv: &Tv) -> String {
    match unit {
        Unit::Year | Unit::Day => value.to_string(),
        Unit::Month => language::say(MONTHS[value as usize - 1]).into(),
        Unit::Hour => clock::hour(value, tv.value(&TIME_FORMAT) != 0),
        Unit::Minute => format!("{value:02}"),
    }
}

/// The rows of the page.
pub(super) fn rows(draft: Draft) -> Vec<Entry> {
    let units = UNITS.map(|unit| Entry::Date(draft, unit));
    units.into_iter().chain([Entry::SetClock(draft)]).collect()
}

/// The rows with all values of one part.
pub(super) fn values(draft: Draft, unit: Unit) -> Vec<Entry> {
    let row = |value| Entry::DateValue(draft, unit, value);
    draft.values(unit).map(row).collect()
}

/// Why a person cannot set the clock now.
pub(super) fn obstacle(tv: &Tv) -> Option<&'static str> {
    if tv.value(&AUTOMATIC_TIME) == 0 {
        return Some("The network sets the clock as long as Automatic Time is enabled.");
    }
    // It needs the time zone, too.
    tv.obstacle(&DAYLIGHT_SAVINGS)
}
