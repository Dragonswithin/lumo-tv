// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_wait::{readable, ready};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

#[test]
fn a_deadline_can_wake_an_idle_display_without_input() {
    let (input, _peer) = UnixStream::pair().unwrap();
    let deadline = Instant::now() + Duration::from_millis(15);
    assert_eq!(readable([input.as_fd()], Some(deadline)).unwrap(), None);
    assert!(Instant::now() >= deadline);
    assert!(readable([], None).is_err());
}

#[test]
fn a_local_choice_wins_over_simultaneous_phone_activity() {
    let (rear, mut buttons) = UnixStream::pair().unwrap();
    let (phone, mut connection) = UnixStream::pair().unwrap();
    let both = [rear.as_fd(), phone.as_fd()];
    connection.write_all(b"r").unwrap();
    assert_eq!(readable(both, None).unwrap(), Some(1));
    buttons.write_all(b"d").unwrap();
    assert_eq!(readable(both, None).unwrap(), Some(0));
    assert_eq!(readable(both, Some(Instant::now())).unwrap(), None);
}

#[test]
fn a_closed_peer_returns_to_the_caller() {
    let (input, peer) = UnixStream::pair().unwrap();
    drop(peer);
    assert_eq!(readable([input.as_fd()], None).unwrap(), Some(0));
}

#[test]
fn a_full_connection_waits_until_the_other_side_reads() {
    let (mut link, mut peer) = UnixStream::pair().unwrap();
    link.set_nonblocking(true).unwrap();
    let mut sent = 0;
    let full = loop {
        match link.write(&[7; 4096]) {
            Ok(size) => sent += size,
            Err(error) => break error,
        }
    };
    assert_eq!(full.kind(), ErrorKind::WouldBlock);
    let soon = || Some(Instant::now() + Duration::from_millis(15));
    assert_eq!(ready([(link.as_fd(), true)], soon()).unwrap(), None);
    peer.read_exact(&mut vec![0; sent]).unwrap();
    assert_eq!(ready([(link.as_fd(), true)], None).unwrap(), Some(0));
    // Nobody wants to write, so the free space does not count.
    assert_eq!(ready([(link.as_fd(), false)], soon()).unwrap(), None);
}
