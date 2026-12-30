// SPDX-License-Identifier: GPL-2.0-or-later
//! Fill the 32-place inbox with six two-transfer reports and 26 short
//! events. At the second round's last reap an interleaved event blocks
//! delivery. Its surrounding report spans the scheduling delay.
use super::{Bus, event};
use bt_hci::{ControllerToHostPacket, transport::Transport};
use lumo_bluetooth::{
    diagnostics,
    wire::{Wire, wait},
};
use std::{
    thread,
    time::{Duration, Instant},
};

pub(super) fn piece(number: usize) -> Vec<u8> {
    match number {
        1..=12 | 39 | 41 => {
            let start = if number == 41 || number.is_multiple_of(2) {
                16
            } else {
                0
            };
            event(32, false, if number >= 39 { 2 } else { 1 })[start..start + 16].to_vec()
        }
        13..=38 | 40 => vec![19, 5, 1, 1, 0, 0, 0],
        _ => unreachable!(),
    }
}

pub(super) fn run(bus: &Bus, wire: &Wire, finish: impl FnOnce()) {
    {
        let mut q = bus.queue.lock().unwrap();
        for n in 1..=16 {
            assert!(q.arrival(Ok(piece(n))));
        }
    }
    let until = Instant::now() + Duration::from_secs(2);
    // Twenty initial requests plus forty replacements. Read 40 is
    // blocked in put, so the next completion must wait in the kernel.
    while bus.queue.lock().unwrap().submitted != 60 {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
    thread::sleep(Duration::from_millis(10));
    bus.send(Ok(piece(41)));
    thread::sleep(Duration::from_millis(150));
    assert_eq!(bus.queue.lock().unwrap().reaped, 40);
    for _ in 0..33 {
        wait(wire.read::<ControllerToHostPacket>(&mut [0; 259])).unwrap();
    }
    while bus.queue.lock().unwrap().reaped != 41 {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
    finish();
    bus.queue.lock().unwrap().drained(20);
    diagnostics::finish(true, None);
    let mut buffer = [0; 259];
    let packet = wait(wire.read::<ControllerToHostPacket>(&mut buffer));
    assert!(
        matches!(packet,Ok(ControllerToHostPacket::Event(e)) if e.kind.0==62 && e.data==&event(32,false,2)[2..])
    );
}
