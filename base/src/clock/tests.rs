// SPDX-License-Identifier: GPL-2.0-or-later
//! The calendar, and the clocks around each kind of change.
use super::Daylight::{Auto, Off, On};
use super::*;

fn local(date: [i64; 3], time: [i64; 3]) -> Local {
    let ([year, month, day], [hour, minute, second]) = (date, time);
    Local {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }
}

/// What the clocks of a place show at a moment of UTC.
fn shown(line: &str, utc: Local) -> String {
    let (rule, time) = (Rule::read(line).unwrap(), utc.seconds());
    let ahead = rule.ahead(time, Auto);
    Local::at(time + ahead).stamp(ahead)
}

#[test]
fn every_day_has_its_date() {
    // One day after the other, counted by hand.
    let (mut year, mut month, mut day) = (1970, 1, 1);
    for count in 0..60_000 {
        assert_eq!(days(year, month, day), count);
        assert_eq!(date(count), (year, month, day));
        day += 1;
        if day > length(year, month) {
            (month, day) = (month + 1, 1);
        }
        if month > 12 {
            (year, month) = (year + 1, 1);
        }
    }
    assert_eq!((year, month, day), (2134, 4, 11));
    assert_eq!(length(2000, 2) + length(2100, 2) + length(2028, 2), 86);
}

#[test]
fn only_a_time_in_these_years_can_be_the_present_one() {
    let day = Duration::from_secs(24 * 60 * 60);
    let first = Duration::from_secs(1_767_225_600) - day;
    let last = Duration::from_secs(2_145_916_799) + day;
    assert_eq!(
        Local::at(first.as_secs() as i64).date(),
        "Wednesday, December 31, 2025"
    );
    assert_eq!(
        Local::at(last.as_secs() as i64).date(),
        "Friday, January 1, 2038"
    );
    assert!(is_possible(first) && is_possible(last));
    let second = Duration::from_secs(1);
    for never in [Duration::ZERO, first - second, last + second] {
        assert!(!is_possible(never));
    }
    // The system can count to all of them.
    assert!(i32::try_from(last.as_secs()).is_ok());
}

#[test]
fn a_time_can_be_read_and_calculated_with() {
    let time = local([2026, 12, 24], [7, 5, 9]);
    assert_eq!(time.seconds(), 1_798_095_909);
    assert_eq!(Local::at(1_798_095_909), time);
    assert_eq!(time.date(), "Thursday, December 24, 2026");
    assert_eq!(time.stamp(0), "Thu, 24 Dec 2026 07:05:09 +0000");
    assert_eq!(time.stamp(-12_600), "Thu, 24 Dec 2026 07:05:09 -0330");
    assert_eq!(time.stamp(20_700), "Thu, 24 Dec 2026 07:05:09 +0545");
    assert_eq!(Local::at(-1), local([1969, 12, 31], [23, 59, 59]));
    for (hour, short, long) in [
        (0, "12:05 AM", "00:05"),
        (7, "7:05 AM", "07:05"),
        (12, "12:05 PM", "12:05"),
        (23, "11:05 PM", "23:05"),
    ] {
        let time = Local { hour, ..time };
        assert_eq!([time.time(false), time.time(true)], [short, long]);
    }
}

#[test]
fn the_clocks_change_at_the_right_second() {
    let us = "PST8PDT,M3.2.0,M11.1.0";
    for (utc, expected) in [
        (
            local([2027, 3, 14], [9, 59, 59]),
            "Sun, 14 Mar 2027 01:59:59 -0800",
        ),
        (
            local([2027, 3, 14], [10, 0, 0]),
            "Sun, 14 Mar 2027 03:00:00 -0700",
        ),
        (
            local([2027, 11, 7], [8, 59, 59]),
            "Sun, 07 Nov 2027 01:59:59 -0700",
        ),
        (
            local([2027, 11, 7], [9, 0, 0]),
            "Sun, 07 Nov 2027 01:00:00 -0800",
        ),
        (
            local([2027, 1, 1], [7, 59, 59]),
            "Thu, 31 Dec 2026 23:59:59 -0800",
        ),
    ] {
        assert_eq!(shown(us, utc), expected);
    }
    // South of the equator. The summer goes over New Year.
    let sydney = "AEST-10AEDT,M10.1.0,M4.1.0/3";
    for (utc, expected) in [
        (
            local([2026, 12, 31], [13, 0, 0]),
            "Fri, 01 Jan 2027 00:00:00 +1100",
        ),
        (
            local([2027, 4, 3], [15, 59, 59]),
            "Sun, 04 Apr 2027 02:59:59 +1100",
        ),
        (
            local([2027, 4, 3], [16, 0, 0]),
            "Sun, 04 Apr 2027 02:00:00 +1000",
        ),
        (
            local([2027, 10, 2], [16, 0, 0]),
            "Sun, 03 Oct 2027 03:00:00 +1100",
        ),
    ] {
        assert_eq!(shown(sydney, utc), expected);
    }
}

#[test]
fn unusual_rules_are_understood() {
    // The change is before the beginning of the day that the rule names.
    let nuuk = "<-02>2<-01>,M3.5.0/-1,M10.5.0/0";
    assert_eq!(
        shown(nuuk, local([2027, 3, 28], [1, 0, 0])),
        "Sun, 28 Mar 2027 00:00:00 -0100"
    );
    // It is two days after the fourth Thursday.
    let gaza = "EET-2EEST,M3.4.4/50,M10.4.4/50";
    assert_eq!(
        shown(gaza, local([2027, 3, 27], [0, 0, 0])),
        "Sat, 27 Mar 2027 03:00:00 +0300"
    );
    // The clocks only change by half an hour.
    let lord_howe = "<+1030>-10:30<+11>-11,M10.1.0,M4.1.0";
    let rule = Rule::read(lord_howe).unwrap();
    let noon = local([2027, 1, 1], [12, 0, 0]).seconds();
    let ahead = [Auto, On, Off].map(|daylight| rule.ahead(noon, daylight));
    assert_eq!(ahead, [39_600, 39_600, 37_800]);
    assert_eq!(
        shown(
            "<+1245>-12:45<+1345>,M9.5.0/2:45,M4.1.0/3:45",
            local([2027, 7, 1], [0, 0, 0])
        ),
        "Thu, 01 Jul 2027 12:45:00 +1245"
    );
    for line in [
        "",
        "PST",
        "PST8PDT",
        "PST8PDT,M3.2.0",
        "PST8PDT,J60,J300",
        "PST8PDT,M3.2,M11.1.0",
        "PSTxPDT,M3.2.0,M11.1.0",
        "<PST8",
    ] {
        assert_eq!(Rule::read(line), None, "{line}");
    }
}

#[test]
fn a_person_can_decide_about_the_summer() {
    let (winter, summer) = (
        local([2027, 1, 1], [0, 0, 0]).seconds(),
        local([2027, 7, 1], [0, 0, 0]).seconds(),
    );
    for (line, auto, on, off) in [
        ("PST8PDT,M3.2.0,M11.1.0", [-8, -7], -7, -8),
        // Also where the clocks do not change.
        ("MST7", [-7, -7], -6, -7),
    ] {
        let rule = Rule::read(line).unwrap();
        for (time, auto) in [winter, summer].into_iter().zip(auto) {
            let ahead = [Auto, On, Off].map(|daylight| rule.ahead(time, daylight) / HOUR);
            assert_eq!(ahead, [auto, on, off], "{line}");
        }
    }
}

#[test]
fn a_time_by_hand_is_the_moment_that_shows_it() {
    let rule = Rule::read("PST8PDT,M3.2.0,M11.1.0").unwrap();
    let start = local([2027, 1, 1], [0, 0, 0]).seconds();
    for daylight in [Auto, On, Off] {
        for time in (start..start + 366 * DAY).step_by(1800) {
            let shown = Local::at(time + rule.ahead(time, daylight));
            let moment = rule.moment(&shown, daylight);
            // In the fall the clocks show an hour twice. The first one counts.
            let twice = local([2027, 11, 7], [9, 0, 0]).seconds();
            let is_second = daylight == Auto && (twice..twice + HOUR).contains(&time);
            let expected = if is_second { time - HOUR } else { time };
            assert_eq!(moment, expected, "{shown:?}");
        }
    }
    // Half past two does not exist on this day.
    let missing = local([2027, 3, 14], [2, 30, 0]);
    let moment = rule.moment(&missing, Auto);
    assert_eq!(
        Local::at(moment + rule.ahead(moment, Auto)),
        Local { hour: 3, ..missing }
    );
}
