// SPDX-License-Identifier: GPL-2.0-or-later
//! The clock on the screen.
//!
//! The main program tells the time of the system again and again, and `settings::time` has
//! the place and the form. Both can be missing: the TV starts without the time, and nobody
//! has to say where it is. Then there is no clock, and nothing else changes.
//!
//! The program for the network can find out the right time. It asks again and again whether
//! the TV wants it, see `talk`, and nothing here waits for it. Without `AUTOMATIC_TIME` a
//! person sets the clock in the menu.
use super::talk::{NO_VALUE, Outcome};
use super::{Order, Tv};
use crate::clock::zones::{self, Zone};
use crate::clock::{Daylight, Local, YEARS, is_possible};
use crate::language;
use crate::settings::time::{AUTOMATIC_TIME, DAYLIGHT_SAVINGS, TIME_FORMAT, TIME_ZONE};
use lumo_line::json::Value;
use lumo_line::player::day::Day;
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);
/// A quartz is wrong by a second after about six hours.
const STAYS_RIGHT: Duration = Duration::from_secs(6 * 3600);

/// What the TV knows about the time.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Known {
    /// `None` as long as nobody has set the clock of the system.
    told: Option<Told>,
    /// When the clock got the time of the network, unless a person has set it since.
    from_network: Option<Instant>,
}

/// The time since the beginning of 1970, and when that was.
#[derive(Clone, Copy, Debug)]
struct Told {
    time: Duration,
    at: Instant,
}

impl Known {
    /// The time goes on between two calls of `tell_time`.
    pub(super) fn pass(&mut self, now: Instant) {
        if let Some(Told { time, at }) = &mut self.told {
            *time += now.saturating_duration_since(*at);
            *at = now;
        }
    }
}

impl Tv {
    /// Take the present time, or `None` as long as nobody has set the clock of the system.
    pub fn tell_time(&mut self, time: Option<Duration>, now: Instant) {
        self.time.told = time.map(|time| Told { time, at: now });
    }

    /// Another program knows the time, in milliseconds since the beginning of 1970. Without
    /// a time it only asks whether the TV wants to have it now.
    pub(super) fn take_time(&mut self, ms: Option<&Value>, now: Instant) -> Outcome {
        if self.value(&AUTOMATIC_TIME) != 0 {
            return Err("a person sets the clock");
        }
        let time = match ms {
            None => {
                let is_right = |at: Instant| now.saturating_duration_since(at) < STAYS_RIGHT;
                if self.time.from_network.is_some_and(is_right) {
                    return Err("the clock is right");
                }
                return Ok(None);
            }
            Some(Value::Number(ms)) => u64::try_from(*ms).ok().map(Duration::from_millis),
            Some(_) => None,
        };
        let time = time.filter(|time| is_possible(*time)).ok_or(NO_VALUE)?;
        self.time.from_network = Some(now);
        Ok(Some(Order::Clock(time)))
    }

    pub(super) fn knows_time(&self) -> bool {
        self.time.told.is_some()
    }

    fn zone(&self) -> Option<&'static Zone> {
        zones::find(self.value(&TIME_ZONE))
    }

    fn daylight(&self) -> Daylight {
        match self.value(&DAYLIGHT_SAVINGS) {
            0 => Daylight::Auto,
            1 => Daylight::On,
            _ => Daylight::Off,
        }
    }

    /// What the clocks of a zone show now, and how far they are ahead of UTC, in seconds.
    fn local(&self, zone: &Zone) -> Option<(Local, i64)> {
        self.local_at(self.time.told?.time, zone)
    }

    fn local_at(&self, time: Duration, zone: &Zone) -> Option<(Local, i64)> {
        let time = time.as_secs() as i64;
        let ahead = zone.rule()?.ahead(time, self.daylight());
        Some((Local::at(time + ahead), ahead))
    }

    /// Where somebody begins who sets the clock: at the present time, or else at the last
    /// one that the TV has noted, or at the first day of all.
    pub(crate) fn last_time(&self) -> Local {
        let told = self.time.told.map(|told| told.time);
        let time = told.or_else(|| self.settings.noted_time());
        let local = time.zip(self.zone());
        let local = local.and_then(|(time, zone)| self.local_at(time, zone));
        local.map_or(
            Local {
                year: YEARS.start,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
            |(local, _)| local,
        )
    }

    /// A person says what the clocks show at this moment.
    pub(crate) fn set_clock(&mut self, shown: &Local) -> Option<Order> {
        let rule = self.zone()?.rule()?;
        let time = rule.moment(shown, self.daylight()).try_into().ok()?;
        let time = Duration::from_secs(time);
        self.settings.note_time(time);
        self.time.from_network = None;
        Some(Order::Clock(time))
    }

    /// Note the time before the TV goes off, if only a person can bring it back after a
    /// power cut.
    pub(super) fn note_time(&mut self) {
        let is_by_hand = self.value(&AUTOMATIC_TIME) != 0;
        if let Some(told) = self.time.told.filter(|_| is_by_hand) {
            self.settings.note_time(told.time);
        }
    }

    /// The time in a zone, such as `7:25 AM`. Empty if the TV does not know it.
    pub(crate) fn time_in(&self, zone: &Zone) -> String {
        let local = self.local(zone);
        let is_24 = self.value(&TIME_FORMAT) != 0;
        local.map_or_else(String::new, |(local, _)| local.time(is_24))
    }

    /// The time where the TV is, in the same form.
    pub fn clock(&self) -> String {
        let zone = self.zone();
        zone.map_or_else(String::new, |zone| self.time_in(zone))
    }

    /// For a program with a clock of its own: `12` or `24` hours, and the zone in the words of
    /// POSIX. Without a zone it is the one of the TV's own clock, UTC.
    pub fn clock_for_programs(&self) -> (&'static str, String) {
        let hours = match self.value(&TIME_FORMAT) {
            0 => "12",
            _ => "24",
        };
        let zone = self.zone();
        let line = match (zone, self.daylight()) {
            (None, _) => "UTC0".into(),
            // Some programs take only capitals for a name such as ChST.
            (Some(zone), Daylight::Auto) => zone.line().to_ascii_uppercase(),
            (Some(zone), fixed) => {
                // The same all year, so the moment makes no difference.
                let ahead = zone.rule().map_or(0, |rule| rule.ahead(0, fixed)) / 60;
                let sign = if ahead > 0 { "-" } else { "" };
                match (ahead.abs() / 60, ahead.abs() % 60) {
                    (hours, 0) => format!("LUMO{sign}{}", hours.min(14)),
                    (hours, minutes) => format!("LUMO{sign}{hours}:{minutes:02}"),
                }
            }
        };
        (hours, line)
    }

    /// The zone for the pages of an app, by its name in the zone database, which is all that the browsers
    /// know. Without a zone there is none, and a page has UTC.
    ///
    /// Clocks that stay the same all year by the owner's choice have a name too, unless they are not a
    /// whole number of hours from UTC. Then the page changes its clocks as the place does.
    pub fn zone_for_pages(&self) -> Option<String> {
        let zone = self.zone()?;
        let fixed = match self.daylight() {
            Daylight::Auto => return Some(zone.id().into()),
            fixed => zone.rule()?.ahead(0, fixed),
        };
        Some(match (fixed / 3600, fixed % 3600) {
            // These names count the hours to UTC, so the sign is the other one.
            (hours, 0) => format!("Etc/GMT{:+}", -hours.min(14)),
            _ => zone.id().into(),
        })
    }

    /// The day where the TV is, or why there is none.
    pub(crate) fn date(&self) -> String {
        let Some(zone) = self.zone() else {
            return language::say("No time zone is set.").into();
        };
        match self.local(zone) {
            Some((local, _)) => language::date(&local),
            None => language::say("The TV does not know the time.").into(),
        }
    }

    /// The day where the TV is, for a program that does not know the place.
    pub fn today(&self) -> Option<Day> {
        let (
            Local {
                year, month, day, ..
            },
            _,
        ) = self.local(self.zone()?)?;
        Day::new(
            year.try_into().ok()?,
            month.try_into().ok()?,
            day.try_into().ok()?,
        )
    }

    /// The day and the time where the TV is, in the form of the network interface.
    pub(super) fn stamp(&self) -> Option<String> {
        let (local, ahead) = self.local(self.zone()?)?;
        Some(local.stamp(ahead))
    }

    /// When the clock on the screen has to change.
    pub(super) fn next_minute(&self) -> Option<Instant> {
        let Told { time, at } = self
            .time
            .told
            .filter(|_| self.menu.is_some() || self.hub.is_some())?;
        let gone = Duration::from_nanos((time.as_nanos() % MINUTE.as_nanos()) as u64);
        Some(at + (MINUTE - gone))
    }
}

#[cfg(test)]
mod tests;
