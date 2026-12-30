// SPDX-License-Identifier: GPL-2.0-or-later
//! Runs a `Job` of the desktop program, such as `lumo-desktop install`, for
//! `tv/hub/desktop/work.rs`. A thread passes on how far it is and waits for the exit status,
//! which is the answer. The program doesn't end with Base, so a job always comes to its end.
use super::{Event, Owner};
use lumo_base::note;
use lumo_line::desktop::{Job, Outcome};
use std::io::{BufRead, BufReader, Result};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

impl Owner {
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
