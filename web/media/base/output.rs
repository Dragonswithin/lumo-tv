// SPDX-License-Identifier: GPL-2.0-or-later
//! Disposable guest only. The chips thread owns the sound route and clock.
//!
//! Send Job::Web once per authorized begin or resume. The visit owner
//! cancels directly before dispatching pause, seek, exit or an input change.
//! There is no decoder or output command in the page protocol. Never pass a
//! device handle, volume, address or input number in a Web job.
//!
//! On request_pause the worker freezes the timer, reads it back and retires
//! the decoder before acknowledging paused(). A resume key arriving earlier
//! can set one pending intent in the coordinator. Dispatch it only after
//! paused(), with a new epoch and a fresh presentation fence. A seek or
//! cancellation supersedes that intent. A flushing seek can start its new
//! segment immediately. It cannot open a decoder before the old one closes.
//!
//! The default control waits for both a presentation and PCM before starting
//! the decoder. Only inject.py --prime may start the muted timer on PCM
//! alone. Send that job only on a paired, authorized PLAYING transition.
//! While waiting for presentation the only ring data is generated silence.
//! Segment::primed allows the controller to release its first picture
//! after a measured clearance interval. The controller must still report
//! a real display exchange to authorize opening the outputs.
//! Neither mode starts raising the amplifier before actual presentation.
//!
//! At natural EOS drained() reports the last sample reached by the timer.
//! Keep the owner alive until settled() confirms output tail and teardown.
//! Pauses, seeks and drained streams retain a muted internal route until
//! Visit::revoke or drop. The worker polls this grant independently of the UI.
//! On an input switch the normal worker chooses the next sound path. Never
//! reopen the old input in between. An unconfirmed decoder shutdown is fatal
//! to this guest worker. It cannot give possibly busy pins to another player.
use super::audio::Audio;
use super::web_queue::{LEAD_US, Segment};
use super::{HELD, PER_LOOK, PLAYING, Player, STALLED, Turn, observe};
use crate::input::Input;
use crate::note;
use crate::sound::Sound;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd};
use std::time::{Duration, Instant};

// The guest can retain 20 ms of PCM across decoder shutdown. Advance
// through fresh generated silence with BOTH outputs closed, plus one
// worker interval and 2 ms rounding. One PES covers this and amplifier
// rise. Never consume the beginning of a movie to achieve this.
const CLEAR_US: u64 = 32_000;
const PRIME_US: u64 = 240_000;
const EARLY: bool = false;
const SILENCE: &[u8] = &[0; (PRIME_US * 48 * 4 / 1000) as usize];
const TAIL: Duration = Duration::from_millis(100);
// A timer progressing only intermittently is still a stalled stream.
// Use one display freshness interval as the largest tolerable divergence.
const MAX_SKEW_US: u64 = 350_000;

// A display exchange cannot refresh a delayed timer reply. Require a
// recent acquisition independently of the reported playhead and drift.
fn check_read(read: Instant, now: Instant) -> Result<()> {
    if now.saturating_duration_since(read) >= Duration::from_micros(MAX_SKEW_US) {
        return Err(Error::new(
            ErrorKind::TimedOut,
            "stale Web audio timer reply",
        ));
    }
    Ok(())
}

// An idle Cast connection is normal. Refuse a held or away movie, an
// incomplete message and unread data (including Start after PER_LOOK).
// Never read, write or acknowledge Cast messages from the Web path.
fn source(player: &Player) -> Option<Input> {
    if player.movie.is_some() || player.waiting.is_some() || !player.deferred.is_empty() {
        return None;
    }
    if let Some(link) = &player.link {
        let mut fd = libc::pollfd {
            fd: link.as_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one initialized local pollfd. No wait, no I/O.
        if link.receiving() || unsafe { libc::poll(&mut fd, 1, 0) } != 0 {
            return None;
        }
    }
    player.input.filter(|i| Input::ALL.contains(i))
}

// The test target records operations without a chip, mixer or audio device.
trait Target {
    type Stream;
    fn route(&mut self) -> Duration;
    fn done(&mut self, delay: Duration, restore: Option<Input>);
    fn open(&mut self, turn: Turn) -> Result<Self::Stream>;
    fn put(&mut self, stream: &Self::Stream, pcm: &[u8], pts: i64) -> Result<bool>;
    fn start(&mut self, stream: &mut Self::Stream, turn: Turn) -> Result<()>;
    fn gate(&mut self, on: bool);
    fn position(&mut self, stream: &Self::Stream, turn: Turn) -> Result<(u64, Instant)>;
    fn stop(&mut self, stream: &mut Self::Stream) -> Result<()>;
    fn release(&mut self, stream: Self::Stream) -> Result<()>;
}

impl Target for Sound {
    type Stream = Audio;

    fn route(&mut self) -> Duration {
        observe("reserving Web sound", || self.web_route())
    }
    fn done(&mut self, delay: Duration, restore: Option<Input>) {
        observe("returning Web sound", || self.web_done(delay, restore));
    }
    fn open(&mut self, turn: Turn) -> Result<Audio> {
        Audio::open(self, 0, turn)
    }
    fn put(&mut self, stream: &Audio, pcm: &[u8], pts: i64) -> Result<bool> {
        stream.put(pcm, pts)
    }
    fn start(&mut self, stream: &mut Audio, turn: Turn) -> Result<()> {
        stream.web_prime(self, turn)
    }
    fn gate(&mut self, on: bool) {
        observe("Web sound gates", || self.player(on));
    }
    fn position(&mut self, stream: &Audio, turn: Turn) -> Result<(u64, Instant)> {
        let read = Instant::now();
        let clock = u64::try_from(stream.position(turn)?).map_err(|_| ErrorKind::InvalidData)?;
        Ok((clock, read))
    }
    fn stop(&mut self, stream: &mut Audio) -> Result<()> {
        stream.pause(Turn::start())
    }
    fn release(&mut self, stream: Audio) -> Result<()> {
        stream.web_release()
    }
}

struct Session<D> {
    segment: Segment,
    input: Input,
    delay: Duration,
    stream: Option<D>,
    base: u64,
    position: u64,
    clock: u64,
    sampled: Option<Instant>,
    early: bool,
    zero: u64,
    received: Instant,
    primed: Instant,
    advanced: Instant,
    audible: bool,
    tail: Option<Instant>,
}

impl<D> Session<D> {
    fn new(segment: Segment, input: Input, delay: Duration, position: u64, now: Instant) -> Self {
        Self {
            segment,
            input,
            delay,
            stream: None,
            base: position,
            position,
            clock: 0,
            sampled: None,
            early: EARLY,
            zero: PRIME_US,
            received: now,
            primed: now,
            advanced: now,
            audible: false,
            tail: None,
        }
    }

    fn measure(&mut self, clock: u64, at: Instant) -> Result<()> {
        check_read(at, Instant::now())?;
        let elapsed = at.saturating_duration_since(self.primed).as_micros();
        if clock < self.clock
            || at.saturating_duration_since(self.advanced) >= STALLED
            || elapsed.abs_diff(u128::from(clock)) > u128::from(MAX_SKEW_US)
        {
            return Err(Error::other("Web audio clock reversed or stalled"));
        }
        if clock > self.clock {
            self.clock = clock;
            self.advanced = at;
        }
        if self.audible {
            self.position = self
                .base
                .checked_add(clock.saturating_sub(self.zero))
                .ok_or(ErrorKind::InvalidData)?;
            self.sampled = Some(at);
        }
        Ok(())
    }

    fn ready(
        &mut self,
        target: &mut impl Target<Stream = D>,
        turn: Turn,
        read: Instant,
    ) -> Result<bool> {
        let shown = self.segment.playable(Instant::now());
        let rise = crate::amplifier::RISE.as_micros() as u64;
        if self.early {
            // Keep at least four worker intervals of silent headroom.
            // Once shown, add just enough for rise and three intervals.
            // Every timer reading is in whole milliseconds (48 pairs).
            let lead = self
                .zero
                .checked_sub(self.clock)
                .ok_or(ErrorKind::TimedOut)?;
            let reserve = if shown { rise + 30_000 } else { 80_000 };
            if (shown && lead < reserve) || lead < 40_000 {
                let extra = reserve - lead;
                if !extra.is_multiple_of(1000) || extra > PRIME_US {
                    return Err(ErrorKind::InvalidData.into());
                }
                let stream = self.stream.as_ref().ok_or(ErrorKind::NotConnected)?;
                let pts = i64::try_from(self.zero).map_err(|_| ErrorKind::InvalidData)?;
                turn.check()?;
                check_read(read, Instant::now())?;
                if !target.put(stream, &SILENCE[..(extra / 1000 * 48 * 4) as usize], pts)? {
                    return Err(ErrorKind::WouldBlock.into());
                }
                self.zero = self.zero.checked_add(extra).ok_or(ErrorKind::InvalidData)?;
            }
        } else {
            let last = PRIME_US - rise - PLAYING.as_micros() as u64;
            if self.clock > last || self.primed.elapsed().as_micros() > u128::from(last) {
                return Err(ErrorKind::TimedOut.into());
            }
        }
        Ok(shown && self.clock >= CLEAR_US)
    }

    fn play(&mut self, player: &Player, target: &mut impl Target<Stream = D>) -> Result<()> {
        let segment = self.segment.clone();
        let input = self.input;
        let valid = || segment.alive(Instant::now()) && source(player) == Some(input);
        let turn = Turn::web(&valid);
        turn.check()?;
        if self.stream.is_none() {
            if self.advanced.elapsed() >= STALLED {
                return Err(ErrorKind::TimedOut.into());
            }
            if !segment.has_pcm(Instant::now())
                || (!self.early && !segment.playable(Instant::now()))
            {
                return Ok(());
            }
            let stream = self.stream.insert(target.open(turn)?);
            turn.check()?;
            if !target.put(stream, SILENCE, 0)? {
                return Err(Error::other("Web sound requires an empty queue"));
            }
            target.start(stream, turn)?;
            self.primed = Instant::now();
            self.advanced = self.primed;
            return turn.check();
        }

        let stream = self.stream.as_ref().ok_or(ErrorKind::NotConnected)?;
        let (clock, read) = target.position(stream, turn)?;
        let cleared = self.early && self.clock < CLEAR_US && clock >= CLEAR_US;
        self.measure(clock, read)?;
        if !self.audible {
            let ready = self.ready(target, turn, read)?;
            if cleared {
                // The old decoder is gone and this one has played only
                // generated zeros. Notify once, after all turn checks.
                turn.check()?;
                check_read(read, Instant::now())?;
                segment.mark_primed(Instant::now())?;
            }
            if !ready {
                return Ok(());
            }
            let stream = self.stream.as_ref().ok_or(ErrorKind::NotConnected)?;
            turn.check()?;
            check_read(read, Instant::now())?;
            target.gate(true);
            // No Web bytes have been submitted, even if the grant was
            // cancelled while raising the amplifier.
            turn.check()?;
            let (after, read) = target.position(stream, turn)?;
            if !(clock..=self.zero).contains(&after) {
                return Err(ErrorKind::TimedOut.into());
            }
            self.audible = true;
            self.measure(after, read)?;
            let (first, _) = segment.displayed()?.ok_or(ErrorKind::Interrupted)?;
            note!(
                "Web PCM ready: early={} job-to-prime={}us prime-to-ready={}us shown-to-ready={}us silent-left={}us",
                self.early,
                self.primed.duration_since(self.received).as_micros(),
                self.primed.elapsed().as_micros(),
                first.elapsed().as_micros(),
                self.zero - after
            );
        }

        // The first turn includes the amplifier rise. Still submit the
        // first batch before returning. Recheck between bounded writes.
        let batch = Turn::web(&valid);
        let stream = self.stream.as_ref().ok_or(ErrorKind::NotConnected)?;
        let sampled = self.sampled.ok_or(ErrorKind::InvalidData)?;
        for _ in 0..PER_LOOK {
            batch.check()?;
            check_read(sampled, Instant::now())?;
            let Some(packet) = segment.next_at(self.position, sampled, Instant::now())? else {
                break;
            };
            let pts = packet
                .running_us()
                .checked_sub(self.base)
                .and_then(|t| t.checked_add(self.zero))
                .and_then(|t| i64::try_from(t).ok())
                .ok_or(ErrorKind::InvalidData)?;
            // When no amplifier rise is needed, most of the primer may
            // still be queued. Count this against the physical lead too.
            let duration = (packet.samples().len() as u64 / 4 * 125).div_ceil(6);
            if self.clock < self.zero && pts as u64 + duration > self.clock + LEAD_US {
                break;
            }
            batch.check()?;
            check_read(sampled, Instant::now())?;
            if !target.put(stream, packet.samples(), pts)? {
                break;
            }
            segment.accepted(&packet, Instant::now())?;
            if batch.full() {
                break;
            }
        }
        Ok(())
    }

    // Cleanup is never subject to a cancelled grant or expired turn.
    // Freeze BEFORE the fade. Keep the measured position if interruption
    // beats the request_pause lock, then acknowledge on a later turn.
    fn retire(&mut self, target: &mut impl Target<Stream = D>) -> Result<()> {
        if let Some(mut stream) = self.stream.take() {
            // The timer freezes before the gate fade. Its later readback
            // belongs to that instant, not to the end of the fade.
            let frozen = Instant::now();
            let stopped = target.stop(&mut stream);
            target.gate(false);
            let measured = if self.audible && self.segment.owns_route() && !self.segment.drained() {
                target
                    .position(&stream, Turn::start())
                    .and_then(|(t, _)| self.measure(t, frozen))
            } else {
                Ok(())
            };
            let released = target.release(stream);
            stopped.and(released)?;
            if measured.is_err() {
                self.segment.revoke();
            }
            self.audible = false;
        }
        if self.segment.pause_requested() {
            // A simultaneous seek can take the epoch away. No stale
            // worker may revoke its successor.
            let _ = self.segment.freeze(self.position, self.sampled);
        }
        if self.segment.drained() {
            self.segment.settle();
        }
        Ok(())
    }
}

// Coalescing never lets a delayed clone cancel a newer epoch.
pub(crate) fn queue(slot: &mut Option<Segment>, next: Segment) {
    if next.position_us().is_err() {
        return;
    }
    if let Some(old) = slot.as_ref()
        && !old.same_visit(&next)
    {
        old.revoke();
    }
    *slot = Some(next);
}

fn close<T: Target>(
    slot: &mut Option<Session<T::Stream>>,
    target: Option<&mut T>,
    restore: bool,
) -> Result<()> {
    let Some(mut session) = slot.take() else {
        return Ok(());
    };
    session.segment.lose_route();
    let target = target.ok_or(ErrorKind::NotConnected)?;
    let result = session.retire(target);
    target.done(
        session.delay,
        (restore && result.is_ok()).then_some(session.input),
    );
    result
}

// Service interruption both before ordinary jobs (which can take time)
// and after the last Web operation in this turn.
fn interrupted<T: Target>(slot: &mut Option<Session<T::Stream>>, target: &mut T) -> Result<()> {
    let Some(session) = slot else { return Ok(()) };
    if session.segment.alive(Instant::now()) {
        return Ok(());
    }
    if !session.segment.owns_route() {
        return close(slot, Some(target), true);
    }
    if session.stream.is_some()
        && session.segment.drained()
        && session.tail.get_or_insert_with(Instant::now).elapsed() < TAIL
    {
        return Ok(());
    }
    if let Err(error) = session.retire(target) {
        close(slot, Some(target), false)?;
        return Err(error);
    }
    Ok(())
}

fn jobs<T: Target>(
    slot: &mut Option<Session<T::Stream>>,
    player: &Player,
    target: Option<&mut T>,
    next: Option<Segment>,
    conflict: bool,
    switching: bool,
) -> Result<()> {
    if slot.is_none() && next.is_none() {
        return Ok(());
    }
    let input = source(player);
    if conflict
        || switching
        || input.is_none()
        || target.is_none()
        || slot.as_ref().is_some_and(|s| Some(s.input) != input)
    {
        if let Some(next) = next {
            next.revoke();
        }
        return close(
            slot,
            target,
            !switching && slot.as_ref().is_some_and(|s| Some(s.input) == player.input),
        );
    }
    let target = target.ok_or(ErrorKind::NotConnected)?;
    interrupted(slot, target)?;
    let Some(next) = next else { return Ok(()) };
    let received = Instant::now();
    if !next.interrupted() && !next.alive(received) {
        return Ok(());
    }
    let Ok(pos) = next.position_us() else {
        return Ok(());
    };
    let delay = if let Some(old) = slot {
        if !old.segment.same_visit(&next) {
            // Two simultaneous owners are a coordinator error.
            next.revoke();
            return close(slot, Some(target), true);
        }
        if old.segment.identity().1 >= next.identity().1 {
            return Ok(());
        }
        if let Err(error) = old.retire(target) {
            old.segment.lose_route();
            target.done(old.delay, None);
            *slot = None;
            return Err(error);
        }
        old.delay
    } else {
        target.route()
    };
    *slot = Some(Session::new(next, input.unwrap(), delay, pos, received));
    Ok(())
}

fn follow<T: Target>(
    slot: &mut Option<Session<T::Stream>>,
    player: &Player,
    target: Option<&mut T>,
) -> Result<()> {
    let Some(session) = slot else { return Ok(()) };
    let target = target.ok_or(ErrorKind::NotConnected)?;
    if !session.segment.interrupted()
        && let Err(error) = session.play(player, target)
    {
        if error.kind() == ErrorKind::ConnectionAborted {
            // The decoder failed to retire after a partial open.
            close(slot, Some(target), false)?;
            return Err(error);
        }
        // EINTR from an actual operation is not proof of cancellation.
        // Never continue with a partially initialized decoder.
        if error.kind() != ErrorKind::Interrupted || !session.segment.interrupted() {
            note!("Web PCM stopped: {error}");
            session.segment.revoke();
        }
    }
    if source(player) != Some(session.input) {
        let restore = player.input == Some(session.input);
        return close(slot, Some(target), restore);
    }
    interrupted(slot, target)
}

#[derive(Default)]
pub(crate) struct Output {
    current: Option<Session<Audio>>,
    barrier: Option<Instant>,
}

impl Output {
    pub fn active(&self) -> bool {
        self.current.is_some()
    }

    pub fn pause(&self, usual: Duration) -> Duration {
        let Some(session) = &self.current else {
            return usual;
        };
        let poll = if session.stream.is_none()
            && session.segment.interrupted()
            && !session.segment.pause_requested()
        {
            HELD
        } else {
            PLAYING
        };
        session.segment.deadline().map_or(usual.min(poll), |d| {
            usual
                .min(poll)
                .min(d.saturating_duration_since(Instant::now()))
        })
    }

    pub fn remember(&mut self, delay: Duration) -> bool {
        if let Some(session) = &mut self.current {
            session.delay = delay;
            return true;
        }
        false
    }

    pub fn jobs(
        &mut self,
        player: &Player,
        sound: Option<&mut Sound>,
        next: Option<Segment>,
        conflict: bool,
        switching: bool,
    ) -> Result<()> {
        // A job authorized before an input change might arrive after it.
        if conflict || switching {
            self.barrier = Some(Instant::now());
        }
        let next = next.filter(|s| {
            if self.barrier.is_some_and(|t| !s.began_after(t)) {
                s.revoke();
                return false;
            }
            true
        });
        jobs(&mut self.current, player, sound, next, conflict, switching)
    }

    pub fn follow(&mut self, player: &Player, sound: Option<&mut Sound>) -> Result<()> {
        follow(&mut self.current, player, sound)
    }

    pub fn close(&mut self, sound: Option<&mut Sound>) -> Result<()> {
        close(&mut self.current, sound, false)
    }
}

#[cfg(test)]
mod tests;
