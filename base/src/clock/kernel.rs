// SPDX-License-Identifier: GPL-2.0-or-later
//! The clock of the system. It counts in UTC, and only the main program sets it.
//!
//! The TV has no clock that goes on without power, so the system starts in the year 1970.
//! An impossible time therefore means that nobody has set the clock yet.
//!
//! For `Pace`, this module also tells when the system ticks, how the clock of `Instant` runs
//! beside the one that nobody can set, and how often this program has slept.
use super::is_possible;
use std::io::{Error, ErrorKind, Result};
use std::mem::MaybeUninit;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant, SystemTime};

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

/// Whoever is held up for longer than this between two looks at a clock has to look again.
const CLOSE: Duration = Duration::from_micros(100);

/// The time on one of the kernel's clocks.
fn look(clock: libc::clockid_t) -> Option<Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: The kernel writes `time` during the call.
    check(unsafe { libc::clock_gettime(clock, &raw mut time) }).ok()?;
    Some(Duration::new(time.tv_sec as _, time.tv_nsec as _))
}

/// The time from the start of the kernel to this moment.
pub fn since_start(moment: Instant) -> Option<Duration> {
    let (now, clock) = (Instant::now(), look(libc::CLOCK_MONOTONIC)?);
    Some(clock + moment.saturating_duration_since(now) - now.saturating_duration_since(moment))
}

/// By how many nanoseconds the clock that nobody can set is ahead of the one of `Instant`: it
/// is somewhere in this range. This changes only while the system evens out a small
/// difference in the time of day. `None` if something came in between.
pub fn ahead() -> Option<RangeInclusive<i64>> {
    let clocks = [
        libc::CLOCK_MONOTONIC,
        libc::CLOCK_MONOTONIC_RAW,
        libc::CLOCK_MONOTONIC,
    ];
    let [before, steady, after] = clocks.map(look);
    let [before, steady, after] = [before?, steady?, after?];
    let ahead = |time: Duration| steady.as_nanos() as i64 - time.as_nanos() as i64;
    (after - before <= CLOSE).then(|| ahead(after)..=ahead(before))
}

/// Wait for the next tick of the system and return its time. The kernel's count of the ticks
/// tells, 100 in a second. This keeps one processor busy for up to 10 ms.
pub fn tick() -> Instant {
    // SAFETY: Without a place for the times of this program, the call only returns a number.
    let count = || unsafe { libc::times(std::ptr::null_mut()) };
    let (mut last, mut before) = (count(), Instant::now());
    loop {
        let (number, now) = (count(), Instant::now());
        // Another program may have run in between. Then the next tick is as good.
        if number != last && now - before < CLOSE {
            return now;
        }
        (last, before) = (number, now);
    }
}

/// How often this thread has gone to sleep since its start, or always 0 if the kernel does not
/// tell. The number begins anew after the highest one.
pub fn sleeps() -> u32 {
    let mut usage = MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: The kernel writes `usage` during the call. All its fields are numbers.
    let usage = unsafe {
        let _ = libc::getrusage(libc::RUSAGE_THREAD, usage.as_mut_ptr());
        usage.assume_init()
    };
    usage.ru_nvcsw as u32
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
    fn each_tick_is_another_one() {
        // A busy computer can be some milliseconds late with one, so no more than this is sure.
        let ticks = [tick(), tick(), tick()];
        for two in ticks.windows(2) {
            assert!(two[1] - two[0] > Duration::from_millis(2), "{ticks:?}");
        }
        assert!(ticks[2] <= Instant::now());
    }

    #[test]
    fn the_steady_clock_stays_as_far_ahead() {
        let (one, two) = (0..100).find_map(|_| Some((ahead()?, ahead()?))).unwrap();
        assert!(one.start() <= one.end());
        assert!((one.start() - two.end()).abs() < 300_000, "{one:?} {two:?}");
    }

    #[test]
    fn each_sleep_counts() {
        let before = sleeps();
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(sleeps() - before, 3);
    }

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
