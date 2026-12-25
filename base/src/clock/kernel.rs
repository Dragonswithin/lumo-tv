// SPDX-License-Identifier: GPL-2.0-or-later
//! The clock of the system. It counts in UTC, and only the main program sets it.
//!
//! The TV has no clock that goes on without power, so the system starts in the year 1970.
//! An impossible time therefore means that nobody has set the clock yet.
use super::is_possible;
use std::io::{Error, ErrorKind, Result};
use std::time::{Duration, SystemTime};

/// Nobody sees a smaller difference. The system can even it out without a jump.
const SMALL: Duration = Duration::from_millis(500);

fn read() -> Duration {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    time.unwrap_or_default()
}

/// The time since the beginning of 1970, if somebody has set the clock.
pub fn now() -> Option<Duration> {
    Some(read()).filter(|time| is_possible(*time))
}

/// Bring the clock to this time.
pub fn set(time: Duration) -> Result<()> {
    match shift(read(), time) {
        Some(microseconds) => adjust(microseconds),
        None => jump(time),
    }
}

/// How many microseconds the clock has to go forward or back, if that is little.
fn shift(from: Duration, to: Duration) -> Option<i32> {
    let difference = to.abs_diff(from);
    let microseconds = difference.as_micros() as i32;
    (difference < SMALL).then_some(if to < from {
        -microseconds
    } else {
        microseconds
    })
}

fn jump(time: Duration) -> Result<()> {
    let seconds = time.as_secs().try_into();
    let time = libc::timeval {
        tv_sec: seconds.map_err(|_| Error::from(ErrorKind::InvalidInput))?,
        tv_usec: time.subsec_micros() as _,
    };
    // SAFETY: The kernel reads `time` during the call. It needs no time zone.
    check(unsafe { libc::settimeofday(&raw const time, std::ptr::null()) })
}

/// Let the clock run a little faster or slower until it has caught up.
fn adjust(microseconds: i32) -> Result<()> {
    // SAFETY: The structure has only numbers, for which zeros are valid.
    let mut change: libc::timex = unsafe { std::mem::zeroed() };
    change.modes = libc::ADJ_OFFSET_SINGLESHOT;
    change.offset = microseconds as _;
    // SAFETY: The kernel reads and writes `change` during the call.
    check(unsafe { libc::adjtimex(&raw mut change) })
}

fn check(result: libc::c_int) -> Result<()> {
    if result < 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_small_difference_goes_away_slowly() {
        let ms = Duration::from_millis;
        assert_eq!(shift(ms(5000), ms(5499)), Some(499_000));
        assert_eq!(shift(ms(5499), ms(5000)), Some(-499_000));
        assert_eq!(shift(ms(5000), ms(5000)), Some(0));
        assert_eq!(shift(ms(5000), ms(5500)), None);
        assert_eq!(shift(ms(1_798_125_931_000), ms(5000)), None);
    }
}
