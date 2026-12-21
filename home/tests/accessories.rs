// SPDX-License-Identifier: GPL-2.0-or-later
#[path = "../src/accessories.rs"]
mod accessories;
use accessories::{Profile, Report, Router};

#[test]
fn old_input_cannot_cross_focus_or_disconnect() {
    let mut r = Router::default();
    let p = Profile::Keyboard;
    let held = [0, 0, 40, 0, 0, 0, 0, 0];
    r.connection(p, true);
    assert!(r.ticket(p).is_none());
    r.focus(true);
    let first = r.ticket(p).unwrap();
    assert!(r.deliver(first, &held).is_none());
    assert!(r.deliver(first, &[0; 8]).is_none());
    assert!(matches!(
        r.deliver(first, &held),
        Some(Report::Keyboard { .. })
    ));
    r.focus(false);
    assert!(r.ticket(p).is_none());
    r.focus(true);
    let second = r.ticket(p).unwrap();
    assert!(r.deliver(first, &[0; 8]).is_none());
    assert!(r.deliver(second, &held).is_none());
    r.connection(p, false);
    assert!(r.ticket(p).is_none());
    r.connection(p, true);
    assert!(r.deliver(second, &[0; 8]).is_none());
    let third = r.ticket(p).unwrap();
    assert!(r.deliver(third, &held).is_none());
}

#[test]
fn malformed_packets_do_not_become_presses() {
    use Profile::*;
    assert!(Keyboard.parse(&[0; 7]).is_none());
    assert!(Keyboard.parse(&[1; 8]).is_none());
    assert!(Keyboard.parse(&[0, 0, 1, 0, 0, 0, 0, 0]).is_none());
    assert!(Keyboard.parse(&[0, 0, 4, 4, 0, 0, 0, 0]).is_none());
    assert!(Mouse.parse(&[8, 0, 0, 0]).is_none());
    for bad in 1..4 {
        let mut pointer = [0; 4];
        pointer[bad] = 128;
        assert!(Mouse.parse(&pointer).is_none());
    }
    assert!(Mouse.parse(&[7, 127, 129, 0]).is_some());
    assert!(Mouse.parse(&[0; 8]).is_none());
    assert!(XboxBle.parse(&[0; 17]).is_none());
    let mut report = [0; 16];
    report[12] = 9;
    assert!(XboxBle.parse(&report).is_none());
    report[12] = 0;
    report[9] = 4;
    assert!(XboxBle.parse(&report).is_none());
}

#[test]
fn three_devices_can_be_armed_independently() {
    use Profile::*;
    let mut r = Router::default();
    r.focus(true);
    for p in [Keyboard, Mouse, XboxBle] {
        r.connection(p, true);
    }
    let pointer = r.ticket(Mouse).unwrap();
    let pad = r.ticket(XboxBle).unwrap();
    assert!(r.deliver(pointer, &[0; 4]).is_none());
    assert!(matches!(
        r.deliver(pointer, &[4, 255, 2, 0]),
        Some(Report::Mouse { dx: -1, dy: 2, .. })
    ));
    let mut rest = [0; 16];
    for n in [1, 3, 5, 7] {
        rest[n] = 128;
    }
    assert!(r.deliver(pad, &rest).is_none());
    rest[13] = 0x1b;
    assert!(matches!(
        r.deliver(pad, &rest),
        Some(Report::Gamepad { buttons: 27, .. })
    ));
    assert!(
        r.deliver(r.ticket(Keyboard).unwrap(), &[0, 0, 4, 0, 0, 0, 0, 0])
            .is_none()
    );
}
