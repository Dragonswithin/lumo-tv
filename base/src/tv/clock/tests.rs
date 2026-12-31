// SPDX-License-Identifier: GPL-2.0-or-later
//! The clock with everything that it needs, and without.
use super::*;
use crate::keys::Key;
use crate::settings::Settings;

/// Thursday, December 24, 2026, 15:25:31 in UTC.
const TIME: Duration = Duration::from_secs(1_798_125_931);
const ZONE: &str = "power_mode = Quick Start\ntimezone = Pacific Time\n";

fn tv(settings: &str, time: Option<Duration>) -> (Tv, Instant) {
    let now = Instant::now();
    let mut tv = Tv::new(Settings::read(settings), now);
    tv.tell_time(time, now);
    (tv, now)
}

#[test]
fn a_clock_needs_the_time_and_a_place() {
    for (settings, time, why) in [
        ("", None, "No time zone is set."),
        ("", Some(TIME), "No time zone is set."),
        (ZONE, None, "The TV does not know the time."),
    ] {
        let (mut tv, now) = tv(settings, time);
        assert_eq!((tv.clock(), tv.stamp()), (String::new(), None));
        assert_eq!(tv.date(), why);
        // Everything else goes on.
        tv.press(Key::Menu, now);
        assert!(tv.menu().is_some() && tv.next().is_some());
    }
    let (tv, _) = tv(ZONE, Some(TIME));
    assert_eq!(tv.clock(), "7:25 AM");
    assert_eq!(tv.date(), "Thursday, December 24, 2026");
    assert_eq!(tv.stamp().unwrap(), "Thu, 24 Dec 2026 07:25:31 -0800");
}

#[test]
fn a_program_gets_the_day_of_the_place() {
    for (settings, time) in [("", Some(TIME)), (ZONE, None)] {
        assert_eq!(tv(settings, time).0.today(), None);
    }
    let day = |time| tv(ZONE, Some(time)).0.today().unwrap().to_string();
    assert_eq!(day(TIME), "2026-12-24");
    // It is evening there, and the next day has begun in UTC.
    let evening = TIME + 12 * 60 * MINUTE;
    assert_eq!(Local::at(evening.as_secs() as i64).day, 25);
    assert_eq!(day(evening), "2026-12-24");
    assert_eq!(day(evening + 5 * 60 * MINUTE), "2026-12-25");
}

#[test]
fn every_setting_counts_at_once() {
    let (mut tv, now) = tv(ZONE, Some(TIME));
    let mut change = |setting, value| {
        assert_eq!(tv.change(setting, value, now), None);
        tv.clock()
    };
    assert_eq!(change(&TIME_FORMAT, 1), "07:25");
    assert_eq!(change(&DAYLIGHT_SAVINGS, 1), "08:25");
    assert_eq!(change(&DAYLIGHT_SAVINGS, 2), "07:25");
    let london = zones::NAMES
        .iter()
        .position(|name| *name == "London, Dublin");
    assert_eq!(change(&TIME_ZONE, london.unwrap() as i16), "15:25");
    assert_eq!(change(&TIME_ZONE, 0), "");
}

#[test]
fn the_time_goes_on_by_itself() {
    let (mut tv, now) = tv(ZONE, Some(TIME));
    tv.pass(now + MINUTE);
    assert_eq!(tv.clock(), "7:26 AM");
    // Also while the TV looks switched off.
    tv.press(Key::Power, now + MINUTE);
    tv.pass(now + 3 * MINUTE);
    assert_eq!(tv.clock(), "7:28 AM");
    assert!(tv.is_asleep());
}

#[test]
fn only_an_open_menu_waits_for_the_next_minute() {
    let (mut tv, now) = tv(ZONE, Some(TIME));
    assert_eq!(tv.next_minute(), None);
    tv.press(Key::Menu, now);
    let minute = now + Duration::from_secs(29);
    assert_eq!(tv.next_minute(), Some(minute));
    // Other things go from the screen before.
    while let Some(next) = tv.next().filter(|next| *next < minute) {
        tv.pass(next);
    }
    assert_eq!(tv.next(), Some(minute));
    tv.tell_time(Some(TIME + Duration::from_secs(29)), minute);
    assert_eq!(tv.clock(), "7:26 AM");
    assert_eq!(tv.next_minute(), Some(minute + MINUTE));
    tv.tell_time(None, minute);
    assert_eq!(tv.next_minute(), None);
}

#[test]
fn a_tv_that_looks_switched_off_keeps_its_clock() {
    let (mut tv, now) = tv(ZONE, Some(TIME));
    tv.press(Key::Power, now);
    assert!(tv.is_asleep());
    assert_eq!(tv.clock(), "7:25 AM");
    tv.press(Key::Power, now);
    assert_eq!((tv.is_asleep(), tv.clock()), (false, "7:25 AM".into()));
}

#[test]
fn a_page_gets_the_zone_by_its_name() {
    let name = |settings: &str| tv(settings, None).0.zone_for_pages();
    assert_eq!(name(""), None);
    assert_eq!(name(ZONE).as_deref(), Some("America/Los_Angeles"));
    for (place, daylight, expected) in [
        ("Pacific Time", "On", "Etc/GMT+7"),
        ("Pacific Time", "Off", "Etc/GMT+8"),
        ("Paris, Berlin, Madrid", "On", "Etc/GMT-2"),
        ("London, Dublin", "Off", "Etc/GMT+0"),
        ("Delhi, Mumbai", "Off", "Asia/Kolkata"),
        ("Kiritimati", "On", "Etc/GMT-14"),
    ] {
        let text = format!("timezone = {place}\ndaylight_savings_time = {daylight}\n");
        assert_eq!(name(&text).as_deref(), Some(expected), "{place}");
    }
}

#[test]
fn a_program_gets_the_clock_in_the_words_of_posix() {
    let line = |settings: &str| tv(settings, None).0.clock_for_programs();
    assert_eq!(line(""), ("12", "UTC0".into()));
    let pacific = "PST8PDT,M3.2.0,M11.1.0";
    assert_eq!(line(ZONE), ("12", pacific.into()));
    let day = "time_format = 24 hour\n";
    assert_eq!(line(&format!("{ZONE}{day}")), ("24", pacific.into()));
    for (place, daylight, expected) in [
        ("Pacific Time", "On", "LUMO7"),
        ("Pacific Time", "Off", "LUMO8"),
        ("Delhi, Mumbai", "Off", "LUMO-5:30"),
        ("Guam", "Auto", "CHST-10"),
        ("Kiritimati", "On", "LUMO-14"),
    ] {
        let text = format!("timezone = {place}\ndaylight_savings_time = {daylight}\n");
        assert_eq!(line(&text).1, expected, "{place}");
    }
}
