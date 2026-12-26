// SPDX-License-Identifier: GPL-2.0-or-later
//! The few words with the power controller that restore mode needs: a sign of life, the light on
//! the front, the Volume buttons on the back, and a new start of the TV.
//!
//! `lumo-base` knows the whole language and explains it (`base/src/controller.rs`). This is on
//! purpose not the same code, so that a fault there cannot be one here. A message is a frame:
//! `ff`, a command, 4, 12 or 28 bytes, a checksum that makes the sum 0, and `fe`. The controller
//! wants each event confirmed, but not its answers.
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::thread::sleep;
use std::time::{Duration, Instant};

const DEVICE: &str = "/dev/mcu_comm";
/// The driver's requests to send and to receive a `Packet`.
const SEND: u32 = 0xc0d8_5f01;
const RECEIVE: u32 = 0xc0d8_5f02;
const REPORT_IN: u8 = 0x04;
/// With the seconds that the controller waits for the next one before it restarts the TV. With
/// the shortest time that it knows, this is an order to restart.
const SIGN_OF_LIFE: (u8, u8) = (0x15, 0x05);
const AT_ONCE: u8 = 2;
const LIGHT: u8 = 0x12;
const CONFIRM: u8 = 0x71;
const KEY: u8 = 0xe1;
/// Volume up and Volume down on the back of the TV. The remote has other numbers for them.
const VOLUME: [u8; 2] = [0x53, 0x54];
const RELEASED: u8 = 0x80;
/// How long the driver may be busy with the message before.
const BUSY: Duration = Duration::from_millis(200);
const PAUSE: Duration = Duration::from_millis(5);

#[repr(C)]
struct Packet {
    length: u32,
    bytes: [u8; 212],
}

#[derive(Clone, Copy)]
pub enum Light {
    Off = 0,
    On = 1,
}

pub struct Controller(File);

impl Controller {
    /// Open it and say that the main processor has started.
    pub fn open() -> Result<Self> {
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK);
        let file = options.open(DEVICE);
        let controller =
            Self(file.map_err(|error| Error::new(error.kind(), format!("{DEVICE}: {error}")))?);
        controller.send(REPORT_IN, &[])?;
        Ok(controller)
    }

    /// The TV starts again if nothing more comes for so many seconds.
    pub fn sign_of_life(&self, seconds: u8) -> Result<()> {
        let (command, kind) = SIGN_OF_LIFE;
        self.send(command, &[kind, seconds.max(AT_ONCE)])
    }

    pub fn restart(&self) -> Result<()> {
        self.sign_of_life(AT_ONCE)
    }

    pub fn light(&self, light: Light) -> Result<()> {
        self.send(LIGHT, &[0, light as u8])
    }

    /// Whether somebody holds a Volume button. Two seconds would be too long for each start, so
    /// this only listens for as long as the next report can take.
    pub fn hears_volume(&self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            match self.receive() {
                Ok(Some((KEY, [code, press, ..]))) if VOLUME.contains(&code) => {
                    return press != RELEASED;
                }
                Ok(Some(_)) => {}
                Ok(None) => sleep(PAUSE),
                Err(_) => return false,
            }
        }
        false
    }

    fn send(&self, command: u8, data: &[u8]) -> Result<()> {
        let mut packet = Packet {
            length: 8,
            bytes: [0; 212],
        };
        packet.bytes[..8].copy_from_slice(&frame(command, data));
        let end = Instant::now() + BUSY;
        loop {
            match self.request(SEND, &mut packet) {
                Err(error) if error.kind() == ErrorKind::WouldBlock && Instant::now() < end => {
                    sleep(PAUSE);
                }
                done => return done,
            }
        }
    }

    /// The next event with the first of its data. Answers are left out.
    fn receive(&self) -> Result<Option<(u8, [u8; 4])>> {
        let mut packet = Packet {
            length: 0,
            bytes: [0; 212],
        };
        match self.request(RECEIVE, &mut packet) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(None),
            done => done?,
        }
        let length = packet.bytes.len().min(packet.length as usize);
        let event = read(&packet.bytes[..length]);
        if event.is_some() {
            self.send(CONFIRM, &[])?;
        }
        Ok(event.or(Some((0, [0; 4]))))
    }

    fn request(&self, number: u32, packet: &mut Packet) -> Result<()> {
        // SAFETY: For both numbers the driver reads and writes one `Packet`, all of whose values
        // are valid, and keeps no address of it.
        match unsafe { libc::ioctl(self.0.as_raw_fd(), number as _, packet) } {
            0.. => Ok(()),
            _ => Err(Error::last_os_error()),
        }
    }
}

/// All commands here have at most four bytes of data.
fn frame(command: u8, data: &[u8]) -> [u8; 8] {
    let mut frame = [0xff, command, 0, 0, 0, 0, 0, 0xfe];
    frame[2..2 + data.len()].copy_from_slice(data);
    frame[6] = sum(&frame[1..6]).wrapping_neg();
    frame
}

/// An event from a whole frame.
fn read(frame: &[u8]) -> Option<(u8, [u8; 4])> {
    let [0xff, inside @ .., 0xfe] = frame else {
        return None;
    };
    let is_answer = |command| matches!(command, 0xf1 | 0xf3);
    match inside {
        [command, a, b, c, d, ..] if sum(inside) == 0 && !is_answer(*command) => {
            Some((*command, [*a, *b, *c, *d]))
        }
        _ => None,
    }
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_adds_up_to_nothing() {
        assert_eq!(frame(0x15, &[5, 30]), [0xff, 0x15, 5, 30, 0, 0, 0xc8, 0xfe]);
        assert_eq!(frame(0x71, &[]), [0xff, 0x71, 0, 0, 0, 0, 0x8f, 0xfe]);
        assert_eq!(
            read(&frame(KEY, &[0x54, 0x40])),
            Some((KEY, [0x54, 0x40, 0, 0]))
        );
        assert_eq!(read(&frame(0xf1, &[1])), None);
        let mut damaged = frame(KEY, &[0x54, 0x40]);
        damaged[3] = 0x41;
        assert_eq!(read(&damaged), None);
        assert_eq!(read(&[]), None);
    }
}
