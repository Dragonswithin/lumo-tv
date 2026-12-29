// SPDX-License-Identifier: GPL-2.0-or-later
//! A second, independent check on the Base side of the viewer pipe.
//! Never treat the page, its DOM events or even a validated UI process
//! as the authority for timestamps, output addresses or playback state.
use super::*;
use std::io::{ErrorKind, Read};

const CLOCK_MAX: u64 = u64::MAX / 1_000;
const PCM_MAX: usize = 4_800 * 4;
const MOVIE_MAX: usize = 10 + 1920 * 1080 * 3 / 2;
const GAP: u32 = 0x100;
const DISCONT: u32 = 0x200;

pub(super) fn require(ok: bool) -> io::Result<()> {
    ok.then_some(())
        .ok_or_else(|| ErrorKind::InvalidData.into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Empty,
    Waiting,
    Playing,
    Paused,
    Flushed,
    Ended,
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Id {
    group: u32,
    pipeline: u32,
    track: u32,
    segment: u32,
    sequence: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Track {
    id: Id,
    pub generation: u32,
    pub phase: Phase,
    // Count this socket's validated transitions into PLAYING. The two
    // sockets can report the same pause in either order.
    pub play: u32,
    pub start: u64,
    pub base: u64,
    pub first: bool,
    last: u64,
    end: u64,
}

pub(super) enum Payload {
    Control(Phase),
    Picture(Frame),
    Sound(Block),
}

pub(super) struct Block {
    pub running: u64,
    pub duration: u64,
    pub bytes: Vec<u8>,
}

pub(super) struct Packet {
    pub stream: usize,
    pub check: Track,
    pub payload: Payload,
}

impl Track {
    // Only fixed numeric playback feedback can travel back to the
    // isolated audio sink. A delayed reply cannot steer a different play.
    pub fn feedback(self, state: u32, time: u64) -> [u8; 33] {
        let mut bytes = [0; 33];
        bytes[0] = 0xff;
        bytes[1..5].copy_from_slice(b"LCK1");
        for (word, value) in bytes[5..25].as_chunks_mut::<4>().0.iter_mut().zip([
            self.id.pipeline,
            self.id.track,
            self.id.segment,
            self.play,
            state,
        ]) {
            word.copy_from_slice(&value.to_le_bytes());
        }
        // Independently rounded timestamps on a clipped AAC boundary
        // can be one pair shorter than the worker's sample count.
        let sent = self.end.saturating_sub(self.base);
        bytes[25..].copy_from_slice(&time.min(sent).to_le_bytes());
        bytes
    }

    pub fn pairs(&self, other: &Self) -> bool {
        self.generation > 0
            && self.generation == other.generation
            && self.id.group == other.id.group
            && self.id.pipeline == other.id.pipeline
            && self.id.track != other.id.track
            && self.id.segment != other.id.segment
            && self.id.track != other.id.segment
            && self.id.segment != other.id.track
    }
}

impl Packet {
    /// The two GStreamer streams have independent segment sequence
    /// numbers. Count flushing boundaries on each one. No seek target,
    /// hard-coded key sequence or nominal frame rate enters this check.
    pub fn read(
        tag: [u8; 4],
        src: &mut impl Read,
        page: Option<&Frame>,
        tracks: &[Track; 2],
    ) -> io::Result<Self> {
        use Phase::*;
        let stream = match &tag {
            b"LWT2" => 0,
            b"LPC2" => 1,
            _ => return Err(ErrorKind::InvalidData.into()),
        };
        let mut r = tracks[stream];
        let other = tracks[1 - stream];
        let mut fields = [[0; 4]; 7];
        let mut times = [[0; 8]; 3];
        for field in &mut fields {
            src.read_exact(field)?;
        }
        for time in &mut times {
            src.read_exact(time)?;
        }
        let [group, pipeline, track, segment, sequence, op, n] = fields.map(u32::from_le_bytes);
        let [pts, running, duration] = times.map(u64::from_le_bytes);
        let id = Id {
            group,
            pipeline,
            track,
            segment,
            sequence,
        };
        let size = n as usize;
        require(
            group != 0
                && pipeline != 0
                && sequence != 0
                && pipeline < track
                && track < segment
                && duration <= CLOCK_MAX
                && pts.max(running) <= CLOCK_MAX - duration,
        )?;
        if op == 1 {
            // A flushing seek keeps the socket and the track. After
            // both EOS records WebKit can instead reopen its sinks.
            // STREAM_START then allocates new process-local IDs, even
            // when playbin kept its pipeline and group. The two stream
            // sequence numbers need not agree.
            let retired_pair = matches!(r.phase, Ended | Stopped)
                && r.phase == other.phase
                && r.generation == other.generation;
            // After Back, both sockets must close. The new pipeline
            // must postdate every identifier on the stopped pair.
            // A natural end can instead replay on the same playbin.
            if retired_pair && r.phase == Stopped {
                require(pipeline > r.id.segment.max(other.id.segment))?;
            }
            let reopening = matches!(r.phase, Ended | Stopped)
                && (retired_pair || other.generation == r.generation.saturating_add(1))
                && track > r.id.segment;
            require(
                n == 0
                    && duration == 0
                    && (r.phase == Empty
                        || reopening
                        || (r.phase == Flushed
                            && r.id.track == track
                            && r.id.segment < segment
                            && r.id.group == group
                            && r.id.pipeline == pipeline)),
            )?;
            r.generation = r.generation.checked_add(1).ok_or(ErrorKind::InvalidData)?;
            r.id = id;
            r.play = 0;
            r.start = pts;
            r.base = running;
            r.last = running;
            r.end = running;
            r.first = true;
            r.phase = Waiting;
            // The first new endpoint can replace the previous pipeline.
            // Its partner must match the new identity before playback.
            if other.generation != 0 && !retired_pair {
                require(
                    other.id.pipeline == pipeline
                        && other.id.group == group
                        && other.id.track != track
                        && other.id.segment != segment,
                )?;
                if r.generation == other.generation {
                    require(r.pairs(&other))?;
                }
            }
        } else {
            require(r.id == id)?;
        }
        let payload = if n == 0 {
            if op != 1 {
                require(pts | running | duration == 0)?;
                r.phase = match (op, r.phase) {
                    (2, Waiting | Paused) => {
                        r.play = r.play.checked_add(1).ok_or(ErrorKind::InvalidData)?;
                        Playing
                    }
                    (3, Waiting | Playing) => Paused,
                    (4, Playing | Paused | Ended) => Flushed,
                    (5, Playing | Paused) => Ended,
                    (6, Playing | Paused | Flushed) => Stopped,
                    _ => return Err(ErrorKind::InvalidData.into()),
                };
            }
            Payload::Control(r.phase)
        } else {
            let video = stream == 0;
            require(
                op & !(GAP | DISCONT) == 0
                    && (!r.first || op & DISCONT != 0)
                    && (r.phase == Playing || (video && r.first && r.phase == Paused))
                    && pts >= r.start
                    && running >= r.last,
            )?;
            let clock = running - r.base;
            // Only unit rate is supported. Each of the three nanosecond
            // clocks is floored independently on the wire.
            require((pts - r.start).abs_diff(clock) <= 1)?;
            let data = if video {
                require((16..=MOVIE_MAX).contains(&size))?;
                let mut prefix = [0; 10];
                src.read_exact(&mut prefix)?;
                let w = u16::from_le_bytes([prefix[4], prefix[5]]) as usize;
                let h = u16::from_le_bytes([prefix[6], prefix[7]]) as usize;
                require(
                    &prefix[..4] == b"LWV1"
                        && (2..=1920).contains(&w)
                        && (2..=1080).contains(&h)
                        && (w | h) & 1 == 0
                        && size == 10 + w * h * 3 / 2
                        && prefix[8] <= 1
                        && prefix[9] <= 1,
                )?;
                // Let the normal reader allocate the one I420 picture.
                let body = src.take((size - 10) as u64);
                let mut bytes = prefix.as_slice().chain(body);
                let Message::Picture(picture) = Message::following(&mut bytes, page)? else {
                    return Err(ErrorKind::InvalidData.into());
                };
                require(bytes.into_inner().1.limit() == 0)?;
                if op & GAP != 0 {
                    let pixels = &picture.video().ok_or(ErrorKind::InvalidData)?.planes;
                    let (y, uv) = pixels.split_at(w * h);
                    let black = if prefix[8] == 1 { 0 } else { 16 };
                    require(y.iter().all(|&v| v == black) && uv.iter().all(|&v| v == 128))?;
                }
                Payload::Picture(picture)
            } else {
                require(
                    size <= PCM_MAX
                        && size.is_multiple_of(4)
                        && duration == u64::from(n / 4) * 1_000_000 / 48_000
                        && (r.first || (running > r.last && running + 22 >= r.end)),
                )?;
                let mut bytes = vec![0; size];
                src.read_exact(&mut bytes)?;
                if op & GAP != 0 {
                    bytes.fill(0);
                }
                Payload::Sound(Block {
                    running: clock,
                    duration,
                    bytes,
                })
            };
            r.last = running;
            r.end = running + duration;
            r.first = false;
            data
        };
        Ok(Self {
            stream,
            check: r,
            payload,
        })
    }
}
