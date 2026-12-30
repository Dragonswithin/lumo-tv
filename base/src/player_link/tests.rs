// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

const TIMELY: Duration = Duration::from_secs(3);

fn user() -> u32 {
    // SAFETY: Reads the effective user of this test process.
    unsafe { libc::geteuid() }
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("player-link-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn next(events: &Receiver<Event>) -> Message {
    let Ok(Event::Player(msg)) = events.recv_timeout(TIMELY) else {
        panic!("No event")
    };
    msg
}

#[test]
fn visit_speaks_both_ways_and_closes_both_sockets() {
    let root = Scratch::new("two");
    let door = root.0.join("film");
    let server = UnixListener::bind(server::socket(&root.0)).unwrap();
    let (send, events) = channel();
    let mut visit = Visit::open(
        &send,
        5,
        Day::new(2026, 12, 29),
        true,
        &root.0,
        &door,
        user(),
    )
    .unwrap();
    let mut control = BufReader::new(server.accept().unwrap().0);
    control.get_ref().set_read_timeout(Some(TIMELY)).unwrap();
    let mut line = String::new();
    control.read_line(&mut line).unwrap();
    assert_eq!(
        Order::read(&line),
        Some(Order::Visit(5, Day::new(2026, 12, 29)))
    );
    writeln!(control.get_mut(), "{}", News::Nothing(None).line()).unwrap();
    writeln!(
        control.get_mut(),
        "{}",
        News::Subtitle(vec!["Early".into()]).line()
    )
    .unwrap();
    let Message::Said(5, News::Nothing(None), ack) = next(&events) else {
        panic!()
    };
    assert!(events.try_recv().is_err());
    ack.send(()).unwrap();
    let Message::Said(5, News::Subtitle(_), ack) = next(&events) else {
        panic!()
    };
    ack.send(()).unwrap();
    visit.send(&Order::Pause.line()).unwrap();
    line.clear();
    control.read_line(&mut line).unwrap();
    assert_eq!(Order::read(&line), Some(Order::Pause));
    let mut peer = UnixStream::connect(&door).unwrap();
    peer.write_all(b"picture").unwrap();
    let Message::Film(5, mut socket, ack) = next(&events) else {
        panic!()
    };
    let mut data = [0; 7];
    socket.read_exact(&mut data).unwrap();
    assert_eq!(&data, b"picture");
    ack.send(()).unwrap();
    // Half a poster is nothing, and the next one finds the door open.
    let posters = root.0.join("posters.sock");
    let sent = Art {
        name: "0a1b".into(),
        size: [2, 1],
        colors: vec![9; 6],
    };
    let bring = |bytes: &[u8]| {
        let mut peer = UnixStream::connect(&posters).unwrap();
        peer.write_all(bytes).unwrap();
    };
    let mut bytes = Vec::new();
    sent.write(&mut bytes).unwrap();
    bring(&bytes[..9]);
    bring(&bytes);
    let Message::Art(5, came, ack) = next(&events) else {
        panic!()
    };
    assert_eq!(came, sent);
    ack.send(()).unwrap();
    visit.send(&art::look("0a1b")).unwrap();
    line.clear();
    control.read_line(&mut line).unwrap();
    assert_eq!(art::read_look(&line).as_deref(), Some("0a1b"));
    drop(visit);
    assert!(!door.exists() && !posters.exists());
    assert!(matches!(next(&events), Message::Closed(5)));
    assert_eq!(control.read_line(&mut line).unwrap(), 0);
}

#[test]
fn a_wrong_peer_is_never_sent_a_visit_and_oversized_news_ends_it() {
    let root = Scratch::new("wrong");
    let door = root.0.join("film");
    let server = UnixListener::bind(server::socket(&root.0)).unwrap();
    let (send, events) = channel();
    let result = Visit::open(
        &send,
        5,
        None,
        false,
        &root.0,
        &door,
        user().wrapping_add(1),
    );
    assert!(result.is_err_and(|e| e.kind() == ErrorKind::PermissionDenied));
    let mut rejected = server.accept().unwrap().0;
    assert_eq!(rejected.read(&mut [0; 1]).unwrap(), 0);
    assert!(!door.exists());
    let _visit = Visit::open(&send, 6, None, false, &root.0, &door, user()).unwrap();
    let mut sender = server.accept().unwrap().0;
    let mut message = String::new();
    BufReader::new(&sender).read_line(&mut message).unwrap();
    assert_eq!(Order::read(message.trim_end()), Some(Order::Local(6)));
    sender.write_all(&vec![b'a'; LONGEST + 1]).unwrap();
    assert!(matches!(next(&events), Message::Closed(6)));
}

mod library;
