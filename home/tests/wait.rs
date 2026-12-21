// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_wait::readable;
use std::io::Write;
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
