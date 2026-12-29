// SPDX-License-Identifier: GPL-2.0-or-later
//! Guest-only controller shared by the web reader and the TV event loop.
//! No I/O under its lock. The chips worker only holds a revocable Segment.
//! Both endpoints can withdraw a grant. Only Base can issue a new one.
use super::track::{Block, Packet, Payload, Phase, Track, require};
use super::*;
use lumo_base::worker::web_queue::{Segment, Visit};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::time::{Duration, Instant};

const AUDIO: usize = 1;
const VIDEO: usize = 0;
const TICK: Duration = Duration::from_millis(10);
const ARM: Duration = Duration::from_secs(8);
const WAIT: Duration = Duration::from_secs(2);

// Once a movie has been shown, Back can dismiss a controls strip.
// Before that first exchange Back cancels the pending start directly.
#[derive(Clone, Copy)]
enum Departure {
    Requested(Instant),
    Stopping { page: Option<u32> },
}

pub(super) struct Timeline {
    lease: Visit,
    epoch: u64,
    tracks: [Track; 2],
    // Only the first FLUSH in a pair retires the old epoch. The other
    // socket may already have sent data for the new one.
    wanted: u32,
    armed: Option<Instant>,
    accepted: bool,
    // Only a successful first movie exchange can make Back an OSD key.
    // Keep it across pauses and seeks, never across players.
    displayed: bool,
    expires: Option<Instant>,
    pending: VecDeque<Block>,
    buffered: usize,
    job: Option<Segment>,
    // A new pair may preroll while the previous sound output is
    // closing. Only the worker can confirm that teardown completed.
    tail: Option<(Segment, Instant)>,
    // A socket can already be playing again while its partner is
    // delivering packets from before the pause. Each needs to advance
    // past its own count before a paused route can run again.
    paused_at: Option<[u32; 2]>,
    handed_end: bool,
    was_withdrawn: bool,
    departure: Option<Departure>,
    finished: bool,
    serial: u32,
    granted_fence: u32,
    first: Option<u32>,
    // The resume fence is cleared on pause. The displayed movie is
    // still there until the viewer replaces it with a regular page.
    has_movie: bool,
    new_clip: bool,
    preroll: Option<Frame>,
    // A single latest presentation while the old route retires. The
    // reader must keep parsing controls and PCM during this interval.
    staged: Option<Frame>,
    released: bool,
    // Only the generated test page promises that Left/Right always seek
    // and OK always toggles playback. Litefin owns its controls.
    transport_keys: bool,
}

impl Timeline {
    pub fn new(ticket: u64) -> Self {
        Self {
            lease: Visit::new(ticket),
            epoch: 0,
            tracks: [Track::default(); 2],
            wanted: 1,
            armed: None,
            accepted: false,
            displayed: false,
            expires: None,
            pending: VecDeque::new(),
            buffered: 0,
            job: None,
            tail: None,
            paused_at: None,
            handed_end: false,
            was_withdrawn: false,
            departure: None,
            finished: false,
            serial: 0,
            granted_fence: 0,
            first: None,
            has_movie: false,
            new_clip: true,
            preroll: None,
            staged: None,
            released: false,
            transport_keys: false,
        }
    }

    pub fn fixture_keys(&mut self, transport: bool) {
        self.transport_keys = transport;
    }

    pub fn withdraw_if_active(&mut self) -> bool {
        // A menu can cover Details before the first PLAYING record.
        // The browser stays open, but it needs another OK on return.
        self.armed = None;
        if self.finished || (!self.accepted && self.tail.is_none()) {
            return false;
        }
        self.stop();
        true
    }

    pub fn stop(&mut self) {
        self.staged = None;
        self.preroll = None;
        self.lease.revoke();
        self.job = None;
        self.tail = None;
        self.finished = true;
        self.pending.clear();
        self.buffered = 0;
    }

    pub fn key(&mut self, key: &Input, now: Instant) -> io::Result<()> {
        if self.finished || matches!(self.departure, Some(Departure::Stopping { .. })) {
            return Ok(());
        }
        // Leaving a loading page also withdraws its unused Play request.
        // During playback Back may just hide controls, as handled below.
        if matches!(key, Input::Key(b'B')) {
            self.armed = None;
        }
        self.departure = None;
        match key {
            Input::Key(b'B') if !self.transport_keys && self.accepted && !self.displayed => {
                // PLAYING on just one socket has already consumed OK.
                // Retire even a partial start before a late packet or
                // a first display can make this grant audible.
                self.departure = Some(Departure::Requested(now + WAIT));
                self.retire_movie(None, now)?;
            }
            Input::Key(b'B')
                if !self.transport_keys
                    && self.paired()
                    && self.displayed
                    && self.has_movie
                    && !self.ended() =>
            {
                self.departure = Some(Departure::Requested(now + WAIT));
            }
            Input::Key(b'O') if !self.accepted || self.ended() => self.armed = Some(now + ARM),
            Input::Key(b'O') if self.transport_keys && self.paused_at.is_none() => {
                self.hold()?;
            }
            Input::Key(b'L' | b'R')
                if self.accepted
                    && !self.ended()
                    && self.transport_keys
                    && self.tracks[VIDEO].generation == self.wanted =>
            {
                self.flush(self.wanted, now)?
            }
            Input::Key(b'D') if self.transport_keys => self.stop(),
            _ => {}
        }
        Ok(())
    }

    pub fn page(&mut self, tag: &[u8; 4], message: &Message) -> io::Result<()> {
        if let Message::Picture(frame) = message {
            self.count()?;
            // A loading page may have no video to withdraw with LWX1.
            // Still require an actual return paint and both track stops.
            if self.cancelling_start() && frame.video().is_none() {
                self.preroll = None;
                return self.retire_movie(Some(self.serial), Instant::now());
            }
            // A normal web page replacing the player withdraws sound.
            // A completed pair can drain its already validated tail.
            if self.accepted && self.has_movie && !matches!(tag, b"LWO1" | b"LWO2") {
                if !self.finished && self.departure.is_some() && !self.ended() {
                    if tag == b"LWX1" {
                        self.retire_movie(Some(self.serial), Instant::now())?;
                        return Ok(());
                    }
                    if matches!(self.departure, Some(Departure::Stopping { page: Some(_) })) {
                        return Ok(());
                    }
                }
                self.was_withdrawn = true;
                if !self.ended() {
                    self.stop();
                }
            }
        }
        if matches!(message, Message::Keyboard { .. }) && self.accepted {
            self.stop();
        }
        Ok(())
    }

    pub fn cancelling_start(&self) -> bool {
        !self.displayed && matches!(self.departure, Some(Departure::Stopping { .. }))
    }

    fn awaiting_hidden_movie(&self) -> bool {
        !self.displayed
            && !self.has_movie
            && !self.was_withdrawn
            && matches!(self.departure, Some(Departure::Stopping { page: None }))
    }

    // The viewer can see a movie before the first picture leaves the
    // reader. Validate its trailing records against that exact frame.
    // Neither the controls nor the close count as a return page.
    pub fn hidden_movie(&mut self, close: bool) -> io::Result<Frame> {
        require(self.awaiting_hidden_movie())?;
        let frame = self.preroll.as_ref().ok_or(ErrorKind::InvalidData)?.clone();
        if close {
            self.was_withdrawn = true;
            self.preroll = None;
        }
        Ok(frame)
    }

    fn retire_movie(&mut self, page: Option<u32>, now: Instant) -> io::Result<()> {
        if let Some(Departure::Stopping { page: shown }) = &mut self.departure {
            *shown = shown.or(page);
            return Ok(());
        }
        if !matches!(self.departure, Some(Departure::Requested(at)) if now < at) {
            self.stop();
            return Ok(());
        }
        // Interrupt immediately on the first STOP or page. As for a
        // seek, the worker must release the old stream before handling
        // a successor on this visit. Never recreate a revoked lease.
        if let Some(job) = self.job.take() {
            job.seek()?;
        } else {
            // A paused seek has already retired the original sound job.
            // The established player still owes both stops and its page.
            require(!self.displayed || (self.accepted && self.has_movie && self.paired()))?;
        }
        self.departure = Some(Departure::Stopping { page });
        self.expires = Some(now + WAIT);
        self.armed = None;
        self.pending.clear();
        self.buffered = 0;
        self.first = None;
        self.staged = None;
        if !self.awaiting_hidden_movie() {
            self.preroll = None;
        }
        Ok(())
    }

    fn count(&mut self) -> io::Result<()> {
        self.serial = self.serial.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        Ok(())
    }

    pub fn number(&self, frame: &mut Frame) {
        // The TV's usual numbering counts the pictures it receives. A
        // coalesced frame must leave the same gap in the display fence.
        *frame = frame.clone().numbered(self.serial);
    }

    pub fn stage(&mut self, frame: &mut Frame) -> bool {
        self.number(frame);
        // A paint or picture already read before Back must not publish
        // the withheld first frame while we wait for the return page.
        if self.cancelling_start() && frame.video().is_some() {
            return true;
        }
        if self.finished || self.released || self.first.is_none() || frame.video().is_none() {
            self.staged = None;
            return false;
        }
        self.staged = Some(frame.clone());
        true
    }

    pub fn release(&mut self) -> Option<Frame> {
        if self.staged.is_some()
            && self.running()
            && self.paused_at.is_none()
            && self.job.as_ref().is_some_and(Segment::primed)
        {
            self.released = true;
            self.staged.take()
        } else {
            None
        }
    }

    fn retire_fence(&mut self) {
        // A pause or seek can beat the first picture reserved by start().
        // Only explicitly numbered frames can skip that serial. A controls
        // update may already have consumed it. Neither counts as a display.
        if self.first.is_none() {
            self.serial = self.serial.max(self.granted_fence);
        }
        self.first = None;
        self.released = false;
        self.staged = None;
    }

    fn flush(&mut self, old: u32, now: Instant) -> io::Result<()> {
        if old < self.wanted {
            return Ok(());
        }
        require(old == self.wanted && !self.was_withdrawn)?;
        if let Some(segment) = self.job.take()
            && !segment.drained()
        {
            allow_drain(&segment, segment.seek())?;
        }
        self.wanted = old.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        self.departure = None;
        self.paused_at = None;
        self.retire_fence();
        self.new_clip = true;
        self.preroll = None;
        self.handed_end = false;
        self.pending.clear();
        self.buffered = 0;
        if self.accepted {
            self.expires = Some(now + WAIT);
        }
        Ok(())
    }

    fn hold(&mut self) -> io::Result<()> {
        if self.paused_at.is_none()
            && let Some(segment) = &self.job
            && !segment.drained()
        {
            allow_drain(segment, segment.request_pause())?;
            self.paused_at = Some(self.tracks.map(|t| t.play));
            self.retire_fence();
        }
        Ok(())
    }

    fn ended(&self) -> bool {
        self.tracks
            .iter()
            .all(|s| s.generation == self.wanted && s.phase == Phase::Ended)
    }

    fn paired(&self) -> bool {
        self.tracks[VIDEO].generation == self.wanted
            && self.tracks[VIDEO].pairs(&self.tracks[AUDIO])
    }

    fn completed(&mut self, now: Instant) -> io::Result<()> {
        // A natural end retires just this pair. Keep the visit, the
        // monotonically increasing display serial and the muted route.
        // A cancelled movie has a separate, bounded return to browsing.
        require(self.handed_end && self.tail.is_none())?;
        let old = self.job.take().ok_or(ErrorKind::InvalidData)?;
        if !old.settled() {
            self.tail = Some((old, now + WAIT));
        }
        self.return_to_page(now)
    }

    fn return_to_page(&mut self, now: Instant) -> io::Result<()> {
        self.accepted = false;
        self.displayed = false;
        self.was_withdrawn = false;
        self.has_movie = false;
        self.expires = None;
        self.flush(self.wanted, now)
    }

    fn playing(&self, stream: usize) -> bool {
        let track = &self.tracks[stream];
        track.phase == Phase::Playing && self.paused_at.is_none_or(|p| track.play > p[stream])
    }

    fn running(&self) -> bool {
        self.paired()
            && [VIDEO, AUDIO]
                .into_iter()
                .all(|i| self.playing(i) || self.tracks[i].phase == Phase::Ended)
    }

    pub fn take(&mut self, p: Packet, now: Instant) -> io::Result<Option<Message>> {
        let Packet {
            stream,
            check,
            payload,
        } = p;
        if self.finished {
            return Ok(None);
        }
        if matches!(self.departure, Some(Departure::Stopping { .. })) {
            // The other socket may have queued data, a pause or its
            // own STOP. Never display or enqueue this generation again.
            require(check.generation == self.wanted && check.phase != Phase::Flushed)?;
            self.tracks[stream] = check;
            if self.awaiting_hidden_movie()
                && let Payload::Picture(frame) = payload
            {
                self.preroll = Some(frame);
            }
            return Ok(None);
        }
        // A replay can arrive before the next TV tick. A FLUSH on
        // either old socket must not count as a second new generation.
        if self.ended() {
            self.completed(now)?;
        }
        if check.generation < self.wanted {
            if check.phase == Phase::Stopped {
                self.stop();
            }
            return Ok(None);
        }
        require(check.generation == self.wanted)?;
        self.tracks[stream] = check;
        if let Payload::Control(Phase::Stopped) = payload {
            self.retire_movie(None, now)?;
            return Ok(None);
        }
        if let Payload::Control(state) = payload {
            match state {
                Phase::Flushed => self.flush(check.generation, now)?,
                Phase::Paused => {
                    self.hold()?;
                    if let Some(boundary) = &mut self.paused_at {
                        boundary[stream] = check.play;
                        // A second video pause supersedes even a staged
                        // resume. A late audio pause must leave it intact.
                        if stream == VIDEO {
                            self.first = None;
                            self.staged = None;
                        }
                    }
                }
                Phase::Playing if !self.accepted => {
                    // Neither a preroll nor a DOM message can authorize
                    // sound. Require a real OK on this foreground visit.
                    require(self.armed.take().is_some_and(|at| now <= at))?;
                    self.accepted = true;
                    self.expires = Some(now + WAIT);
                }
                _ => {}
            }
            if stream == VIDEO
                && state == Phase::Playing
                && let Some(mut frame) = self.preroll.take()
            {
                self.count()?;
                frame.begin_segment()?;
                self.new_clip = false;
                self.has_movie = true;
                self.first = Some(self.serial);
                return Ok(Some(Message::Picture(frame)));
            }
            if self.paired() && self.tracks.iter().all(|s| s.phase == Phase::Paused) {
                self.expires = None;
            }
            return Ok(None);
        }
        if !self.accepted || (!self.has_movie && check.phase == Phase::Paused) {
            // WPE can preroll a picture well before the owner presses OK.
            // PLAYING on the audio socket may also overtake that picture.
            require(stream == VIDEO && check.phase == Phase::Paused)?;
            if let Payload::Picture(frame) = payload {
                self.preroll = Some(frame);
            }
            return Ok(None);
        }
        match payload {
            Payload::Sound(block) => {
                // At most one second across a delayed partner, pause or
                // pending job. The chips queue has its own hard limit.
                self.buffered += block.bytes.len();
                require(self.buffered <= 192000 && self.pending.len() < 128)?;
                self.pending.push_back(block);
                Ok(None)
            }
            Payload::Picture(mut frame) => {
                self.count()?;
                self.has_movie = true;
                if self.new_clip {
                    frame.begin_segment()?;
                    self.new_clip = false;
                }
                // Keep a new video sample even if the audio socket has
                // not resumed. Neither a paused preroll nor an old packet
                // can move the fence. Release still requires both streams.
                if self.playing(VIDEO) {
                    self.first.get_or_insert(self.serial);
                }
                Ok(Some(Message::Picture(frame)))
            }
            Payload::Control(_) => unreachable!(),
        }
    }

    fn start(&mut self, now: Instant) -> io::Result<Option<Segment>> {
        if !self.running() || self.job.is_some() && self.paused_at.is_none() {
            return Ok(None);
        }
        let fence = self
            .first
            .unwrap_or(self.serial.checked_add(1).ok_or(ErrorKind::InvalidData)?);
        let epoch = self.epoch.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        let grant = if let Some(s) = &self.job {
            if s.pause_requested() || s.drained() {
                return Ok(None);
            }
            require(s.paused())?;
            s.resume(epoch, fence, now)?
        } else {
            if self.pending.is_empty() {
                return Ok(None);
            }
            // Both tracks are scheduled on the same running-time clock.
            // Source PTS can differ because of the codec's priming edit.
            require(self.tracks[AUDIO].base == self.tracks[VIDEO].base)?;
            self.lease
                .begin(epoch, self.tracks[VIDEO].start, fence, now)?
        };
        self.epoch = epoch;
        self.granted_fence = fence;
        self.paused_at = None;
        self.expires = None;
        self.job = Some(grant.clone());
        Ok(Some(grant))
    }

    pub fn timing(&self) -> bool {
        self.job.is_some() && self.paused_at.is_none() && self.running()
    }

    pub fn feedback(&self, now: Instant) -> Option<[u8; 33]> {
        if !self.timing() {
            return None;
        }
        let sample = self.job.as_ref()?.clock(now).ok()?;
        // After five missed worker polls, wait for another real
        // measurement. Merely reading the same value is not a clock.
        if sample.state == 2 && sample.age_us.is_none_or(|us| us > 50_000) {
            return None;
        }
        Some(self.tracks[AUDIO].feedback(sample.state, sample.position_us))
    }

    /// Called by the TV after screen.show. The pair is the serial of a
    /// real sample exchange and the number of distinct samples shown.
    /// A controls-only redraw advances neither permission nor freshness.
    pub fn tick(
        &mut self,
        display: Option<(u32, u32)>,
        now: Instant,
    ) -> io::Result<(Option<Segment>, Option<Instant>)> {
        if self.finished || (!self.accepted && self.tail.is_none()) {
            return Ok((None, None));
        }
        let (shown, distinct) = display.ok_or(ErrorKind::Interrupted)?;
        require(self.expires.is_none_or(|at| now < at))?;
        if let Some(Departure::Stopping { page }) = self.departure {
            if self.paired()
                && self.tracks.iter().all(|s| s.phase == Phase::Stopped)
                && page.is_some_and(|serial| shown >= serial)
            {
                require(shown <= self.serial)?;
                self.return_to_page(now)?;
                return Ok((None, None));
            }
            return Ok((None, Some(now + TICK)));
        }
        if let Some((old, deadline)) = &self.tail {
            if !old.settled() {
                require(now < *deadline && (old.alive(now) || old.drained()))?;
                return Ok((None, Some(now + TICK)));
            }
            self.tail = None;
            if !self.accepted {
                return Ok((None, None));
            }
        }
        let next = self.start(now)?;
        if let Some(segment) = &self.job {
            if segment.settled() && self.ended() {
                self.completed(now)?;
                return Ok((None, None));
            }
            if self.paused_at.is_some() {
                segment.position_us()?;
            } else if !segment.drained() {
                if !segment.alive(now) {
                    require(segment.drained())?;
                    return Ok((None, Some(now + TICK)));
                }
                if self.first.is_some_and(|first| shown >= first) {
                    require(shown <= self.serial)?;
                    let display = segment.present(shown, distinct, now);
                    self.displayed |= matches!(display, Ok(true));
                    allow_drain(segment, display.map(|_| ()))?;
                }
                while let Some(b) = self.pending.pop_front() {
                    self.buffered -= b.bytes.len();
                    segment.push(b.running, b.duration, b.bytes)?;
                }
                if self.tracks[AUDIO].phase == Phase::Ended && !self.handed_end {
                    segment.end()?;
                    self.handed_end = true;
                }
            }
        }
        let interval = if self.paused_at.is_some() && !self.running() {
            Duration::from_millis(80)
        } else {
            TICK
        };
        Ok((next, Some(now + interval)))
    }
}

// A successful worker-side drain can race a final display or key.
// Never turn revocation, clock expiry or a route loss into clean EOS.
fn allow_drain(s: &Segment, result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == ErrorKind::Interrupted && s.drained() => Ok(()),
        other => other,
    }
}
