// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts `lumo-desktop check` and `lumo-desktop repair` for the pages in the Hub, see
//! `tv/hub/desktop/repair.rs`. A thread waits for the exit status, which is the answer.
//! The program doesn't end with Base, so a repair always comes to its end.
use super::{Event, Owner};
use lumo_base::note;
use lumo_line::desktop::{Care, Health};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

impl Owner {
    /// Call it only while no program of the desktop runs. None may start before this one ends.
    pub(super) fn care(&mut self, ticket: u64, care: Care) {
        let mut command = Command::new(&self.program);
        command
            .arg(care.word())
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let events = self.events.clone();
        let running = Arc::new(());
        self.running = Arc::downgrade(&running);
        let work = move || {
            let status = command.status().ok().and_then(|status| status.code());
            let health = status.and_then(Health::from_status);
            note!("Desktop's files, {}: {health:?}", care.word());
            drop(running);
            let _ = events.send(crate::Event::Desktop(Event::Cared(ticket, health)));
        };
        let thread = thread::Builder::new().name("desktop".into()).spawn(work);
        if let Err(error) = thread {
            note!("Desktop's files, {}: {error}", care.word());
            let event = Event::Cared(ticket, None);
            let _ = self.events.send(crate::Event::Desktop(event));
        }
    }
}
