// SPDX-License-Identifier: GPL-2.0-or-later
//! Asks the other programs of Lumo for the pages that they bring along for the menu.
//!
//! `lumo_line::page` describes what the two sides say. Each program has a thread here that
//! carries one question after the other to it. So a program that hangs holds up neither
//! the TV nor the other programs: its page says that there is no answer. What the pages
//! mean for the menu is in `menu::guests`.
//!
//! Each question has a connection of its own, because a program can start again at any
//! time. No order goes out twice.
use crate::settings::Setting;
use lumo_line::client::Client;
use lumo_line::page::Order;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::Builder;
use std::time::Duration;

/// How long a program has for each line of an answer.
const PATIENCE: Duration = Duration::from_secs(2);

/// Something for the program with this switch.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub part: &'static Setting,
    pub order: Order,
}

/// What came back: all lines, or nothing if the program does not run or takes too long.
#[derive(Clone, Debug)]
pub struct Reply {
    pub ask: Ask,
    pub lines: Option<Vec<String>>,
}

/// The ways to the threads.
pub struct Guests(Vec<(&'static Setting, Sender<Order>)>);

impl Guests {
    /// Start a thread for each program, which has its socket in this folder. `hear` gets
    /// each reply, and is false once nobody listens any more.
    pub fn start(
        programs: Vec<(&'static Setting, PathBuf)>,
        hear: impl Fn(Reply) -> bool + Clone + Send + 'static,
    ) -> Result<Self> {
        let start = |(part, folder): (&'static Setting, PathBuf)| {
            let (sender, orders) = channel();
            let hear = hear.clone();
            let thread = Builder::new().name("guest".into());
            thread.spawn(move || serve(part, &folder, &orders, hear))?;
            Ok((part, sender))
        };
        programs
            .into_iter()
            .map(start)
            .collect::<Result<_>>()
            .map(Self)
    }

    pub fn ask(&self, ask: Ask) {
        let way = self.0.iter().find(|(part, _)| *part == ask.part);
        if let Some((_, way)) = way {
            // Without the thread there is no answer, and the page says so.
            let _ = way.send(ask.order);
        }
    }
}

fn serve(
    part: &'static Setting,
    folder: &Path,
    orders: &Receiver<Order>,
    hear: impl Fn(Reply) -> bool,
) {
    for order in orders {
        // Only a page in the active Player visit can wait for a server.
        // The local System page and every other guest keep the short limit.
        let remote = part == &crate::settings::general::PLAYER
            && match &order {
                Order::Page(id) | Order::Choose { page: id, .. } => !id.is_empty(),
            };
        let timeout = if remote {
            Duration::from_secs(10)
        } else {
            PATIENCE
        };
        let client = Client::open(folder, timeout);
        let lines = client.and_then(|mut client| client.ask(&order.line()));
        let reply = Reply {
            ask: Ask { part, order },
            lines: lines.ok(),
        };
        if !hear(reply) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::general::{NETWORK, PHONE_CONTROL};
    use lumo_line::page::{Page, Row, Value};
    use lumo_line::server::Server;
    use lumo_line::wait;

    #[test]
    fn a_program_that_hangs_holds_nobody_up() {
        let folder = std::env::temp_dir().join(format!("lumo-guest-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut server = Server::open(&folder).unwrap();
        std::thread::spawn(move || {
            loop {
                let files: Vec<_> = server.files().collect();
                wait(&files, Duration::from_secs(5)).unwrap();
                for (client, line) in server.news().lines {
                    let Some(Order::Page(id)) = Order::read(&line) else {
                        panic!("{line}")
                    };
                    let page = Page {
                        rows: vec![Row::new("1", "One", Value::Action)],
                        ..Page::default()
                    };
                    page.lines(&id)
                        .iter()
                        .for_each(|line| server.say(client, line));
                    server.say(client, "{\"done\":\"page\"}");
                }
            }
        });
        let (sender, replies) = channel();
        let programs = vec![
            (&NETWORK, folder.join("none")),
            (&PHONE_CONTROL, folder.clone()),
        ];
        let guests = Guests::start(programs, move |reply| sender.send(reply).is_ok()).unwrap();
        for part in [&NETWORK, &PHONE_CONTROL] {
            let order = Order::Page("a".into());
            guests.ask(Ask { part, order });
        }
        for _ in 0..2 {
            let reply = replies.recv_timeout(Duration::from_secs(5)).unwrap();
            let page = reply.lines.and_then(|lines| Page::read(&lines, "a"));
            assert_eq!(page.is_some(), reply.ask.part == &PHONE_CONTROL);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
