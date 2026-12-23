// SPDX-License-Identifier: GPL-2.0-or-later
//! home/service/src/window.rs with shell scripts in place of the graphics program.
//!
//! Late answers are simulated with a later time. Nothing here waits ten seconds.
use lumo_service::window::{Program, Window};
use lumo_wait::ready;
use std::io::{self, ErrorKind};
use std::process::Command;
use std::time::{Duration, Instant};

/// Fits into the connection at once.
const SMALL: usize = 50_000;
/// Does not, like every real picture.
const LARGE: usize = 1_000_000;

/// Takes one picture, says that number 7 is on the screen, and hides it when asked.
fn good(size: usize) -> String {
    let whole = size + 5;
    format!(
        r"head -c {whole} <&0 >/dev/null; printf 'S\007\000\000\000' >&0
        head -c 5 <&0 >&0; cat >/dev/null"
    )
}

fn window(script: impl Into<String>) -> Program {
    let script = script.into();
    Program::new(move || {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &script]);
        command
    })
}

/// Go on like the main loop does, until the program has said something.
fn answer(window: &mut Program, now: Instant) -> io::Result<Option<u32>> {
    loop {
        let source = window.source().expect("a running program");
        let limit = Instant::now() + Duration::from_secs(20);
        assert_eq!(ready([source], Some(limit)).unwrap(), Some(0));
        let shown = window.answer(now)?;
        if window.due().is_none() {
            return Ok(shown);
        }
    }
}

#[test]
fn it_starts_with_the_first_picture_and_says_what_is_visible() {
    let now = Instant::now();
    let mut window = window(good(LARGE));
    assert!(window.usable(now) && window.source().is_none() && window.due().is_none());
    window.show(7, vec![7; LARGE], now).unwrap();
    assert_eq!(window.due(), Some(now + Duration::from_secs(10)));
    assert_eq!(answer(&mut window, now).unwrap(), Some(7));
    assert_eq!(window.due(), None);
    window.hide(now).unwrap();
    assert_eq!(answer(&mut window, now).unwrap(), None);
}

#[test]
fn nobody_waits_for_a_program_that_takes_its_time() {
    let now = Instant::now();
    let mut window = window(format!("sleep 1; {}", good(LARGE)));
    window.show(7, vec![7; LARGE], now).unwrap();
    // The program has not read anything yet.
    assert_eq!(window.answer(now).unwrap(), None);
    assert!(window.due().is_some() && window.source().unwrap().1);
    assert_eq!(answer(&mut window, now).unwrap(), Some(7));
    assert!(!window.source().unwrap().1, "there is nothing left to take");
}

#[test]
fn a_program_that_ends_or_talks_unasked_is_an_error() {
    let now = Instant::now();
    for size in [SMALL, LARGE] {
        let mut ends = window("exit 1");
        // It may have ended already.
        if ends.show(1, vec![7; size], now).is_ok() {
            assert!(answer(&mut ends, now).is_err());
        }
    }
    let twice = format!(
        r"head -c {} <&0 >/dev/null; printf 'S\1\0\0\0S\1\0\0\0' >&0; cat",
        SMALL + 5
    );
    let mut talks = window(twice);
    talks.show(1, vec![7; SMALL], now).unwrap();
    assert_eq!(answer(&mut talks, now).unwrap(), Some(1));
    let error = answer(&mut talks, now).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    let mut early = window(r"printf 'S\1\0\0\0' >&0; sleep 60");
    early.show(1, vec![7; LARGE], now).unwrap();
    let error = answer(&mut early, now).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}

#[test]
fn a_late_answer_counts_only_if_it_is_there_already() {
    let now = Instant::now();
    let late = now + Duration::from_secs(10);
    for size in [SMALL, LARGE] {
        let mut silent = window("sleep 60");
        silent.show(1, vec![7; size], now).unwrap();
        assert_eq!(silent.answer(late).unwrap_err().kind(), ErrorKind::TimedOut);
    }
    let mut good = window(good(SMALL));
    good.show(7, vec![7; SMALL], now).unwrap();
    assert_eq!(answer(&mut good, late).unwrap(), Some(7));
}

#[test]
fn it_takes_the_connection_until_that_fails_once() {
    let now = Instant::now();
    let late = now + Duration::from_secs(10);
    let shown = |window: &mut Program| {
        window.show(7, vec![7; SMALL], now).unwrap();
        assert_eq!(answer(window, now).unwrap(), Some(7));
    };
    // The second order of each program is the one for the connection.
    let mut good = window(good(SMALL));
    for _ in 0..2 {
        shown(&mut good);
        good.take_over(now).unwrap();
        assert_eq!(good.due(), Some(late));
        assert_eq!(answer(&mut good, now).unwrap(), None);
        // Ending later has nothing to do with it.
        good.stop(now);
    }
    let picture = format!(
        r"head -c {} <&0 >/dev/null; printf 'S\007\000\000\000' >&0; head -c 5 <&0 >/dev/null",
        SMALL + 5
    );
    for (after, kind) in [
        ("exit 1", ErrorKind::UnexpectedEof),
        ("sleep 60", ErrorKind::TimedOut),
    ] {
        let mut fails = window(format!("{picture}; {after}"));
        shown(&mut fails);
        fails.take_over(now).unwrap();
        let error = match kind {
            ErrorKind::TimedOut => fails.answer(late),
            _ => answer(&mut fails, now),
        };
        assert_eq!(error.unwrap_err().kind(), kind);
        fails.stop(now);
        shown(&mut fails);
        fails.take_over(now).unwrap();
        assert_eq!(fails.due(), None, "it only shows pictures now");
    }
}

#[test]
fn after_three_failures_it_rests_for_a_minute() {
    let now = Instant::now();
    let mut window = window("exit 1");
    for left in [2, 1, 0] {
        assert!(window.usable(now));
        let _ = window.show(1, vec![7; SMALL], now);
        window.stop(now);
        assert!(window.source().is_none() && window.due().is_none());
        assert_eq!(window.usable(now), left > 0);
    }
    assert!(!window.usable(now + Duration::from_secs(59)));
    assert!(window.usable(now + Duration::from_secs(60)));
}
