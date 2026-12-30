// SPDX-License-Identifier: GPL-2.0-or-later
//! Only a running standalone trial needs a clock. A new Start never
//! inherits the old clock. The file on the TV's volatile filesystem is
//! a second witness, never a way to restore credit from a previous run.
//! All waiting and all I/O stay off the login and display threads.
use crate::{archive, cover, releases, restart};
use lumo_line::{
    client::Client,
    json::{self, Value},
};
use std::fs::{self, OpenOptions};
use std::io::{Error, Result, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::{self, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);
/// How long the version has to run, and for how much of that with a picture. Short while the
/// only TV with Lumo has its owner beside it. A public release needs longer, see `docs/issues.md`.
const RUN: Duration = Duration::from_secs(10 * 60);
const PICTURE: Duration = Duration::from_secs(2 * 60);
/// The pause after a confirmation that failed.
const RETRY: Duration = Duration::from_secs(3600);
const PERIOD: Duration = Duration::from_secs(5);
const MAX_GAP: Duration = Duration::from_secs(60);
const FILE: &str = "trial-time";

#[derive(Default)]
pub(crate) struct Clock {
    started: bool,
    // Zero means unavailable. The worker publishes minutes remaining plus one.
    minutes: Arc<AtomicU32>,
}

impl Clock {
    pub(crate) fn minutes(&self) -> Option<u32> {
        self.minutes.load(Ordering::Relaxed).checked_sub(1)
    }

    pub(crate) fn start(&mut self, system: &Path, folder: &Path) {
        if self.started {
            return;
        }
        self.started = true;
        let system = system.to_owned();
        let folder = folder.to_owned();
        let minutes = Arc::clone(&self.minutes);
        let _ = std::thread::Builder::new()
            .name("trial".into())
            .spawn(move || {
                monitor(&system, &folder, &minutes);
                minutes.store(0, Ordering::Relaxed);
            });
    }
}

fn unknown() -> Error {
    Error::other("trial evidence unavailable")
}

/// Linux stat field 22 is the process start tick. Base is a child
/// which the same parent can replace, even without a new system boot.
fn start_tick(pid: u32) -> Result<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    stat.rsplit_once(')')
        .and_then(|(_, s)| s.split_whitespace().nth(19))
        .and_then(|n| n.parse().ok())
        .ok_or_else(unknown)
}

#[derive(Clone)]
struct Reading {
    identity: String,
    picture: Duration,
    visible: bool,
}

fn read(base: &Path, release: &Path, start: u32) -> Result<Reading> {
    let lines = Client::open(base, Duration::from_secs(2))?.ask(r#"{"order":"owner-trial-v1"}"#)?;
    let [line, done] = lines.as_slice() else {
        return Err(unknown());
    };
    if done != r#"{"done":"owner-trial-v1"}"# {
        return Err(unknown());
    }
    let fields = json::read(line).ok_or_else(unknown)?;
    let [
        (a, Value::Flag(visible)),
        (b, Value::Number(ms)),
        (c, Value::Number(faults)),
        (d, Value::Number(pid)),
    ] = fields.as_slice()
    else {
        return Err(unknown());
    };
    if a != "visible" || b != "picture_ms" || c != "faults" || d != "base" || *ms < 0 || *faults < 0
    {
        return Err(unknown());
    }
    let base = u32::try_from(*pid).map_err(|_| unknown())?;
    let slot = release
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(unknown)?;
    let ino = fs::metadata(release)?.ino();
    let identity = format!(
        "{slot}:{ino}:{start}:{}:{base}:{}:{faults}",
        start_tick(start)?,
        start_tick(base)?
    );
    Ok(Reading {
        identity,
        picture: Duration::from_millis(*ms as u64),
        visible: *visible,
    })
}

fn matches(folder: &Path, text: &str) -> bool {
    let path = folder.join(FILE);
    let Ok(info) = path.symlink_metadata() else {
        return false;
    };
    info.is_file()
        && info.nlink() == 1
        && info.mode() & 0o7777 == 0o600
        && info.len() == text.len() as u64
        && fs::metadata(folder).is_ok_and(|parent| parent.uid() == info.uid())
        && fs::read(path).is_ok_and(|b| b == text.as_bytes())
}

fn save(folder: &Path, text: &str) -> Result<()> {
    archive::check_folder(folder)?;
    let draft = folder.join("trial-time.new");
    let _ = fs::remove_file(&draft);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft)?;
    file.write_all(text.as_bytes())?;
    fs::rename(draft, folder.join(FILE))
}

struct Count {
    since: Instant,
    last_good: Instant,
    first: Reading,
    last: Duration,
    record: String,
    retry: Option<Instant>,
}

impl Count {
    fn begin(now: Instant, first: Reading) -> Self {
        Self {
            since: now,
            last_good: now,
            last: first.picture,
            first,
            record: String::new(),
            retry: None,
        }
    }

    /// Base accumulates visible time at actual power and Screen Off
    /// transitions, so a short sleep between two samples never counts.
    fn step(&mut self, folder: &Path, now: Instant, s: Reading) -> Result<(u32, bool)> {
        let visible = s.visible;
        if self.first.identity != s.identity
            || self.last > s.picture
            || self.record.is_empty()
            || !matches(folder, &self.record)
        {
            *self = Self::begin(now, s);
        } else {
            self.last = s.picture;
        }
        let age = now.saturating_duration_since(self.since);
        let lit = (self.last - self.first.picture).min(age);
        let left = RUN.saturating_sub(age).max(PICTURE.saturating_sub(lit));
        let due = left.is_zero() && visible && self.retry.is_none_or(|when| now >= when);
        self.record = format!(
            "{} {} {} {}",
            self.first.identity,
            age.as_secs(),
            lit.as_millis(),
            self.last.as_millis()
        );
        save(folder, &self.record)?;
        self.last_good = now;
        if due {
            self.retry = Some(now + RETRY);
        }
        let minutes = left.as_nanos().div_ceil(MINUTE.as_nanos()) as u32;
        Ok((minutes, due))
    }
}

/// A waiting release (Ok(None)) cancels the count. A missed answer
/// only hides the estimate for a short gap. The next live answer must
/// still match the generation, picture counter and private witness.
/// Only a fresh, successfully saved decision may reach the settler.
fn sample<'a>(
    count: &'a mut Option<Count>,
    folder: &Path,
    minutes: &AtomicU32,
    now: Instant,
    answer: Result<Option<Reading>>,
) -> Option<&'a mut Count> {
    if matches!(answer, Ok(None))
        || count
            .as_ref()
            .is_some_and(|c| now.saturating_duration_since(c.last_good) >= MAX_GAP)
    {
        *count = None;
        let _ = fs::remove_file(folder.join(FILE));
    }
    if let Ok(Some(s)) = answer {
        let timer = count.get_or_insert_with(|| Count::begin(now, s.clone()));
        if let Ok((left, due)) = timer.step(folder, now, s) {
            minutes.store(left + 1, Ordering::Relaxed);
            return if due { count.as_mut() } else { None };
        }
        // Writing the private witness failed. Do not reuse that decision.
        *count = None;
    }
    minutes.store(0, Ordering::Relaxed);
    None
}

fn monitor(system: &Path, folder: &Path, minutes: &AtomicU32) {
    let original = system.join(cover::ORIGINAL);
    let running = loop {
        match releases::running(&original, system) {
            Ok(running) => break running,
            Err(_) => std::thread::sleep(PERIOD),
        }
    };
    let mut count: Option<Count> = None;
    loop {
        let answer = match releases::trial(&original, &running) {
            Ok(releases::Trial::End) => break,
            Ok(releases::Trial::Waiting) => Ok(None),
            Ok(releases::Trial::Count) => {
                read(Path::new(restart::BASE), &running, process::id()).map(Some)
            }
            Err(error) => Err(error),
        };
        if let Some(timer) = sample(&mut count, folder, minutes, Instant::now(), answer) {
            // No shared mount changes in this process. Only the usual
            // one-shot settler ever gets a private view of /system.
            let done = Command::new(system.join(super::TOOL))
                .args(["settle", "after-trial", &timer.record])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if done {
                break;
            }
            timer.retry = Some(Instant::now() + RETRY);
        }
        std::thread::sleep(PERIOD);
    }
    let _ = fs::remove_file(folder.join(FILE));
}

/// In the settling child, under the release lock. Re-read the live
/// process generation and require the exact parent's saved decision.
/// A missing or replaced file, even at the last moment, grants nothing.
pub fn verify(root: &Path, release: &Path, record: &str) -> Result<()> {
    let base = root.join(restart::BASE.trim_start_matches('/'));
    let folder = root.join(super::MENU.trim_start_matches('/'));
    archive::check_folder(&folder)?;
    // SAFETY: getppid takes no arguments. If Start died the live parent
    // no longer matches the generation in the record.
    let s = read(&base, release, unsafe { libc::getppid() } as u32)?;
    eligible(&folder, &s, record)
}

fn eligible(folder: &Path, s: &Reading, record: &str) -> Result<()> {
    let mut fields = record.split(' ');
    let valid = fields.next() == Some(&s.identity)
        && fields
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .is_some_and(|age| age >= RUN.as_secs())
        && fields
            .next()
            .and_then(|v| v.parse::<u128>().ok())
            .is_some_and(|lit| lit >= PICTURE.as_millis())
        && fields
            .next()
            .and_then(|v| v.parse::<u128>().ok())
            .is_some_and(|last| last <= s.picture.as_millis())
        && fields.next().is_none();
    if !valid || !s.visible || !matches(folder, record) {
        return Err(unknown());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake(name: &str, picture: Duration, visible: bool) -> Reading {
        Reading {
            identity: name.into(),
            picture,
            visible,
        }
    }
    fn with_file(label: &str, check: impl FnOnce(&Path, Instant)) {
        let folder = std::env::temp_dir().join(format!("trial-{label}-{}", process::id()));
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        check(&folder, Instant::now());
        fs::remove_dir_all(folder).unwrap();
    }

    fn nearly_due(folder: &Path, start: Instant) -> Option<Count> {
        let first = fake("same", Duration::ZERO, true);
        let mut count = Count::begin(start, first.clone());
        count.step(folder, start, first).unwrap();
        let age = RUN - PERIOD;
        assert_eq!(
            count
                .step(folder, start + age, fake("same", PICTURE, true))
                .unwrap(),
            (1, false)
        );
        Some(count)
    }

    #[test]
    fn one_missed_answer_hides_the_estimate_and_cannot_keep_the_trial() {
        with_file("miss", |folder, start| {
            let clock = Clock::default();
            let mut count = nearly_due(folder, start);
            let due = start + RUN;
            clock.minutes.store(2, Ordering::Relaxed);
            assert!(sample(&mut count, folder, &clock.minutes, due, Err(unknown())).is_none());
            assert_eq!(clock.minutes(), None);
            let answer = Ok(Some(fake("same", PICTURE, true)));
            assert!(sample(&mut count, folder, &clock.minutes, due + PERIOD, answer).is_some());
            assert_eq!(clock.minutes(), Some(0));
        });
    }

    #[test]
    fn a_minute_without_a_good_answer_reset_even_at_the_deadline() {
        with_file("gap", |folder, start| {
            let clock = Clock::default();
            let limit = start + RUN - PERIOD + MAX_GAP;
            let answer = || Ok(Some(fake("same", PICTURE, true)));
            for (when, due) in [(limit - Duration::from_millis(1), true), (limit, false)] {
                let mut count = nearly_due(folder, start);
                assert_eq!(
                    sample(&mut count, folder, &clock.minutes, when, answer()).is_some(),
                    due
                );
                assert_eq!(clock.minutes(), Some(if due { 0 } else { 10 }));
            }
            let mut count = nearly_due(folder, start);
            assert!(sample(&mut count, folder, &clock.minutes, limit, Err(unknown())).is_none());
            assert!(count.is_none() && !folder.join(FILE).exists());
            assert_eq!(clock.minutes(), None);
        });
    }

    #[test]
    fn a_short_gap_cannot_hide_a_restart_lost_time_or_a_damaged_witness() {
        with_file("hidden", |folder, start| {
            let clock = Clock::default();
            let due = start + RUN;
            for (who, shown, damage) in [
                ("restarted", PICTURE, false),
                ("same", PICTURE - PERIOD, false),
                ("same", PICTURE, true),
            ] {
                let mut count = nearly_due(folder, start);
                assert!(sample(&mut count, folder, &clock.minutes, due, Err(unknown())).is_none());
                if damage {
                    let text = &count.as_ref().unwrap().record;
                    save(folder, &"x".repeat(text.len())).unwrap();
                }
                let answer = Ok(Some(fake(who, shown, true)));
                assert!(sample(&mut count, folder, &clock.minutes, due + PERIOD, answer).is_none());
                assert_eq!(clock.minutes(), Some(10));
            }
        });
    }

    #[test]
    fn withdrawing_a_waiting_update_starts_a_new_count() {
        with_file("waiting", |folder, start| {
            let clock = Clock::default();
            let due = start + RUN;
            let mut count = nearly_due(folder, start);
            assert!(sample(&mut count, folder, &clock.minutes, due, Ok(None)).is_none());
            assert!(count.is_none() && !folder.join(FILE).exists());
            assert_eq!(clock.minutes(), None);
            let answer = Ok(Some(fake("same", PICTURE, true)));
            assert!(sample(&mut count, folder, &clock.minutes, due + PERIOD, answer).is_none());
            assert_eq!(clock.minutes(), Some(10));
            assert_eq!(count.unwrap().since, due + PERIOD);
        });
    }

    #[test]
    fn the_time_includes_sleep_but_needs_two_minutes_of_picture_and_a_fresh_awake_answer() {
        with_file("sleep", |folder, start| {
            let mut count = Count::begin(start, fake("same", PICTURE, true));
            let mut tick = |age, lit, on| {
                count
                    .step(folder, start + age, fake("same", PICTURE + lit, on))
                    .unwrap()
            };
            assert_eq!(tick(Duration::ZERO, Duration::ZERO, true), (10, false));
            let half = PICTURE / 2;
            assert_eq!(tick(half, half, false), (9, false));
            assert_eq!(tick(RUN, half, false), (1, false));
            assert_eq!(tick(RUN, half, true), (1, false));
            assert_eq!(tick(RUN + half, PICTURE, false), (0, false));
            assert_eq!(tick(RUN + half, PICTURE, true), (0, true));
            // Treat a failed attempt as pending for the entire next RETRY.
            assert!(!tick(RUN + half + RETRY - Duration::from_millis(1), PICTURE, true).1);
            assert!(tick(RUN + half + RETRY, PICTURE, true).1);
            let receipt = &count.record;
            let now = fake("same", 2 * PICTURE, true);
            assert!(eligible(folder, &now, receipt).is_ok());
            for stale in [
                fake("new", 2 * PICTURE, true),
                fake("same", PICTURE, true),
                fake("same", 2 * PICTURE, false),
            ] {
                assert!(eligible(folder, &stale, receipt).is_err());
            }
            fs::remove_file(folder.join(FILE)).unwrap();
            assert!(eligible(folder, &now, receipt).is_err());
        });
    }

    #[test]
    fn none_of_the_three_processes_can_inherit_credit() {
        with_file("changed", |folder, start| {
            let first = fake("one", Duration::ZERO, true);
            let mut count = Count::begin(start, first.clone());
            count.step(folder, start, first).unwrap();
            let one = Duration::from_secs(1);
            for (n, current) in ["one", "base", "phone", "start"].iter().enumerate() {
                let when = start + n as u32 * RUN;
                assert!(
                    !count
                        .step(folder, when + RUN - one, fake(current, RUN, true))
                        .unwrap()
                        .1
                );
                if n == 3 {
                    break;
                }
                let next = ["base", "phone", "start"][n];
                assert_eq!(
                    count
                        .step(folder, when + RUN, fake(next, RUN, true))
                        .unwrap(),
                    (10, false)
                );
            }
            let s = fake("start", 2 * RUN, true);
            assert!(count.step(folder, start + 4 * RUN, s.clone()).unwrap().1);
            // A newly started login begins with a fresh in-memory witness.
            let mut new = Count::begin(start + 4 * RUN, s.clone());
            assert_eq!(new.step(folder, start + 4 * RUN, s).unwrap(), (10, false));
        });
    }

    #[test]
    fn files_are_witnesses_never_a_source_of_credit() {
        with_file("file", |folder, start| {
            let path = folder.join(FILE);
            for (n, damage) in ["missing", "truncated", "foreign", "public", "link"]
                .iter()
                .enumerate()
            {
                let s = fake("ours", Duration::ZERO, true);
                let mut count = Count::begin(start, s.clone());
                count.step(folder, start, s).unwrap();
                match *damage {
                    "missing" => fs::remove_file(&path).unwrap(),
                    "truncated" => fs::write(&path, "x").unwrap(),
                    "foreign" => save(folder, "other 600 120000 120000").unwrap(),
                    "public" => {
                        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap()
                    }
                    _ => fs::hard_link(&path, folder.join("other")).unwrap(),
                }
                let late = fake("ours", RUN, true);
                assert_eq!(
                    count.step(folder, start + RUN, late.clone()).unwrap(),
                    (10, false),
                    "{n}"
                );
                assert!(eligible(folder, &late, &count.record).is_err());
                assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
            }
        });
    }

    #[test]
    fn monotonic_deadline_is_inclusive_and_restarts_on_decreasing_evidence() {
        with_file("whole", |folder, start| {
            let s = fake("same", Duration::ZERO, true);
            let mut c = Count::begin(start, s.clone());
            c.step(folder, start, s.clone()).unwrap();
            let full = fake("same", RUN, true);
            assert_eq!(
                c.step(folder, start + RUN - Duration::from_millis(1), full.clone())
                    .unwrap(),
                (1, false)
            );
            assert!(c.step(folder, start + RUN, full).unwrap().1);
            assert_eq!(
                c.step(folder, start + RUN + PICTURE, s).unwrap(),
                (10, false)
            );
        });
    }

    #[test]
    fn the_settler_checks_another_live_answer_from_the_same_boot_and_services() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixListener;
        with_file("owner", |root, start| {
            let base = root.join(restart::BASE.trim_start_matches('/'));
            let menu = root.join(super::super::MENU.trim_start_matches('/'));
            fs::create_dir_all(&base).unwrap();
            fs::create_dir(&menu).unwrap();
            let listener = UnixListener::bind(lumo_line::server::socket(&base)).unwrap();
            let serve = std::thread::spawn(move || {
                for (visible, ms, faults) in [
                    (true, 0, 0),
                    (true, 120_001, 0),
                    (true, 120_002, 0),
                    (false, 120_003, 0),
                    (true, 120_004, 1),
                ] {
                    let (mut client, _) = listener.accept().unwrap();
                    let mut request = String::new();
                    BufReader::new(&client).read_line(&mut request).unwrap();
                    assert_eq!(request.trim_end(), r#"{"order":"owner-trial-v1"}"#);
                    writeln!(
                        client,
                        r#"{{"visible":{visible},"picture_ms":{ms},"faults":{faults},"base":{}}}"#,
                        process::id()
                    )
                    .unwrap();
                    writeln!(client, r#"{{"done":"owner-trial-v1"}}"#).unwrap();
                }
            });
            // SAFETY: As in verify, only the PID of this process's parent.
            let login = unsafe { libc::getppid() } as u32;
            let first = read(&base, root, login).unwrap();
            let mut counter = Count::begin(start, first.clone());
            assert!(!counter.step(&menu, start, first).unwrap().1);
            let last = read(&base, root, login).unwrap();
            assert!(counter.step(&menu, start + RUN, last).unwrap().1);
            assert!(verify(root, root, &counter.record).is_ok());
            assert!(verify(root, root, &counter.record).is_err());
            assert!(verify(root, root, &counter.record).is_err());
            serve.join().unwrap();
        });
    }
}
