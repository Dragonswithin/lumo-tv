// SPDX-License-Identifier: GPL-2.0-or-later
//! home/service/src/color.rs with shell scripts in place of the program that has the TV's
//! library. The lab (home/service/lab.py) runs the real one.
use lumo_home::status::Refusal;
use lumo_service::color::{Color, LIMIT, PAUSE};
use serde_json::{Value, json};
use std::process::Command;
use std::time::{Duration, Instant};

/// Waits for one question. `says 0 5` answers it, in octal numbers.
const TALKS: &str = r#"
    asked() { [ "$(head -c 1 <&0)" = "?" ] || exit; }
    says() { asked; printf "\\$1\\$2" >&0; }
"#;

fn color(script: &str) -> Color {
    let script = format!("{TALKS}{script}");
    Color::new(move || {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &script]);
        command
    })
}

fn known(full: impl Into<Value>, computer: impl Into<Value>) -> Value {
    json!({"FULL_COLOR": full.into(), "COMPUTER": computer.into()})
}

fn read(color: &mut Color, now: Instant) -> Result<Value, Refusal> {
    color.read(now).map(|reading| reading.value)
}

#[test]
fn the_numbers_of_the_tv_have_a_meaning() {
    let now = Instant::now();
    for (answer, expected) in [
        // RGB and 4:4:4 with 8, 10 and 12 bits.
        ("0 5", known(true, true)),
        ("1 5", known(true, true)),
        ("2 5", known(true, true)),
        ("3 5", known(true, true)),
        ("4 5", known(true, true)),
        ("5 5", known(true, true)),
        // The first and the last one of 4:2:2, and of 4:2:0.
        ("6 5", known(false, true)),
        ("10 5", known(false, true)),
        ("11 5", known(false, true)),
        ("13 5", known(false, true)),
        // The TV's other picture modes.
        ("0 0", known(true, false)),
        ("0 4", known(true, false)),
        // It does not say one of them.
        ("377 5", known(Value::Null, true)),
        ("0 377", known(true, Value::Null)),
    ] {
        let mut color = color(&format!("says {answer}"));
        assert_eq!(read(&mut color, now), Ok(expected), "{answer}");
    }
}

#[test]
fn one_program_answers_until_it_ends_by_itself() {
    let now = Instant::now();
    // Every new program begins with full color.
    let mut color = color("says 0 5; says 11 5");
    for _ in 0..2 {
        assert_eq!(read(&mut color, now), Ok(known(true, true)));
        assert_eq!(read(&mut color, now), Ok(known(false, true)));
    }
}

#[test]
fn after_a_failure_nobody_asks_for_a_while() {
    let now = Instant::now();
    for script in [
        "exit 1",
        // Half an answer.
        r"asked; printf '\0' >&0",
    ] {
        let mut color = color(script);
        assert_eq!(read(&mut color, now), Err(Refusal::FAILURE), "{script}");
    }
    let marks = std::env::temp_dir().join(format!("lumo-color-{}", std::process::id()));
    let mut color = color(&format!("echo >> {}; exit 1", marks.display()));
    let starts = |count: usize| {
        // The program may still be on its way when nobody waits for it.
        let seen = || std::fs::read(&marks).unwrap_or_default().len();
        let end = Instant::now() + Duration::from_secs(5);
        while seen() < count && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(seen(), count);
    };
    for (later, count) in [
        (0, 1),
        (1, 1),
        (PAUSE.as_secs() - 1, 1),
        (PAUSE.as_secs(), 2),
    ] {
        let now = now + Duration::from_secs(later);
        assert_eq!(read(&mut color, now), Err(Refusal::FAILURE));
        starts(count);
    }
    std::fs::remove_file(marks).unwrap();
}

/// The TV's library can wait for the TV without an end, at the start and later.
#[test]
fn nobody_waits_long_for_a_program_that_is_stuck() {
    for (script, answers) in [("sleep 60", 0), ("says 0 5; sleep 60", 1)] {
        let now = Instant::now();
        let mut color = color(script);
        for _ in 0..answers {
            assert_eq!(read(&mut color, now), Ok(known(true, true)));
        }
        let start = Instant::now();
        assert_eq!(read(&mut color, now), Err(Refusal::FAILURE), "{script}");
        let took = start.elapsed();
        assert!((LIMIT..LIMIT * 2).contains(&took), "{script}: {took:?}");
        let start = Instant::now();
        assert_eq!(read(&mut color, now), Err(Refusal::FAILURE), "{script}");
        assert!(start.elapsed() < LIMIT, "nobody asks it again");
    }
}
