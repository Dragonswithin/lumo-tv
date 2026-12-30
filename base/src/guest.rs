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
use crate::settings::{Setting, general::PLAYER};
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

impl Ask {
    /// This namespace belongs only to the paired phone relay. Neither
    /// menu navigation nor a Player row may initiate a job this way.
    pub(crate) fn library_job(&self) -> bool {
        self.part == &PLAYER
            && match &self.order {
                Order::Page(id) | Order::Choose { page: id, .. } => id.starts_with("library "),
            }
    }
}

/// What came back: all lines, or nothing if the program does not run or takes too long.
#[derive(Clone)]
pub struct Reply {
    pub ask: Ask,
    pub lines: Option<Vec<String>>,
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A result can contain someone's library. The order itself
        // already hides its arguments in Debug.
        f.debug_struct("Reply")
            .field("ask", &self.ask)
            .field("answered", &self.lines.is_some())
            .finish()
    }
}

/// The ways to the threads.
pub struct Guests {
    regular: Vec<(&'static Setting, Sender<Order>)>,
    library: Option<Sender<Order>>,
}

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
        // A slow search must never run ahead of a screen request.
        // Tv sends at most one order at a time on this separate lane.
        let library = programs
            .iter()
            .find(|(part, _)| *part == &PLAYER)
            .map(|p| start(p.clone()))
            .transpose()?
            .map(|(_, worker)| worker);
        let regular = programs.into_iter().map(start).collect::<Result<_>>()?;
        Ok(Self { regular, library })
    }

    pub fn ask(&self, ask: Ask) {
        let way = if ask.library_job() {
            self.library.as_ref()
        } else {
            self.regular
                .iter()
                .find(|(part, _)| *part == ask.part)
                .map(|(_, way)| way)
        };
        if let Some(way) = way {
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
        let remote = part == &PLAYER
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
    fn library_job_waiting_for_player_does_not_hold_up_the_screen() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::fd::AsFd;
        use std::os::unix::net::UnixListener;

        let folder = std::env::temp_dir().join(format!("lumo-browse-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let listener = UnixListener::bind(lumo_line::server::socket(&folder)).unwrap();
        let (sender, replies) = channel();
        let guests = Guests::start(vec![(&PLAYER, folder.clone())], move |r| {
            sender.send(r).is_ok()
        })
        .unwrap();
        let issue = |id: &str| {
            let order = Order::Page(id.into());
            guests.ask(Ask {
                part: &PLAYER,
                order: order.clone(),
            });
            assert_eq!(wait(&[listener.as_fd()], PATIENCE).unwrap(), [true]);
            let (conn, _) = listener.accept().unwrap();
            conn.set_read_timeout(Some(PATIENCE)).unwrap();
            let mut line = String::new();
            BufReader::new(&conn).read_line(&mut line).unwrap();
            assert_eq!(Order::read(&line), Some(order));
            conn
        };
        let mut browse = issue("library 7 1 {}");
        let mut screen = issue("home");
        let done = b"{\"done\":\"page\"}\n";
        screen.write_all(done).unwrap();
        assert!(!replies.recv_timeout(PATIENCE).unwrap().ask.library_job());
        browse.write_all(done).unwrap();
        assert!(replies.recv_timeout(PATIENCE).unwrap().ask.library_job());
        std::fs::remove_dir_all(folder).unwrap();
    }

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
