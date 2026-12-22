// SPDX-License-Identifier: GPL-2.0-or-later
//! home/src/extra.rs against small shell programs that behave well or badly.
//!
//! The question behind each test is what the rest of Lumo notices. A late
//! answer is simulated by a real sleep that is longer than `PATIENCE`. The long
//! `PAUSE` is not waited for: the tests pass a later time instead.
use lumo_home::extra::{Extra, PATIENCE, PAUSE, TRIES};
use serde_json::{Value, json};
use std::{
    fs::{self, Permissions},
    ops::{Deref, DerefMut},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

/// Longer than `PATIENCE`, with room for a busy computer. Only a failing test
/// waits this long.
const LATE: Duration = Duration::from_secs(10);
const ABOUT: &str = r#"{"name":"Lab","does":"It is a lab.","without":"The lab ends.",
                        "serves":"lab","program":"run"}"#;

/// An extra in a folder of its own, which goes away with it.
struct Lab(Extra, PathBuf);

impl Deref for Lab {
    type Target = Extra;
    fn deref(&self) -> &Extra {
        &self.0
    }
}

impl DerefMut for Lab {
    fn deref_mut(&mut self) -> &mut Extra {
        &mut self.0
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        // The program could still write there.
        self.0.turn(false);
        let _ = fs::remove_dir_all(&self.1);
    }
}

/// The program is a shell script. Another process writes it: a file that this
/// one has open cannot be started while another test starts a program as well.
fn lab(script: &str) -> Lab {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "lumo-extra-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let folder = std::env::temp_dir().join(name);
    fs::create_dir(&folder).unwrap();
    let done = Command::new("/bin/sh")
        .args([
            "-c",
            "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$2\"",
            "sh",
            script,
        ])
        .arg(folder.join("run"))
        .status();
    assert!(done.unwrap().success());
    fs::set_permissions(folder.join("run"), Permissions::from_mode(0o755)).unwrap();
    fs::write(folder.join("extra.json"), ABOUT).unwrap();
    Lab(Extra::new(folder.clone(), true), folder)
}

fn ask(extra: &mut Extra, now: Instant) -> Option<Value> {
    extra.answer(
        now,
        "GET",
        "/path",
        &Value::Null,
        |question| json!({"asked":question}),
    )
}

fn alive(process: Option<u32>) -> bool {
    process.is_some_and(|id| Path::new("/proc").join(id.to_string()).exists())
}

/// A program that Lumo has not started itself is cleared away by the system,
/// which takes a moment.
fn ends(process: Option<u32>) -> bool {
    let began = Instant::now();
    while alive(process) && began.elapsed() < LATE {
        std::thread::sleep(Duration::from_millis(5));
    }
    !alive(process)
}

#[test]
fn a_part_that_is_missing_or_off_is_never_started() {
    let now = Instant::now();
    let mut missing = Extra::new("/no/such/folder".into(), true);
    assert!(missing.about().is_none() && !missing.serves("lab") && !missing.available(now));
    assert_eq!((ask(&mut missing, now), missing.process()), (None, None));
    let mut off = lab("cat");
    off.turn(false);
    // Its client is still known, so that Lumo can decline for it.
    assert!(off.serves("lab") && !off.serves("phone") && !off.available(now));
    assert_eq!((ask(&mut off, now), off.process()), (None, None));
    assert_eq!(&*off.about().unwrap().name, "Lab");
}

#[test]
fn an_incomplete_or_strange_folder_is_not_an_installed_part() {
    let mut texts = vec![String::new(), "{}".into()];
    for (key, value) in [
        ("name", Value::Null),
        ("serves", "".into()),
        ("program", "/bin/sh".into()),
        ("program", "other".into()),
        ("more", 1.into()),
        // The owner's page could not show these.
        ("name", "x".repeat(25).into()),
        ("does", "two\nlines".into()),
        ("without", " ".into()),
    ] {
        let mut about: Value = serde_json::from_str(ABOUT).unwrap();
        about[key] = value;
        texts.push(about.to_string());
    }
    for text in texts {
        let lab = lab("cat");
        assert!(lab.available(Instant::now()));
        fs::write(lab.1.join("extra.json"), &text).unwrap();
        assert!(
            lab.about().is_none() && !lab.available(Instant::now()),
            "{text}"
        );
    }
}

#[test]
fn the_owner_sees_the_choice_and_whether_the_program_works() {
    let now = Instant::now();
    let mut extra = lab("exit 0");
    let state = |extra: &Extra| extra.row(now).map(|row| (row.on, row.works));
    assert_eq!(state(&extra), Some((true, true)));
    for _ in 0..TRIES {
        ask(&mut extra, now);
    }
    assert_eq!(state(&extra), Some((true, false)));
    extra.turn(false);
    assert_eq!(state(&extra), Some((false, true)));
    fs::remove_dir_all(&extra.1).unwrap();
    assert_eq!(state(&extra), None);
}

#[test]
fn one_program_answers_all_requests_and_its_questions_reach_the_base() {
    let now = Instant::now();
    let mut extra = lab("while read -r request; do\n\
         echo \"{\\\"ask\\\":$request}\"\n\
         read -r answer\n\
         echo \"{\\\"reply\\\":[$answer,\\\"$HOME\\\"]}\"\ndone");
    let asked = json!({"method":"GET","path":"/path","body":null});
    // The second value shows that the program gets no environment.
    assert_eq!(ask(&mut extra, now), Some(json!([{"asked":asked}, ""])));
    let process = extra.process();
    assert!(alive(process) && ask(&mut extra, now).is_some());
    assert_eq!(extra.process(), process);
    extra.turn(false);
    assert!(!alive(process) && extra.process().is_none());
    extra.turn(true);
    assert!(ask(&mut extra, now).is_some() && extra.process() != process);
    // Without its folder it ends with the next request.
    let last = extra.process();
    fs::remove_dir_all(&extra.1).unwrap();
    assert!(alive(last) && ask(&mut extra, now).is_none() && !alive(last));
}

#[test]
fn what_a_part_has_started_ends_together_with_it() {
    // The helper neither reads nor writes, so nothing else would end it.
    for (rest, off) in [("cat", true), ("read -r next; exit 0", false)] {
        let mut extra = lab(&format!(
            "sleep 60 > /dev/null & read -r request; echo \"{{\\\"reply\\\":$!}}\"; {rest}"
        ));
        let now = Instant::now();
        let reply = ask(&mut extra, now).and_then(|reply| reply.as_u64());
        let helper = reply.and_then(|id| u32::try_from(id).ok());
        assert!(alive(helper), "{rest}");
        match off {
            true => extra.turn(false),
            false => assert_eq!(ask(&mut extra, now), None),
        }
        assert!(extra.process().is_none() && ends(helper), "{rest}");
    }
}

#[test]
fn a_program_that_breaks_the_rules_is_stopped() {
    for script in [
        "exit 0",
        "read -r request; exit 0",
        "echo nonsense; cat",
        "echo '{\"other\":1}'; cat",
        "while read -r line; do echo '{\"ask\":1}'; done",
        "yes no | tr -d '\\n'",
    ] {
        let mut extra = lab(script);
        let reply = ask(&mut extra, Instant::now());
        assert_eq!((reply, extra.process()), (None, None), "{script}");
    }
}

#[test]
fn a_second_answer_is_never_taken_for_the_next_one() {
    for pause in ["0", "0.1"] {
        // The mark appears when the second answer is there.
        let mut extra = lab(&format!(
            "read -r request; echo '{{\"reply\":1}}'\n\
             sleep {pause}; echo '{{\"reply\":2}}'; : > \"$0.mark\"; cat"
        ));
        let (now, mark) = (Instant::now(), extra.1.join("run.mark"));
        assert_eq!(ask(&mut extra, now), Some(json!(1)));
        while !mark.exists() {
            assert!(now.elapsed() < LATE);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((ask(&mut extra, now), extra.process()), (None, None));
        // The program starts anew for the request after that.
        assert_eq!(ask(&mut extra, now), Some(json!(1)));
    }
}

#[test]
fn a_late_program_holds_up_a_request_only_briefly() {
    for script in [
        "exec sleep 60",
        // Each part is in time, but not all of them together.
        "read -r request; sleep 0.45; echo '{\"ask\":1}'\n\
         read -r answer; sleep 0.45; echo '{\"reply\":1}'; cat",
    ] {
        let mut extra = lab(script);
        let began = Instant::now();
        assert_eq!(ask(&mut extra, began), None);
        let waited = began.elapsed();
        assert!(
            waited >= PATIENCE && waited < PATIENCE + LATE,
            "{waited:?} {script}"
        );
    }
}

#[test]
fn a_program_that_never_reads_cannot_block_the_base() {
    let mut extra = lab("while :; do echo '{\"ask\":1}'; sleep 0.01; done");
    let big = json!("x".repeat(60_000));
    let began = Instant::now();
    assert_eq!(
        extra.answer(began, "PUT", "/path", &big, |_| big.clone()),
        None
    );
    assert!(began.elapsed() < PATIENCE + LATE);
}

#[test]
fn after_several_failures_it_rests_and_then_gets_another_try() {
    let now = Instant::now();
    let mut extra = lab("exit 0");
    for _ in 0..TRIES {
        assert!(extra.available(now));
        assert_eq!(ask(&mut extra, now), None);
    }
    assert!(!extra.available(now) && !extra.available(now + PAUSE - Duration::from_secs(1)));
    // One try after the rest. It fails again, so the next rest begins.
    let later = now + PAUSE;
    assert!(extra.available(later));
    assert_eq!(ask(&mut extra, later), None);
    assert!(!extra.available(later) && extra.available(later + PAUSE));
    // The owner does not have to wait.
    extra.turn(true);
    assert!(extra.available(later));
}
