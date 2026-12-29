// SPDX-License-Identifier: GPL-2.0-or-later
//! Isolated Web PCM timeline. No device, renderer or Cast connection.
//!
//! Base owns one [Visit] per Web child, including ticket zero. Only an
//! authorized play or a completed flushing seek may call [Visit::begin].
//! Epochs start at one and advance by one without wrapping. A [Segment]
//! is a revocable handle, never an authority supplied by a page. Drop the
//! owner or call [Visit::revoke] on exit, input change, lost renderer or
//! child failure. This invalidates every copy, including queued jobs.
//! A worker reporting a terminal error calls [Segment::revoke], which
//! closes the visit only while that epoch is still current.
//! [Segment::identity] returns the ticket and epoch for correlation. Use
//! [Segment::same_visit] to check ownership even if a ticket is reused.
//!
//! The reader validates track identity, flags and 1x interleaved 48 kHz
//! S16LE stereo before calling [Segment::push], [Segment::gap] or
//! [Segment::end]. Supply at most 4,800 stereo pairs (19,200 bytes)
//! per packet. A gap supplies a pair count instead of untrusted samples.
//! Times are microseconds relative to this segment, even
//! after a non-flushing pause. The first packet may start up to 100 ms
//! late. Preserve its timestamp. Longer holes require explicit zero-filled
//! gap records. Timestamps use the total stereo pair count, never a sum
//! of independently rounded durations. At the first packet boundary only,
//! tolerate one clipped pair of skew without discarding any actual PCM.
//! [Segment::origin_us] is the absolute media start supplied to begin.
//! [Packet::running_us] timestamps the first pair of [Packet::samples]
//! on the relative clock. The packet can be a suffix after a pause.
//!
//! Only Base reports a successful layer exchange via [Segment::present].
//! Supply the actual exchanged picture serial and this visit's count of
//! distinct displayed samples (video exchanges minus redraws). Both must
//! advance, including after a pause. Begin and resume require a strictly
//! newer first serial than the previous fence and all observed exchanges.
//! [Segment::displayed] records the first and most recent accepted times.
//! No frame within 2 s or no new sample within 350 ms revokes the visit.
//! Use [Segment::deadline] to wake the owner. A worker must poll [Segment::alive]
//! even when no packets arrive and check [Segment::playable] before any
//! audible operation. An expired grant cannot be revived by a late frame.
//! In the early priming experiment [Segment::primed] lets the owner release
//! the first picture after the worker has measured its silent startup.
//! Keep reading both tracks while waiting. This signal never counts as a
//! presentation, opens an output, or extends either deadline.
//!
//! One chips worker calls [Segment::next] with the measured audio clock,
//! then [Segment::accepted] only after a successful write. A full output
//! ring leaves the same data available. If a pause overtook a successful
//! write, acceptance records it for the frozen clock and returns
//! [ErrorKind::Interrupted]. No locks cross a hardware operation. Check
//! the grant again after blocking operations. At most 250 ms can be handed
//! to the output ahead of the clock. Pending and submitted but unplayed
//! packets share a one-second, 128-packet limit. A malformed current
//! stream, overrun or clock regression closes the visit. Obsolete handles
//! cannot close a successor.
//!
//! [Segment::request_pause] cuts permission before the key goes to WebKit.
//! Check [Segment::interrupted] without a queue lock during slow work.
//! On [Segment::pause_requested] the worker mutes, stops and records the position
//! with [Segment::pause_at]. For non-flushing [Segment::resume], reopen
//! at [Segment::position_us] and continue the same producer timeline.
//! Already submitted, unheard PCM is replayed exactly once. A flushing
//! seek instead calls [Segment::seek] immediately and then [Visit::begin]
//! with fresh tracks. Neither path may open behind a held or redrawn
//! picture. End of input only permits the remaining audio to drain. Keep
//! reporting position until [Segment::drained] or an explicit revocation.
//!
//! During [Segment::pause_requested], the owner can latch one resume
//! intent. Only send it to the player and call [Segment::resume] after
//! [Segment::paused] confirms the worker has frozen the clock and released
//! the decoder. Drop that intent on a seek, loss of the grant or drain.
//! At natural EOS, wait for [Segment::settled] before dropping the owner
//! if the output tail should be heard. A revoked or superseded segment
//! cannot report readiness. Cancellation itself never waits on settlement.
//!
//! [Segment::clock] gives the reverse path one coherent sample. Times are
//! relative to this track pair, independent of the source PTS. State 1
//! covers priming and hold, including a resume at a nonzero frozen base.
//! State 2 starts only when the timer has advanced beyond that base. State
//! 3 means the submitted stream drained. Its position never exceeds the
//! exact PCM endpoint, even if the worker observed the end a poll late.
//! [Clock::age_us] dates the worker observation, including freeze before
//! fade. UI pulses, arrivals and repeated reads cannot refresh this age.
use std::collections::VecDeque;
use std::io::{ErrorKind, Result};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const FIRST: Duration = Duration::from_secs(2);
const FRESH: Duration = Duration::from_millis(350);
pub(super) const LEAD_US: u64 = 250_000;
const PAIR: usize = 4;
const MAX_PACKET: usize = 4_800 * PAIR;
const MAX_BYTES: usize = 48_000 * PAIR;
const MAX_BLOCKS: usize = 128;

// Six pairs span exactly 125 microseconds. Divide before multiplying,
// particularly on 32-bit ARM and for long streams.
fn micros(pairs: u64) -> Result<u64> {
    (pairs / 6)
        .checked_mul(125)
        .and_then(|n| n.checked_add(pairs % 6 * 125 / 6))
        .ok_or(ErrorKind::InvalidData.into())
}

fn first_unheard(us: u64) -> u64 {
    us / 125 * 6 + (us % 125 * 6).div_ceil(125)
}

#[derive(Default)]
struct Timeline {
    first_us: u64,
    skew_pairs: i64,
    second: bool,
    received: u64,
    submitted: u64,
    position: u64,
    ended: bool,
    bytes: usize,
    blocks: VecDeque<Block>,
}

struct Block {
    first: u64,
    end: u64,
    data: Arc<[u8]>,
}

/// Immutable view into a queued packet. Never retain it across a turn.
pub struct Packet {
    epoch: u64,
    first: u64,
    end: u64,
    running: u64,
    data: Arc<[u8]>,
    skip: usize,
}

impl Packet {
    pub fn running_us(&self) -> u64 {
        self.running
    }

    pub fn samples(&self) -> &[u8] {
        &self.data[self.skip..]
    }
}

impl Timeline {
    fn time(&self, pair: u64) -> Result<u64> {
        self.first_us
            .checked_add(micros(pair)?)
            .ok_or(ErrorKind::InvalidData.into())
    }

    fn push(&mut self, origin: u64, running: u64, duration: u64, data: Vec<u8>) -> Result<()> {
        let bytes = data.len();
        if self.ended || !(PAIR..=MAX_PACKET).contains(&bytes) || !bytes.is_multiple_of(PAIR) {
            return Err(ErrorKind::InvalidData.into());
        }
        if self.blocks.len() >= MAX_BLOCKS || self.bytes + bytes > MAX_BYTES {
            return Err(ErrorKind::WouldBlock.into());
        }
        let pairs = (bytes / PAIR) as u64;
        if duration.abs_diff(micros(pairs)?) > 1 {
            return Err(ErrorKind::InvalidData.into());
        }
        if self.received == 0 {
            if running > 100_000 {
                return Err(ErrorKind::InvalidData.into());
            }
            self.first_us = running;
        } else {
            if self.second {
                let expected = self.time(self.received)?;
                if running.abs_diff(expected) > 1 {
                    self.skew_pairs = if running < expected { -1 } else { 1 };
                }
            }
            let at = self
                .received
                .checked_add_signed(self.skew_pairs)
                .ok_or(ErrorKind::InvalidData)?;
            if running <= self.first_us || running.abs_diff(self.time(at)?) > 1 {
                return Err(ErrorKind::InvalidData.into());
            }
        }
        let end = self
            .received
            .checked_add(pairs)
            .ok_or(ErrorKind::InvalidData)?;
        origin
            .checked_add(self.time(end)?)
            .ok_or(ErrorKind::InvalidData)?;
        origin
            .checked_add(running)
            .and_then(|t| t.checked_add(duration))
            .ok_or(ErrorKind::InvalidData)?;
        self.blocks.push_back(Block {
            first: self.received,
            end,
            data: data.into(),
        });
        self.second = self.received == 0;
        self.received = end;
        self.bytes += bytes;
        Ok(())
    }

    // Never discard an unsubmitted sample, even if the clock jumps.
    fn advance(&mut self, origin: u64, position: u64, pause: bool) -> Result<bool> {
        let done = self.ended && self.submitted == self.received;
        if origin.checked_add(position).is_none()
            || position < self.position
            || (!done && position > self.time(self.submitted)?)
        {
            return Err(ErrorKind::InvalidData.into());
        }
        self.position = position;
        let heard = first_unheard(position.saturating_sub(self.first_us)).min(self.submitted);
        while self.blocks.front().is_some_and(|b| b.end <= heard) {
            self.bytes -= self.blocks.pop_front().unwrap().data.len();
        }
        if pause {
            self.submitted = heard;
        }
        Ok(done && heard == self.received && (pause || position >= self.time(self.received)?))
    }

    fn packet(&self, epoch: u64) -> Result<Option<Packet>> {
        let Some(b) = self.blocks.iter().find(|b| b.end > self.submitted) else {
            return Ok(None);
        };
        if self.time(b.end)?.saturating_sub(self.position) > LEAD_US {
            return Ok(None);
        }
        Ok(Some(Packet {
            epoch,
            first: self.submitted,
            end: b.end,
            running: self.time(self.submitted)?,
            data: b.data.clone(),
            skip: (self.submitted - b.first) as usize * PAIR,
        }))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Playing,
    Pausing,
    Paused,
    Seeking,
    Drained,
}

#[derive(Default)]
struct State {
    epoch: u64,
    phase: Phase,
    primed: bool,
    settled: bool,
    base: u64,
    sampled: Option<Instant>,
    serial: u32,
    distinct: u32,
    fence: u32,
    opened: Option<Instant>,
    first: Option<Instant>,
    last: Option<Instant>,
    audio: Timeline,
}

impl State {
    fn deadline(&self) -> Option<Instant> {
        match self.last {
            Some(t) => t.checked_add(FRESH),
            None => self.opened?.checked_add(FIRST),
        }
    }

    fn check_age(&mut self, core: &Core, now: Instant) -> Result<()> {
        if self.phase == Phase::Playing && self.deadline().is_none_or(|t| now >= t) {
            core.abort(self);
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

struct Core {
    ticket: u64,
    closed: AtomicBool,
    live: AtomicU64,
    state: Mutex<State>,
}

impl Core {
    fn revoke(&self) {
        self.closed.store(true, Ordering::Release);
        self.live.store(0, Ordering::Release);
        if let Ok(mut s) = self.state.lock() {
            s.audio = Timeline::default();
        }
    }

    fn state(&self) -> Result<MutexGuard<'_, State>> {
        let state = self.state.lock().map_err(|_| ErrorKind::BrokenPipe)?;
        if self.closed.load(Ordering::Acquire) {
            return Err(ErrorKind::BrokenPipe.into());
        }
        Ok(state)
    }

    fn abort(&self, state: &mut State) {
        self.closed.store(true, Ordering::Release);
        self.live.store(0, Ordering::Release);
        state.audio = Timeline::default();
    }

    fn start(
        self: &Arc<Self>,
        state: &mut State,
        epoch: u64,
        origin: u64,
        fence: u32,
        now: Instant,
    ) -> Result<Segment> {
        if state.epoch.checked_add(1) != Some(epoch)
            || fence <= state.serial
            || fence <= state.fence
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        state.epoch = epoch;
        state.base = if state.phase == Phase::Paused {
            state.audio.position
        } else {
            0
        };
        state.sampled = None;
        state.phase = Phase::Playing;
        state.primed = false;
        state.settled = false;
        state.fence = fence;
        state.opened = Some(now);
        state.first = None;
        state.last = None;
        self.live.store(epoch, Ordering::Release);
        Ok(Segment {
            core: self.clone(),
            epoch,
            origin,
        })
    }
}

/// Unique owner. Only the owner can begin an independent stream.
pub struct Visit(Arc<Core>);

impl Visit {
    pub fn new(ticket: u64) -> Self {
        Self(Arc::new(Core {
            ticket,
            closed: AtomicBool::new(false),
            live: AtomicU64::new(0),
            state: Mutex::default(),
        }))
    }

    pub fn begin(
        &self,
        epoch: u64,
        origin_us: u64,
        first_video_serial: u32,
        now: Instant,
    ) -> Result<Segment> {
        let mut s = self.0.state()?;
        if !matches!(s.phase, Phase::Idle | Phase::Seeking | Phase::Drained) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let next = self
            .0
            .start(&mut s, epoch, origin_us, first_video_serial, now)?;
        s.audio = Timeline::default();
        Ok(next)
    }

    pub fn revoke(&self) {
        self.0.revoke();
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        self.revoke();
    }
}

/// Capability for one epoch only. A ticket is diagnostic, never a key.
#[derive(Clone)]
pub struct Segment {
    core: Arc<Core>,
    epoch: u64,
    origin: u64,
}

/// One measurement for the current epoch. A committed write by itself is
/// not a clock sample. A newly started epoch has no sample yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// 1 preparing or held, 2 advancing, 3 drained.
    pub state: u32,
    pub position_us: u64,
    /// Elapsed since the worker measured this epoch, or None before that.
    pub age_us: Option<u64>,
}

impl std::fmt::Debug for Segment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebAudioSegment").finish_non_exhaustive()
    }
}

impl Segment {
    pub fn identity(&self) -> (u64, u64) {
        (self.core.ticket, self.epoch)
    }

    pub fn origin_us(&self) -> u64 {
        self.origin
    }

    /// Compare grants by allocation, even if the TV reuses a ticket.
    pub fn same_visit(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.core, &other.core)
    }

    fn current(&self) -> Result<MutexGuard<'_, State>> {
        let s = self.core.state()?;
        if s.epoch != self.epoch {
            return Err(ErrorKind::Interrupted.into());
        }
        Ok(s)
    }

    fn live(&self, now: Instant) -> Result<MutexGuard<'_, State>> {
        let mut s = self.current()?;
        if self.interrupted() {
            return Err(ErrorKind::Interrupted.into());
        }
        s.check_age(&self.core, now)?;
        Ok(s)
    }

    /// Immediate cancellation barrier. Use alive() for clock expiry too.
    pub fn interrupted(&self) -> bool {
        self.core.closed.load(Ordering::Acquire)
            || self.core.live.load(Ordering::Acquire) != self.epoch
    }

    pub fn alive(&self, now: Instant) -> bool {
        self.live(now).is_ok()
    }

    pub fn deadline(&self) -> Option<Instant> {
        let s = self.current().ok()?;
        if self.interrupted() {
            return None;
        }
        s.deadline()
    }

    pub fn playable(&self, now: Instant) -> bool {
        self.live(now)
            .is_ok_and(|s| s.last.is_some() && !s.audio.blocks.is_empty())
    }

    /// Enough for a muted decoder to start generating silence. This
    /// alone never permits a gate change or submitting page samples.
    pub(super) fn has_pcm(&self, now: Instant) -> bool {
        self.live(now).is_ok_and(|s| !s.audio.blocks.is_empty())
    }

    /// Only the worker with an active silent decoder can publish this
    /// handoff. The ordinary, display-first control never sets it.
    pub(super) fn mark_primed(&self, now: Instant) -> Result<()> {
        let mut s = self.live(now)?;
        if s.audio.blocks.is_empty() {
            return Err(ErrorKind::InvalidData.into());
        }
        s.primed = true;
        Ok(())
    }

    /// True only while this epoch owns a live, cleared early decoder.
    pub fn primed(&self) -> bool {
        self.live(Instant::now()).is_ok_and(|s| s.primed)
    }

    pub fn position_us(&self) -> Result<u64> {
        Ok(self.current()?.audio.position)
    }

    pub fn clock(&self, now: Instant) -> Result<Clock> {
        let mut s = self.current()?;
        s.check_age(&self.core, now)?;
        let state = match s.phase {
            Phase::Playing if self.interrupted() => return Err(ErrorKind::Interrupted.into()),
            Phase::Playing if s.audio.position > s.base && s.sampled.is_some() => 2,
            Phase::Playing | Phase::Pausing | Phase::Paused => 1,
            Phase::Drained => 3,
            Phase::Idle | Phase::Seeking => return Err(ErrorKind::Interrupted.into()),
        };
        let mut position_us = s.audio.position;
        if s.phase == Phase::Drained {
            position_us = position_us.min(s.audio.time(s.audio.received)?);
        }
        Ok(Clock {
            state,
            position_us,
            age_us: s.sampled.map(|at| {
                u64::try_from(now.saturating_duration_since(at).as_micros()).unwrap_or(u64::MAX)
            }),
        })
    }

    pub fn present(&self, serial: u32, distinct: u32, now: Instant) -> Result<bool> {
        let mut s = self.live(now)?;
        if s.last.or(s.opened).is_some_and(|t| now < t) {
            return Ok(false);
        }
        let sample = serial >= s.fence && serial > s.serial && distinct > s.distinct;
        // A late old sample before the fence must not be counted again
        // by a subsequent overlay bearing a newer picture serial.
        s.serial = s.serial.max(serial);
        s.distinct = s.distinct.max(distinct);
        if !sample {
            return Ok(false);
        }
        s.first.get_or_insert(now);
        s.last = Some(now);
        Ok(true)
    }

    pub fn displayed(&self) -> Result<Option<(Instant, Instant)>> {
        let s = self.current()?;
        Ok(s.first.zip(s.last))
    }

    pub fn push(&self, running_us: u64, duration_us: u64, data: Vec<u8>) -> Result<()> {
        let mut s = self.live(Instant::now())?;
        s.audio
            .push(self.origin, running_us, duration_us, data)
            .inspect_err(|_| self.core.abort(&mut s))
    }

    pub fn gap(&self, running_us: u64, duration_us: u64, pairs: usize) -> Result<()> {
        // Ignore any unspecified GAP payload. Bound the allocation first.
        let bytes = pairs
            .checked_mul(PAIR)
            .filter(|&n| n <= MAX_PACKET)
            .unwrap_or(0);
        self.push(running_us, duration_us, vec![0; bytes])
    }

    pub fn end(&self) -> Result<()> {
        let mut s = self.live(Instant::now())?;
        if s.audio.ended || s.audio.received == 0 {
            self.core.abort(&mut s);
            return Err(ErrorKind::InvalidData.into());
        }
        s.audio.ended = true;
        Ok(())
    }

    pub fn next(&self, position_us: u64, now: Instant) -> Result<Option<Packet>> {
        self.next_at(position_us, now, now)
    }

    // All writes in one batch use the same timer observation. Check the
    // permission at each write with a fresh time independently of it.
    pub(super) fn next_at(
        &self,
        position_us: u64,
        sampled: Instant,
        now: Instant,
    ) -> Result<Option<Packet>> {
        let mut s = self.live(now)?;
        if s.last.is_none() || s.audio.received == 0 {
            return Ok(None);
        }
        let drained = s
            .audio
            .advance(self.origin, position_us, false)
            .inspect_err(|_| self.core.abort(&mut s))?;
        s.sampled = Some(sampled);
        if drained {
            s.phase = Phase::Drained;
            self.core.live.store(0, Ordering::Release);
            return Ok(None);
        }
        s.audio.packet(self.epoch)
    }

    pub fn accepted(&self, packet: &Packet, now: Instant) -> Result<()> {
        let mut s = self.current()?;
        if !matches!(s.phase, Phase::Playing | Phase::Pausing) {
            return Err(ErrorKind::Interrupted.into());
        }
        s.check_age(&self.core, now)?;
        if packet.epoch != self.epoch
            || packet.first != s.audio.submitted
            || !s
                .audio
                .blocks
                .iter()
                .any(|b| b.end == packet.end && Arc::ptr_eq(&b.data, &packet.data))
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        s.audio.submitted = packet.end;
        if self.interrupted() {
            return Err(ErrorKind::Interrupted.into());
        }
        Ok(())
    }

    pub fn drained(&self) -> bool {
        self.current().is_ok_and(|s| s.phase == Phase::Drained)
    }

    /// The worker has closed the outputs after the measured end and tail.
    pub fn settled(&self) -> bool {
        self.current().is_ok_and(|s| s.settled)
    }

    pub(super) fn settle(&self) {
        if let Ok(mut s) = self.current()
            && s.phase == Phase::Drained
        {
            s.settled = true;
        }
    }

    /// A paused, drained or seeking owner can retain the muted route,
    /// including while the successor's job is still in transit.
    pub(super) fn owns_route(&self) -> bool {
        self.core.state().is_ok()
    }

    pub(super) fn began_after(&self, barrier: Instant) -> bool {
        self.current()
            .is_ok_and(|s| s.opened.is_some_and(|t| t > barrier))
    }

    /// Losing the route (standby, input change, Cast or hardware error)
    /// invalidates even a successor whose job is still on its way.
    pub(super) fn lose_route(&self) {
        self.core.revoke();
    }

    fn interrupt(&self) -> bool {
        self.core
            .live
            .compare_exchange(self.epoch, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn revoke(&self) {
        self.interrupt();
        if let Ok(mut s) = self.current() {
            self.core.abort(&mut s);
        }
    }

    pub fn request_pause(&self) -> Result<()> {
        if !self.interrupt() {
            return Err(ErrorKind::Interrupted.into());
        }
        let mut s = self.current()?;
        if s.phase != Phase::Playing {
            return Err(ErrorKind::Interrupted.into());
        }
        s.check_age(&self.core, Instant::now())?;
        s.phase = Phase::Pausing;
        Ok(())
    }

    pub fn pause_requested(&self) -> bool {
        self.current().is_ok_and(|s| s.phase == Phase::Pausing)
    }

    pub fn paused(&self) -> bool {
        self.current().is_ok_and(|s| s.phase == Phase::Paused)
    }

    pub fn pause_at(&self, position_us: u64) -> Result<()> {
        self.freeze(position_us, Some(Instant::now()))
    }

    pub(super) fn freeze(&self, position_us: u64, sampled: Option<Instant>) -> Result<()> {
        let mut s = self.current()?;
        if s.phase != Phase::Pausing {
            return Err(ErrorKind::Interrupted.into());
        }
        s.phase = if s
            .audio
            .advance(self.origin, position_us, true)
            .inspect_err(|_| self.core.abort(&mut s))?
        {
            Phase::Drained
        } else {
            Phase::Paused
        };
        s.sampled = sampled;
        Ok(())
    }

    pub fn resume(&self, epoch: u64, first_video_serial: u32, now: Instant) -> Result<Segment> {
        let mut s = self.current()?;
        if s.phase != Phase::Paused {
            return Err(ErrorKind::InvalidInput.into());
        }
        self.core
            .start(&mut s, epoch, self.origin, first_video_serial, now)
    }

    pub fn seek(&self) -> Result<()> {
        self.interrupt();
        let mut s = self.current()?;
        if !matches!(s.phase, Phase::Playing | Phase::Pausing | Phase::Paused) {
            return Err(ErrorKind::Interrupted.into());
        }
        s.check_age(&self.core, Instant::now())?;
        s.phase = Phase::Seeking;
        s.audio = Timeline::default();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
