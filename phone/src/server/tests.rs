// SPDX-License-Identifier: GPL-2.0-or-later
//! Phones of all kinds at the door, over real connections on this computer.
use super::*;
use crate::identity::tests::pair;
use crate::system::wait;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};

const PATIENCE: Duration = Duration::from_secs(5);

type Encrypted = StreamOwned<ClientConnection, TcpStream>;

/// A server in a thread of its own. It ends when it is dropped.
struct Running {
    address: SocketAddr,
    phone: Arc<ClientConfig>,
    /// The paths of all requests that it has answered.
    asked: Receiver<String>,
    /// How far its clock is ahead.
    ahead: Arc<Mutex<Duration>>,
    /// How often it has looked after its connections.
    rounds: Arc<AtomicUsize>,
    _end: std::sync::mpsc::Sender<()>,
}

impl Running {
    /// The answer to each request has its path, and its body as text.
    fn start() -> Self {
        let (config, phone) = pair();
        let any = SocketAddr::from(([127, 0, 0, 1], 0));
        let mut server = Server::open(config, &[any]).unwrap();
        let address = server.listeners[0].local_addr().unwrap();
        let (sender, asked) = channel();
        let (_end, end) = channel::<()>();
        let ahead = Arc::new(Mutex::new(Duration::ZERO));
        let shift = ahead.clone();
        let rounds = Arc::new(AtomicUsize::new(0));
        let count = rounds.clone();
        std::thread::spawn(move || {
            while end.try_recv() != Err(std::sync::mpsc::TryRecvError::Disconnected) {
                let files: Vec<_> = server.files().collect();
                wait(&files, Duration::from_millis(5)).unwrap();
                let now = Instant::now() + *shift.lock().unwrap();
                server.go_on(now, |request, pending| {
                    if request.uri == "/delayed" && pending.is_none() {
                        let _ = sender.send("waiting".into());
                        return Delivery::Later(Pending::Launch(crate::launch::Launch::waiting(
                            now + Duration::from_secs(3),
                        )));
                    }
                    let _ = sender.send(request.uri.clone());
                    let body = String::from_utf8_lossy(&request.body);
                    let size = request.uri.strip_prefix("/size/");
                    let size = size.map_or(0, |size| size.parse().unwrap());
                    let more = "x".repeat(size);
                    Delivery::Now(Reply {
                        code: 200,
                        body: json!({"URI": request.uri, "BODY": body, "MORE": more}),
                    })
                });
                count.fetch_add(1, Relaxed);
            }
        });
        Self {
            address,
            phone,
            asked,
            ahead,
            rounds,
            _end,
        }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(self.address).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        // Otherwise this side can hold a request back and lose it with the connection.
        stream.set_nodelay(true).unwrap();
        stream
    }

    fn phone(&self) -> Encrypted {
        let phone = ClientConnection::new(self.phone.clone(), name()).unwrap();
        StreamOwned::new(phone, self.connect())
    }

    /// Let time go by for the server.
    fn pass(&self, time: Duration) {
        *self.ahead.lock().unwrap() += time;
        // The round that is on its way does not count.
        let enough = self.rounds.load(Relaxed) + 2;
        while self.rounds.load(Relaxed) < enough {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn name() -> ServerName<'static> {
    ServerName::from(std::net::Ipv4Addr::LOCALHOST)
}

/// Read one answer: its first line, and its body.
fn hear(phone: &mut impl Read) -> Result<(String, serde_json::Value)> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        phone.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let mut lines = head.lines();
    let length = lines
        .clone()
        .find_map(|l| l.strip_prefix("Content-Length: "));
    let mut body = vec![0; length.unwrap().parse().unwrap()];
    phone.read_exact(&mut body)?;
    let body = serde_json::from_slice(&body).unwrap();
    Ok((lines.next().unwrap().into(), body))
}

fn ask(phone: &mut (impl Read + Write), path: &str) -> Result<serde_json::Value> {
    phone.write_all(format!("GET {path} HTTP/1.1\r\nHost: tv\r\n\r\n").as_bytes())?;
    phone.flush()?;
    let (line, body) = hear(phone)?;
    assert_eq!(line, "HTTP/1.1 200 OK");
    assert_eq!(body["URI"], path);
    Ok(body)
}

fn is_over(phone: &mut impl Read) -> bool {
    let end = phone.read(&mut [0]);
    match end {
        Ok(count) => count == 0,
        Err(e) => e.kind() != ErrorKind::WouldBlock,
    }
}

#[test]
fn a_connection_serves_many_requests() {
    let server = Running::start();
    let mut phone = server.phone();
    let begin = Instant::now();
    for number in 0..50 {
        ask(&mut phone, &format!("/{number}")).unwrap();
    }
    // One pause for each of them would take longer.
    assert!(begin.elapsed() < PAUSE * 40);
    // Longer than all buffers on the way.
    let body = ask(&mut phone, "/size/3000000").unwrap();
    assert_eq!(body["MORE"].as_str().unwrap().len(), 3_000_000);
    assert_eq!(server.asked.try_iter().count(), 51);
}

#[test]
fn waiting_for_a_launch_does_not_block_a_second_remote_or_reorder_a_pipeline() {
    let server = Running::start();
    let mut phone = server.phone();
    phone
        .write_all(b"PUT /delayed HTTP/1.1\r\nContent-Length: 0\r\n\r\nGET /after HTTP/1.1\r\n\r\n")
        .unwrap();
    phone.flush().unwrap();
    assert_eq!(server.asked.recv_timeout(PATIENCE).unwrap(), "waiting");
    ask(&mut server.phone(), "/key").unwrap();
    assert_eq!(server.asked.recv_timeout(PATIENCE).unwrap(), "/key");
    assert!(server.asked.try_recv().is_err());
    *server.ahead.lock().unwrap() += Duration::from_secs(4);
    for expected in ["/delayed", "/after"] {
        assert_eq!(hear(&mut phone).unwrap().1["URI"], expected);
    }
}

#[test]
fn requests_that_arrive_together_are_answered_in_their_order() {
    let server = Running::start();
    let mut phone = server.phone();
    let one = |n| format!("PUT /{n} HTTP/1.1\r\nContent-Length: 2\r\n\r\n{n}{n}");
    let all: String = (0..9).map(one).collect();
    phone.write_all(all.as_bytes()).unwrap();
    for n in 0..9 {
        let (_, body) = hear(&mut phone).unwrap();
        assert_eq!(body["URI"], format!("/{n}"));
        assert_eq!(body["BODY"], format!("{n}{n}"));
    }
}

#[test]
fn the_phone_ends_the_connection() {
    let server = Running::start();
    let mut phone = server.phone();
    phone
        .write_all(b"GET /a HTTP/1.1\r\nConnection: close\r\n\r\nGET /b HTTP/1.1\r\n\r\n")
        .unwrap();
    assert!(hear(&mut phone).is_ok());
    assert!(is_over(&mut phone));
    // This one does not wait for the answer. Its request counts all the same.
    let mut phone = server.phone();
    phone.write_all(b"GET /c HTTP/1.1\r\n\r\n").unwrap();
    phone.conn.send_close_notify();
    phone.flush().unwrap();
    drop(phone);
    for path in ["/a", "/c"] {
        assert_eq!(server.asked.recv_timeout(PATIENCE).unwrap(), path);
    }
    assert_eq!(server.asked.try_iter().count(), 0);
}

#[test]
fn a_request_counts_even_if_its_connection_breaks_off() {
    let server = Running::start();
    let mut phone = server.phone();
    phone.write_all(b"GET /a HTTP/1.1\r\n\r\n").unwrap();
    // Whoever leaves without reading an answer breaks the connection off.
    phone.sock.peek(&mut [0]).unwrap();
    let pause = server.ahead.lock().unwrap();
    phone.write_all(b"GET /b HTTP/1.1\r\n\r\n").unwrap();
    drop(phone);
    drop(pause);
    for path in ["/a", "/b"] {
        assert_eq!(server.asked.recv_timeout(PATIENCE).unwrap(), path);
    }
}

#[test]
fn the_next_request_waits_until_the_answer_has_left() {
    let server = Running::start();
    let mut phone = server.phone();
    phone
        .write_all(b"GET /size/9000000 HTTP/1.1\r\n\r\nGET /next HTTP/1.1\r\n\r\n")
        .unwrap();
    let first = server.asked.recv_timeout(PATIENCE).unwrap();
    assert_eq!(first, "/size/9000000");
    server.pass(Duration::ZERO);
    assert_eq!(server.asked.try_iter().count(), 0);
    hear(&mut phone).unwrap();
    assert_eq!(hear(&mut phone).unwrap().1["URI"], "/next");
}

#[test]
fn bytes_that_are_no_request_end_the_connection() {
    let server = Running::start();
    let mut phone = server.phone();
    phone.write_all(b"HELLO\r\n\r\n").unwrap();
    let (line, body) = hear(&mut phone).unwrap();
    assert_eq!(line, "HTTP/1.1 400 Bad Request");
    assert_eq!(body["STATUS"]["RESULT"], "INVALID_PARAMETER");
    assert!(is_over(&mut phone));
    // Without encryption there is no answer in words, only an alert.
    let mut plain = server.connect();
    plain.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut alert = Vec::new();
    let _ = plain.read_to_end(&mut alert);
    assert_eq!(alert.first(), Some(&21));
    assert_eq!(server.asked.try_iter().count(), 0);
}

#[test]
fn there_is_always_room_for_a_new_phone() {
    let server = Running::start();
    let mut phones: Vec<_> = (0..MOST).map(|_| server.phone()).collect();
    for phone in &mut phones {
        ask(phone, "/").unwrap();
    }
    // The first one is used once more, so the second one has rested longest.
    ask(&mut phones[0], "/").unwrap();
    // Nobody waits for a phone that says nothing.
    let mut silent = server.connect();
    ask(&mut server.phone(), "/").unwrap();
    assert!(!is_over_now(&mut silent));
    let over: Vec<_> = phones.iter_mut().map(|p| ask(p, "/").is_err()).collect();
    let expected: Vec<_> = (0..MOST).map(|place| place == 1 || place == 2).collect();
    assert_eq!(over, expected);
}

fn is_over_now(stream: &mut TcpStream) -> bool {
    stream.set_nonblocking(true).unwrap();
    is_over(stream)
}

#[test]
fn a_phone_that_stops_in_the_middle_loses_its_connection() {
    let server = Running::start();
    let mut silent = server.connect();
    let mut resting = server.phone();
    ask(&mut resting, "/").unwrap();
    let mut slow = server.phone();
    slow.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    slow.flush().unwrap();
    let mut deaf = server.phone();
    deaf.write_all(b"GET /size/9000000 HTTP/1.1\r\n\r\n")
        .unwrap();
    deaf.flush().unwrap();
    server.pass(PATIENCE);
    assert!(!is_over_now(&mut silent));
    server.pass(PATIENCE * 2);
    assert!(is_over_now(&mut silent));
    assert!(is_over(&mut slow));
    assert!(hear(&mut deaf).is_err());
    // Five minutes later the phone can still go on where it was.
    server.pass(Duration::from_secs(300));
    ask(&mut resting, "/").unwrap();
    server.pass(Duration::from_secs(361));
    assert!(ask(&mut resting, "/").is_err());
}

#[test]
fn a_port_of_another_program_takes_nothing_from_the_phones() {
    let (config, _) = pair();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = other.local_addr().unwrap();
    let any = SocketAddr::from(([127, 0, 0, 1], 0));
    let mut server = Server::open(config.clone(), &[any, taken]).unwrap();
    assert_eq!(server.listeners.len(), 1);
    assert_eq!(server.taken().collect::<Vec<_>>(), [taken.port()]);
    // It wakes up for the next attempt, which finds the port as soon as it is free.
    let again = server.deadline().unwrap();
    let answer = |_: &crate::http::Request, _: Option<Pending>| -> Delivery {
        unreachable!("nobody has asked")
    };
    server.go_on(again, answer);
    assert_eq!(server.listeners.len(), 1);
    drop(other);
    server.go_on(again, answer);
    assert_eq!(server.listeners.len(), 1);
    server.go_on(server.deadline().unwrap(), answer);
    assert_eq!(server.listeners[1].local_addr().unwrap(), taken);
    assert_eq!((server.taken().count(), server.deadline()), (0, None));
    // Without the first one no phone finds the TV, so the program has to start again.
    assert!(Server::open(config, &[taken, any]).is_err());
}
