// SPDX-License-Identifier: GPL-2.0-or-later
//! Runs a `Job` of the desktop program, such as `lumo-desktop install`, for
//! `tv/hub/desktop/work.rs`. A thread passes on how far it is and waits for the exit status,
//! which is the answer. The program doesn't end with Base, so a job always comes to its end.
//! `tidy` is nobody's wish: it deletes what a killed desktop or a power cut has left.
use super::{AWAY, Event, Owner, TIDY};
use lumo_base::note;
use lumo_line::desktop::{Job, Outcome};
use std::io::{BufRead, BufReader, Result};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

impl Owner {
    /// The files of a desktop that was out of the memory hold pieces of somebody's work, and with
    /// one of them on, the kernel could write other programs there. There are none normally.
    pub(super) fn tidy(&mut self) {
        let is_left = |name: std::ffi::OsString| name.to_string_lossy().starts_with(AWAY);
        let mut files = std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten();
        if self.running.strong_count() != 0 || !files.any(|file| is_left(file.file_name())) {
            return;
        }
        let mut command = Command::new(&self.program);
        let nothing = Stdio::null;
        command.arg(TIDY).env_clear().current_dir("/");
        command.stdin(nothing()).stdout(nothing()).stderr(nothing());
        let running = Arc::new(());
        self.running = Arc::downgrade(&running);
        self.may_cut = true;
        let events = self.events.clone();
        let work = move || {
            let status = command.status();
            note!("Desktop, {TIDY}: {status:?}");
            drop(running);
            // Somebody can be waiting to open it.
            let _ = events.send(crate::Event::Desktop(Event::Done(0, None)));
        };
        if let Err(error) = thread::Builder::new().name("desktop".into()).spawn(work) {
            note!("Desktop, {TIDY}: {error}");
        }
    }

    /// Call it only while no program of the desktop runs. None may start before this one ends.
    pub(super) fn work(&mut self, ticket: u64, job: Job) {
        let mut command = Command::new(&self.program);
        command
            .arg(job.word())
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let events = self.events.clone();
        let running = Arc::new(());
        self.running = Arc::downgrade(&running);
        self.may_cut = job == Job::Install;
        let tell = move |event| {
            let _ = events.send(crate::Event::Desktop(event));
        };
        let failed = tell.clone();
        let work = move || {
            let status = run(command, |percent| tell(Event::Progress(ticket, percent)));
            let outcome = status.ok().flatten().and_then(Outcome::from_status);
            note!("Desktop, {}: {outcome:?}", job.word());
            drop(running);
            tell(Event::Done(ticket, outcome));
        };
        let thread = thread::Builder::new().name("desktop".into()).spawn(work);
        if let Err(error) = thread {
            note!("Desktop, {}: {error}", job.word());
            failed(Event::Done(ticket, None));
        }
    }
}

fn run(mut command: Command, tell: impl Fn(u8)) -> Result<Option<i32>> {
    let mut child = command.spawn()?;
    if let Some(output) = child.stdout.take() {
        let lines = BufReader::new(output).lines().map_while(Result::ok);
        for percent in lines.filter_map(|line| line.parse().ok()) {
            tell(percent);
        }
    }
    Ok(child.wait()?.code())
}
