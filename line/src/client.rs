// SPDX-License-Identifier: GPL-2.0-or-later
//! A connection to another program of Lumo TV, for one order after the other or to hear
//! its news.
use crate::lines::Lines;
use crate::server::socket;
use std::io::{BufRead, BufReader, ErrorKind, Read, Result, Write, copy, sink};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// Longer than every answer, also a page with a whole library. A program that sends more is out of
/// order.
const LONGEST: u64 = 8 << 20;

/// Hear what the program with this folder tells everybody.
pub fn listen(folder: &Path) -> Result<Lines> {
    Lines::new(UnixStream::connect(socket(folder))?, LONGEST as usize)
}

pub struct Client {
    stream: BufReader<UnixStream>,
}

impl Client {
    /// Connect to the program with this folder. It gets `patience` for each line of an
    /// answer.
    pub fn open(folder: &Path, patience: Duration) -> Result<Self> {
        let stream = UnixStream::connect(socket(folder))?;
        stream.set_read_timeout(Some(patience))?;
        stream.set_write_timeout(Some(patience))?;
        Ok(Self {
            stream: BufReader::new(stream),
        })
    }

    fn send(&mut self, order: &str) -> Result<()> {
        let line = format!("{order}\n");
        self.stream.get_mut().write_all(line.as_bytes())
    }

    /// Send an order whose effect can take long, and leave as soon as the program has it.
    /// Nobody hears how it ends.
    pub fn tell(mut self, order: &str) -> Result<()> {
        self.send(order)?;
        self.stream.get_ref().shutdown(Shutdown::Write)?;
        // The program hangs up when it has read everything.
        copy(&mut self.stream.take(LONGEST), &mut sink()).map(drop)
    }

    /// Send an order, and return all lines up to the one that ends it. After an error the
    /// connection is of no use any more, because the answer can still be on its way.
    pub fn ask(&mut self, order: &str) -> Result<Vec<String>> {
        self.send(order)?;
        let mut answer = Vec::new();
        let mut rest = self.stream.by_ref().take(LONGEST);
        loop {
            let mut line = String::new();
            if rest.read_line(&mut line)? == 0 || !line.ends_with('\n') {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            line.truncate(line.trim_end().len());
            let is_end = ["{\"done\":", "{\"failed\":"]
                .iter()
                .any(|s| line.starts_with(s));
            answer.push(line);
            if is_end {
                return Ok(answer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::Server;
    use crate::wait;

    /// Answer every order with these lines, until the client is gone.
    fn serve(mut server: Server, lines: &'static [&'static str]) {
        std::thread::spawn(move || {
            loop {
                let files: Vec<_> = server.files().collect();
                wait(&files, Duration::from_secs(5)).unwrap();
                for (client, _) in server.news().lines {
                    lines.iter().for_each(|line| server.say(client, line));
                }
            }
        });
    }

    fn open(name: &str, lines: &'static [&'static str]) -> Client {
        let name = format!("lumo-client-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        serve(Server::open(&folder).unwrap(), lines);
        let client = Client::open(&folder, Duration::from_millis(200)).unwrap();
        std::fs::remove_dir_all(folder).unwrap();
        client
    }

    #[test]
    fn an_answer_goes_up_to_its_end() {
        let lines = &["{\"news\":1}", "{\"state\":{}}", "{\"done\":\"state\"}"];
        let mut client = open("whole", lines);
        for _ in 0..3 {
            assert_eq!(client.ask("{\"order\":\"state\"}").unwrap(), lines);
        }
    }

    #[test]
    fn a_program_has_the_order_when_its_client_leaves() {
        let name = format!("lumo-client-tell-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let mut server = Server::open(&folder).unwrap();
        let patience = Duration::from_millis(200);
        let (send, orders) = std::sync::mpsc::channel();
        let open = || Client::open(&folder, patience).unwrap();
        // Nobody takes it yet.
        let error = open().tell("lost").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        std::thread::spawn(move || {
            loop {
                let files: Vec<_> = server.files().collect();
                wait(&files, Duration::from_secs(5)).unwrap();
                let news = server.news();
                for client in news.clients {
                    server.say(client, "{\"state\":{}}");
                }
                for (_, line) in news.lines {
                    send.send(line).unwrap();
                }
            }
        });
        let next = || orders.recv_timeout(Duration::from_secs(5)).unwrap();
        // An order can still count after its client has given up.
        assert_eq!(next(), "lost");
        for count in 0..20 {
            open().tell(&count.to_string()).unwrap();
            assert_eq!(next(), count.to_string());
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn news_come_to_whoever_listens() {
        let name = format!("lumo-client-news-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let mut server = Server::open(&folder).unwrap();
        let mut lines = listen(&folder).unwrap();
        assert!(lines.take().is_empty() && !lines.is_over());
        server.news();
        let long = "x".repeat(10_000);
        server.say_to_all("one");
        server.say_to_all(&long);
        let mut news = Vec::new();
        while news.len() < 2 && !lines.is_over() {
            news.extend(lines.take());
        }
        assert_eq!(news, ["one", &long]);
        server.say_to_all("last");
        drop(server);
        assert_eq!(lines.take(), ["last"]);
        assert!(lines.is_over());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nobody_waits_for_ever() {
        let mut client = open("silent", &["{\"news\":1}"]);
        let error = client.ask("{\"order\":\"state\"}").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert!(Client::open(Path::new("/nowhere"), Duration::from_secs(1)).is_err());
    }
}
