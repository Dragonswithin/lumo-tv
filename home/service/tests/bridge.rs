// SPDX-License-Identifier: GPL-2.0-or-later
//! home/service/src/bridge.rs with shell scripts in place of the program that has the
//! TV's library.
//!
//! The lab (home/service/lab.py) runs the real one, which keeps to the format. These
//! scripts break it, or answer more than they were asked.
use lumo_home::status::Refusal;
use lumo_home::tv::{COLOR, Tv};
use lumo_service::bridge::{Bridge, MOMENT, OPENING, SETTLE, Stage};
use lumo_service::color::Color;
use lumo_service::event::Event;
use lumo_service::television::POWER;
use serde_json::json;
use std::cell::Cell;
use std::iter::from_fn;
use std::process::Command;
use std::rc::Rc;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Accepts one change and then waits for the end.
const ACCEPTS: &str =
    r"head -c 6 <&1 >/dev/null; printf '\0\0\0\0\0\0\0\0\0' >&1; cat <&1 >/dev/null";

/// `says` answers a question about the TV's power, and `tells` says the same without being
/// asked, with the TV's comma. `event` tells anything else. `room` ends the program if a
/// change comes too early.
const POWERED: &str = r#"
    exec 3<&1
    asked() { head -c 29 <&1 >/dev/null; }
    answers() { printf '\0\0\0\0\0\27\0\0\0{"SUCCESS":0,"VALUE":%s}' $1 >&1; }
    says() { asked; answers $1; }
    tells() { printf '%s{"URI": "state/device/power_mode", "VALUE": %s, }' E $1 >&0; }
    event() { printf '%s{"URI": "%s", "VALUE": 1}' E $1 >&0; }
    room() { [ -z "$(timeout 0.3 head -c 1 <&3)" ] || exit; }
"#;

/// The start of a TV that takes its manager.
const STARTS: &str = r"
    printf 'P\377\377\377\377\0' >&0
    head -c 4 <&0 >/dev/null; printf 'A\377\377\377\377' >&0
";

fn start(script: &str, runs: impl Fn() -> bool + 'static) -> Bridge {
    let script = format!("{POWERED}{script}");
    let shell = |script: &str| {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    };
    let color = Color::new(move || shell(r"head -c 1 <&0 >/dev/null; printf '\0\5' >&0"));
    Bridge::start(&mut shell(&script), color, runs).unwrap()
}

/// A TV whose interface program runs.
fn bridge(script: &str) -> Bridge {
    start(script, || true)
}

#[test]
fn a_value_that_is_too_long_never_reaches_the_program() {
    let mut tv = bridge(ACCEPTS);
    let long = json!("y".repeat(8192));
    let refused = tv.write("cast/device_name", "T_STRING_V1", &long);
    assert_eq!(refused, Err(Refusal::INVALID_PARAMETER));
    let path = "a".repeat(256);
    assert_eq!(
        tv.write(&path, "T_STRING_V1", &json!("TV")),
        Err(Refusal::URI_NOT_FOUND)
    );
    assert!(tv.lost().is_none());
    assert_eq!(
        tv.write("cast/device_name", "T_STRING_V1", &json!("TV")),
        Ok(())
    );
}

#[test]
fn an_answer_in_the_wrong_format_ends_the_connection() {
    for script in [
        // More than the largest answer.
        r"head -c 6 <&1 >/dev/null; printf '\0\0\0\0\0\1\0\1\0' >&1; cat <&1 >/dev/null",
        // Less than it has announced.
        r"head -c 6 <&1 >/dev/null; printf '\0\0\0\0\0\5\0\0\0{}' >&1",
        "exit 0",
    ] {
        let mut tv = bridge(script);
        assert!(tv.read("state/device/power_mode").is_err(), "{script}");
        assert!(tv.lost().is_some(), "{script}");
        // Nothing is asked again, and nothing waits.
        assert_eq!(
            tv.write("a", "T_STRING_V1", &json!("b")),
            Err(Refusal::FAILURE)
        );
    }
}

/// The starter keeps this manager for the next start once it is `Trusted`.
#[test]
fn only_what_the_tv_has_taken_counts() {
    // The TV's question comes before the start is through, which is no fault.
    let mut tv = bridge(
        r"printf 'P\377\377\377\377\0' >&0; printf 'P\7\0\0\0\0' >&0
        head -c 4 <&0 >/dev/null; printf 'A\377\377\377\377' >&0
        head -c 4 <&0 >/dev/null; printf 'A\7\0\0\0' >&0; cat <&1 >/dev/null",
    );
    let stages = [(); 4].map(|()| {
        tv.notice();
        tv.stage()
    });
    assert_eq!(
        stages,
        [
            Stage::Starting,
            Stage::Starting,
            Stage::Ready,
            Stage::Trusted
        ]
    );
    assert!(tv.lost().is_none());
}

/// The TV has its manager long before its interface program runs. It can say how things
/// are meanwhile, but it may drop what a phone wants to change. An app that the TV wants
/// open has to wait as well.
#[test]
fn the_tv_is_busy_until_its_interface_program_runs() {
    let key = json!({"KEYLIST": []});
    let runs = Rc::new(Cell::new(false));
    let seen = runs.clone();
    let script = format!("{STARTS}\nsays 0; event app/launch; event app/current\n{ACCEPTS}");
    let mut tv = start(&script, move || seen.get());
    tv.notice();
    let before = Instant::now();
    assert_eq!((tv.stage(), tv.starting(before)), (Stage::Starting, false));
    tv.notice();
    assert_eq!(tv.read(POWER).map(|power| power.value), Ok(json!(0)));
    assert_eq!(tv.press(&key), Err(Refusal::BUSY));
    // This also ends if that program never seems to run.
    assert!(tv.starting(before + OPENING) && !tv.starting(Instant::now() + OPENING));
    assert_eq!(tv.deadline(), None);
    tv.notice();
    tv.notice();
    assert_eq!((tv.event(), tv.event()), (Some(Event::Screen), None));
    let soon = tv.deadline().unwrap() - Instant::now();
    assert!(soon <= Duration::from_secs(1) && !soon.is_zero());
    assert_eq!(tv.press(&key), Err(Refusal::BUSY));
    runs.set(true);
    let app = Event::Open(json!(1));
    assert_eq!((tv.event(), tv.event()), (Some(app), None));
    assert_eq!(tv.deadline(), None);
    assert_eq!(tv.press(&key), Ok(()));
}

/// The TV says that this program runs just before there is room for a change.
#[test]
fn only_the_first_change_waits_a_moment() {
    let accepts = r"head -c 31 <&1 >/dev/null; printf '\0\0\0\0\0\0\0\0\0' >&1;";
    let mut tv = bridge(&accepts.repeat(9));
    let mut press = || {
        let start = Instant::now();
        assert_eq!(tv.press(&json!({"KEYLIST": []})), Ok(()));
        start.elapsed()
    };
    assert!(press() >= MOMENT);
    let others: Duration = (0..8).map(|_| press()).sum();
    assert!(others < MOMENT * 8, "{others:?}");
}

#[test]
fn an_app_does_not_wait_for_a_tv_that_goes_dark() {
    let script = format!("{STARTS}\nevent app/launch; tells 0\n{ACCEPTS}");
    let mut tv = start(&script, || false);
    for _ in 0..4 {
        tv.notice();
    }
    assert_eq!((tv.event(), tv.event()), (Some(Event::Power(false)), None));
    assert_eq!(tv.deadline(), None);
}

#[test]
fn a_key_that_comes_twice_counts_twice() {
    let keys = |code: u8| json!([{"CODESET": 4, "CODE": code, "ACTION": "KEYPRESS"}]);
    let press = |code| {
        let event = json!({"URI": "key_command", "VALUE": {"KEYLIST": keys(code)}});
        format!("printf '%s' 'E{event}' >&0;").repeat(2)
    };
    let changes = "event app/current; event system/input/list";
    let mut tv = bridge(&format!("{} {} {changes}\n{ACCEPTS}", press(15), press(0)));
    for _ in 0..6 {
        tv.notice();
    }
    let events: Vec<_> = from_fn(|| tv.event()).collect();
    let [back, again] = [0, 0].map(|code| Event::Keys(keys(code)));
    assert_eq!(
        events,
        [Event::Home, Event::Home, back, again, Event::Screen]
    );
}

#[test]
fn a_notice_out_of_turn_ends_the_connection() {
    for script in [
        // A sign of life is asked for before the start.
        r"printf 'P\7\0\0\0\0' >&0; cat <&1 >/dev/null",
        // The TV takes an answer that nobody has given.
        r"printf 'A\377\377\377\377' >&0; cat <&1 >/dev/null",
        r"printf 'X' >&0; cat <&1 >/dev/null",
        // Something on the connection for calls, without a call.
        "echo >&1; cat <&1 >/dev/null",
    ] {
        let mut tv = bridge(script);
        tv.notice();
        assert!(
            tv.lost().is_some() && tv.stage() == Stage::Starting,
            "{script}"
        );
    }
}

/// Asks a TV about its power as often as wanted, and then presses a key. Returns the
/// answers, how the key went and how long everything took.
fn key_after(script: &str, questions: usize) -> (Vec<u8>, Result<(), Refusal>, Duration) {
    let mut tv = bridge(&format!("{script}\n{ACCEPTS}"));
    let start = Instant::now();
    let mut power = || tv.read(POWER).unwrap().value.as_u64().unwrap() as u8;
    let answers = (0..questions).map(|_| power()).collect();
    let outcome = tv.press(&json!({"KEYLIST": []}));
    (answers, outcome, start.elapsed())
}

/// Its interface program would drop the key.
#[test]
fn a_key_waits_while_the_tv_falls_asleep() {
    let (answers, outcome, took) = key_after("says 1; says 0; says 0; room; tells 0", 3);
    assert_eq!((answers, outcome), (vec![1, 0, 0], Ok(())));
    assert!(took < SETTLE);
    // It has been turned on again in the meantime.
    let (_, outcome, took) = key_after("says 1; says 0; room; tells 1", 2);
    assert!(outcome.is_ok() && took < SETTLE);
}

#[test]
fn a_key_does_not_wait_forever() {
    let (_, outcome, took) = key_after("says 1; says 0", 2);
    assert_eq!(outcome, Ok(()));
    assert!((SETTLE..SETTLE * 2).contains(&took), "{took:?}");
}

#[test]
fn a_key_only_waits_for_a_tv_that_falls_asleep() {
    for (script, answers) in [
        ("says 1", vec![1]),
        // It was off from the beginning.
        ("says 0", vec![0]),
        // It has already said so by itself.
        ("says 1; tells 0; says 0", vec![1, 0]),
        ("says 1; says 0; says 1", vec![1, 0, 1]),
    ] {
        let (given, outcome, took) = key_after(script, answers.len());
        assert_eq!((given, outcome), (answers, Ok(())), "{script}");
        assert!(took < SETTLE, "{script}: {took:?}");
    }
}

/// Its last answer can still be on the way when the TV says something newer by itself.
#[test]
fn an_old_answer_does_not_take_back_what_the_tv_says() {
    let mut tv = bridge(&format!("answers 1; tells 0; asked; says 0\n{ACCEPTS}"));
    // Now both are there.
    sleep(Duration::from_millis(500));
    let start = Instant::now();
    let answers = [(); 2].map(|()| tv.read(POWER).unwrap().value);
    assert_eq!(answers, [1, 0]);
    assert_eq!(tv.press(&json!({"KEYLIST": []})), Ok(()));
    assert!(start.elapsed() < SETTLE);
}

/// Lumo Home closes when the TV goes dark, so the manager has to hear of it as well.
#[test]
fn what_ends_the_wait_is_not_lost() {
    let mut tv = bridge(&format!("says 1; says 0; tells 0\n{ACCEPTS}"));
    assert!(tv.read(POWER).is_ok() && tv.read(POWER).is_ok());
    assert_eq!(tv.press(&json!({"KEYLIST": []})), Ok(()));
    assert_eq!(tv.event(), Some(Event::Power(false)));
}

/// The TV's service has no such path, and has to answer all other questions meanwhile.
#[test]
fn the_colors_of_the_picture_come_from_somewhere_else() {
    let mut tv = bridge("says 1");
    let color = tv.read(COLOR).unwrap().value;
    assert_eq!(color, json!({"FULL_COLOR": true, "COMPUTER": true}));
    assert_eq!(tv.read(POWER).map(|power| power.value), Ok(json!(1)));
}
