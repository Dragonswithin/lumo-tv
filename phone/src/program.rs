// SPDX-License-Identifier: GPL-2.0-or-later
//! The other programs of Lumo TV, which know and do everything that a phone wants.
//!
//! The base has the picture, the sound and the keys, and `lumo-net` has the network. Each
//! order goes out once. If no answer comes, nobody knows whether it was carried out, and
//! asking again could press a key twice.
use crate::reply::Refusal;
use lumo_line::client::Client;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

/// Shorter than the six seconds that Lumo Remote waits for its own answer.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The program has refused the order, for this reason.
    Refused(String),
    /// It does not run, or it takes too long.
    Silent,
}

impl From<Failure> for Refusal {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Refused(_) => Self::FAILURE,
            Failure::Silent => Self::BUSY,
        }
    }
}

pub trait Program {
    /// Send an order, and return everything that came before the end of the answer.
    fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure>;

    /// Send an order that can take long. The answer only says that the program has it.
    fn tell(&mut self, order: &Value) -> Result<(), Failure>;
}

/// A program that has a socket in this folder.
pub struct Neighbor(pub PathBuf);

impl Program for Neighbor {
    fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
        // A library exchange may ask twice. Only enqueue or read a ready
        // result here. The phone link must stay free while Player works.
        let wait = match order["order"].as_str() {
            Some("library" | "library-job") => Duration::from_millis(100),
            _ => PATIENCE,
        };
        let client = Client::open(&self.0, wait);
        let lines = client.and_then(|mut client| client.ask(&order.to_string()));
        understand(&lines.map_err(|_| Failure::Silent)?)
    }

    fn tell(&mut self, order: &Value) -> Result<(), Failure> {
        let patience = if order["order"] == "library-job" {
            Duration::from_millis(20)
        } else {
            PATIENCE
        };
        let client = Client::open(&self.0, patience);
        let done = client.and_then(|client| client.tell(&order.to_string()));
        done.map_err(|_| Failure::Silent)
    }
}

/// Take an answer apart. Its last line says how it ended.
pub fn understand(lines: &[String]) -> Result<Vec<Value>, Failure> {
    let lines = lines.iter().map(|line| serde_json::from_str(line));
    let lines: Result<Vec<Value>, _> = lines.collect();
    let mut lines = lines.map_err(|_| Failure::Silent)?;
    let end = lines.pop().ok_or(Failure::Silent)?;
    if end["failed"].is_null() {
        return Ok(lines);
    }
    let why = end["why"].as_str().unwrap_or_default();
    Err(Failure::Refused(why.into()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lumo_base::clients::rights::{PHONE, may};
    use lumo_base::settings::Settings;
    use lumo_base::tv::Tv;
    use lumo_line::server::Server;
    use serde_json::json;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    /// The base with everything but its chips.
    pub struct Base {
        pub tv: Tv,
        /// Every order, the oldest first.
        pub orders: Vec<Value>,
        /// Whether it answers.
        pub runs: bool,
        /// Whether it can write its settings.
        pub saves: bool,
        /// How far its clock is ahead, for a test that lets time go by.
        pub ahead: Duration,
    }

    impl Base {
        pub fn new(settings: &str) -> Self {
            Self {
                tv: Tv::new(Settings::read(settings), Instant::now()),
                orders: Vec::new(),
                runs: true,
                saves: true,
                ahead: Duration::ZERO,
            }
        }

        /// The orders since the last call that change or show something.
        pub fn done(&mut self) -> Vec<Value> {
            let orders = std::mem::take(&mut self.orders);
            let is_question = |order: &Value| order["order"] == "state";
            orders.into_iter().filter(|o| !is_question(o)).collect()
        }
    }

    impl Program for Base {
        fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
            if !self.runs {
                return Err(Failure::Silent);
            }
            self.orders.push(order.clone());
            let line = order.to_string();
            assert!(may(Some(PHONE), 0, &line), "the base refuses {line}");
            let now = Instant::now() + self.ahead;
            let answer = self.tv.answer(&line, now).0;
            // As the main thread of the base does.
            let instead = self.tv.setup_saved(self.saves, now);
            understand(&instead.unwrap_or(answer))
        }

        fn tell(&mut self, order: &Value) -> Result<(), Failure> {
            self.ask(order).map(drop)
        }
    }

    /// A program that the test can look at while the interface has it.
    impl<P: Program> Program for Rc<RefCell<P>> {
        fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
            self.borrow_mut().ask(order)
        }

        fn tell(&mut self, order: &Value) -> Result<(), Failure> {
            self.borrow_mut().tell(order)
        }
    }

    #[test]
    fn an_answer_has_an_end() {
        let lines = |lines: &[&str]| -> Vec<String> { lines.iter().map(|&l| l.into()).collect() };
        let good = lines(&["{\"state\":{\"name\":\"TV\"}}", "{\"done\":\"state\"}"]);
        assert_eq!(
            understand(&good),
            Ok(vec![json!({"state": {"name": "TV"}})])
        );
        let bad = lines(&["{\"failed\":\"set\",\"why\":\"no such setting\"}"]);
        let why = Failure::Refused("no such setting".into());
        assert_eq!(understand(&bad), Err(why));
        for lines in [lines(&[]), lines(&["{", "{\"done\":\"state\"}"])] {
            assert_eq!(understand(&lines), Err(Failure::Silent));
        }
    }

    #[test]
    fn a_program_that_does_not_run_is_silent() {
        let scratch = crate::store::tests::Scratch::new("neighbor");
        let _ = scratch.folder();
        let mut neighbor = Neighbor(scratch.path().into());
        let order = json!({"order": "state"});
        assert_eq!(neighbor.ask(&order), Err(Failure::Silent));
        let mut server = Server::open(scratch.path()).unwrap();
        let answers = std::thread::spawn(move || {
            let (client, line) = loop {
                let files: Vec<_> = server.files().collect();
                lumo_line::wait(&files, Duration::from_secs(5)).unwrap();
                if let Some(line) = server.news().lines.pop() {
                    break line;
                }
            };
            assert_eq!(line, "{\"order\":\"state\"}");
            server.say(client, "{\"state\":1}");
            server.say(client, "{\"done\":\"state\"}");
        });
        assert_eq!(neighbor.ask(&order), Ok(vec![json!({"state": 1})]));
        answers.join().unwrap();
    }
}
