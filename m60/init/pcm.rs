// SPDX-License-Identifier: GPL-2.0-or-later
//! Timed, signed stereo output for the lab clip. The guest publishes a
//! trace in shared emulator RAM, independent of the HDMI control port.
use crate::{Result, media, uio::Device};
use std::{
    sync::{
        atomic::{Ordering, fence},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const BLOCK: usize = media::RATE / 100; // 10 ms
pub const PERIOD: Duration = Duration::from_millis(10);
const SLOTS: usize = 64;
const STRIDE: usize = 2048;
const HEADER: usize = 4096;
const _: () = assert!(20 + BLOCK * 4 <= STRIDE && media::RATE.is_multiple_of(BLOCK));

// A linear preview level with a fixed peak cap. This has no relationship
// to the gain of an actual amplifier or the volume of physical speakers.
fn scale(pair: u32, level: u8) -> u32 {
    let one = |s: i16| {
        let sample = i32::from(s.clamp(-4096, 4096)) * i32::from(level.min(100)) / 100;
        u32::from(sample as u16)
    };
    one(pair as i16) | (one((pair >> 16) as i16) << 16)
}

// A 10 ms crossfade avoids a discontinuity when the remote changes tracks.
fn fade(old: u32, new: u32, index: usize) -> u32 {
    let blend = |a: i16, b: i16| {
        let last = (BLOCK - 1) as i32;
        let i = index as i32;
        let sample = (i32::from(a) * (last - i) + i32::from(b) * i) / last;
        u32::from(sample as u16)
    };
    blend(old as i16, new as i16) | (blend((old >> 16) as i16, (new >> 16) as i16) << 16)
}

enum Command {
    Play(Instant, u8, bool),
    Seek(usize),
    Pause,
    Stop,
}

pub struct Sound {
    tx: mpsc::Sender<Command>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Sound {
    pub fn open(pages: media::Pages, timeline: media::Timeline, first: usize) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (ready, wait) = mpsc::sync_channel(0);
        let worker = thread::spawn(move || {
            let output =
                Device::open("virtual-media").and_then(|dev| dev.map(0, HEADER + SLOTS * STRIDE));
            let Ok(ram) = output else { return };
            let restart = |block: usize| {
                let epoch = ram.word(0).wrapping_add(1).max(1);
                ram.put_word(0, 0);
                fence(Ordering::SeqCst);
                ram.put_word(4, 0);
                ram.put_word(8, block as u32);
                ram.put_word(12, block as u32);
                fence(Ordering::Release);
                ram.put_word(0, epoch);
                epoch
            };
            let mut epoch = restart(first);
            if ready.send(()).is_err() {
                return;
            }
            let mut current: Option<(Instant, u8, bool)> = None;
            let mut mix = None;
            let mut next = first;
            loop {
                let command = match current {
                    Some((origin, _, _)) if next < timeline.seconds() * 100 => {
                        let deadline = origin + PERIOD * next as u32;
                        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    }
                    _ => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match command {
                    Ok(Command::Play(start, volume, alternate)) => {
                        current = Some((start, volume, alternate));
                        ram.put_word(4, 1);
                    }
                    Ok(Command::Pause) => {
                        current = None;
                        ram.put_word(4, 0);
                    }
                    Ok(Command::Seek(block)) => {
                        current = None;
                        mix = None;
                        next = block;
                        epoch = restart(next);
                    }
                    Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        let (start, level, alternate) = current.unwrap();
                        let Some(part) = pages.get(next / 100) else {
                            current = None;
                            ram.put_word(4, 0);
                            continue;
                        };
                        let offset = HEADER + next % SLOTS * STRIDE;
                        // Invalidate before reuse. Publish the sequence last so
                        // the reader can detect torn slots and skipped blocks.
                        ram.put_word(offset, 0);
                        fence(Ordering::SeqCst);
                        ram.put_word(offset + 4, epoch);
                        ram.put_word(offset + 12, u32::from(level));
                        let first = next % 100 * BLOCK;
                        let old = mix.replace(alternate).unwrap_or(alternate);
                        let chunk = &part.stereo(alternate)[first..first + BLOCK];
                        let previous = &part.stereo(old)[first..first + BLOCK];
                        for (i, &pair) in chunk.iter().enumerate() {
                            let pair = if old == alternate {
                                pair
                            } else {
                                fade(previous[i], pair, i)
                            };
                            ram.put_word(offset + 16 + 4 * i, scale(pair, level));
                        }
                        // A 32-bit microsecond timestamp wraps after 71 minutes.
                        let time = start.elapsed().as_micros() as u64;
                        ram.put_word(offset + 8, time as u32);
                        ram.put_word(offset + 16 + BLOCK * 4, (time >> 32) as u32);
                        fence(Ordering::Release);
                        next += 1;
                        ram.put_word(offset, next as u32);
                        fence(Ordering::Release);
                        ram.put_word(8, next as u32);
                    }
                }
            }
            ram.put_word(4, 0);
        });
        wait.recv().map_err(|_| "PCM output unavailable")?;
        Ok(Self {
            tx,
            worker: Some(worker),
        })
    }

    pub fn set(&self, start: Option<Instant>, volume: u8, alternate: bool) -> Result<()> {
        let command = start.map_or(Command::Pause, |t| Command::Play(t, volume, alternate));
        self.tx.send(command).map_err(|_| "PCM output stopped")
    }

    pub fn seek(&self, block: usize) -> Result<()> {
        self.tx
            .send(Command::Seek(block))
            .map_err(|_| "PCM output stopped")
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
        if let Some(thread) = self.worker.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn crossfade_is_one_block_and_keeps_the_channels_separate() {
    let old = 0x7fff_8000;
    let new = 0x8000_7fff;
    assert_eq!(fade(old, new, 0), old);
    assert_eq!(fade(old, new, BLOCK - 1), new);
    for i in 0..BLOCK {
        assert_eq!(fade(old, old, i), old);
    }
    let middle = fade(old, new, BLOCK / 2);
    assert!((middle as i16) > 0 && ((middle >> 16) as i16) < 0);
}

#[test]
fn stereo_preserves_sign_channel_order_and_peak_limit() {
    let pair = |l: i16, r: i16| u32::from(l as u16) | (u32::from(r as u16) << 16);
    assert_eq!(scale(pair(2200, -3300), 20), pair(440, -660));
    assert_eq!(scale(pair(-55, 101), 50), pair(-27, 50));
    assert_eq!(scale(pair(i16::MIN, i16::MAX), 100), pair(-4096, 4096));
    assert_eq!(scale(pair(i16::MAX, i16::MIN), 0), 0);
}
