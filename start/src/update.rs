// SPDX-License-Identifier: GPL-2.0-or-later
//! The page in the menu of the TV that brings a new version of Lumo from a USB drive.
//!
//! It is for a TV that has nothing but Lumo, see `releases`. `lumo-base` asks for the page and says what
//! somebody has chosen, see `lumo_line::page`. `login::serve` carries both to `Update`, because that
//! service is root already and no network reaches it.
//!
//! `Update` does no work itself. Each `Task` is a program of its own, so the login goes on whatever
//! happens there. `lumo-update` reads the drive and checks the owner's signature. The others are commands
//! of `lumo-start`.
//!
//! A person chooses when to install and restart. Keeping the running trial is possible manually
//! after the first minute, or automatically after ten minutes with two of picture evidence.
pub mod automatic;
use crate::cover::ORIGINAL;
use crate::releases;
use lumo_line::page::{Choice, Order, Page, Row, Value, go};
use std::fs;
use std::io::{Read, Result};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// The folder with the socket for the menu.
pub const MENU: &str = "/tmp/lumo-update";
/// In a release of Lumo.
const PROGRAM: &str = "bin/lumo-update";
const TOOL: &str = "bin/lumo-start";
/// The kernel's list of drives. USB drives are the only ones with `KIND`.
const DRIVES: &str = "/sys/class/block";
const KIND: &str = "sd";
/// How long a new release has to run before anybody can keep it, in seconds since the kernel has
/// started. The power controller restarts a TV whose `lumo-base` does not work after about 42.
pub const PROOF: u64 = 60;
/// In bytes. More of what a program says is cut.
const LONGEST: u64 = 400;

const INSTALL: &str = "install";
const RESTART: &str = "restart";
const DISCARD: &str = "discard";
const KEEP: &str = "keep";
const REMOVE_PLAYER: &str = "remove_player";

/// Whether this TV can bring itself up to date. `system` is where the system partition usually is.
pub fn is_there(system: &Path) -> bool {
    releases::is_alone(system) && system.join(PROGRAM).is_file()
}

/// Whether the release that runs is a new one that nobody has kept yet.
pub fn is_trial(system: &Path) -> bool {
    let original = system.join(ORIGINAL);
    !releases::running(&original, system)
        .is_ok_and(|running| releases::is_kept(&original, &running))
}

/// Something that takes a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    Install,
    Restart,
    /// Delete the version that waits.
    Discard,
    /// Delete the former version.
    Keep,
    RemovePlayer,
}

impl Task {
    /// The program with its words, in a release of Lumo.
    fn command(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Install => (PROGRAM, &[]),
            Self::Restart => (TOOL, &["restart"]),
            // It keeps the version that runs and deletes all others.
            Self::Discard | Self::Keep => (TOOL, &["settle"]),
            Self::RemovePlayer => (TOOL, &["settle", "remove-player"]),
        }
    }

    /// What the page says meanwhile.
    fn text(self) -> &'static str {
        match self {
            Self::Install => "Reading Drive",
            Self::Restart => "Restarting",
            Self::Discard => "Deleting",
            Self::Keep | Self::RemovePlayer => "Deleting Former",
        }
    }
}

/// How far the TV is.
#[derive(Debug, PartialEq, Eq)]
enum Stage {
    /// It has one version.
    Settled,
    /// This one starts next, a single time.
    Waits(String),
    /// The version that runs is new, and the TV still has the former one. In seconds, how long nobody
    /// can keep it yet.
    Trial(u64),
    Busy(Task),
}

/// What the page depends on.
struct State {
    version: String,
    stage: Stage,
    has_drive: bool,
    removes_player: bool,
    /// Rounded up. Zero means the time has elapsed but the checks still need to pass.
    minutes: Option<u32>,
    /// Why the last task has changed nothing, or nothing.
    fault: String,
}

pub struct Update<'a> {
    pub(crate) clock: automatic::Clock,
    /// The release that runs.
    release: PathBuf,
    /// Where the system partition is while Lumo runs.
    original: PathBuf,
    work: Option<(Task, Child)>,
    fault: String,
    note: &'a dyn Fn(&str),
}

impl<'a> Update<'a> {
    pub fn new(system: &Path, note: &'a dyn Fn(&str)) -> Self {
        Self {
            clock: automatic::Clock::default(),
            release: system.into(),
            original: system.join(ORIGINAL),
            work: None,
            fault: String::new(),
            note,
        }
    }

    /// Take in the end of a task.
    pub fn follow(&mut self) {
        let Some((task, child)) = &mut self.work else {
            return;
        };
        let (task, done) = match child.try_wait() {
            Ok(None) => return,
            Ok(Some(status)) => (*task, status.success()),
            Err(_) => (*task, false),
        };
        let mut words = String::new();
        if let Some(said) = child.stderr.take() {
            let _ = said.take(LONGEST).read_to_string(&mut words);
        }
        self.work = None;
        let words = words.trim().trim_start_matches("lumo-start: ");
        self.fault = match done {
            true => String::new(),
            false => sentence(words),
        };
        (self.note)(&match done {
            true => format!("update: {task:?} is done"),
            false => format!("update: {task:?} has failed: {words}"),
        });
    }

    fn state(&self) -> State {
        let named = |release: &Path| releases::version(release).unwrap_or_else(|| "unknown".into());
        let stage = match (&self.work, releases::next(&self.original)) {
            (Some((task, _)), _) => Stage::Busy(*task),
            (None, _) if is_trial(&self.release) => Stage::Trial(PROOF.saturating_sub(uptime())),
            (None, Some(next)) => Stage::Waits(named(&next)),
            (None, None) => Stage::Settled,
        };
        let removes_player = match stage {
            Stage::Trial(_) => releases::removes_player(&self.original, &self.release),
            Stage::Waits(_) => releases::next(&self.original).map_or(Ok(false), |next| {
                releases::removes_player(&self.original, &next)
            }),
            _ => Ok(false),
        };
        // This is a preview. The starter verifies both programs again
        // when accepting an update and refuses any ambiguous change.
        State {
            minutes: self.clock.minutes(),
            removes_player: removes_player.unwrap_or(false),
            version: named(&self.release),
            stage,
            has_drive: has_drive(Path::new(DRIVES)),
            fault: self.fault.clone(),
        }
    }

    /// Answer a line of the menu.
    pub fn answer(&mut self, line: &str) -> Vec<String> {
        let Some(order) = Order::read(line) else {
            return vec!["{\"failed\":\"\",\"why\":\"no such order\"}".into()];
        };
        self.follow();
        let state = self.state();
        let outcome = match &order {
            Order::Page(id) if id.is_empty() => Ok(page(&state).lines(id)),
            Order::Page(_) => Err("There is no such page any more."),
            Order::Choose { row, choice, .. } => {
                choose(&state, row, choice).and_then(|task| self.begin(task))
            }
        };
        order.answer(outcome)
    }

    fn begin(&mut self, task: Task) -> std::result::Result<Vec<String>, &'static str> {
        self.fault.clear();
        match self.start(task) {
            Ok(child) => {
                self.work = Some((task, child));
                Ok(vec![go("")])
            }
            Err(error) => {
                (self.note)(&format!("update: {task:?} does not start: {error}"));
                Err("The TV cannot do that now.")
            }
        }
    }

    fn start(&self, task: Task) -> Result<Child> {
        let (program, words) = task.command();
        Command::new(self.release.join(program))
            .args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
    }
}

/// The subtitle has one line. The full explanation fits below the selected row.
fn trial_text(state: &State) -> (String, String) {
    if state.removes_player {
        return (
            "Player removal needs approval".into(),
            "Only you can confirm. This deletes Player and all its saved sign-ins.".into(),
        );
    }
    match state.minutes {
        Some(0) => (
            "On trial · waiting for checks".into(),
            "The TV will keep this version when its checks pass.".into(),
        ),
        Some(minutes) => {
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            (
                format!("On trial · about {minutes} min left"),
                format!(
                    "On trial, kept automatically in about {minutes} {unit}. Confirming deletes the old version."
                ),
            )
        }
        None => (
            "On trial".into(),
            "The TV cannot estimate the remaining trial time.".into(),
        ),
    }
}

fn page(state: &State) -> Page {
    let fact = |id, title, text: &str| Row::new(id, title, Value::Fact(text.into()));
    let action = |id, title| Row::new(id, title, Value::Action);
    let mut rows = vec![fact("version", "Version", &state.version)];
    let mut about = String::new();
    match &state.stage {
        Stage::Settled => {
            let mut install = action(INSTALL, "Install From USB").with_help(
                "Takes a version of Lumo TV that you have signed. The present one goes on until you \
                 restart the TV.",
            );
            if !state.has_drive {
                install.obstacle = "Put a USB drive with lumo-restore.bin into the TV.".into();
            }
            rows.push(install);
        }
        Stage::Waits(next) => rows.extend([
            fact("next", "New Version", next),
            action(RESTART, "Restart Now").with_help(if state.removes_player {
                "Try without Lumo Player. Keeping this version deletes Player and all its saved sign-ins."
            } else {
                "Starts the new version once. If it does not work, the next start has the present one again."
            }),
            action(DISCARD, "Discard").with_help("Deletes the new version. The present one stays."),
        ]),
        Stage::Trial(left) => {
            (about, rows[0].help) = trial_text(state);
            // A stale press on an ordinary confirmation must never approve removal.
            let mut keep = if state.removes_player {
                action(REMOVE_PLAYER, "Confirm Now").with_help(
                    "Deletes the old version, Player and all its saved sign-ins. Go Back keeps them.",
                )
            } else {
                // Software Update opens on the second row. Keep the estimate
                // visible there as well as under Version.
                let help = if matches!(state.minutes, Some(1..)) {
                    rows[0].help.as_str()
                } else {
                    "Deletes the former version. Do this if everything works."
                };
                action(KEEP, "Confirm Now").with_help(help)
            };
            if *left > 0 {
                keep.obstacle = "The new version has to run for a minute first.".into();
            }
            rows.extend([
                keep,
                action(RESTART, "Go Back").with_help("Restarts the TV with the previous version."),
            ]);
        }
        Stage::Busy(task) => rows.push(
            fact("busy", "Please Wait", task.text()).with_help("Leave the drive in and the TV on."),
        ),
    }
    if !state.fault.is_empty() {
        rows.push(fact("fault", "It Did Not Work", "").with_help(&state.fault));
    }
    Page {
        title: "Software Update".into(),
        about,
        summary: match &state.stage {
            // The page names the version. In the row that opens it, the digits of one take so much room
            // that the title gets smaller letters than the rows around it.
            Stage::Settled => String::new(),
            Stage::Waits(_) => "Ready to restart".into(),
            Stage::Trial(_) => "On trial".into(),
            Stage::Busy(_) => "Working".into(),
        },
        rows,
    }
}

/// What follows from a choice. The TV can be somewhere else by now than the page that somebody saw.
fn choose(state: &State, row: &str, choice: &Choice) -> std::result::Result<Task, &'static str> {
    match (&state.stage, row, choice) {
        (Stage::Busy(_), ..) => Err("Something else is still going on."),
        (Stage::Settled, INSTALL, Choice::Action) => Ok(Task::Install),
        (Stage::Waits(_), RESTART, Choice::Action) => Ok(Task::Restart),
        (Stage::Waits(_), DISCARD, Choice::Action) => Ok(Task::Discard),
        (Stage::Trial(0), KEEP, Choice::Action) if !state.removes_player => Ok(Task::Keep),
        (Stage::Trial(0), REMOVE_PLAYER, Choice::Action) if state.removes_player => {
            Ok(Task::RemovePlayer)
        }
        (Stage::Trial(_), RESTART, Choice::Action) => Ok(Task::Restart),
        _ => Err("This is not possible any more."),
    }
}

/// What a program has said, for a person.
fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), letters.as_str()),
        None => "The TV does not say why.".into(),
    }
}

fn has_drive(list: &Path) -> bool {
    let is_drive = |name: &str| name.starts_with(KIND);
    let mut drives = fs::read_dir(list).into_iter().flatten().flatten();
    drives.any(|drive| drive.file_name().to_str().is_some_and(is_drive))
}

/// In seconds. Without an answer the TV has just started.
fn uptime() -> u64 {
    let text = fs::read_to_string("/proc/uptime").unwrap_or_default();
    let seconds = text.split('.').next().and_then(|text| text.parse().ok());
    seconds.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::language::faults;

    fn state(stage: Stage) -> State {
        State {
            version: "0123456789ab".into(),
            stage,
            has_drive: true,
            removes_player: false,
            minutes: None,
            fault: String::new(),
        }
    }

    /// The rows as the menu gets them: the title, and whether something can be done there.
    fn rows(state: &State) -> Vec<(String, bool)> {
        let page = Page::read(&page(state).lines(""), "").unwrap();
        assert_eq!(page.summary.is_empty(), state.stage == Stage::Settled);
        let versions = ["0123456789ab", "ba9876543210"];
        let faults = faults(&page, &versions);
        assert!(faults.is_empty(), "{}", faults.join("\n"));
        // The menu has no more room, in letters.
        for row in &page.rows {
            if let Value::Fact(text) = &row.value {
                assert!(row.title.len() + text.len() <= 28, "{} {text}", row.title);
            }
            assert!(
                row.help.len().max(row.obstacle.len()) <= 130,
                "{}",
                row.help
            );
        }
        let can = |row: &Row| row.value == Value::Action && row.obstacle.is_empty();
        let row = |row: Row| (row.title.clone(), can(&row));
        page.rows.into_iter().map(row).collect()
    }

    fn act(state: &State, row: &str) -> Option<Task> {
        choose(state, row, &Choice::Action).ok()
    }

    #[test]
    fn a_version_can_only_come_from_a_drive() {
        let mut state = state(Stage::Settled);
        let install = |can| ("Install From USB".to_owned(), can);
        assert_eq!(rows(&state)[1], install(true));
        assert_eq!(act(&state, INSTALL), Some(Task::Install));
        for row in [RESTART, DISCARD, KEEP, "version"] {
            assert_eq!(act(&state, row), None, "{row}");
        }
        state.has_drive = false;
        assert_eq!(rows(&state)[1], install(false));
    }

    #[test]
    fn a_version_that_waits_can_start_or_go() {
        let state = state(Stage::Waits("ba9876543210".into()));
        let titles: Vec<_> = rows(&state).into_iter().map(|(title, _)| title).collect();
        assert_eq!(titles, ["Version", "New Version", "Restart Now", "Discard"]);
        assert_eq!(act(&state, RESTART), Some(Task::Restart));
        assert_eq!(act(&state, DISCARD), Some(Task::Discard));
        assert_eq!((act(&state, INSTALL), act(&state, KEEP)), (None, None));
    }

    #[test]
    fn a_new_version_has_to_run_before_it_stays() {
        let early = state(Stage::Trial(1));
        assert_eq!(rows(&early)[1], ("Confirm Now".into(), false));
        assert_eq!(act(&early, KEEP), None);
        assert_eq!(act(&early, RESTART), Some(Task::Restart));
        let later = state(Stage::Trial(0));
        assert_eq!(rows(&later)[1], ("Confirm Now".into(), true));
        assert_eq!(act(&later, KEEP), Some(Task::Keep));
        assert_eq!(act(&later, DISCARD), None);
    }

    #[test]
    fn the_trial_estimate_includes_the_last_minute_and_waits_for_the_final_checks() {
        let mut trial = state(Stage::Trial(0));
        for minutes in 1..=10 {
            trial.minutes = Some(minutes);
            let view = page(&trial);
            assert_eq!(view.about, format!("On trial · about {minutes} min left"));
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            assert_eq!(
                view.rows[0].help,
                format!(
                    "On trial, kept automatically in about {minutes} {unit}. Confirming deletes the old version."
                )
            );
            assert_eq!(view.rows[1].help, view.rows[0].help);
            assert_eq!(rows(&trial)[1], ("Confirm Now".into(), true));
        }
        for (minutes, expected) in [
            (Some(0), "On trial · waiting for checks"),
            (None, "On trial"),
        ] {
            trial.minutes = minutes;
            assert_eq!(page(&trial).about, expected);
            assert_eq!(rows(&trial)[1], ("Confirm Now".into(), true));
        }
        trial.stage = Stage::Settled;
        trial.minutes = Some(10);
        assert!(page(&trial).about.is_empty());
        assert!(page(&trial).rows[0].help.is_empty());
    }

    #[test]
    fn player_removal_cannot_use_an_ordinary_keep_or_a_stale_action() {
        let mut test = state(Stage::Trial(0));
        assert!(act(&test, REMOVE_PLAYER).is_none());
        test.removes_player = true;
        assert!(act(&test, KEEP).is_none());
        for minutes in [None, Some(0), Some(10)] {
            test.minutes = minutes;
            let view = page(&test);
            assert_eq!(view.about, "Player removal needs approval");
            assert!(view.rows[0].help.contains("Only you can confirm"));
            assert_eq!(view.rows[1].id, REMOVE_PLAYER);
            assert!(view.rows[1].help.contains("all its saved sign-ins"));
            assert_eq!(rows(&test)[1], ("Confirm Now".into(), true));
        }
        assert_eq!(act(&test, REMOVE_PLAYER), Some(Task::RemovePlayer));
        assert_eq!(
            Task::RemovePlayer.command(),
            (TOOL, &["settle", "remove-player"][..])
        );
        assert_eq!(act(&test, RESTART), Some(Task::Restart));
        test.stage = Stage::Trial(1);
        assert!(act(&test, REMOVE_PLAYER).is_none());
        test.stage = Stage::Waits("ba9876543210".into());
        assert!(act(&test, REMOVE_PLAYER).is_none());
        assert!(rows(&test).contains(&("Restart Now".into(), true)));
        assert!(
            page(&test)
                .rows
                .iter()
                .any(|r| r.help.contains("all its saved sign-ins"))
        );
    }

    #[test]
    fn nothing_begins_while_something_goes_on() {
        for task in [
            Task::Install,
            Task::Restart,
            Task::Discard,
            Task::Keep,
            Task::RemovePlayer,
        ] {
            let state = state(Stage::Busy(task));
            for row in [INSTALL, RESTART, DISCARD, KEEP] {
                assert_eq!(act(&state, row), None, "{row}");
            }
            assert!(rows(&state).iter().all(|(_, can)| !can));
        }
    }

    #[test]
    fn a_fault_is_a_sentence_on_the_page() {
        let mut state = state(Stage::Settled);
        state.fault = sentence("the drive has no lumo-restore.bin");
        assert_eq!(state.fault, "The drive has no lumo-restore.bin.");
        let page = page(&state);
        let last = page.rows.last().unwrap();
        assert_eq!(last.help, state.fault);
        assert!(!sentence("").is_empty());
    }

    #[test]
    fn the_answer_of_a_program_comes_onto_the_page() {
        let said = std::cell::RefCell::new(Vec::new());
        let note = |text: &str| said.borrow_mut().push(text.to_owned());
        let mut update = Update::new(Path::new("/nowhere"), &note);
        // No program is there.
        let lines = update.answer("{\"order\":\"choose\",\"page\":\"\",\"row\":\"restart\"}");
        assert!(lines.last().unwrap().contains("cannot do that now"));
        let mut command = Command::new("sh");
        command.args(["-c", "echo 'lumo-start: no room' >&2; exit 1"]);
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        child.wait().unwrap();
        update.work = Some((Task::Install, child));
        let lines = update.answer("{\"order\":\"page\",\"page\":\"\"}");
        assert!(
            lines.iter().any(|line| line.contains("No room.")),
            "{lines:?}"
        );
        assert!(update.work.is_none());
        assert_eq!(said.borrow().len(), 2);
    }
}
