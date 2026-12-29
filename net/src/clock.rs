// SPDX-License-Identifier: GPL-2.0-or-later
//! Asks the network for the time (SNTP, RFC 4330) and tells it to the base.
//!
//! The base owns the clock of the TV and knows when it needs the time. So `Clock` asks it
//! again and again as long as there is a network. If the TV wants the time, the servers that
//! the network itself names come first, and then a public one. If a person sets the clock,
//! nobody on the network hears a question.
//!
//! All of this is in a thread of its own, because looking up a name can take seconds.
use crate::system::random;
use lumo_line::client::Client;
use lumo_line::mailbox::{Mailbox, Slot, mailbox};
use std::io::{Error, ErrorKind, Result};
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

const PORT: u16 = 123;
const LENGTH: usize = 48;
/// Version 4, and the kind of a computer that asks.
const QUESTION: u8 = 0x23;
const ANSWER: u8 = 4;
/// From the start of the servers' time, 1900, to that of the system's, 1970.
const SECONDS_TO_1970: u64 = 2_208_988_800;
/// The year 2026. A server with an earlier time does not know it itself.
const EARLIEST: Duration = Duration::from_secs(1_767_225_600);
/// The year 2038. The base takes no later time, so another server has to be asked.
const LATEST: Duration = Duration::from_secs(2_145_916_800);

const PATIENCE: Duration = Duration::from_secs(5);
/// The base is on the same TV and answers at once.
const BASE_PATIENCE: Duration = Duration::from_secs(2);
/// How often the base is asked. It is the longest time until the clock is right again after
/// a person has given it back to the network.
const ROUND: Duration = Duration::from_secs(15);
/// After a failure the pause doubles from the first of these to the second.
const FIRST_PAUSE: Duration = Duration::from_secs(4);
const LONGEST_PAUSE: Duration = Duration::from_secs(1024);

/// A time of the servers: seconds in the upper half, their fraction in the lower one.
fn since_1970(stamp: u64) -> Option<Duration> {
    let seconds = stamp >> 32;
    // The seconds start again from 0 in the year 2036.
    let round = if seconds < 1 << 31 { 1 << 32 } else { 0 };
    let nanoseconds = ((stamp & 0xffff_ffff) * 1_000_000_000) >> 32;
    let seconds = (seconds + round).checked_sub(SECONDS_TO_1970)?;
    Some(Duration::new(seconds, nanoseconds as u32))
}

/// Read an answer that took this long, counted from the question. `mark` is the number
/// that the question held in place of a time. The result is the time at the arrival.
fn read(answer: &[u8], mark: [u8; 8], took: Duration) -> Option<Duration> {
    let answer: &[u8; LENGTH] = answer.get(..LENGTH)?.try_into().ok()?;
    let stamp = |at: usize| u64::from_be_bytes(std::array::from_fn(|i| answer[at + i]));
    let unsynchronised = answer[0] >> 6 == 3 || !(1..16).contains(&answer[1]);
    if answer[0] & 7 != ANSWER || unsynchronised || answer[24..32] != mark {
        return None;
    }
    let (arrived, sent) = (since_1970(stamp(32))?, since_1970(stamp(40))?);
    // What is left without the server's own work is the way there and the way back.
    let way = took.saturating_sub(sent.checked_sub(arrived)?) / 2;
    (EARLIEST..LATEST).contains(&sent).then_some(sent + way)
}

/// Ask one server.
fn ask(server: SocketAddr) -> Result<Duration> {
    let any: SocketAddr = match server {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let socket = UdpSocket::bind(any)?;
    // From now on the socket receives nothing from others.
    socket.connect(server)?;
    let (mut question, mark) = ([0; LENGTH], random()?);
    question[0] = QUESTION;
    question[40..].copy_from_slice(&mark);
    let start = Instant::now();
    socket.send(&question)?;
    let mut answer = [0; LENGTH];
    loop {
        let rest = PATIENCE.checked_sub(start.elapsed());
        let rest = rest.filter(|rest| !rest.is_zero());
        socket.set_read_timeout(Some(rest.ok_or(ErrorKind::TimedOut)?))?;
        let length = socket.recv(&mut answer).map_err(|e| match e.kind() {
            ErrorKind::WouldBlock => ErrorKind::TimedOut.into(),
            _ => e,
        })?;
        if answer[24..32] == mark {
            let time = read(&answer[..length], mark, start.elapsed());
            return time.ok_or_else(|| Error::other("the server does not know the time"));
        }
    }
}

/// The servers behind a public name.
pub fn servers(name: &str) -> Result<impl Iterator<Item = SocketAddr>> {
    (name, PORT).to_socket_addrs()
}

/// Ask one server after the other until one answers.
pub fn ask_any(servers: impl Iterator<Item = SocketAddr>) -> Result<Duration> {
    let mut last = Error::other("no server");
    for server in servers {
        match ask(server) {
            Err(e) => last = e,
            time => return time,
        }
    }
    Err(last)
}

fn find_out(near: &[Ipv4Addr], public: &str) -> Result<Duration> {
    let near = near.iter().map(|server| SocketAddr::from((*server, PORT)));
    ask_any(near).or_else(|e| match public {
        "" => Err(e),
        name => ask_any(servers(name)?),
    })
}

/// Give the base the time if it wants to have it. Returns the time that it has taken. The
/// clock of the system gets there a moment later.
fn serve(base: &Path, time: impl FnOnce() -> Result<Duration>) -> Result<Option<Duration>> {
    let agrees = |order: &str| -> Result<bool> {
        let answer = Client::open(base, BASE_PATIENCE)?.ask(order)?;
        Ok(answer
            .last()
            .is_some_and(|end| end.starts_with("{\"done\"")))
    };
    if !agrees("{\"order\":\"time\"}")? {
        return Ok(None);
    }
    let time = time()?;
    let ms = time.as_millis();
    // As a failure it makes the pause before the next question to the server longer.
    match agrees(&format!("{{\"order\":\"time\",\"ms\":{ms}}}"))? {
        true => Ok(Some(time)),
        false => Err(Error::other("the TV does not take the time of the server")),
    }
}

/// The servers of the network, or `None` without a network.
type Network = Option<Vec<Ipv4Addr>>;

fn work(news: &Receiver<Network>, done: &mut Slot<Result<Duration>>, public: &str, base: &Path) {
    let mut network: Network = None;
    let mut next = Instant::now();
    let mut pause = FIRST_PAUSE;
    loop {
        let message = match &network {
            Some(_) => news.recv_timeout(next.saturating_duration_since(Instant::now())),
            None => news.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match message {
            // A new network may know the time if the last one did not.
            Ok(new) => (network, next, pause) = (new, Instant::now(), FIRST_PAUSE),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                let near = network.as_deref().unwrap_or(&[]);
                let result = serve(base, || find_out(near, public));
                if result.is_ok() {
                    (next, pause) = (Instant::now() + ROUND, FIRST_PAUSE);
                } else {
                    next = Instant::now() + pause;
                    pause = (pause * 2).min(LONGEST_PAUSE);
                }
                if let Some(result) = result.transpose() {
                    done.put(result);
                }
            }
        }
    }
}

/// The thread that brings the time from the network to the base.
pub struct Clock {
    news: Sender<Network>,
    done: Mailbox<Result<Duration>>,
}

impl Clock {
    /// `public` is the name of a server for networks that name none. It can be empty.
    /// `base` is the folder with the socket of the base.
    pub fn start(public: String, base: PathBuf) -> Result<Self> {
        let (news, inbox) = channel();
        let (mut slot, done) = mailbox()?;
        std::thread::Builder::new()
            .name("clock".into())
            .spawn(move || work(&inbox, &mut slot, &public, &base))?;
        Ok(Self { news, done })
    }

    /// Say that the network is another one now, or gone.
    pub fn network(&self, network: Network) {
        // The thread ends only together with this value.
        let _ = self.news.send(network);
    }

    /// What the thread has done since the last call: the time since the beginning of 1970
    /// that the TV has got, or why it has none.
    pub fn result(&mut self) -> Option<Result<Duration>> {
        self.done.take()
    }
}

impl AsFd for Clock {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.done.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::dice::{Dice, rounds};
    use lumo_line::server::Server;
    use lumo_line::wait;

    const MARK: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    /// 2026-12-23 20:00:00, and a quarter of a second more.
    const TIME: Duration = Duration::new(1_798_056_000, 250_000_000);

    fn stamp(time: Duration) -> [u8; 8] {
        let fraction = (u64::from(time.subsec_nanos()) << 32).div_ceil(1_000_000_000);
        let seconds = (time.as_secs() + SECONDS_TO_1970) & 0xffff_ffff;
        (seconds << 32 | fraction).to_be_bytes()
    }

    /// An answer of a server that worked for 100 ms and sent it at `time`.
    fn answer(time: Duration) -> [u8; LENGTH] {
        let mut answer = [0; LENGTH];
        answer[..2].copy_from_slice(&[0x24, 2]);
        answer[24..32].copy_from_slice(&MARK);
        answer[32..40].copy_from_slice(&stamp(time - Duration::from_millis(100)));
        answer[40..].copy_from_slice(&stamp(time));
        answer
    }

    fn milliseconds(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    #[test]
    fn half_of_the_way_is_added() {
        let time = read(&answer(TIME), MARK, milliseconds(140)).unwrap();
        assert!(time.abs_diff(TIME + milliseconds(20)) < Duration::from_micros(1));
        // The server cannot have worked longer than the whole question took.
        let time = read(&answer(TIME), MARK, milliseconds(10)).unwrap();
        assert!(time.abs_diff(TIME) < Duration::from_micros(1));
    }

    #[test]
    fn the_time_goes_on_after_2036() {
        let late = Duration::from_secs(2_100_000_000);
        assert_eq!(read(&answer(late), MARK, milliseconds(100)), Some(late));
    }

    #[test]
    fn a_damaged_answer_is_no_problem() {
        let mut dice = Dice::new();
        for _ in 0..rounds(20_000) {
            let mut message = answer(TIME).to_vec();
            dice.damage(&mut message);
            let time = read(&message, MARK, milliseconds(dice.below(5000) as u64));
            assert!(time.is_none_or(|time| time >= EARLIEST));
        }
    }

    #[test]
    fn servers_without_a_time_are_refused() {
        let wrong = |at: usize, value: u8| {
            let mut answer = answer(TIME);
            answer[at] = value;
            read(&answer, MARK, milliseconds(140))
        };
        assert!(wrong(1, 1).is_some());
        assert_eq!(wrong(0, 0xe4), None, "not synchronised");
        assert_eq!(wrong(0, 0x23), None, "a question");
        assert_eq!(wrong(1, 0), None, "a wish to be left alone");
        assert_eq!(wrong(1, 16), None, "too far from a clock");
        assert_eq!(wrong(24, 0), None, "an answer to somebody else");
        assert_eq!(read(&answer(TIME)[..47], MARK, milliseconds(1)), None);
        let old = answer(Duration::from_secs(1_000_000_000));
        assert_eq!(read(&old, MARK, milliseconds(1)), None);
    }

    /// A server on this computer that sends the given answers to one question.
    fn server(answers: fn(&[u8]) -> Vec<Vec<u8>>) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut question = [0; 100];
            let (length, from) = socket.recv_from(&mut question).unwrap();
            for answer in answers(&question[..length]) {
                socket.send_to(&answer, from).unwrap();
            }
        });
        address
    }

    fn reply(question: &[u8]) -> Vec<u8> {
        assert_eq!((question.len(), question[0]), (LENGTH, QUESTION));
        let mut answer = answer(TIME);
        answer[24..32].copy_from_slice(&question[40..]);
        answer.to_vec()
    }

    /// A base that answers these lines, one after the other. The result is what it heard.
    fn base(name: &str, answers: &'static [&'static str]) -> (PathBuf, Receiver<String>) {
        let folder = format!("lumo-net-clock-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut server = Server::open(&folder).unwrap();
        let (said, heard) = channel();
        std::thread::spawn(move || {
            let mut answers = answers.iter();
            while !answers.as_slice().is_empty() {
                wait(&server.files().collect::<Vec<_>>(), PATIENCE).unwrap();
                for (client, line) in server.news().lines {
                    server.say(client, answers.next().unwrap());
                    said.send(line).unwrap();
                }
            }
        });
        (folder, heard)
    }

    #[test]
    fn the_base_gets_the_time_only_if_it_wants_it() {
        const DONE: &str = "{\"done\":\"time\"}";
        const FAILED: &str = "{\"failed\":\"time\",\"why\":\"the clock is right\"}";
        let question = "{\"order\":\"time\"}";
        let offer = "{\"order\":\"time\",\"ms\":1798056000250}";
        let serve = |name, answers, time: Option<Duration>| {
            let (folder, heard) = base(name, answers);
            let mut asked = false;
            let result = serve(&folder, || {
                asked = true;
                time.ok_or_else(|| ErrorKind::TimedOut.into())
            });
            std::fs::remove_dir_all(folder).unwrap();
            let result = result.map_err(|e| e.kind());
            (result, asked, heard.iter().collect::<Vec<_>>())
        };
        let done = serve("done", &[DONE, DONE], Some(TIME));
        let both = vec![question.into(), offer.into()];
        assert_eq!(done, (Ok(Some(TIME)), true, both));
        // Nobody on the network hears a question for nothing.
        let right = serve("right", &[FAILED], Some(TIME));
        assert_eq!(right, (Ok(None), false, vec![question.into()]));
        let silent = serve("silent", &[DONE], None);
        let failed = Err(ErrorKind::TimedOut);
        assert_eq!(silent, (failed, true, vec![question.into()]));
        // A time that the base refuses must not be asked for again and again.
        let refused = serve("refused", &[DONE, FAILED], Some(TIME));
        assert_eq!(refused.0, Err(ErrorKind::Other));
        // Without a base nobody needs the time.
        let nobody = super::serve(Path::new("/nowhere"), || unreachable!());
        assert!(nobody.is_err());
    }

    #[test]
    fn a_server_is_asked_over_the_network() {
        // An old answer to another question comes first and is left out.
        let time = ask(server(|q| vec![answer(TIME * 2).to_vec(), reply(q)])).unwrap();
        assert!(time.abs_diff(TIME) < Duration::from_secs(1));
        let error = ask(server(|q| {
            let mut answer = reply(q);
            answer[1] = 0;
            vec![answer]
        }));
        assert!(error.is_err());
    }

    #[test]
    fn after_an_impossible_time_the_next_server_is_asked() {
        let late = |question: &[u8]| {
            let mut answer = answer(Duration::from_secs(2_200_000_000));
            answer[24..32].copy_from_slice(&question[40..]);
            vec![answer.to_vec()]
        };
        assert!(ask_any([server(late)].into_iter()).is_err());
        let servers = [server(late), server(|q| vec![reply(q)])];
        let time = ask_any(servers.into_iter()).unwrap();
        assert!(time.abs_diff(TIME) < Duration::from_secs(1));
    }
}
