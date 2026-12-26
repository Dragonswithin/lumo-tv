// SPDX-License-Identifier: GPL-2.0-or-later
//! The other programs of Lumo TV, which the TV can do without.
//!
//! Each of them is a program of its own, so that a fault in it leaves the picture, the
//! sound and the keys alone. A person can turn it off, and it can be missing altogether.
//! It keeps what it has to remember in one folder of its own, so a `reset` knows what to
//! delete.
//!
//! A thread for each program starts it, writes what it says into the log, and starts it
//! again if it ends. One that ends again and again gets fewer and fewer tries. All of them
//! end together with this program, and the kernel takes them first if the memory runs out.
use crate::input::Input;
use crate::note;
use crate::settings::cast::GOOGLE_TERMS;
use crate::settings::general::{NETWORK, PHONE_CONTROL};
use crate::settings::{Setting, Settings};
use lumo_line::mailbox::{Mailbox, Slot, mailbox};
use lumo_line::wait;
use std::io::{Read, Result};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Program {
    path: &'static str,
    /// A file without which it is of no use. It is there only if somebody has installed that extra.
    /// For most programs it is the program itself.
    needs_file: &'static str,
    /// The folder with its socket.
    folder: &'static str,
    /// The folder with everything that it remembers.
    settings: &'static str,
    switch: &'static Setting,
    /// One more switch that it cannot do without.
    needs: &'static Setting,
}

const PROGRAMS: [Program; 3] = [
    Program {
        path: "/system/bin/lumo-net",
        needs_file: "/system/bin/lumo-net",
        folder: "/tmp/lumo-net",
        settings: "/data/lumo-net",
        switch: &NETWORK,
        needs: &NETWORK,
    },
    Program {
        path: "/system/bin/lumo-phone",
        needs_file: "/system/bin/lumo-phone",
        folder: "/tmp/lumo-phone",
        settings: "/data/lumo-phone",
        switch: &PHONE_CONTROL,
        needs: &NETWORK,
    },
    Program {
        path: "/system/bin/lumo-cast",
        // Google's receiver itself, which is not part of Lumo. `lumo-cast` opens it.
        needs_file: "/data/lumo-extras/cast.img",
        folder: "/tmp/lumo-cast",
        settings: "/data/lumo-cast",
        switch: &GOOGLE_TERMS,
        needs: &NETWORK,
    },
];

/// How long a program has for its end once it has to go.
const PATIENCE: Duration = Duration::from_secs(3);
/// The pause before another start. It doubles each time, unless the program ran for
/// `STEADY` in between.
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
const STEADY: Duration = Duration::from_secs(60);
/// Longer lines are cut, in bytes.
const LONGEST_LINE: usize = 200;
/// From -1000 to 1000: how early the kernel ends a program if there is no more memory.
const TAKE_FIRST: &str = "500";

/// The folders with what the programs remember. A program that is off or missing has left its
/// own there, too.
pub fn settings() -> [&'static Path; PROGRAMS.len()] {
    PROGRAMS.map(|program| Path::new(program.settings))
}

/// All programs that are there.
#[derive(Default)]
pub struct Parts(Vec<Part>);

/// One program, in the hands of its thread.
struct Part {
    program: &'static Program,
    wanted: bool,
    reins: Reins,
}

/// What the thread of a program shares with everybody else.
struct Reins {
    /// Takes the wishes for the program: whether it has to run.
    wishes: Slot<bool>,
    /// Whether it runs now.
    runs: Arc<AtomicBool>,
}

impl Parts {
    /// Start the programs that a person wants.
    pub fn start(settings: &Settings) -> Self {
        let there = PROGRAMS.iter().filter(|program| {
            [program.path, program.needs_file]
                .iter()
                .all(|file| Path::new(file).exists())
        });
        let parts = there.filter_map(|program| {
            let wanted = program.is_wanted(settings);
            let mut command = Command::new(program.path);
            command.arg(format!("settings={}", program.settings));
            match Keeper::start(command, wanted) {
                Ok(reins) => Some(Part {
                    program,
                    wanted,
                    reins,
                }),
                Err(error) => {
                    note!("{}: {error}", program.path);
                    None
                }
            }
        });
        Self(parts.collect())
    }

    /// The switches of the programs.
    pub fn switches(&self) -> Vec<&'static Setting> {
        self.0.iter().map(|part| part.program.switch).collect()
    }

    /// The switches again, each with the folder where its program can be asked for its
    /// pages of the menu.
    pub fn folders(&self) -> Vec<(&'static Setting, PathBuf)> {
        let part = |part: &Part| (part.program.switch, part.program.folder.into());
        self.0.iter().map(part).collect()
    }

    /// Start and end programs after a change of the settings.
    pub fn follow(&mut self, settings: &Settings) {
        for part in &mut self.0 {
            part.want(part.program.is_wanted(settings));
        }
    }

    /// Ask all of them to end, because the TV goes to standby or starts again.
    pub fn end(&mut self) {
        self.0.iter_mut().for_each(|part| part.want(false));
    }

    /// Wait for the end of all of them, but not longer than each of them has for it.
    pub fn wait(&self) {
        let late = Instant::now() + PATIENCE;
        let runs = |part: &Part| part.reins.runs.load(Ordering::Relaxed);
        while self.0.iter().any(runs) && Instant::now() < late {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Program {
    fn is_wanted(&self, settings: &Settings) -> bool {
        let on = |setting| settings.value(setting, Input::ALL[0]) != 0;
        on(self.switch) && on(self.needs)
    }
}

impl Part {
    fn want(&mut self, wanted: bool) {
        if self.wanted != wanted {
            self.wanted = wanted;
            self.reins.wishes.put(wanted);
        }
    }
}

/// The thread that takes care of one program. The kernel ends the program together with
/// this thread, so it stays for as long as the TV is on.
struct Keeper {
    name: String,
    command: Command,
    wishes: Mailbox<bool>,
    wanted: bool,
    runs: Arc<AtomicBool>,
}

impl Keeper {
    fn start(mut command: Command, wanted: bool) -> Result<Reins> {
        let name = Path::new(command.get_program()).file_name();
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        command.stdin(Stdio::null()).stdout(Stdio::null());
        command.stderr(Stdio::piped());
        // SAFETY: The new process only asks the kernel for something and uses no memory.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let (slot, wishes) = mailbox()?;
        let runs = Arc::new(AtomicBool::new(false));
        let mut keeper = Self {
            name,
            command,
            wishes,
            wanted,
            runs: runs.clone(),
        };
        let thread = std::thread::Builder::new().name("part".into());
        thread.spawn(move || keeper.keep())?;
        Ok(Reins { wishes: slot, runs })
    }

    fn keep(&mut self) {
        let mut pause = FIRST_PAUSE;
        loop {
            while !self.wanted {
                self.listen(Duration::MAX);
                pause = FIRST_PAUSE;
            }
            let start = Instant::now();
            self.runs.store(true, Ordering::Relaxed);
            let end = self.run().unwrap_or_else(|error| error.to_string());
            self.runs.store(false, Ordering::Relaxed);
            if !self.wanted {
                note!("{} is off", self.name);
                continue;
            }
            if start.elapsed() >= STEADY {
                pause = FIRST_PAUSE;
            }
            let seconds = pause.as_secs();
            note!("{} ended with {end}, again in {seconds} s", self.name);
            let again = Instant::now() + pause;
            while self.wanted && Instant::now() < again {
                self.listen(again.saturating_duration_since(Instant::now()));
            }
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    /// Wait for another wish.
    fn listen(&mut self, time: Duration) {
        let _ = wait(&[self.wishes.as_fd()], time);
        while let Some(wanted) = self.wishes.take() {
            self.wanted = wanted;
        }
    }

    /// Start the program and stay with it until its end. The answer says how it ended.
    fn run(&mut self) -> Result<String> {
        let mut child = self.command.spawn()?;
        let _ = std::fs::write(format!("/proc/{}/oom_score_adj", child.id()), TAKE_FIRST);
        if let Some(words) = child.stderr.take() {
            self.follow(&child, words);
        }
        // It says nothing more, so it has ended or has to.
        let late = Instant::now() + PATIENCE;
        while child.try_wait()?.is_none() && Instant::now() < late {
            std::thread::sleep(Duration::from_millis(20));
        }
        child.kill()?;
        Ok(child.wait()?.to_string())
    }

    /// Write what the program says into the log until it stops to speak. Ask it to end in
    /// between if nobody wants it any more.
    fn follow(&mut self, child: &Child, mut words: ChildStderr) {
        let mut text = Vec::new();
        let mut buffer = [0; 1024];
        let mut late: Option<Instant> = None;
        loop {
            let left = late.map_or(Duration::MAX, |late| {
                late.saturating_duration_since(Instant::now())
            });
            let ready = wait(&[words.as_fd(), self.wishes.as_fd()], left);
            if ready.is_ok_and(|ready| ready[0]) {
                match words.read(&mut buffer) {
                    Ok(length @ 1..) => text.extend(&buffer[..length]),
                    _ => return,
                }
                self.write_lines(&mut text);
            }
            self.listen(Duration::ZERO);
            match late {
                None if !self.wanted => {
                    late = Some(Instant::now() + PATIENCE);
                    // SAFETY: Nobody has waited for the program yet, so the number is still
                    // its own.
                    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
                }
                Some(late) if late <= Instant::now() => return,
                _ => {}
            }
        }
    }

    /// Write the whole lines at the beginning of `text` into the log.
    fn write_lines(&self, text: &mut Vec<u8>) {
        while let Some(end) = text.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = text.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line[..end.min(LONGEST_LINE)]);
            note!("{}: {line}", self.name);
        }
        if text.len() > LONGEST_LINE {
            text.push(b'\n');
            self.write_lines(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A shell script as the program, which writes into a file of its own.
    struct Trial {
        file: PathBuf,
        parts: Parts,
    }

    impl Trial {
        fn new(name: &str, script: &str, wanted: bool) -> Self {
            let file = format!("lumo-base-part-{name}-{}", std::process::id());
            let file = std::env::temp_dir().join(file);
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script, "part"]).arg(&file);
            let part = Part {
                program: &PROGRAMS[0],
                wanted,
                reins: Keeper::start(command, wanted).unwrap(),
            };
            let parts = Parts(vec![part]);
            Self { file, parts }
        }

        fn want(&mut self, wanted: bool) {
            self.parts.0[0].want(wanted);
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.file).unwrap_or_default()
        }

        /// Wait until the program has written this.
        fn until(&self, text: &str) {
            let end = Instant::now() + Duration::from_secs(10);
            while self.text() != text {
                assert!(Instant::now() < end, "{:?}, not {text:?}", self.text());
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// The thread has to go on for the rest of the tests, as it does on the TV.
        fn end(mut self) {
            self.parts.end();
            std::mem::forget(self.parts);
            let _ = std::fs::remove_file(self.file);
        }
    }

    #[test]
    fn a_program_runs_while_somebody_wants_it() {
        let script = "trap 'echo end >> $1; exit' TERM; echo start >> $1; \
                      while :; do sleep 0.02; done";
        let mut trial = Trial::new("wanted", script, false);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(trial.text(), "");
        trial.want(true);
        trial.until("start\n");
        trial.want(false);
        trial.until("start\nend\n");
        trial.want(true);
        trial.until("start\nend\nstart\n");
        // Its last word is there when the wait is over.
        trial.parts.end();
        trial.parts.wait();
        assert_eq!(trial.text(), "start\nend\nstart\nend\n");
        trial.end();
    }

    #[test]
    fn a_program_that_ends_starts_again_after_a_pause() {
        let trial = Trial::new("again", "echo start >> $1; echo words >&2; exit 3", true);
        trial.until("start\n");
        let first = Instant::now();
        trial.until("start\nstart\n");
        assert!(first.elapsed() > FIRST_PAUSE - Duration::from_millis(100));
        trial.end();
    }

    #[test]
    fn a_program_that_does_not_want_to_end_has_to() {
        let script = "trap '' TERM; echo $$ > $1; while :; do sleep 0.02; done";
        let mut trial = Trial::new("stubborn", script, true);
        while !trial.text().ends_with('\n') {
            std::thread::sleep(Duration::from_millis(5));
        }
        let process = format!("/proc/{}", trial.text().trim());
        assert!(Path::new(&process).exists());
        trial.parts.end();
        let start = Instant::now();
        trial.parts.wait();
        // Nobody waits longer for it, although it is still there.
        assert!((PATIENCE..PATIENCE * 2).contains(&start.elapsed()));
        while Path::new(&process).exists() {
            assert!(start.elapsed() < PATIENCE * 3);
            std::thread::sleep(Duration::from_millis(20));
        }
        trial.end();
    }

    #[test]
    fn each_program_has_a_folder_of_its_own_to_forget() {
        let folders = settings();
        for (i, folder) in folders.iter().enumerate() {
            let name = folder.strip_prefix("/data").unwrap().to_str().unwrap();
            assert!(name.starts_with("lumo-") && !name.contains('/'), "{name}");
            assert!(!folders[..i].contains(folder));
        }
    }

    #[test]
    fn without_the_network_no_phone_can_control_the_tv() {
        let wanted = |lines: &str| {
            let settings = Settings::read(lines);
            PROGRAMS.map(|program| program.is_wanted(&settings))
        };
        // Google's software waits until the owner has accepted its terms.
        assert_eq!(wanted(""), [true, true, false]);
        assert_eq!(wanted("google_terms = On"), [true; 3]);
        assert_eq!(wanted("google_terms = On\nnetwork = Off"), [false; 3]);
        assert_eq!(wanted("phone_control = Off"), [true, false, false]);
        assert_eq!(wanted("network = Off"), [false; 3]);
    }
}
