// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts the TV again from a login, in the way that the running system has for it.
//!
//! Lumo gets the same order as from its menu. So it can write down what has changed and end
//! its programs before the power goes. For the original it is the power controller that gets
//! an order, from the locked tool of the TV that speaks with it. The controller takes the power
//! from the main board and gives it back a moment later.
use lumo_line::client::Client;
use std::io::{Error, Result};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where `lumo-base` takes orders.
pub const BASE: &str = "/tmp/lumo-base";
const ORDER: &str = "{\"order\":\"do\",\"path\":\"system/reset_and_admin/service_reset\"}";
/// Lumo answers at once.
const PATIENCE: Duration = Duration::from_secs(10);

/// Only a local owner may make this request. Phone Control and the
/// network service have distinct, restricted lists of orders in Base.
pub const UPDATE: &str = "owner-update-v1";
pub const STANDBY: &str = "standby";
pub const AWAKE: &str = "awake";
/// Base says this while a desktop closes its windows for the update. Then the same order has to
/// come again, and only that restarts the TV.
pub const CLOSING: &str = "Desktop is closing, ask again";
/// Longer than Base waits for a desktop that has left the memory and has to come back first. Base
/// takes one that says nothing until then for one with unsaved work.
const CLOSES: Duration = Duration::from_secs(30);
const AGAIN_AFTER: Duration = Duration::from_millis(500);

/// Ask without changing anything. The second request must name the
/// very state seen here. If power changes in between, the trial is withdrawn.
pub fn before_update(base: &Path) -> Result<&'static str> {
    let order = format!(r#"{{"order":"{UPDATE}"}}"#);
    let reply = Client::open(base, PATIENCE)?.ask(&order)?;
    if let [line, done] = reply.as_slice()
        && *done == format!(r#"{{"done":"{UPDATE}"}}"#)
        && let Some(mode) = [AWAKE, STANDBY]
            .into_iter()
            .find(|mode| *line == format!(r#"{{"power":"{mode}"}}"#))
    {
        return Ok(mode);
    }
    Err(Error::other("the TV cannot restart for an update"))
}

pub fn after_update(base: &Path, mode: &str) -> Result<()> {
    if ![AWAKE, STANDBY].contains(&mode) {
        return Err(Error::other("unknown update mode"));
    }
    let order = format!(r#"{{"order":"{UPDATE}","restart":"{mode}"}}"#);
    let closing = format!(r#"{{"failed":"{UPDATE}","why":"{CLOSING}"}}"#);
    let late = Instant::now() + CLOSES;
    loop {
        let reply = Client::open(base, PATIENCE)?.ask(&order)?;
        let [answer] = reply.as_slice() else {
            return Err(Error::other("the TV declined the update restart"));
        };
        if *answer == format!(r#"{{"done":"{UPDATE}"}}"#) {
            return Ok(());
        }
        if *answer != closing || Instant::now() >= late {
            let text = format!("the TV declined the update restart: {answer}");
            return Err(Error::other(text));
        }
        std::thread::sleep(AGAIN_AFTER);
    }
}

/// An error if the program with this folder does not answer. It refuses this order, which is an answer.
pub fn is_alive(base: &Path) -> Result<()> {
    probe(base, PATIENCE)
}

/// The client timeouts cover individual reads and writes. A full
/// accept queue can even block connect. In these one-shot approval
/// commands a worker may wait only until the command itself exits.
/// It has no authority to change the plan, even with a late answer.
fn probe(base: &Path, limit: Duration) -> Result<()> {
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};
    let (send, receive) = sync_channel(1);
    let folder = base.to_owned();
    std::thread::Builder::new().spawn(move || {
        let ask = || Client::open(&folder, limit)?.ask("{\"order\":\"nothing\"}");
        let _ = send.send(ask().map(drop));
    })?;
    match receive.recv_timeout(limit) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Timeout) => Err(std::io::ErrorKind::TimedOut.into()),
        Err(RecvTimeoutError::Disconnected) => Err(std::io::ErrorKind::BrokenPipe.into()),
    }
}

pub const TOOL: &str = "/sbin/MCUCommand";
/// The last number is the time until the power goes. No shorter one has ever been tried.
const AGAIN: [&str; 3] = ["0x15", "0x05", "0x02"];

/// Ask the program with this folder for it.
pub fn lumo(base: &Path) -> Result<()> {
    let answer = Client::open(base, PATIENCE)?.ask(ORDER)?;
    match answer.last() {
        Some(last) if last.starts_with("{\"done\":") => Ok(()),
        last => Err(Error::other(format!(
            "Lumo does not start again: {}",
            last.map_or("", |line| line)
        ))),
    }
}

/// Have the controller do it. Everything is on the card before.
pub fn original(tool: &Path) -> Result<()> {
    // SAFETY: This call has no conditions.
    unsafe { libc::sync() };
    // It repeats every order in words.
    let done = Command::new(tool)
        .args(AGAIN)
        .stdout(Stdio::null())
        .status();
    match done? {
        done if done.success() => Ok(()),
        done => {
            let text = format!("{} ended with {done}", tool.display());
            Err(Error::other(text))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::{env, fs, process, thread};

    /// What the caller hears if Lumo gives this answer.
    fn after(name: &str, answer: &'static str) -> Result<()> {
        let base = env::temp_dir().join(format!("lumo-restart-{}-{name}", process::id()));
        fs::create_dir_all(&base).unwrap();
        let listener = UnixListener::bind(lumo_line::server::socket(&base)).unwrap();
        let program = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut order = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut order)
                .unwrap();
            assert_eq!(order.trim_end(), ORDER);
            stream.write_all(answer.as_bytes()).unwrap();
        });
        let done = lumo(&base);
        program.join().unwrap();
        fs::remove_dir_all(&base).unwrap();
        done
    }

    #[test]
    fn an_update_asks_again_while_the_desktop_closes() {
        let done = format!(r#"{{"done":"{UPDATE}"}}"#);
        let failed = |why: &str| format!(r#"{{"failed":"{UPDATE}","why":"{why}"}}"#);
        for (name, last, is_done) in [
            ("closed", done, true),
            ("unsaved", failed("Desktop has unsaved changes"), false),
        ] {
            let base = env::temp_dir().join(format!("lumo-update-{}-{name}", process::id()));
            fs::create_dir_all(&base).unwrap();
            let listener = UnixListener::bind(lumo_line::server::socket(&base)).unwrap();
            let answers = [failed(CLOSING), last];
            let program = thread::spawn(move || {
                for answer in answers {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut order = String::new();
                    let mut lines = BufReader::new(stream.try_clone().unwrap());
                    lines.read_line(&mut order).unwrap();
                    assert!(order.contains(r#""restart":"awake""#));
                    writeln!(stream, "{answer}").unwrap();
                }
            });
            assert_eq!(after_update(&base, AWAKE).is_ok(), is_done);
            program.join().unwrap();
            fs::remove_dir_all(&base).unwrap();
        }
    }

    #[test]
    fn a_trial_cannot_wait_forever_for_news_to_end() {
        let base = env::temp_dir().join(format!("lumo-probe-{}", process::id()));
        fs::create_dir_all(&base).unwrap();
        let listener = UnixListener::bind(lumo_line::server::socket(&base)).unwrap();
        let talk = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut order = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut order)
                .unwrap();
            assert_eq!(order.trim_end(), "{\"order\":\"nothing\"}");
            for _ in 0..20 {
                if stream.write_all(b"{\"news\":1}\n").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        let result = probe(&base, Duration::from_millis(150));
        talk.join().unwrap();
        fs::remove_dir_all(base).unwrap();
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn lumo_says_whether_it_starts_again() {
        assert!(after("yes", "{\"done\":\"do\"}\n").is_ok());
        let refused = after("no", "{\"failed\":\"do\",\"why\":\"the TV is off\"}\n");
        assert!(refused.unwrap_err().to_string().contains("the TV is off"));
        assert!(after("gone", "").is_err());
        assert!(lumo(Path::new("/nothing")).is_err());
    }

    #[test]
    fn a_tool_that_fails_is_an_error() {
        assert!(original(Path::new("/bin/true")).is_ok());
        assert!(original(Path::new("/bin/false")).is_err());
        assert!(original(Path::new("/nothing")).is_err());
    }
}
