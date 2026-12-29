// SPDX-License-Identifier: GPL-2.0-or-later
//! Private 12 s cues.sh experiment. Only the chips worker touches Sound or Audio.
//! A seek or resume requires a fresh, independently authorized handle.
use super::audio::Audio;
use super::{PER_LOOK, PLAYING, Player, STALLED, Turn, observe};
use crate::input::Input;
use crate::note;
use crate::sound::Sound;
use lumo_line::cast::media::sound_prefix;
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const LIVE: u8 = 0;
const REVOKED: u8 = 1;
const DRAINED: u8 = 2;
const HELD: u8 = 3;
const SECOND: usize = 48_000 * 4;
// The clipped AAC end can carry one extra stereo pair.
const PAIRS: usize = 12 * 48_000;

// The M60 model can retain 960 speaker pairs (20 ms) while its counter
// stands still across a seek. Advance a new clock through silence before
// opening either gate. Allow another worker tick and 2 ms for rounding.
const CLEAR_US: i64 = 32_000;
// Fit the measured 165 ms amplifier rise and scheduling margin inside
// one 250 ms PCM packet. This applies only to the silent cue fixture.
const LEAD_US: i64 = 240_000;
const SILENCE: &[u8] = &[0; (SECOND as i64 * LEAD_US / 1_000_000) as usize];

fn ready_to_open(clock: i64, elapsed: Duration) -> Result<bool> {
    // Reserve one final worker tick beyond the normal rise time.
    let last = LEAD_US - (crate::amplifier::RISE + PLAYING).as_micros() as i64;
    if !(0..=last).contains(&clock) || elapsed.as_micros() > last as u128 {
        return Err(ErrorKind::TimedOut.into());
    }
    Ok(clock >= CLEAR_US)
}

fn alignment(
    block: &Block,
    lead: i64,
    clock: i64,
    elapsed: i64,
    silence: i64,
) -> Result<(i64, i64)> {
    let first_end = lead + (block.samples.len() / 4 * 125 / 6) as i64;
    if !(0..=lead).contains(&clock) || first_end > silence {
        return Err(ErrorKind::InvalidData.into());
    }
    // Account for time already consumed by the new clock. Keep the first
    // packet intact and trim only the verified quiet part of the fixture.
    let offset = (block.running + elapsed - clock).clamp(0, silence - first_end);
    Ok((first_end, offset))
}

struct Block {
    arrival: Instant,
    running: i64,
    samples: Box<[u8]>,
}

struct Queue {
    blocks: VecDeque<Arc<Block>>,
    bytes: usize,
    pairs: usize,
    until: i64,
    ended: bool,
    updated: Instant,
}

/// Trusted producer only. Never hold the queue across a device operation.
pub struct WebPcm {
    visit: u64,
    generation: u64,
    state: AtomicU8,
    queue: Mutex<Queue>,
    // Only the controls experiment retains muted ownership between segments.
    lease: Option<Arc<AtomicBool>>,
    presented: AtomicBool,
    limit: usize,
}

impl std::fmt::Debug for WebPcm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebPcm")
            .field("active", &self.active())
            .finish_non_exhaustive()
    }
}

impl WebPcm {
    pub fn new(visit: u64, generation: u64) -> Arc<Self> {
        Self::build(visit, generation, PAIRS, None)
    }

    pub fn segment(visit: u64, generation: u32, frame: u32, lease: Arc<AtomicBool>) -> Arc<Self> {
        if !(1..=4).contains(&generation) || frame > 264 || !matches!(frame % 24, 0 | 1 | 17..=23) {
            lease.store(false, Ordering::Release);
            return Self::build(visit, 0, 0, Some(lease));
        }
        Self::build(
            visit,
            generation.into(),
            PAIRS - frame as usize * 2000,
            Some(lease),
        )
    }

    fn build(
        visit: u64,
        generation: u64,
        limit: usize,
        lease: Option<Arc<AtomicBool>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            visit,
            generation,
            presented: AtomicBool::new(lease.is_none()),
            lease,
            limit,
            state: AtomicU8::new(if generation == 0 { REVOKED } else { LIVE }),
            queue: Mutex::new(Queue {
                blocks: VecDeque::new(),
                bytes: 0,
                pairs: 0,
                until: 0,
                ended: false,
                updated: Instant::now(),
            }),
        })
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn active(&self) -> bool {
        self.state.load(Ordering::Acquire) == LIVE && self.authorized()
    }

    fn authorized(&self) -> bool {
        self.lease
            .as_ref()
            .is_none_or(|token| token.load(Ordering::Acquire))
    }

    pub fn presented(&self) {
        self.presented.store(true, Ordering::Release);
    }

    pub fn picture_ready(&self) -> bool {
        self.presented.load(Ordering::Acquire)
    }

    fn holding(&self) -> bool {
        self.lease.is_some()
            && self.authorized()
            && matches!(self.state.load(Ordering::Acquire), HELD | DRAINED)
    }

    fn replaces(&self, old: &Self) -> bool {
        old.holding()
            && self.active()
            && old.visit == self.visit
            && old.generation + 1 == self.generation
            && matches!((&self.lease, &old.lease), (Some(a), Some(b)) if Arc::ptr_eq(a, b))
    }

    pub fn interrupt(&self) -> bool {
        if self.lease.is_none()
            || !self.authorized()
            || self
                .state
                .compare_exchange(LIVE, HELD, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return false;
        }
        self.discard();
        true
    }

    pub fn drained(&self) -> bool {
        self.state.load(Ordering::Acquire) == DRAINED
    }

    pub fn revoke(&self) {
        if self
            .state
            .compare_exchange(LIVE, REVOKED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            && let Some(owner) = &self.lease
        {
            owner.store(false, Ordering::Release);
        }
        self.discard();
    }

    fn discard(&self) {
        let mut q = self.queue();
        q.blocks.clear();
        q.bytes = 0;
    }

    fn submit(&self, block: Option<Block>) -> Result<()> {
        let mut q = self.queue();
        if !self.active() {
            return Err(ErrorKind::BrokenPipe.into());
        }
        if q.ended || (q.pairs > 0 && q.updated.elapsed() >= STALLED) {
            return Err(ErrorKind::InvalidData.into());
        }
        if let Some(block) = block {
            let bytes = block.samples.len();
            let pairs = bytes / 4;
            // Only contiguous 1x, 48 kHz stereo. Timestamps truncate to us.
            if block.running.abs_diff((q.pairs * 125 / 6) as i64) > 1
                || q.pairs + pairs > self.limit + 1
            {
                return Err(ErrorKind::InvalidData.into());
            }
            // One second covers 250 ms lookahead, a 100 ms packet, amplifier
            // fade/rise and the chip setup. Limit tiny blocks independently.
            if q.blocks.len() >= 128 || q.bytes + bytes > SECOND {
                return Err(ErrorKind::WouldBlock.into());
            }
            q.until = block.running + (pairs * 125 / 6) as i64;
            q.pairs += pairs;
            q.bytes += bytes;
            q.blocks.push_back(Arc::new(block));
        } else if q.pairs < self.limit {
            return Err(ErrorKind::InvalidData.into());
        } else {
            q.ended = true;
        }
        q.updated = Instant::now();
        Ok(())
    }

    pub fn push(&self, running_us: u64, samples: Vec<u8>) -> Result<()> {
        if samples.is_empty()
            || !samples.len().is_multiple_of(4)
            || samples.len() > SECOND / 10
            || running_us > 12_000_001
            || samples
                .as_chunks::<2>()
                .0
                .iter()
                .any(|s| i16::from_le_bytes(*s).unsigned_abs() > 64)
        {
            self.revoke();
            return Err(ErrorKind::InvalidData.into());
        }
        self.submit(Some(Block {
            arrival: Instant::now(),
            running: running_us as i64,
            samples: samples.into_boxed_slice(),
        }))
        .inspect_err(|_| self.revoke())
    }

    pub fn end(&self) -> Result<()> {
        self.submit(None).inspect_err(|_| self.revoke())
    }
}

struct Session {
    pcm: Arc<WebPcm>,
    input: Input,
    delay: Option<u32>,
    audio: Option<Audio>,
    priming: Option<Instant>,
    offset: i64,
    first_end: i64,
    position: i64,
    advanced: Instant,
    measure: Instant,
}

impl Session {
    fn new(pcm: Arc<WebPcm>, input: Input, delay: Option<u32>) -> Self {
        let now = Instant::now();
        Self {
            pcm,
            input,
            delay,
            audio: None,
            priming: None,
            offset: 0,
            first_end: 0,
            position: 0,
            advanced: now,
            measure: now,
        }
    }

    fn replace_segment(&mut self, pcm: &Arc<WebPcm>) -> bool {
        if self.audio.is_some() || self.delay.is_none() || !pcm.replaces(&self.pcm) {
            return false;
        }
        // Never detach the previous route between two permission checks.
        // Cancellation can race this handoff, including after the check.
        *self = Self::new(pcm.clone(), self.input, self.delay);
        true
    }

    fn retire(&mut self, sound: &mut Sound) -> Result<()> {
        if let Some(audio) = self.audio.take() {
            observe("closing Web sound", || sound.player(false));
            audio.web_release()?;
        }
        Ok(())
    }

    fn follow(&mut self, sound: &mut Sound) -> Result<bool> {
        let pcm = &self.pcm;
        let turn = Turn::web(pcm);
        turn.check()?;
        if pcm.lease.is_some() && self.delay.is_none() {
            self.delay = Some(turn.run("reserving Web sound", || Ok(sound.web_route()))?);
            sound.player_chip()?;
        }
        if !pcm.picture_ready() {
            return Ok(false);
        }
        for _ in 0..PER_LOOK {
            if turn.full() {
                break;
            }
            let next = pcm.queue().blocks.front().cloned();
            let Some(block) = next else { break };
            if block.arrival.elapsed() >= STALLED {
                return Err(Error::other("stale Web PCM"));
            }
            turn.check()?;
            if let Some(start) = self.priming {
                let audio = self.audio.as_ref().ok_or(ErrorKind::NotConnected)?;
                let before = audio.position(turn)?;
                if !ready_to_open(before, start.elapsed())? {
                    // Leave the first block at the head of the queue. The
                    // worker can process an interruption between checks.
                    return Ok(false);
                }
                turn.run("opening primed Web outputs", || {
                    sound.player(true);
                    Ok(())
                })?;
                let clock = audio.position(turn)?;
                if clock < before {
                    return Err(Error::other("Web clock reversed during startup"));
                }
                (self.first_end, self.offset) = alignment(
                    &block,
                    LEAD_US,
                    clock,
                    block.arrival.elapsed().as_micros() as i64,
                    425_000,
                )?;
                self.priming = None;
                self.advanced = Instant::now();
            } else if let Some(audio) = &self.audio {
                let pts = block.running - self.offset;
                let skip = sound_prefix(block.samples.len(), pts, self.first_end);
                if skip < block.samples.len()
                    && !audio.put(&block.samples[skip..], pts.max(self.first_end))?
                {
                    break; // Retry next turn, after revocation and input checks.
                }
            } else {
                if self.delay.is_none() {
                    self.delay = Some(turn.run("selecting Web sound", || Ok(sound.web_route()))?);
                }
                let audio = self.audio.insert(Audio::open(sound, 0, turn)?);
                turn.check()?;
                if pcm.lease.is_some() && pcm.generation > 1 {
                    if !audio.put(SILENCE, 0)? || !audio.put(&block.samples, LEAD_US)? {
                        return Err(Error::other("Web restart needs an empty ring"));
                    }
                    audio.web_prime(sound, turn)?;
                    self.priming = Some(Instant::now());
                    return Ok(false);
                }
                if !audio.put(&block.samples, 0)? {
                    return Err(Error::other("Web sound did not start with an empty ring"));
                }
                audio.play(sound, turn)?;
                // On the first play gate rise still precedes Timer_Unpause.
                let elapsed = block.arrival.elapsed().as_micros() as i64;
                let silence = if pcm.lease.is_some() {
                    425_000
                } else {
                    450_000
                };
                (self.first_end, self.offset) = alignment(&block, 0, 0, elapsed, silence)?;
                self.advanced = Instant::now();
                note!(
                    "Web PCM started after {elapsed} us, origin {} us",
                    self.offset
                );
            }
            let mut q = pcm.queue();
            if let Some(done) = q.blocks.pop_front() {
                q.bytes -= done.samples.len();
            }
        }
        turn.check()?;
        let q = pcm.queue();
        let finished = q.ended && q.blocks.is_empty();
        let until = q.until - self.offset;
        if !finished && q.pairs > 0 && q.updated.elapsed() >= STALLED {
            return Err(Error::other("Web PCM starved"));
        }
        drop(q);
        if let Some(audio) = &self.audio
            && Instant::now() >= self.measure
        {
            let position = audio.position(turn)?;
            self.measure = Instant::now() + Duration::from_millis(30);
            if position > self.position {
                self.advanced = Instant::now();
                self.position = position;
            } else if self.advanced.elapsed() >= STALLED {
                return Err(Error::other("Web PCM timer stalled"));
            }
        }
        // Let the last samples leave the stereo path before fading out.
        Ok(finished && self.position >= until + 100_000)
    }
}

#[derive(Default)]
pub(crate) struct Guest {
    current: Option<Session>,
    last: Option<(u64, u64)>,
    failed: bool,
}

impl Guest {
    pub fn active(&self) -> bool {
        self.current.is_some()
    }

    pub fn pause(&self, usual: Duration) -> Duration {
        if self.active() {
            usual.min(PLAYING)
        } else {
            usual
        }
    }

    fn source(player: &Player) -> Option<Input> {
        if player.link.is_some() || player.movie.is_some() {
            return None;
        }
        player.input.filter(|i| Input::ALL.contains(i))
    }

    pub fn jobs(
        &mut self,
        player: &Player,
        mut sound: Option<&mut Sound>,
        next: Option<Arc<WebPcm>>,
        conflict: bool,
        switching: bool,
    ) {
        let source = Self::source(player);
        let blocked = self.failed || conflict || switching || source.is_none() || sound.is_none();
        if !blocked
            && let Some(session) = &mut self.current
            && session.pcm.holding()
        {
            let Some(sound) = sound.as_deref_mut() else {
                return;
            };
            // Preserve the muted internal route until the visit actually ends.
            // A fresh decoder may only open after the old one is gone.
            if let Err(error) = session.retire(sound) {
                note!("Web PCM could not retire the decoder: {error}");
                self.failed = true;
                self.close(Some(sound), false, false);
                if let Some(pcm) = next {
                    pcm.revoke();
                }
                return;
            }
            let Some(pcm) = &next else { return };
            if session.replace_segment(pcm) {
                self.last = Some((pcm.visit, pcm.generation));
            } else {
                pcm.revoke();
                self.close(Some(sound), true, false);
            }
            return;
        } else if blocked
            || next.is_some()
            || self.current.as_ref().is_some_and(|s| !s.pcm.active())
        {
            self.close(sound, !switching, false);
        }
        let Some(pcm) = next else { return };
        if blocked
            || self.failed
            || (pcm.lease.is_some() && pcm.generation > 1)
            || !pcm.active()
            || self
                .last
                .is_some_and(|(v, g)| v == pcm.visit && g >= pcm.generation)
        {
            pcm.revoke();
            return;
        }
        let Some(input) = source else { return };
        self.last = Some((pcm.visit, pcm.generation));
        self.current = Some(Session::new(pcm, input, None));
    }

    pub fn follow(&mut self, sound: Option<&mut Sound>) {
        let (Some(session), Some(sound)) = (&mut self.current, sound) else {
            return;
        };
        if session.pcm.holding() {
            return;
        }
        match session.follow(sound) {
            Ok(false) => {}
            Ok(true) if session.pcm.lease.is_some() => {
                if session
                    .pcm
                    .state
                    .compare_exchange(LIVE, DRAINED, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    note!("Web PCM drained at {} us", session.position);
                }
            }
            Ok(true) => self.close(Some(sound), true, true),
            Err(error) if error.kind() == ErrorKind::Interrupted && session.pcm.holding() => {}
            Err(error) => {
                note!("Web PCM stopped: {error}");
                self.close(Some(sound), true, false);
            }
        }
    }

    pub fn close(&mut self, sound: Option<&mut Sound>, restore: bool, drained: bool) {
        let Some(mut session) = self.current.take() else {
            return;
        };
        if let Some(owner) = &session.pcm.lease {
            owner.store(false, Ordering::Release);
        }
        if !drained {
            session.pcm.revoke();
        }
        if let (Some(delay), Some(sound)) = (session.delay, sound) {
            if let Err(error) = session.retire(sound) {
                note!("Web PCM could not close the decoder: {error}");
                self.failed = true;
            }
            sound.web_done(delay, (restore && !self.failed).then_some(session.input));
        }
        if drained
            && session
                .pcm
                .state
                .compare_exchange(LIVE, DRAINED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            note!("Web PCM drained at {} us", session.position);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn opening_requires_clock_progress_and_room_for_the_amplifier() {
        assert_eq!(SILENCE.len(), 46_080);
        let ms = Duration::from_millis;
        assert!(!ready_to_open(0, ms(50)).unwrap());
        assert!(!ready_to_open(31_999, ms(40)).unwrap());
        assert!(ready_to_open(32_000, ms(32)).unwrap());
        assert!(ready_to_open(65_000, ms(65)).unwrap());
        assert!(ready_to_open(65_001, ms(60)).is_err());
        assert!(ready_to_open(0, ms(66)).is_err());
        assert!(ready_to_open(-1, ms(10)).is_err());
    }

    #[test]
    fn first_packet_is_retained_and_only_verified_silence_can_be_trimmed() {
        let mut b = Block {
            arrival: Instant::now(),
            running: 0,
            samples: vec![0; 4096].into_boxed_slice(),
        };
        assert_eq!(
            alignment(&b, 0, 0, 183_000, 450_000).unwrap(),
            (21_333, 183_000)
        );
        assert_eq!(
            alignment(&b, LEAD_US, 204_000, 215_000, 425_000).unwrap(),
            (261_333, 11_000)
        );
        assert!(alignment(&b, LEAD_US, LEAD_US + 1, 241_000, 425_000).is_err());
        assert!(alignment(&b, LEAD_US, -1, 241_000, 425_000).is_err());
        b.samples = vec![0; SECOND / 10].into_boxed_slice();
        let (end, offset) = alignment(&b, LEAD_US, 200_000, 550_000, 425_000).unwrap();
        assert_eq!(end, 340_000);
        assert_eq!(end + offset, 425_000);
        assert!(alignment(&b, LEAD_US, 200_000, 215_000, end - 1).is_err());
    }

    #[test]
    fn cancellation_on_either_side_of_handoff_preserves_the_return_route() {
        for before in [true, false] {
            let lease = Arc::new(AtomicBool::new(true));
            let first = WebPcm::segment(1, 1, 0, lease.clone());
            let next = WebPcm::segment(1, 2, 42, lease);
            let input = Input::hdmi(5).unwrap();
            assert!(first.interrupt());
            let mut session = Session::new(first.clone(), input, Some(85));
            if before {
                next.revoke();
            }
            assert_eq!(session.replace_segment(&next), !before);
            next.revoke();
            assert!(!session.pcm.authorized());
            assert_eq!((session.input, session.delay), (input, Some(85)));
            assert_eq!(Arc::ptr_eq(&first, &session.pcm), before);
        }
    }

    #[test]
    fn interrupt_clears_the_old_generation_and_only_its_direct_successor_can_replace_it() {
        let lease = Arc::new(AtomicBool::new(true));
        let first = WebPcm::segment(9, 1, 0, lease.clone());
        assert!(!first.presented.load(Ordering::Acquire));
        first.presented();
        first.push(0, vec![0; 4096]).unwrap();
        let second = WebPcm::segment(9, 2, 42, lease.clone());
        assert!(!second.replaces(&first));
        assert!(first.interrupt());
        assert!(first.queue().blocks.is_empty() && first.holding());
        assert!(first.push(21_333, vec![0; 4096]).is_err());
        assert!(second.replaces(&first));
        assert!(!second.presented.load(Ordering::Acquire));
        assert_eq!(second.limit, 492_000);
        assert!(!WebPcm::segment(9, 3, 192, lease.clone()).replaces(&first));
        assert!(!WebPcm::segment(10, 2, 42, lease.clone()).replaces(&first));
        let other = Arc::new(AtomicBool::new(true));
        assert!(!WebPcm::segment(9, 2, 42, other).replaces(&first));
        second.revoke();
        assert!(!first.holding() && !lease.load(Ordering::Acquire));
    }

    #[test]
    fn the_shortened_tail_requires_a_complete_end_and_one_optional_clipped_pair() {
        for frames in [431_999, 432_000, 432_001] {
            let pcm = WebPcm::segment(1, 4, 72, Arc::new(AtomicBool::new(true)));
            let mut count = 0;
            while count < frames {
                let pairs = 4800.min(frames - count);
                pcm.push((count * 125 / 6) as u64, vec![0; pairs * 4])
                    .unwrap();
                count += pairs;
                let mut q = pcm.queue();
                q.blocks.pop_front().unwrap();
                q.bytes = 0;
            }
            assert_eq!(pcm.end().is_ok(), frames >= 432_000);
        }
    }

    #[test]
    fn accepts_zero_visit_but_not_generation_and_revocation_precedes_the_gate() {
        assert!(!WebPcm::new(1, 0).active());
        let pcm = WebPcm::new(0, 1);
        pcm.push(0, vec![0; 4096]).unwrap();
        let turn = Turn::web(&pcm);
        turn.check().unwrap();
        pcm.revoke();
        let result: Result<()> = turn.run("opening playback outputs", || panic!("stale gate"));
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Interrupted);
        assert!(pcm.queue().blocks.is_empty());
        assert!(pcm.push(21_333, vec![0; 4096]).is_err());
        assert!(pcm.end().is_err());
        assert!(!pcm.drained());
    }

    #[test]
    fn a_bad_or_loud_record_discards_even_the_valid_prefix() {
        for samples in [
            vec![],
            vec![0; 3],
            vec![0; SECOND / 10 + 4],
            vec![65, 0, 0, 0],
            vec![0, 0, 191, 255],
            vec![0, 128, 0, 0],
        ] {
            let pcm = WebPcm::new(3, 2);
            pcm.push(0, vec![64, 0, 192, 255]).unwrap();
            assert!(pcm.push(21, samples).is_err());
            assert!(!pcm.active());
            assert!(pcm.queue().blocks.is_empty());
        }
        for time in [0, 1, 12_010_666, u64::MAX] {
            let pcm = WebPcm::new(3, 2);
            pcm.push(0, vec![0; 4096]).unwrap();
            assert!(pcm.push(time, vec![0; 4096]).is_err());
            assert!(!pcm.active());
        }
    }

    #[test]
    fn bounded_by_time_and_packet_count_without_waiting_for_a_reader() {
        for (bytes, count) in [(19200, 10), (4, 128)] {
            let pcm = WebPcm::new(2, 1);
            for i in 0..count {
                pcm.push((i * bytes * 125 / 24) as u64, vec![0; bytes])
                    .unwrap();
            }
            let result = pcm.push((count * bytes * 125 / 24) as u64, vec![0; 4]);
            assert_eq!(result.unwrap_err().kind(), ErrorKind::WouldBlock);
            assert!(!pcm.active());
            assert_eq!(pcm.queue().bytes, 0);
        }
    }

    #[test]
    fn end_request_is_distinct_from_drain_and_abort() {
        assert!(WebPcm::new(3, 2).end().is_err());
        let pcm = WebPcm::new(3, 2);
        pcm.push(0, vec![0; 4096]).unwrap();
        assert!(pcm.end().is_err());
        let pcm = WebPcm::new(3, 3);
        // Feed one complete clip in 100 ms blocks, consuming each in turn.
        for i in 0..120 {
            pcm.push(i * 100_000, vec![0; SECOND / 10]).unwrap();
            let mut q = pcm.queue();
            q.blocks.pop_front().unwrap();
            q.bytes = 0;
        }
        pcm.push(12_000_000, vec![0; 4]).unwrap();
        pcm.end().unwrap();
        assert!(pcm.active() && !pcm.drained());
        assert_eq!(pcm.queue().blocks.len(), 1);
        assert!(pcm.push(12_000_000, vec![0; 4]).is_err());
        assert!(!pcm.active() && !pcm.drained());
        let stale = WebPcm::new(3, 3);
        stale.queue().updated = Instant::now() - STALLED;
        stale.push(0, vec![0; 4]).unwrap(); // The user may wait at Play.
        stale.queue().updated = Instant::now() - STALLED;
        assert!(stale.push(21, vec![0; 4]).is_err());
        assert!(!stale.active());
    }

    #[test]
    fn requires_an_awake_socket_and_exclusive_ownership() {
        let mut player = Player::new();
        assert_eq!(Guest::source(&player), None);
        player.select(Some(Input::CAST), None);
        assert_eq!(Guest::source(&player), None);
        for input in Input::ALL {
            player.select(Some(input), None);
            assert_eq!(Guest::source(&player), Some(input));
        }
        let (socket, _peer) = UnixStream::pair().unwrap();
        player.connect(socket, None);
        assert_eq!(Guest::source(&player), None);
        let mut guest = Guest::default();
        let pcm = WebPcm::new(1, 2);
        guest.jobs(&player, None, Some(pcm.clone()), false, false);
        assert!(!pcm.active() && !guest.active());
    }
}
