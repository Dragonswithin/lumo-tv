// SPDX-License-Identifier: GPL-2.0-or-later
//! Input receiver for the isolated Bluetooth lab. No desktop or host HID access.
#[path = "../src/accessories.rs"]
mod accessories;
use accessories::{Profile, Report, Router};
use serde::Deserialize;
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    device: u8,
    data: Vec<u8>,
}

fn main() -> io::Result<()> {
    use Profile::*;
    let devices = [Keyboard, Mouse, XboxBle];
    let mut host = Router::default();
    for profile in devices {
        host.connection(profile, true);
        assert!(host.ticket(profile).is_none());
    }
    host.focus(true);
    let mut stdout = io::stdout().lock();
    let stdin = io::stdin();
    let mut counts = [0; 3];
    for line in stdin.lock().lines() {
        let input: Sample = serde_json::from_str(&line?).map_err(|_| io::ErrorKind::InvalidData)?;
        let i = usize::from(input.device);
        let device = *devices.get(i).ok_or(io::ErrorKind::InvalidInput)?;
        let token = host.ticket(device).unwrap();
        let event = host.deliver(token, &input.data);
        // Match the lab vectors without writing actual keystrokes to output.
        let result = match event {
            None => "filtered",
            Some(Report::Keyboard {
                modifiers: 2,
                usages: [4, 0, 0, 0, 0, 0],
            }) => "key",
            Some(Report::Mouse {
                buttons: 1,
                dx: 12,
                dy: -7,
                wheel: -1,
            }) => "pointer",
            Some(Report::Gamepad {
                sticks: [12345, 54321, 0, 65535],
                triggers: [127, 1023],
                hat: 3,
                buttons: 1,
                share: false,
            }) => "gamepad",
            _ => "other",
        };
        counts[i] += 1;
        writeln!(stdout, "{result}")?;
        stdout.flush()?;
    }
    assert_eq!(counts, [3; 3]);
    let tickets = devices.map(|p| host.ticket(p).unwrap());
    host.focus(false);
    for (p, old) in devices.into_iter().zip(tickets) {
        assert!(host.ticket(p).is_none());
        assert!(host.deliver(old, &[0; 8]).is_none());
        host.connection(p, false);
    }
    Ok(())
}
