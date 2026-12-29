// SPDX-License-Identifier: GPL-2.0-or-later
//! Private links from the screen helper to the Cast compositor. A swap
//! can complete on a different thread from the command that requested it.
use crate::frames::{COUNT, FRAME, HEIGHT, OFFSET, WIDTH};
use std::fs::File;
use std::io::{self, Error, ErrorKind, Read, Result, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::{Duration, Instant};

const VIDEO: &str = "LUMO_CAST_VIDEO";
const FLIP: &str = "LUMO_CAST_FLIP";
const LIMIT: Duration = Duration::from_secs(2);
// The receiver starts at 32 MiB and Web at 64 MiB. These three slots
// fit the next 32 MiB block, inside the M60's 226 MiB display memory.
const START: u32 = 96 << 20;
const _: () = assert!(COUNT == 3 && OFFSET + COUNT * FRAME <= 64 << 20);
const _: () = assert!((64 << 20) + COUNT * FRAME <= START);
const _: () = assert!(FRAME.is_multiple_of(4096) && START + COUNT * FRAME <= 128 << 20);

pub struct Pipes {
    pub(super) wire: UnixStream,
    pub(super) flips: UnixStream,
    pub(super) previous: Option<u8>,
}

// One deadline covers the whole initial check or command. Short writes
// on a large upload must not restart the timeout and strand the layer.
fn left(end: Instant) -> Result<Duration> {
    end.checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| ErrorKind::TimedOut.into())
}

fn send(socket: &mut UnixStream, mut data: &[u8], end: Instant) -> Result<()> {
    while !data.is_empty() {
        socket.set_write_timeout(Some(left(end)?))?;
        match socket.write(data)? {
            0 => return Err(ErrorKind::WriteZero.into()),
            n => data = &data[n..],
        }
    }
    Ok(())
}

fn one(socket: &mut UnixStream, end: Instant) -> Result<u8> {
    socket.set_read_timeout(Some(left(end)?))?;
    let mut item = [0];
    match socket.read(&mut item)? {
        0 => Err(ErrorKind::UnexpectedEof.into()),
        _ => Ok(item[0]),
    }
}

fn enable(fd: i32) -> Result<()> {
    // SAFETY: child before exec, only the specific open descriptor.
    crate::check(unsafe { libc::fcntl(fd, libc::F_SETFD, 0) })
}

impl Pipes {
    pub fn provided() -> bool {
        // Treat a partial handoff as a renderer startup failure too.
        std::env::var_os(VIDEO).is_some() || std::env::var_os(FLIP).is_some()
    }

    pub fn prepare(&self, command: &mut Command) {
        command.env(VIDEO, self.wire.as_raw_fd().to_string());
        command.env(FLIP, self.flips.as_raw_fd().to_string());
    }

    pub fn inherit(&self) -> Result<()> {
        enable(self.wire.as_raw_fd())?;
        enable(self.flips.as_raw_fd())
    }

    fn next(&mut self, end: Instant) -> Result<u32> {
        let slot = one(&mut self.flips, end)?;
        if u32::from(slot) >= COUNT
            || self
                .previous
                .is_some_and(|last| slot != (last + 1) % COUNT as u8)
        {
            return Err(Error::other("unexpected GPU slot"));
        }
        self.previous = Some(slot);
        Ok(START + u32::from(slot) * FRAME)
    }

    fn expect(&mut self, byte: u8, end: Instant) -> Result<()> {
        if one(&mut self.wire, end)? != byte {
            return Err(Error::other("wrong GPU reply"));
        }
        Ok(())
    }

    fn import(wire: i32, flips: i32) -> Result<Self> {
        if wire <= 2 || flips <= 2 || wire == flips {
            return Err(Error::other("invalid GPU channels"));
        }
        let duplicate = |fd| -> Result<UnixStream> {
            // SAFETY: fcntl duplicates an open descriptor or fails. Own
            // only the duplicate, even on a standalone invocation.
            let new = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
            crate::check(new)?;
            // SAFETY: new is a fresh, owned descriptor.
            let stream = UnixStream::from(unsafe { OwnedFd::from_raw_fd(new) });
            // A missing channel cannot be replaced by the first duplicate.
            if new == wire || new == flips {
                return Err(Error::other("missing GPU channel"));
            }
            stream.peer_addr()?;
            Ok(stream)
        };
        Ok(Self {
            wire: duplicate(wire)?,
            flips: duplicate(flips)?,
            previous: None,
        })
    }

    pub(super) fn connect(device: &File, picture: &File, overlay: &File) -> Result<Self> {
        let number = |key| {
            std::env::var(key)
                .ok()
                .and_then(|text| text.parse::<i32>().ok())
                .ok_or_else(|| Error::other("missing GPU channel"))
        };
        let mut client = Self::import(number(VIDEO)?, number(FLIP)?)?;
        let checked = client.qualify(|at| {
            let mut bgra = [0; 4];
            device.read_exact_at(&mut bgra, at)?;
            Ok(u32::from_le_bytes(bgra))
        });
        // Acknowledge each read-only mapping before offering the next,
        // under one deadline. No descriptors travel with draw commands.
        let checked = checked.and_then(|()| {
            let end = Instant::now() + LIMIT;
            crate::pictures::send_file(&client.wire, picture, b'F')?;
            client.expect(b'K', end)?;
            crate::pictures::send_file(&client.wire, overlay, b'P')?;
            client.expect(b'K', end)
        });
        if let Err(error) = checked {
            client.stop();
            return Err(error);
        }
        let _ = io::stderr().write_all(b"video: gpu qualified 4\n");
        Ok(client)
    }

    // The helper may continue showing the browser after a failure. Close
    // the inherited copies too. The launcher's copies must never do this.
    pub(super) fn stop(&self) {
        let _ = self.wire.shutdown(Shutdown::Both);
        let _ = self.flips.shutdown(Shutdown::Both);
    }

    fn qualify(&mut self, mut pixel: impl FnMut(u64) -> Result<u32>) -> Result<()> {
        let end = Instant::now() + LIMIT;
        // The fourth pass reuses the first slot with different markers.
        // None of the test pictures may be shown on the layer.
        let colors = [0xffff0000u32, 0xff00ff00, 0xff0000ff, 0xffffffff];
        for pass in 0..4 {
            let completed = self.next(end)?;
            for i in 0..4 {
                let x = [WIDTH / 4, WIDTH * 3 / 4][i % 2];
                let y = [HEIGHT / 4, HEIGHT * 3 / 4][i / 2];
                let offset = u64::from(completed + (y * WIDTH + x) * 4);
                if pixel(offset)? != colors[(pass + i) % 4] {
                    return Err(Error::other("GPU slot check failed"));
                }
            }
            send(&mut self.flips, &[0], end)?;
            send(&mut self.wire, b"Q", end)?;
        }
        self.expect(b'R', end)
    }

    fn command(&mut self, args: [u32; 7], pixels: &[u8]) -> Result<Instant> {
        let end = Instant::now() + LIMIT;
        let mut packet = [0; 32];
        packet[..4].copy_from_slice(b"LGP1");
        for (word, value) in packet[4..].as_chunks_mut::<4>().0.iter_mut().zip(args) {
            *word = value.to_le_bytes();
        }
        send(&mut self.wire, &packet, end)?;
        send(&mut self.wire, pixels, end)?;
        Ok(end)
    }

    pub(super) fn stage(&mut self, args: [u32; 7], pixels: &[u8]) -> Result<(Instant, Duration)> {
        let end = self.command(args, pixels)?;
        let sent = Instant::now();
        let mut us = [0; 4];
        for byte in &mut us {
            *byte = one(&mut self.wire, end)?;
        }
        let upload = Duration::from_micros(u32::from_le_bytes(us).into());
        if upload > LIMIT {
            return Err(ErrorKind::InvalidData.into());
        }
        self.expect(b'K', end)?;
        Ok((sent, upload))
    }

    pub(super) fn frame(&mut self, args: [u32; 7], pixels: &[u8]) -> Result<u32> {
        let end = self.command(args, pixels)?;
        let offset = self.next(end)?;
        // Grant only the following slot. The caller holds the next command
        // until the previous exchange has finished and a third slot is free.
        send(&mut self.flips, &[0], end)?;
        self.expect(b'K', end)?;
        Ok(offset)
    }
}

#[cfg(test)]
impl Pipes {
    pub(super) fn test_pair() -> Result<(Self, UnixStream, UnixStream)> {
        let (wire, commands) = UnixStream::pair()?;
        let (flips, callbacks) = UnixStream::pair()?;
        Ok((
            Self {
                wire,
                flips,
                previous: None,
            },
            commands,
            callbacks,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handed_off_channels_are_private_and_can_end_while_the_browser_continues() -> Result<()> {
        let (launcher, mut wire, mut flips) = Pipes::test_pair()?;
        let mut command = Command::new("lumo-cast");
        launcher.prepare(&mut command);
        let fd = |name: &str| {
            command
                .get_envs()
                .find(|(key, _)| *key == name)
                .and_then(|(_, value)| value?.to_str()?.parse().ok())
                .unwrap()
        };
        let a = fd("LUMO_CAST_VIDEO");
        let b = fd("LUMO_CAST_FLIP");
        assert!(Pipes::import(a, a).is_err());
        assert!(Pipes::import(a, 1).is_err());
        let mut screen = Pipes::import(a, b)?;
        wire.write_all(&[20, 0, 0, 0, b'K'])?;
        let (_, cost) = screen.stage([32, 0, 0, 0, 0, 0, 0], &[])?;
        assert_eq!(cost, Duration::from_micros(20));
        let mut packet = [0; 32];
        wire.set_read_timeout(Some(LIMIT))?;
        wire.read_exact(&mut packet)?;
        assert_eq!(&packet[..8], b"LGP1\x20\0\0\0");
        // The originals remain open in this process after helper import.
        // Dropping only the duplicates could leave the compositor blocked.
        screen.stop();
        flips.set_read_timeout(Some(LIMIT))?;
        assert_eq!(wire.read(&mut [0])?, 0);
        assert_eq!(flips.read(&mut [0])?, 0);
        Ok(())
    }

    #[test]
    fn four_checked_slots_before_commands_and_the_next_must_follow() -> Result<()> {
        let (mut pipes, mut wire, mut flips) = Pipes::test_pair()?;
        flips.write_all(&[2, 0, 1, 2, 0])?;
        wire.write_all(b"RK")?;
        let mut checked = 0;
        pipes.qualify(|address| {
            let pass = checked / 4;
            let i = checked % 4;
            let slot = [2, 0, 1, 2][pass];
            let x = [480, 1440][i % 2];
            let y = [270, 810][i / 2];
            assert_eq!(
                address,
                u64::from(START + slot * FRAME + (y * WIDTH + x) * 4)
            );
            checked += 1;
            Ok([0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff][(pass + i) % 4])
        })?;
        assert_eq!(checked, 16);
        assert_eq!(pipes.frame([11, 0, 0, 0, 0, 0, 0], &[])?, START);
        drop(pipes);
        let mut grants = Vec::new();
        flips.read_to_end(&mut grants)?;
        assert_eq!(grants, [0; 5]);
        let mut sent = Vec::new();
        wire.read_to_end(&mut sent)?;
        assert_eq!(sent.len(), 4 + 32);
        assert_eq!(&sent[..8], b"QQQQLGP1");
        assert_eq!(&sent[8..12], &11u32.to_le_bytes());
        Ok(())
    }

    #[test]
    fn no_grant_for_a_bad_marker_or_unexpected_slot() -> Result<()> {
        for slot in [0, 1, 2, 3, 255] {
            let (mut pipes, mut wire, mut flips) = Pipes::test_pair()?;
            // After slot 0 only slot 1 is valid. Give it the wrong marker.
            flips.write_all(&[0, slot])?;
            let mut colors = [0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff].into_iter();
            assert!(pipes.qualify(|_| Ok(colors.next().unwrap_or(0))).is_err());
            drop(pipes);
            let mut reply = Vec::new();
            flips.read_to_end(&mut reply)?;
            assert_eq!(reply, [0]);
            reply.clear();
            wire.read_to_end(&mut reply)?;
            assert_eq!(reply, b"Q");
        }
        Ok(())
    }

    #[test]
    fn a_callback_without_the_matching_command_reply_is_not_a_frame() -> Result<()> {
        let (mut pipes, mut wire, mut flips) = Pipes::test_pair()?;
        flips.write_all(&[0])?;
        wire.write_all(b"R")?;
        assert!(pipes.frame([11, 0, 0, 0, 0, 0, 0], &[]).is_err());
        assert_eq!(one(&mut flips, Instant::now() + LIMIT)?, 0);
        assert_eq!(
            one(&mut pipes.wire, Instant::now()).unwrap_err().kind(),
            ErrorKind::TimedOut
        );
        Ok(())
    }
}
