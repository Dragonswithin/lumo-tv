// SPDX-License-Identifier: GPL-2.0-or-later
//! The socket over which the other programs of Lumo speak with this one.
//!
//! A thread of its own waits for their lines. It hands each line to the main thread, which
//! owns the state, and brings the answer back before it goes on with the next one. What
//! the lines mean is in `tv`, and their form is that of `lumo_line`.
//!
//! No other program can hold the main thread up: whoever does not read an answer is let
//! go. `rights` says who can ask for what. Everything else gets a refusal here, and the main
//! thread never hears of it.
use crate::note;
use crate::tv::{Order, Tv, apps::Inventory, order_of};
use lumo_line::json::Value;
use lumo_line::server::Server;
use lumo_line::wait;
use std::fs::DirBuilder;
use std::io::Result;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

pub mod rights;

/// The folder with the socket. It ends with the TV.
pub const FOLDER: &str = "/tmp/lumo-base";
/// The main thread answers much faster, unless it is on its way to standby.
const PATIENCE: Duration = Duration::from_secs(10);

/// A line of another program, for the main thread.
pub struct Question {
    pub line: String,
    apps: Option<Inventory>,
    answer: Sender<Vec<String>>,
}

impl Question {
    /// Keep manifest reads on the socket thread and lock decisions on the TV.
    pub fn respond(self, tv: &mut Tv, now: Instant) -> Option<Order> {
        let (lines, order) = self.prepare(tv, now);
        self.answer(lines);
        order
    }

    /// Let the lab publish a new setup PIN before releasing the reply.
    pub fn prepare(&self, tv: &mut Tv, now: Instant) -> (Vec<String>, Option<Order>) {
        tv.answer_with(&self.line, now, self.apps.as_ref())
    }

    /// Send the lines of the answer.
    pub fn answer(self, lines: Vec<String>) {
        // Nobody waits for it any more if it comes too late.
        let _ = self.answer.send(lines);
    }
}

/// Open the socket. `ask` hands a question to the main thread, and is false once there is
/// none.
pub fn listen(folder: &Path, ask: impl Fn(Question) -> bool + Send + 'static) -> Result<()> {
    listen_with(folder, Inventory::read, ask)
}

/// The paired phone lab runs Hub with the same mapped user as Base.
/// Look only inside that run's private TV folder, even on an apps query.
#[cfg(feature = "phone-lab")]
pub fn listen_for_phone_lab(
    root: &Path,
    ask: impl Fn(Question) -> bool + Send + 'static,
) -> Result<()> {
    let library = root.join("library");
    let extras = root.join("extras");
    // SAFETY: Reads this process's effective user.
    let owner = unsafe { libc::geteuid() };
    listen_with(
        &root.join("base"),
        move || Inventory::at(&library, owner, &extras, false),
        ask,
    )
}

fn listen_with(
    folder: &Path,
    inventory: impl Fn() -> Inventory + Send + 'static,
    ask: impl Fn(Question) -> bool + Send + 'static,
) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let mut server = Server::open(folder)?;
    // SAFETY: This only reads a number.
    let own = unsafe { libc::geteuid() };
    let serve = move || {
        loop {
            let files: Vec<_> = server.files().collect();
            if let Err(error) = wait(&files, Duration::MAX) {
                note!("the socket for other programs: {error}");
                std::thread::sleep(Duration::from_millis(100));
            }
            let news = server.news();
            for (client, line) in &news.lines {
                if !rights::may(news.user(*client), own, line) {
                    server.say(*client, &refusal(line));
                    continue;
                }
                let (sender, answer) = channel();
                let question = Question {
                    line: line.clone(),
                    apps: ((line.contains("apps") || line.contains("\\u"))
                        && order_of(line).as_deref() == Some("apps"))
                    .then(&inventory),
                    answer: sender,
                };
                if !ask(question) {
                    return;
                }
                let lines = answer.recv_timeout(PATIENCE).unwrap_or_default();
                lines.iter().for_each(|line| server.say(*client, line));
            }
        }
    };
    let thread = std::thread::Builder::new().name("clients".into());
    thread.spawn(serve).map(drop)
}

/// The answer for a program that has no right to its order.
fn refusal(line: &str) -> String {
    let order = order_of(line).unwrap_or_default();
    let why = "not an order for this program";
    Value::Object(vec![("failed", order.into()), ("why", why.into())]).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::client::Client;

    #[test]
    fn every_program_gets_the_answer_to_its_own_question() {
        let folder = format!("lumo-base-clients-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let (sender, questions) = channel::<Question>();
        listen(&folder, move |question| sender.send(question).is_ok()).unwrap();
        std::thread::spawn(move || {
            for question in questions {
                let news = format!("about {}", question.line);
                question.answer(vec![news, "{\"done\":\"x\"}".into()]);
            }
        });
        let open = || Client::open(&folder, Duration::from_secs(5)).unwrap();
        let mut clients = [open(), open()];
        for (client, order) in [(1, "b"), (0, "a"), (1, "c")] {
            let answer = clients[client].ask(order).unwrap();
            assert_eq!(answer, [&format!("about {order}"), "{\"done\":\"x\"}"]);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
