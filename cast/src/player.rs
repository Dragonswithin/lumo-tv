// SPDX-License-Identifier: GPL-2.0-or-later
//! The way of a movie from the receiver to the screen, in the isolated Cast process.
//!
//! Sound and controls go to the base, and so do the compressed pictures as long as the TV's own
//! decoder takes them. See `route`. If it refuses a movie in H.264, FFmpeg decodes that here. Only
//! a single ready notice about it goes to the base then, and its clock decides which of the
//! decoded pictures belongs under the receiver's page. If FFmpeg is too slow for a movie, it puts
//! less work into each picture, and `waiting` leaves out some in front of it. For any other code there
//! is no other decoder, so the receiver hears that the movie has failed. The same is true for a
//! protected movie, whose pictures only the TV's decoder ever gets open.
mod decoder;
mod diagnostics;
mod route;
#[cfg(test)]
mod tests;
mod waiting;
mod worker;

use crate::pictures::{Channel, PREPARE};
use crate::timing::Delivery;
use decoder::Frame;
use diagnostics::{Cause, Diagnostics};
use lumo_line::cast::media::{FIRST_PICTURES, IN_FLIGHT, Kind, Link, Message};
use lumo_line::cast::priority;
use lumo_line::cast::video::Code;
use route::Route;
use std::collections::VecDeque;
use std::io::{ErrorKind, Result, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};
use waiting::Waiting;
use worker::{Answer, Packet, Worker};

pub const ARGUMENT: &str = "player";

/// The receiver normally leads by 350 ms, a little over ten 30 Hz
/// pictures. Leave room for a short burst on startup. This bounds the
/// display queue even when the sender fills it with future timestamps.
const FRAMES: usize = 16;
/// Twelve 60 Hz pictures cover 200 ms. Leave four of the sixteen slots
/// for reordered pictures and a final decoder flush.
const RETAINED: usize = 12;
/// Nobody can say more than this about the time when a picture comes out of FFmpeg. The receiver
/// sends pictures so far ahead of the clock, and what is not here yet decides about the rest.
const LONGEST_WORK: Duration = Duration::from_millis(350);
/// A picture that comes out of FFmpeg with less time than this to spare gets less work.
const SPARE: i64 = 50_000;
/// Ask for the exchange half a 60 Hz refresh before presentation. This
/// centers the request between two vertical blanks. Prepare pixels earlier.
const EARLY: i64 = 8_333;
/// The base usually reports every 30 ms. At most three 60 Hz refreshes
/// can pass on local time alone. An unresponsive base freezes the picture.
const INTERPOLATE: Duration = Duration::from_millis(50);
/// Match the receiver's feedback timeout. Its task can be idle between
/// pushes, so the player also needs to wake when the base goes silent.
const REPLY_LIMIT: Duration = Duration::from_secs(4);

#[cfg(any(target_arch = "arm", test))]
fn ceiling(mut limits: libc::rlimit) -> libc::rlimit {
    // The ARM guest peaked at 58 MiB of address space for the 1080p
    // clip. With a full display queue and sixteen H.264 references the
    // isolated ARM test added 134 MiB of resident memory. Leave room for
    // large access units, different strides and the decoder changing size.
    const SPACE: libc::rlim_t = 224 * 1024 * 1024;
    limits.rlim_cur = limits.rlim_cur.min(SPACE);
    limits.rlim_max = limits.rlim_max.min(SPACE);
    limits
}

#[cfg(target_arch = "arm")]
fn limit_player() -> Result<()> {
    let mut limits = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: each call has one complete rlimit. Change only this
    // isolated helper, before FFmpeg can create any decoder threads.
    unsafe {
        crate::check(libc::getrlimit(libc::RLIMIT_AS, &mut limits))?;
        crate::check(libc::setrlimit(libc::RLIMIT_AS, &ceiling(limits)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Empty,
    Pictures,
    Finishing,
    Exchanging,
    Drained,
}

/// Position for scheduling only. The receiver always gets the measured
/// clock. A report several milliseconds late should not make the next
/// picture wait another whole refresh.
#[derive(Clone, Copy)]
struct Anchor {
    at: Instant,
    position: i64,
}

impl Anchor {
    fn update(last: Option<Self>, now: Instant, measured: i64) -> Self {
        let mut position = measured;
        if let Some(before) = last {
            let elapsed = now.saturating_duration_since(before.at);
            let predicted = before
                .position
                .saturating_add(elapsed.min(INTERPOLATE).as_micros() as i64);
            // Smooth delivery jitter over about four clock readings. A
            // gap in replies or a full refresh of drift needs an immediate
            // correction instead. A pause also discards this estimate.
            if elapsed <= INTERPOLATE && measured.abs_diff(predicted) <= 16_667 {
                position = measured.saturating_add((predicted - measured) * 3 / 4);
            }
        }
        Self { at: now, position }
    }
}

struct Movie {
    number: u32,
    origin: i64,
    clock: Option<i64>,
    reply_by: Option<Instant>,
    running: Option<Anchor>,
    paused: bool,
    displayed: Option<i64>,
    route: Route,
    /// What FFmpeg gets next, if the pictures go there.
    waiting: Waiting,
    decoder: Option<Worker>,
    /// How long FFmpeg takes for one picture, the last few together, and how many are in it. It
    /// works on some at once and gives them back in the order of the screen.
    each: Duration,
    inside: u32,
    /// How many pictures got less work.
    hurried: u64,
    /// So many pictures came for it, and the receiver may send so many.
    received: u64,
    granted: u64,
    /// Decoded pictures that came too late for the screen, and how many of these and of those that
    /// were left out before the receiver knows.
    unseen: u64,
    told: u64,
    stage: Stage,
    queue: VecDeque<Frame>,
    timing: Delivery,
    diagnostics: Diagnostics,
}

impl Movie {
    fn new(number: u32, origin: i64) -> Self {
        Self {
            number,
            origin,
            clock: None,
            reply_by: None,
            running: None,
            paused: false,
            displayed: None,
            route: Route::Here,
            waiting: Waiting::default(),
            decoder: None,
            each: Duration::ZERO,
            inside: 0,
            hurried: 0,
            received: 0,
            granted: FIRST_PICTURES,
            unseen: 0,
            told: 0,
            stage: Stage::Empty,
            // One spare slot to choose which frame to discard.
            queue: VecDeque::with_capacity(FRAMES + 1),
            timing: Delivery::default(),
            diagnostics: Diagnostics::default(),
        }
    }

    fn report(&mut self, cause: Cause) {
        let now = Instant::now();
        self.timing.report();
        // The worker already exits on a decoding failure. Collect the
        // operation from its join result only on that terminal path.
        let decode = match cause {
            Cause::Submit | Cause::Collect => self
                .decoder
                .as_mut()
                .and_then(Worker::finish)
                .unwrap_or("state"),
            _ => "none",
        };
        if let Some(mut line) = self.diagnostics.line(cause, decode, now) {
            let (less, left_out) = (self.hurried, self.waiting.left_out());
            if less + left_out != 0 {
                line += &format!(
                    "video: too slow: {less} pictures with less work, {left_out} left out\n"
                );
            }
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }

    /// The last picture before a seek can still cover the requested
    /// instant. Keep that one while decoding the reference pictures.
    fn discard_old(&mut self, due: i64) -> u64 {
        let before = self.queue.len();
        while self.queue.get(1).is_some_and(|f| f.pts <= due) {
            let old = self.queue.pop_front();
            self.unseen += u64::from(old.is_some_and(|f| f.pts >= self.origin));
        }
        (before - self.queue.len()) as u64
    }

    fn enqueue(&mut self, frame: Frame) {
        self.timing.decoded += 1;
        // Compare arrival with the last confirmed clock, before throwing
        // away late frames. A seek can require much earlier references.
        if frame.pts >= self.origin
            && let Some(clock) = self.clock
        {
            self.diagnostics.lag = self.diagnostics.lag.max(clock.saturating_sub(frame.pts));
        }
        if self.displayed.is_some_and(|pts| frame.pts <= pts) {
            self.timing.obsolete += 1;
            self.unseen += 1;
            return;
        }
        let at = self.queue.partition_point(|p| p.pts < frame.pts);
        if self.queue.get(at).is_some_and(|p| p.pts == frame.pts) {
            self.timing.replaced += 1;
            self.queue[at] = frame;
        } else {
            self.queue.insert(at, frame);
        }
        let old = self.discard_old(self.clock.unwrap_or(self.origin));
        self.timing.obsolete += old;
        if self.queue.len() > FRAMES {
            // Keep the next picture and the most distant one. Drop the
            // interior picture whose removal makes the smallest gap.
            let closest = (1..FRAMES)
                .min_by_key(|&i| self.queue[i + 1].pts.abs_diff(self.queue[i - 1].pts))
                .unwrap();
            self.queue.remove(closest);
            self.timing.full += 1;
            self.unseen += 1;
        }
        self.diagnostics.high = self.diagnostics.high.max(self.queue.len());
    }

    fn pending(&self) -> Option<BorrowedFd<'_>> {
        self.decoder.as_ref().and_then(Worker::pending)
    }

    /// A picture or the end of the movie, for FFmpeg.
    fn keep(&mut self, m: Message) -> Result<()> {
        if m.is_sealed {
            return Err(ErrorKind::Unsupported.into());
        }
        if m.kind == Kind::VideoEnd {
            return self.waiting.close();
        }
        self.received = self.received.saturating_add(1);
        self.waiting.push(m.pts, m.data)
    }

    /// The TV's decoder does not take this movie, so FFmpeg begins it again.
    fn take_back(&mut self) -> Result<()> {
        let copies = self.route.refuse().ok_or(ErrorKind::InvalidData)?;
        copies.into_iter().try_for_each(|m| self.keep(m))?;
        self.granted = self.received.max(FIRST_PICTURES);
        Ok(())
    }

    /// Give FFmpeg the next picture when it has finished the last one, unless the screen has enough.
    fn feed(&mut self) -> Result<()> {
        if self.pending().is_some() {
            if !self.waiting.is_empty() {
                self.diagnostics.packet.begin();
            }
            return Ok(());
        }
        self.diagnostics.packet.finish(Instant::now());
        if self.queue.len() >= RETAINED {
            return Ok(());
        }
        // One that goes in now comes out behind all that are in there. A clock that stands waits for
        // it.
        let ahead = self.running.map_or(0, |_| self.inside + 1);
        let work = self.each.saturating_mul(ahead).min(LONGEST_WORK);
        let clock = self.clock.unwrap_or(self.origin);
        let due = clock.saturating_add(work.as_micros() as i64);
        let Some(packet) = self.waiting.next(due, self.origin) else {
            return Ok(());
        };
        // It manages more pictures then, so fewer have to be left out.
        let is_late = self.running.is_some()
            && packet
                .as_ref()
                .is_some_and(|(_, pts)| *pts < due.saturating_add(SPARE));
        self.submit(packet, is_late)
    }

    /// How many pictures nobody sees that belong on the screen.
    fn left_out(&self) -> u64 {
        self.waiting.left_out() + self.unseen
    }

    fn submit(&mut self, packet: Packet, is_late: bool) -> Result<()> {
        self.diagnostics.video = true;
        if matches!(
            self.stage,
            Stage::Finishing | Stage::Exchanging | Stage::Drained
        ) {
            return Err(ErrorKind::InvalidData.into());
        }
        if self.decoder.is_none() && packet.is_some() {
            self.decoder = Some(Worker::open()?);
        }
        self.inside += u32::from(packet.is_some());
        self.hurried += u64::from(is_late);
        self.decoder
            .as_mut()
            .ok_or(ErrorKind::InvalidData)?
            .push(packet, is_late)
    }

    /// The first decoded picture may arrive only at the end of a short
    /// stream. Never mark it complete until all delayed pictures arrive.
    fn collect(&mut self) -> Result<Option<i64>> {
        let mut first = None;
        while let Some(answer) = self
            .decoder
            .as_mut()
            .ok_or(ErrorKind::InvalidData)?
            .take()?
        {
            match answer {
                Answer::Picture(frame) => {
                    self.inside = self.inside.saturating_sub(1);
                    if self.stage == Stage::Empty {
                        first = Some(frame.pts);
                        self.stage = Stage::Pictures;
                    }
                    self.enqueue(frame);
                }
                Answer::Complete { end, time } => {
                    self.timing.decode.record(time);
                    self.each = (self.each * 3 + time) / 4;
                    if end {
                        self.decoder = None;
                        if self.stage == Stage::Empty {
                            return Err(ErrorKind::InvalidData.into());
                        }
                        self.stage = Stage::Finishing;
                    }
                    break;
                }
            }
        }
        Ok(first)
    }

    fn pause(&mut self, paused: bool) {
        self.paused = paused;
        // Freeze as soon as Pause arrives. On Resume, wait until the
        // base confirms that the clock is free to advance again.
        self.running = None;
    }

    fn expect_reply(&mut self) {
        // Start alone may buffer indefinitely. Further packets must not
        // extend the wait for a reply to the first playable data.
        self.reply_by
            .get_or_insert_with(|| Instant::now() + REPLY_LIMIT);
    }

    /// Only a new Start can move backwards. Return the measured position
    /// to the receiver. Extrapolation belongs only to presentation here.
    fn measure(&mut self, pts: i64, held: bool, now: Instant) -> i64 {
        // Even a paused or hidden movie gets periodic Held reports.
        // A report before the first media data must not arm the timer.
        self.reply_by = self.reply_by.map(|_| now + REPLY_LIMIT);
        let previous = self.clock.unwrap_or(self.origin);
        if held || self.paused {
            self.running = None;
        } else if pts >= previous && (self.running.is_none() || pts > previous) {
            self.running = Some(Anchor::update(self.running, now, pts));
        }
        let position = pts.max(previous);
        self.clock = Some(position);
        position
    }

    fn ready(&self) -> bool {
        // During a seek the receiver can send seconds of earlier reference
        // pictures. Wait for the frame that covers the new starting point.
        self.stage == Stage::Finishing || self.queue.back().is_some_and(|f| f.pts >= self.origin)
    }

    fn due(&mut self, now: Instant) -> Option<(Frame, Duration)> {
        if !self.ready() {
            return None;
        }
        let mut limit = self.clock?;
        let mut prepare = limit;
        if let Some(anchor) = self.running {
            let elapsed = now.saturating_duration_since(anchor.at).min(INTERPOLATE);
            limit = anchor
                .position
                .saturating_add(elapsed.as_micros() as i64)
                .min(limit.saturating_add(INTERPOLATE.as_micros() as i64))
                .saturating_add(EARLY);
            // Start only the nearest frame early. Do not use this lead
            // for skipping frames, sender feedback or paused playback.
            let last = anchor
                .position
                .min(prepare)
                .saturating_add(INTERPOLATE.as_micros() as i64 + EARLY);
            prepare = limit.saturating_add(PREPARE.as_micros() as i64).min(last);
        }
        let skipped = self.discard_old(limit);
        self.timing.coalesced += skipped;
        let frame = self.queue.pop_front_if(|f| f.pts <= prepare)?;
        self.displayed = Some(frame.pts);
        let ahead = frame.pts.saturating_sub(limit).max(0);
        Some((frame, Duration::from_micros(ahead as u64)))
    }

    fn wait(&self, now: Instant) -> Option<Duration> {
        let anchor = self.running?;
        if !self.ready() {
            return None;
        }
        let target = self.queue.front()?.pts.saturating_sub(EARLY);
        if target > self.clock?.saturating_add(INTERPOLATE.as_micros() as i64) {
            return None;
        }
        let delay = target.saturating_sub(anchor.position).max(0);
        let after = Duration::from_micros(delay as u64);
        (after <= INTERPOLATE).then(|| {
            (anchor.at + after)
                .saturating_duration_since(now)
                .saturating_sub(PREPARE)
        })
    }
}

struct Player {
    receiver: Link,
    base: Link,
    screen: Channel,
    movie: Option<Movie>,
    /// Every movie can go to the TV's own decoder first.
    outside: bool,
    showing: bool,
    clear: bool,
}

impl Player {
    fn new(receiver: UnixStream, base: UnixStream, screen: Channel) -> Result<Self> {
        Ok(Self {
            receiver: Link::new(receiver)?.passing(),
            base: Link::new(base)?,
            screen,
            movie: None,
            outside: true,
            showing: false,
            clear: false,
        })
    }

    fn stop(&mut self, cause: Cause) {
        if let Some(mut movie) = self.movie.take() {
            movie.report(cause);
        }
        self.clear = self.showing;
    }

    fn fail(&mut self, number: u32, cause: Cause) -> Result<()> {
        eprintln!("video: the movie ends early: {}", cause.name());
        // Release the decoder and all outstanding frame references before
        // allocating either reply. The next Start gets a fresh decoder.
        self.stop(cause);
        self.base.send(&Message::new(number, Kind::Failed, 0))?;
        self.receiver.send(&Message::new(number, Kind::Failed, 0))?;
        Ok(())
    }

    fn request(&mut self, mut m: Message) -> Result<()> {
        if let Some(way) = &mut m.way {
            way.passed = lumo_line::cast::late::now();
        }
        match m.kind {
            Kind::Start if m.pts != i64::MIN => {
                self.stop(Cause::Replaced);
                let mut movie = Movie::new(m.number, m.pts);
                if self.outside {
                    movie.route = Route::Trying(VecDeque::new());
                }
                self.movie = Some(movie);
                self.base.send(&m)?;
                return Ok(());
            }
            // The backend already told the receiver. Forward its failure
            // like a stop, after checking that the stream still owns playback.
            Kind::Failed if m.pts == 0 => {}
            Kind::Start
            | Kind::Clock
            | Kind::Held
            | Kind::Failed
            | Kind::VideoReady
            | Kind::VideoCredit
            | Kind::VideoDrained
            | Kind::VideoTaken
            | Kind::VideoRefused
            | Kind::LeftOut
            | Kind::VideoCounts
            | Kind::KeyExpired => {
                return Err(ErrorKind::InvalidData.into());
            }
            _ => {}
        }
        let Some(movie) = self.movie.as_mut().filter(|p| p.number == m.number) else {
            // A late message from a stream that failed or was replaced.
            return Ok(());
        };
        let is_only_outside = m
            .code()
            .is_some_and(|code| code != Code::H264 || m.is_sealed);
        if is_only_outside && movie.route.is_outside() {
            movie.route.settle();
        } else if is_only_outside {
            return self.fail(m.number, Cause::Submit);
        }
        let is_about_place = matches!(m.kind, Kind::VideoShape | Kind::VideoPlace);
        if (is_about_place || matches!(m.kind, Kind::Picture | Kind::VideoEnd))
            && movie.route.is_outside()
        {
            if m.kind == Kind::Picture {
                movie.expect_reply();
            }
            self.base.send(&m)?;
            movie.route.passed(m);
        } else if is_about_place {
            // FFmpeg finds the size itself, and its movie always has the whole screen.
        } else if matches!(m.kind, Kind::Picture | Kind::VideoEnd) {
            let number = m.number;
            if movie.keep(m).is_err() {
                self.fail(number, Cause::Submit)?;
            }
        } else {
            match m.kind {
                Kind::Sound | Kind::Frame => movie.expect_reply(),
                Kind::Pause | Kind::Resume => movie.pause(m.kind == Kind::Pause),
                Kind::Stop => self.stop(Cause::Stop),
                Kind::Failed => self.stop(Cause::Rejected),
                _ => {}
            }
            self.base.send(&m)?;
        }
        Ok(())
    }

    fn decoding(&self) -> Option<BorrowedFd<'_>> {
        self.movie.as_ref().and_then(Movie::pending)
    }

    fn collect(&mut self) -> Result<()> {
        let movie = self.movie.as_mut().ok_or(ErrorKind::InvalidData)?;
        let number = movie.number;
        match movie.collect() {
            Ok(Some(pts)) => {
                self.base
                    .send(&Message::new(number, Kind::VideoReady, pts))?;
                movie.expect_reply();
            }
            Ok(None) => {}
            Err(_) => self.fail(number, Cause::Collect)?,
        }
        Ok(())
    }

    /// Reconsider both after decoding and after presentation. If the
    /// queue was full, a display receipt alone can unblock the next push.
    fn feed(&mut self) -> Result<()> {
        if let Some(movie) = &mut self.movie
            && movie.feed().is_err()
        {
            let number = movie.number;
            self.fail(number, Cause::Submit)?;
        }
        Ok(())
    }

    /// The receiver knows by itself how far it may be ahead of the clock. It gets a count for every
    /// picture that came, also when FFmpeg is slow: a key picture that is due already helps only if
    /// it is here. It also hears how many pictures nobody sees, for the page.
    fn grant(&mut self) -> Result<()> {
        let Some(movie) = self.movie.as_mut().filter(|m| !m.route.is_outside()) else {
            return Ok(());
        };
        let upto = movie.received.saturating_add(IN_FLIGHT);
        let left_out = movie.left_out();
        let mut tell = |kind, count: u64, before: &mut u64| {
            if count <= *before {
                return Ok(());
            }
            *before = count;
            let count = i64::try_from(count).map_err(|_| ErrorKind::InvalidData)?;
            let message = Message::new(movie.number, kind, count);
            self.receiver.send(&message).map(drop)
        };
        if matches!(movie.stage, Stage::Empty | Stage::Pictures) {
            tell(Kind::VideoCredit, upto, &mut movie.granted)?;
        }
        tell(Kind::LeftOut, left_out, &mut movie.told)
    }

    fn reply(&mut self, mut m: Message) -> Result<()> {
        let Some(movie) = self.movie.as_mut().filter(|p| p.number == m.number) else {
            return Ok(());
        };
        match m.kind {
            Kind::Clock | Kind::Held if m.pts != i64::MIN => {
                // Keep Held distinct. A repeated running clock must not
                // suspend the receiver's wait for the last screen ACK.
                m.pts = movie.measure(m.pts, m.kind == Kind::Held, Instant::now());
            }
            Kind::Failed => self.stop(Cause::Base),
            // The sound can be protected and the pictures not, and then those can be here.
            Kind::KeyExpired => {}
            Kind::VideoTaken | Kind::VideoDrained | Kind::LeftOut if movie.route.is_outside() => {}
            Kind::VideoReady if movie.route.is_outside() => movie.route.settle(),
            Kind::VideoRefused if movie.route.is_outside() => {
                if movie.take_back().is_err() {
                    return self.fail(m.number, Cause::Base);
                }
            }
            _ => return Err(ErrorKind::InvalidData.into()),
        }
        self.receiver.send(&m)?;
        Ok(())
    }

    fn reply_wait(&mut self, now: Instant) -> Result<Duration> {
        if let Some(movie) = &mut self.movie
            && let Some(by) = &mut movie.reply_by
        {
            // We stop reading the base while the receiver socket is full.
            // Its queued clocks must get a chance to arrive before expiry.
            if self.receiver.has_pending() {
                *by = now + REPLY_LIMIT;
            }
            if *by > now {
                return Ok(*by - now);
            }
            let number = movie.number;
            self.fail(number, Cause::Timeout)?;
        }
        Ok(Duration::MAX)
    }

    fn read_replies(&mut self) -> Result<Duration> {
        for _ in 0..16 {
            if !self.receiver.flush()? {
                return self.reply_wait(Instant::now());
            }
            let Some(m) = self.base.take()? else {
                return self.reply_wait(Instant::now());
            };
            self.reply(m)?;
        }
        // A clock for this movie could still be behind a batch from the
        // previous one. Visit the screen, then continue before timing out.
        Ok(Duration::ZERO)
    }

    /// Return true while waiting for a screen receipt. Continue to relay
    /// sound and clock readings even when the screen is behind.
    fn show(&mut self) -> Result<bool> {
        if self.clear && self.screen.cancel_drain()? {
            self.clear = false;
            self.showing = false;
            return Ok(true);
        }
        if !self.screen.ready()? {
            return Ok(true);
        }
        if let Some(movie) = &mut self.movie
            && movie.diagnostics.screen.start.is_some()
        {
            movie.diagnostics.screen.finish(Instant::now());
        }
        if !self.clear
            && let Some(movie) = self.movie.as_mut()
            && let Some((frame, ahead)) = movie.due(Instant::now())
        {
            let start = Instant::now();
            if frame.send(&mut self.screen, ahead)? {
                let sent = Instant::now();
                movie
                    .timing
                    .send
                    .record(sent.saturating_duration_since(start));
                movie.diagnostics.screen.start = Some(sent);
                self.showing = true;
                return Ok(true);
            }
            drop(frame);
            let number = movie.number;
            self.fail(number, Cause::Transfer)?;
        }
        if self.clear {
            self.screen.send(None)?;
            self.clear = false;
            self.showing = false;
            return Ok(true);
        }
        // The normal receipt releases the RAM for the next picture. At
        // the end also wait for the driver's exchange, even when VideoEnd
        // arrived after the screen had already copied the final pixels.
        if let Some(movie) = &mut self.movie
            && movie.stage == Stage::Finishing
            && movie.queue.is_empty()
            && movie.displayed.is_some()
        {
            self.screen.drain()?;
            movie.diagnostics.screen.start = Some(Instant::now());
            movie.stage = Stage::Exchanging;
            return Ok(true);
        }
        if let Some(movie) = &mut self.movie
            && movie.stage == Stage::Exchanging
        {
            self.receiver
                .send(&Message::new(movie.number, Kind::VideoDrained, 0))?;
            movie.stage = Stage::Drained;
            movie.report(Cause::Drained);
        }
        Ok(false)
    }

    /// The base takes compressed pictures only as fast as the TV's decoder
    /// has room for them, and here are only some seconds of them for FFmpeg.
    /// Leave the others in the receiver's socket. Everything else in there
    /// passes the pictures that wait here.
    fn can_read(&self) -> bool {
        self.movie.as_ref().is_none_or(|m| {
            let is_outside = m.route.is_outside();
            m.waiting.has_room() && !(is_outside && self.base.has_pending())
        })
    }

    fn read_request(&mut self) -> Result<()> {
        if self.can_read()
            && let Some(m) = self.receiver.take()?
        {
            self.request(m)?;
        }
        Ok(())
    }

    fn follow(&mut self) -> Result<()> {
        loop {
            if self.decoding().is_some() {
                self.collect()?;
            }
            self.read_request()?;
            let mut wait = self.read_replies()?;
            let ack = self.show()?;
            self.feed()?;
            self.grant()?;
            let to_base = self.base.flush()?;
            let to_receiver = self.receiver.flush()?;
            let files: Vec<_> = [
                self.decoding(),
                self.can_read().then_some(self.receiver.as_fd()),
                to_receiver.then_some(self.base.as_fd()),
                ack.then_some(self.screen.control.as_fd()),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !to_base || !to_receiver {
                // Retry a blocked write twice per refresh.
                wait = wait.min(Duration::from_millis(8));
            }
            if !ack && let Some(delay) = self.movie.as_ref().and_then(|m| m.wait(Instant::now())) {
                wait = wait.min(delay);
            }
            lumo_line::wait(&files, wait)?;
        }
    }
}

pub fn run() -> Result<()> {
    #[cfg(target_arch = "arm")]
    limit_player()?;
    if let Err(error) = priority::go_first() {
        eprintln!("lumo-cast: movies wait for a processor like everything else: {error}");
    }
    let receiver = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let base = UnixStream::from(std::io::stdout().as_fd().try_clone_to_owned()?);
    let screen = Channel::receive_writer()?;
    let mut player = Player::new(receiver, base, screen)?;
    let result = player.follow();
    if let Some(mut movie) = player.movie {
        if let Err(error) = &result {
            movie.report(match error.kind() {
                ErrorKind::UnexpectedEof => Cause::Closed,
                ErrorKind::BrokenPipe | ErrorKind::ConnectionReset => Cause::Broken,
                _ => Cause::Transport,
            });
        }
        player.base.finish(movie.number);
    }
    match result {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(()),
        other => other,
    }
}
