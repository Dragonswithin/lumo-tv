// SPDX-License-Identifier: GPL-2.0-or-later
//! Disposable cue controls. The separate Litefin build allows only Sample 01
//! and one seek to zero or one silent pause. The page cannot grant permission.
use super::{Input, Message};
use lumo_base::worker::{Job, WebPcm};
use lumo_line::web::{Frame, Video};
use std::io::{Error, ErrorKind, Read, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc::Sender};
use std::time::{Duration, Instant};

const SECOND: u64 = 48_000;
const END: u64 = 12 * SECOND;
// Litefin loads its player module on demand. One cold guest took 2419 ms
// to produce a segment. Bound this phase without owning the sound path.
const COLD: Duration = Duration::from_secs(8);
const WAIT: Duration = Duration::from_secs(2);
const FRESH: Duration = Duration::from_millis(350);
// Selected by link.py in the private tree, never from a page or a record.
const LITEFIN_SEEK: bool = false;

fn invalid() -> Error {
    ErrorKind::InvalidData.into()
}

#[derive(Clone, Copy)]
enum Start {
    Loading,
    At(u32),
    Resume,
}

#[derive(Default)]
struct State {
    step: usize,
    generation: u32,
    pending: Option<Start>,
    used: u8,
    paused: bool,
    // The publisher can repaint only the held sample after its audio
    // lease has ended. This flag never grants a new media record.
    held_picture: bool,
    pcm: Option<Arc<WebPcm>>,
    sent: bool,
    until: Option<Instant>,
    // Ordinal of the first LWV1 delivered to the TV for this generation.
    fence: Option<u32>,
    shown: bool,
    received: bool,
    started: bool,
    cleared: bool,
    flips: u32,
    progress: Option<Instant>,
}

pub struct Permission {
    visit: u64,
    litefin_seek: bool,
    lease: Arc<AtomicBool>,
    state: Mutex<State>,
}

impl Permission {
    pub fn new(visit: u64) -> Arc<Self> {
        Self::for_fixture(visit, LITEFIN_SEEK)
    }

    fn for_fixture(visit: u64, litefin_seek: bool) -> Arc<Self> {
        Arc::new(Self {
            visit,
            litefin_seek,
            lease: Arc::new(AtomicBool::new(true)),
            state: Mutex::default(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn live(&self) -> bool {
        self.lease.load(Ordering::Acquire)
    }

    pub fn close(&self) {
        self.lease.store(false, Ordering::Release);
        let mut s = self.state();
        s.held_picture = false;
        if let Some(pcm) = &s.pcm {
            pcm.revoke();
        }
    }

    pub fn key(&self, key: &Input) {
        if !self.live() {
            if self.litefin_seek && !matches!(key, Input::Key(b'B')) {
                self.state().held_picture = false;
            }
        } else if !self.transition(key) {
            self.close();
        }
    }

    fn transition(&self, key: &Input) -> bool {
        let mut s = self.state();
        if s.cleared {
            return false;
        }
        let start = if s.generation == 0 {
            let route: &[u8] = if self.litefin_seek { b"DOO" } else { b"O" };
            if !matches!(key, Input::Key(code) if route.get(s.step) == Some(code)) {
                return false;
            }
            s.step += 1;
            if s.step < route.len() {
                return true;
            }
            if self.litefin_seek {
                Start::Loading
            } else {
                // The synthetic fixture already has the player loaded.
                s.pcm = Some(WebPcm::segment(self.visit, 1, 0, self.lease.clone()));
                Start::At(0)
            }
        } else if self.litefin_seek {
            // Revoke the full lease before the key reaches WebKit.
            // Unlike a flushing seek this can never own another segment.
            if s.generation == 1 && s.started && matches!(key, Input::Key(b'O')) {
                let Some(pcm) = &s.pcm else { return false };
                self.lease.store(false, Ordering::Release);
                pcm.revoke();
                s.held_picture = true;
                return true;
            }
            // The real player debounces Left and then performs a flushing
            // seek. Cut sound now. Only a new, zero-based segment may start.
            if s.generation != 1
                || !s.started
                || !matches!(key, Input::Key(b'L'))
                || !s.pcm.as_ref().is_some_and(|p| p.interrupt())
            {
                return false;
            }
            Start::At(0)
        } else if s.paused && matches!(key, Input::Key(b'O')) {
            s.paused = false;
            Start::Resume
        } else {
            if s.paused || !s.started {
                return false;
            }
            let (bit, target) = match key {
                Input::Key(b'O') => (1, None),
                Input::Key(b'R') => (2, Some(8_000_000)),
                Input::Key(b'L') => (4, Some(3_000_000)),
                _ => return false,
            };
            if s.used & bit != 0 || !s.pcm.as_ref().is_some_and(|p| p.interrupt()) {
                return false;
            }
            s.used |= bit;
            let Some(target) = target else {
                s.paused = true;
                return true;
            };
            Start::At(target)
        };
        s.generation += 1;
        s.pending = Some(start);
        let wait = if matches!(start, Start::Loading) {
            COLD
        } else {
            WAIT
        };
        s.until = Some(Instant::now() + wait);
        s.fence = None;
        s.shown = false;
        s.received = false;
        s.started = false;
        s.progress = None;
        true
    }

    fn begin(&self, generation: u32, us: u64) -> Result<u32> {
        let mut s = self.state();
        // The reader can acquire the lock before a due display tick.
        let now = Instant::now();
        if !self.live()
            || generation != s.generation
            || us > 11_000_000
            || s.until.is_none_or(|until| now >= until)
        {
            return Err(invalid());
        }
        let frame = ((us * 24 + 500_000) / 1_000_000) as u32;
        let valid = match s.pending {
            Some(Start::Loading) => {
                self.litefin_seek && generation == 1 && us == 0 && s.pcm.is_none()
            }
            Some(Start::At(target)) => us == u64::from(target),
            Some(Start::Resume) => {
                matches!(frame % 24, 0 | 1 | 17..=23)
                    && us.abs_diff(u64::from(frame) * 1_000_000 / 24) <= 1
            }
            None => false,
        };
        if !valid {
            return Err(invalid());
        }
        if matches!(s.pending, Some(Start::Loading)) {
            // Only the cold first play gets a new presentation window.
            // A seek must still finish within two seconds of the key.
            s.until = Some(now + WAIT);
        }
        if generation > 1 || s.pcm.is_none() {
            s.pcm = Some(WebPcm::segment(
                self.visit,
                generation,
                frame,
                self.lease.clone(),
            ));
            s.sent = false;
        }
        s.pending = None;
        Ok(frame)
    }
}

#[derive(Default)]
pub struct Display;

impl Display {
    pub fn deadline(&self, permit: &Permission) -> Option<Instant> {
        if !permit.live() {
            return None;
        }
        let s = permit.state();
        if s.paused || s.pcm.as_ref().is_some_and(|p| p.drained()) {
            return None;
        }
        s.until
            .into_iter()
            .chain(s.progress.map(|t| t + FRESH))
            .min()
    }

    pub fn update(
        &mut self,
        permit: &Permission,
        visible: Option<u32>,
        shown: u32,
        jobs: &Sender<Job>,
    ) {
        if !permit.live() && visible.is_none() && permit.litefin_seek {
            permit.state().held_picture = false;
        }
        let close = permit.live()
            && !Self::advance(&mut permit.state(), visible, shown, jobs, Instant::now());
        if close {
            permit.close();
        }
    }

    fn advance(
        s: &mut State,
        visible: Option<u32>,
        shown: u32,
        jobs: &Sender<Job>,
        now: Instant,
    ) -> bool {
        if s.generation == 0 {
            return true;
        }
        let Some(count) = visible else { return false };
        if count < s.flips {
            return false;
        }
        let changed = count > s.flips;
        s.flips = count;
        if s.paused || s.pcm.as_ref().is_some_and(|p| p.drained()) {
            return true;
        }
        if !s.started && s.until.is_none_or(|until| now >= until) {
            return false;
        }
        if matches!(s.pending, Some(Start::Loading)) {
            return s.pcm.is_none() && !s.sent;
        }
        let Some(pcm) = &s.pcm else { return false };
        if !s.sent {
            if jobs.send(Job::WebPcm(pcm.clone())).is_err() {
                return false;
            }
            s.sent = true;
        }
        // A late PCM packet or delayed first-frame acknowledgement must
        // never date a picture newer than the actual GPU flip. Ignore old
        // completions before this generation's first LWV1 was delivered.
        if changed && s.fence.is_some() && !s.cleared {
            s.progress = Some(now);
        }
        if s.progress
            .is_some_and(|last| now.saturating_duration_since(last) >= FRESH)
        {
            return false;
        }
        if !s.started {
            if s.progress.is_some() && s.fence.is_some_and(|serial| shown >= serial) {
                s.shown = true;
            }
            if !s.shown || !s.received {
                return true;
            }
            pcm.presented();
            s.started = true;
            s.until = None;
        }
        true
    }
}

#[derive(Default)]
struct Segment {
    generation: u32,
    start_us: u64,
    start_pairs: u64,
    pairs: u64,
    first: Option<Vec<u8>>,
    ended: bool,
}

impl Segment {
    // Both running time and wire durations truncate to microseconds.
    fn push(&mut self, pcm: &WebPcm, running: u64, data: Vec<u8>) -> Result<()> {
        if let Some(mut first) = self.first.take() {
            // A flushing seek can keep one extra whole pair in the clipped
            // first AAC packet. The second packet determines its true length.
            let length = (running * SECOND + 500_000) / 1_000_000;
            if length == 0 || !(length..=length + 1).contains(&(first.len() as u64 / 4)) {
                return Err(invalid());
            }
            first.truncate(length as usize * 4);
            pcm.push(0, first)?;
            self.pairs = length;
        }
        let count = data.len() as u64 / 4;
        if running.abs_diff(self.pairs * 1_000_000 / SECOND) > 1
            || self.start_pairs + self.pairs + count > END + 1
        {
            return Err(invalid());
        }
        for (i, pair) in data.as_chunks::<4>().0.iter().enumerate() {
            let at = self.start_pairs + self.pairs + i as u64;
            let cue = (22_800..31_200).contains(&(at % SECOND));
            for (channel, &sample) in pair.as_chunks::<2>().0.iter().enumerate() {
                let cap = if cue && channel as u64 == at / SECOND % 2 {
                    64
                } else {
                    4
                };
                if i16::from_le_bytes(sample).unsigned_abs() > cap {
                    return Err(invalid());
                }
            }
        }
        if self.pairs == 0 {
            self.first = Some(data);
        } else {
            pcm.push(running, data)?;
            self.pairs += count;
        }
        Ok(())
    }
}

pub struct Trial {
    allowed: bool,
    permit: Arc<Permission>,
    pub(super) wake_on_load: Option<Sender<crate::Event>>,
    segment: Segment,
    sequences: Vec<u32>,
    pictures: u32,
    sample: Weak<Video>,
}

impl Trial {
    pub fn new(allowed: bool, permit: Arc<Permission>) -> Self {
        if !allowed {
            permit.close();
        }
        Self {
            allowed,
            permit,
            wake_on_load: None,
            segment: Segment::default(),
            sequences: Vec::new(),
            pictures: 0,
            sample: Weak::new(),
        }
    }

    fn current(&self, s: &State) -> bool {
        self.permit.live()
            && !s.paused
            && !s.cleared
            && s.pending.is_none()
            && self.segment.generation > 0
            && self.segment.generation == s.generation
    }

    fn audio(&mut self, source: &mut impl Read) -> Result<()> {
        let mut h = [0; 36];
        source.read_exact(&mut h)?;
        let word = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap());
        let time = |i: usize| u64::from_le_bytes(h[i..i + 8].try_into().unwrap());
        let (seq, flags, bytes) = (word(0), word(4), word(8) as usize);
        let (pts, running, duration) = (time(12), time(20), time(28));
        if bytes > 19_200 || !bytes.is_multiple_of(4) {
            return Err(invalid());
        }
        let mut data = vec![0; bytes];
        source.read_exact(&mut data)?;
        let mut s = self.permit.state();
        if !self.current(&s) {
            // A key overtakes buffered records. Never reassign those records
            // to the pending generation. Pre-play PCM is always a protocol error.
            return if s.generation > 1 || s.paused || !self.permit.live() {
                Ok(())
            } else {
                Err(invalid())
            };
        }
        let pcm = s.pcm.as_ref().ok_or_else(invalid)?;
        let segment = &mut self.segment;
        if seq == 0 || segment.ended {
            return Err(invalid());
        }
        if flags == 4 {
            if self.sequences.last() != Some(&seq)
                || bytes != 0
                || pts | running | duration != 0
                || !(END..=END + 1).contains(&(segment.start_pairs + segment.pairs))
            {
                return Err(invalid());
            }
            segment.ended = true;
            return pcm.end();
        }
        let first = self.sequences.len() < segment.generation as usize;
        if bytes == 0
            || running > 12_000_001
            || duration != bytes as u64 / 4 * 1_000_000 / SECOND
            || pts.abs_diff(segment.start_us + running + 21_333) > 1
        {
            return Err(invalid());
        }
        if first {
            // Match the viewer's one-microsecond tolerance for a rounded
            // 24 fps seek point. The queue starts its first packet at zero.
            if flags != 2 || running > 1 || self.sequences.contains(&seq) {
                return Err(invalid());
            }
            self.sequences.push(seq);
        } else if flags != 0 || self.sequences.last() != Some(&seq) {
            return Err(invalid());
        }
        segment.push(pcm, running, data)?;
        s.received = segment.pairs > 0;
        Ok(())
    }

    pub fn read(&mut self, output: impl Read, last: Option<&Frame>) -> Result<Message> {
        self.next(output, last).inspect_err(|_| self.permit.close())
    }

    fn next(&mut self, mut output: impl Read, last: Option<&Frame>) -> Result<Message> {
        loop {
            let mut tag = [0; 4];
            output.read_exact(&mut tag)?;
            if matches!(&tag, b"LPB1" | b"LPC1" | b"LPX1") {
                if !self.allowed || last.is_none() {
                    return Err(invalid());
                }
                match &tag {
                    b"LPB1" => {
                        let mut fields = [0; 12];
                        output.read_exact(&mut fields)?;
                        let generation = u32::from_le_bytes(fields[..4].try_into().unwrap());
                        let start_us = u64::from_le_bytes(fields[4..].try_into().unwrap());
                        let frame = self.permit.begin(generation, start_us)?;
                        self.segment = Segment {
                            generation,
                            start_us,
                            start_pairs: u64::from(frame) * 2000,
                            ..Default::default()
                        };
                        // A boundary can precede any picture or UI event.
                        // Recompute the owner's deadline once after loading.
                        if generation == 1
                            && let Some(owner) = self.wake_on_load.take()
                        {
                            owner
                                .send(crate::Event::Graphics)
                                .map_err(|_| ErrorKind::BrokenPipe)?;
                        }
                    }
                    b"LPC1" => self.audio(&mut output)?,
                    _ => self.permit.close(),
                }
                continue;
            }
            let mut message = Message::following(tag.as_slice().chain(&mut output), last)?;
            if let Message::Picture(frame) = &mut message {
                let mut s = self.permit.state();
                if self.allowed && matches!(&tag, b"LWO1" | b"LWO2") {
                    // A redraw can update a held sample while paused or
                    // seeking. It advances the page ordinal only. In
                    // particular it can never stand in for the first LWV1.
                    if (!self.permit.live() && !s.held_picture) || s.cleared {
                        continue;
                    }
                    let video = frame.video().ok_or_else(invalid)?;
                    if !self.sample.ptr_eq(&Arc::downgrade(video)) {
                        return Err(invalid());
                    }
                } else if self.allowed
                    && let Some(video) = frame.video()
                {
                    if !self.current(&s) {
                        continue;
                    }
                    // Keep exactly the first new picture until screen.show
                    // confirms that ordinal. Keep draining audio meanwhile.
                    if s.fence.is_some() && !s.shown {
                        continue;
                    }
                    self.sample = Arc::downgrade(video);
                    if s.fence.is_none() {
                        if s.generation > 1 {
                            frame.begin_segment()?;
                        }
                        s.fence = Some(self.pictures.checked_add(1).ok_or_else(invalid)?);
                    }
                } else if self.allowed && s.held_picture {
                    // LWX1 or a replacement page ends the one held picture.
                    // A late overlay can never attach to a new page or clip.
                    s.held_picture = false;
                    s.cleared = true;
                    self.sample = Weak::new();
                } else if self.allowed
                    && !s.cleared
                    && self.permit.live()
                    && (s.fence.is_some() || last.is_some_and(|frame| frame.video().is_some()))
                {
                    // Clearing the surface mid-play cancels audio without
                    // killing the page. Only a clean end permits a tail.
                    if &tag == b"LWX1" && self.current(&s) && self.segment.ended && s.started {
                        s.cleared = true;
                    } else {
                        drop(s);
                        self.permit.close();
                    }
                }
                self.pictures = self.pictures.checked_add(1).ok_or_else(invalid)?;
            }
            return Ok(message);
        }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.permit.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::web::MAGIC;
    use std::sync::{OnceLock, mpsc::channel};

    const VIDEO: &[u8] = b"LWV1\x02\0\x02\0\0\0\x10\x10\x10\x10\x80\x80";

    fn page() -> &'static Frame {
        static PAGE: OnceLock<Frame> = OnceLock::new();
        PAGE.get_or_init(|| Frame::read(MAGIC.as_slice().chain(std::io::repeat(0))).unwrap())
    }

    fn boundary(generation: u32, start: u64) -> Vec<u8> {
        let mut bytes = b"LPB1".to_vec();
        bytes.extend(generation.to_le_bytes());
        bytes.extend(start.to_le_bytes());
        bytes
    }

    fn packet(seq: u32, start: u64, running: u64, pairs: u32) -> Vec<u8> {
        let mut bytes = b"LPC1".to_vec();
        for field in [seq, if running == 0 { 2 } else { 0 }, pairs * 4] {
            bytes.extend(field.to_le_bytes());
        }
        for field in [
            start + running + 21_333,
            running,
            u64::from(pairs) * 125 / 6,
        ] {
            bytes.extend(field.to_le_bytes());
        }
        bytes.resize(40 + pairs as usize * 4, 0);
        bytes
    }

    fn send(t: &mut Trial, input: &[u8]) -> Result<()> {
        match t.read(input.chain(b"LWB1".as_slice()), Some(page()))? {
            Message::BackInside(true) => Ok(()),
            _ => Err(invalid()),
        }
    }

    fn picture(t: &mut Trial, input: &[u8], previous: &Frame) -> Frame {
        let Message::Picture(next) = t.read(input, Some(previous)).unwrap() else {
            panic!()
        };
        next
    }

    fn overlay() -> Vec<u8> {
        let mut data = b"LWO1\x01\0\0\0".to_vec();
        data.resize(8 + lumo_line::web::WIDTH * 4, 0);
        data
    }

    fn active(
        t: &mut Trial,
        generation: u32,
        target: u64,
        seq: u32,
        pairs: u32,
        run: u64,
    ) -> Arc<WebPcm> {
        let (tx, rx) = channel();
        send(t, &boundary(generation, target)).unwrap();
        if generation % 2 == 1 {
            send(t, &packet(seq, target, 0, pairs)).unwrap();
        }
        assert!(matches!(
            t.read(VIDEO, Some(page())),
            Ok(Message::Picture(_))
        ));
        assert_eq!(t.pictures, generation);
        if generation.is_multiple_of(2) {
            send(t, &packet(seq, target, 0, pairs)).unwrap();
        }
        send(t, &packet(seq, target, run, 1024)).unwrap();
        let permit = &t.permit;
        // The old surface and a completed older flip are both insufficient.
        Display.update(permit, Some(generation), generation - 1, &tx);
        let Job::WebPcm(pcm) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert!(!permit.state().started);
        // A second video record cannot prevent the first one being presented.
        send(t, VIDEO).unwrap();
        assert_eq!(t.pictures, generation);
        Display.update(&t.permit, Some(generation), generation, &tx);
        assert!(t.permit.state().started && pcm.active());
        assert!(rx.try_recv().is_err());
        pcm
    }

    fn initial() -> Trial {
        let mut t = Trial::new(true, Permission::for_fixture(0, false));
        t.permit.key(&Input::Key(b'O'));
        active(&mut t, 1, 0, 130, 1024, 21_333);
        t
    }

    fn loading() -> Trial {
        let t = Trial::new(true, Permission::for_fixture(1, true));
        for &code in b"DOO" {
            assert!(t.permit.state().pcm.is_none());
            t.permit.key(&Input::Key(code));
        }
        assert!(matches!(t.permit.state().pending, Some(Start::Loading)));
        assert!(t.permit.state().pcm.is_none());
        t
    }

    fn sample() -> Trial {
        let mut t = loading();
        active(&mut t, 1, 0, 130, 1024, 21_333);
        t
    }

    #[test]
    fn build_selects_one_route_and_requires_the_right_visit() {
        for (route, allowed) in [(b"O".as_slice(), !LITEFIN_SEEK), (b"DOO", LITEFIN_SEEK)] {
            for fixture in [false, true] {
                let t = Trial::new(fixture, Permission::new(4));
                for &code in route {
                    t.permit.key(&Input::Key(code));
                }
                assert_eq!(t.permit.live(), fixture && allowed);
                let s = t.permit.state();
                assert_eq!(s.pending.is_some(), fixture && allowed);
                assert_eq!(s.pcm.is_some(), fixture && allowed && !LITEFIN_SEEK);
            }
        }
    }

    #[test]
    fn cold_player_holds_no_route_and_only_a_fresh_sample_can_start_audio() {
        let (tx, jobs) = channel();
        let (wake, events) = channel();
        let before = Instant::now();
        let mut t = loading();
        t.wake_on_load = Some(wake);
        let p = t.permit.clone();
        let cold = Display.deadline(&p).unwrap();
        assert!((before + COLD..=Instant::now() + COLD).contains(&cold));
        // Reproduce the measured late first segment without a wall-clock sleep.
        let waited = Duration::from_millis(2419);
        assert!(waited > WAIT && waited < COLD);
        p.state().until = Some(cold - waited);
        Display.update(&p, Some(0), 0, &tx);
        assert!(p.live() && p.state().pcm.is_none() && jobs.try_recv().is_err());
        let boundary_at = Instant::now();
        send(&mut t, &boundary(1, 0)).unwrap();
        let until = Display.deadline(&p).unwrap();
        assert!((boundary_at + WAIT..=Instant::now() + WAIT).contains(&until));
        assert!(matches!(events.try_recv(), Ok(crate::Event::Graphics)));
        assert!(events.try_recv().is_err());
        Display.update(&p, Some(0), 0, &tx);
        let Job::WebPcm(pcm) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert!(pcm.active() && !pcm.picture_ready());
        send(&mut t, &packet(130, 0, 0, 1024)).unwrap();
        send(&mut t, &packet(130, 0, 21_333, 1024)).unwrap();
        Display.update(&p, Some(0), 0, &tx);
        assert!(!pcm.picture_ready());
        picture(&mut t, VIDEO, page());
        Display.update(&p, Some(1), 0, &tx);
        assert!(!pcm.picture_ready());
        Display.update(&p, Some(1), 1, &tx);
        assert!(pcm.picture_ready() && pcm.active());
        assert!(jobs.try_recv().is_err());
        let progress = p.state().progress.unwrap();
        assert_eq!(Display.deadline(&p), Some(progress + FRESH));
    }

    #[test]
    fn an_early_picture_waits_for_contiguous_audio_and_back_cancels_buffering() {
        for back in [false, true] {
            let mut t = loading();
            let (tx, jobs) = channel();
            send(&mut t, &boundary(1, 0)).unwrap();
            picture(&mut t, VIDEO, page());
            Display.update(&t.permit, Some(1), 1, &tx);
            let Job::WebPcm(pcm) = jobs.try_recv().unwrap() else {
                panic!()
            };
            assert!(pcm.active() && !pcm.picture_ready());
            send(&mut t, &packet(130, 0, 0, 1024)).unwrap();
            Display.update(&t.permit, Some(1), 1, &tx);
            assert!(!pcm.picture_ready());
            if back {
                t.permit.key(&Input::Key(b'B'));
            }
            send(&mut t, &packet(130, 0, 21_333, 1024)).unwrap();
            Display.update(&t.permit, Some(1), 1, &tx);
            assert_eq!(pcm.active(), !back);
            assert_eq!(pcm.picture_ready(), !back);
            assert!(jobs.try_recv().is_err());
        }
    }

    #[test]
    fn early_back_abort_or_bad_boundary_cannot_reserve_a_cold_route() {
        fn refused(mut t: Trial, first: &[u8]) {
            let (tx, jobs) = channel();
            assert!(send(&mut t, first).is_err());
            Display.update(&t.permit, Some(1), 1, &tx);
            assert!(!t.permit.live() && t.permit.state().pcm.is_none());
            assert_eq!(Display.deadline(&t.permit), None);
            assert!(jobs.try_recv().is_err());
        }
        for &key in b"BL" {
            let t = loading();
            t.permit.key(&Input::Key(key));
            refused(t, &boundary(1, 0));
        }
        let mut aborted = loading();
        send(&mut aborted, b"LPX1").unwrap();
        refused(aborted, &boundary(1, 0));
        // No display tick between expiry and the reader's check.
        let expired = loading();
        expired.permit.state().until = Some(Instant::now());
        refused(expired, &boundary(1, 0));
        refused(loading(), &packet(130, 0, 0, 1024));
        refused(loading(), &boundary(1, 3_000_000));
    }

    #[test]
    fn no_late_reservation_on_missing_segment_or_stalled_first_presentation() {
        for boundary_seen in [false, true] {
            let mut t = loading();
            let (tx, jobs) = channel();
            if boundary_seen {
                send(&mut t, &boundary(1, 0)).unwrap();
            }
            let until = Display.deadline(&t.permit).unwrap();
            assert!(!Display::advance(
                &mut t.permit.state(),
                Some(0),
                0,
                &tx,
                until
            ));
            t.permit.state().until = Some(Instant::now());
            Display.update(&t.permit, Some(0), 0, &tx);
            assert!(!t.permit.live() && jobs.try_recv().is_err());
        }
        let mut t = loading();
        t.wake_on_load = Some(channel().0);
        assert!(send(&mut t, &boundary(1, 0)).is_err());
        assert!(!t.permit.live());
    }

    #[test]
    fn rewind_deadline_belongs_to_left_even_when_the_new_segment_is_late() {
        for expired in [false, true] {
            let mut t = sample();
            let before = Instant::now();
            t.permit.key(&Input::Key(b'L'));
            let until = Display.deadline(&t.permit).unwrap();
            assert!((before + WAIT..=Instant::now() + WAIT).contains(&until));
            let cutoff = if expired {
                Instant::now()
            } else {
                until - Duration::from_secs(1)
            };
            t.permit.state().until = Some(cutoff);
            let accepted = send(&mut t, &boundary(2, 0)).is_ok();
            assert_eq!(accepted, !expired);
            if accepted {
                assert_eq!(Display.deadline(&t.permit), Some(cutoff));
                t.permit.state().until = Some(Instant::now());
                let (tx, jobs) = channel();
                Display.update(&t.permit, Some(1), 1, &tx);
                assert!(jobs.try_recv().is_err());
            }
            assert!(!t.permit.live());
        }
    }

    #[test]
    fn litefin_left_revokes_before_the_scrub_then_needs_a_fresh_zero_based_play() {
        let mut t = sample();
        let first = t.permit.state().pcm.clone().unwrap();
        t.permit.key(&Input::Key(b'L'));
        assert!(!first.active() && t.permit.live());
        // Old packets overtaken by the key cannot fill the new queue.
        send(&mut t, &packet(130, 0, 42_666, 1024)).unwrap();
        send(&mut t, VIDEO).unwrap();
        assert_eq!(t.pictures, 1);
        assert!(!t.permit.state().started);
        let second = active(&mut t, 2, 0, 651, 1024, 21_333);
        assert!(second.active() && !first.active());
        assert_eq!(t.segment.pairs, 2048);
        t.permit.key(&Input::Key(b'L'));
        assert!(!t.permit.live() && !second.active());
    }

    #[test]
    fn litefin_rejects_an_early_left_or_any_other_interruption() {
        for wrong in [b"OOO", b"DRO", b"DOL"] {
            let p = Permission::for_fixture(1, true);
            for &code in wrong {
                p.key(&Input::Key(code));
            }
            assert!(!p.live() && p.state().pcm.is_none());
        }
        let mut t = Trial::new(true, Permission::for_fixture(1, true));
        for &code in b"DOO" {
            t.permit.key(&Input::Key(code));
        }
        send(&mut t, &boundary(1, 0)).unwrap();
        send(&mut t, &packet(130, 0, 0, 1024)).unwrap();
        send(&mut t, &packet(130, 0, 21_333, 1024)).unwrap();
        t.read(VIDEO, Some(page())).unwrap();
        let (tx, _rx) = channel();
        Display.update(&t.permit, Some(1), 0, &tx);
        t.permit.key(&Input::Key(b'L'));
        assert!(!t.permit.live());
        for key in [
            Input::Key(b'O'),
            Input::Key(b'R'),
            Input::Key(b'B'),
            Input::Cancel,
        ] {
            let t = sample();
            t.permit.key(&key);
            assert!(!t.permit.live());
        }
    }

    #[test]
    fn litefin_cannot_reuse_a_track_or_seek_to_the_other_fixtures_targets() {
        for (generation, start) in [(1, 0), (3, 0), (2, 3_000_000), (2, 8_000_000)] {
            let mut t = sample();
            t.permit.key(&Input::Key(b'L'));
            assert!(send(&mut t, &boundary(generation, start)).is_err());
            assert!(!t.permit.live());
        }
        let mut t = sample();
        t.permit.key(&Input::Key(b'L'));
        send(&mut t, &boundary(2, 0)).unwrap();
        assert!(send(&mut t, &packet(130, 0, 0, 1024)).is_err());
        assert!(!t.permit.live());
    }

    #[test]
    fn a_paused_redraw_counts_as_a_picture_without_restarting_sound() {
        let (tx, _rx) = channel();
        let mut t = initial();
        let held = picture(&mut t, VIDEO, page());
        Display.update(&t.permit, Some(2), 2, &tx);
        let last = t.permit.state().progress;
        t.permit.key(&Input::Key(b'O'));
        let redraw = picture(&mut t, &overlay(), &held);
        assert!(Arc::ptr_eq(held.video().unwrap(), redraw.video().unwrap()));
        assert!(redraw.app_controls().is_some());
        assert_eq!(t.pictures, 3);
        Display.update(&t.permit, Some(2), 3, &tx);
        assert_eq!(Display.deadline(&t.permit), None);
        let s = t.permit.state();
        assert!(t.permit.live() && s.paused && !s.pcm.as_ref().unwrap().active());
        assert_eq!(s.progress, last);
    }

    fn paused_litefin() -> (Trial, Frame) {
        let mut t = sample();
        let (tx, jobs) = channel();
        let frame = picture(&mut t, VIDEO, page());
        Display.update(&t.permit, Some(2), 2, &tx);
        let pcm = t.permit.state().pcm.clone().unwrap();
        assert!(pcm.active());
        t.permit.key(&Input::Key(b'O'));
        assert!(!t.permit.live() && !pcm.active() && t.permit.state().held_picture);
        assert_eq!(Display.deadline(&t.permit), None);
        send(&mut t, VIDEO).unwrap();
        send(&mut t, &packet(130, 0, 42_666, 1024)).unwrap();
        Display.update(&t.permit, Some(2), 2, &tx);
        assert!(jobs.try_recv().is_err());
        assert_eq!((t.pictures, t.segment.pairs), (2, 2048));
        (t, frame)
    }

    #[test]
    fn litefin_pause_keeps_only_the_held_picture_and_its_controls() {
        let (mut t, held) = paused_litefin();
        let painted = picture(&mut t, &overlay(), &held);
        let packed = picture(&mut t, b"LWO2\x01\0\0\0\0\0\0\0\0\0\0\x80", &painted);
        assert!(packed.app_controls().unwrap().spans);
        t.permit.key(&Input::Key(b'B'));
        let hidden = picture(&mut t, b"LWO1\0\0\0\0", &packed);
        assert!(hidden.app_controls().is_none());
        assert!(Arc::ptr_eq(held.video().unwrap(), hidden.video().unwrap()));
        assert!(t.permit.state().held_picture);
        t.permit.key(&Input::Key(b'B'));
        let details = picture(&mut t, b"LWX1", &hidden);
        assert!(details.video().is_none() && !t.permit.state().held_picture);
        t.permit.key(&Input::Key(b'B'));
        send(&mut t, VIDEO).unwrap();
        assert_eq!(t.pictures, 6);
        assert!(send(&mut t, &boundary(2, 0)).is_err());
    }

    #[test]
    fn litefin_pause_cannot_restart_or_accept_a_different_sample() {
        for &key in b"OLR" {
            let (mut t, _) = paused_litefin();
            t.permit.key(&Input::Key(key));
            assert!(!t.permit.state().held_picture);
            assert!(send(&mut t, &boundary(2, 0)).is_err());
            assert!(!t.permit.live());
        }
        let (mut t, _) = paused_litefin();
        let mut other = sample();
        let stale = picture(&mut other, VIDEO, page());
        assert!(t.read(overlay().as_slice(), Some(&stale)).is_err());
        assert!(!t.permit.state().held_picture);
        let (t, _) = paused_litefin();
        Display.update(&t.permit, None, 2, &channel().0);
        assert!(!t.permit.state().held_picture);
    }

    #[test]
    fn wake_only_for_pending_play_or_fresh_video_until_revoked() {
        let p = Permission::for_fixture(1, true);
        for &code in b"DOO" {
            assert_eq!(Display.deadline(&p), None);
            p.key(&Input::Key(code));
        }
        let first = p.state().until.unwrap();
        assert_eq!(Display.deadline(&p), Some(first));
        let mut t = Trial::new(true, p.clone());
        active(&mut t, 1, 0, 130, 1024, 21_333);
        let cutoff = p.state().progress.unwrap() + FRESH;
        assert_eq!(Display.deadline(&p), Some(cutoff));
        p.key(&Input::Key(b'L'));
        let seek = p.state().until.unwrap();
        assert_eq!(Display.deadline(&p), Some(seek));
        p.close();
        assert_eq!(Display.deadline(&p), None);
    }

    #[test]
    fn redraws_around_a_seek_never_substitute_for_a_new_sample() {
        let (tx, _rx) = channel();
        let mut t = sample();
        let held = picture(&mut t, VIDEO, page());
        Display.update(&t.permit, Some(2), 2, &tx);
        t.permit.key(&Input::Key(b'L'));
        send(&mut t, &boundary(2, 0)).unwrap();
        send(&mut t, &packet(651, 0, 0, 1024)).unwrap();
        send(&mut t, &packet(651, 0, 21_333, 1024)).unwrap();
        let old = picture(&mut t, &overlay(), &held);
        assert_eq!(t.pictures, 3);
        Display.update(&t.permit, Some(2), 3, &tx);
        assert!(t.permit.state().fence.is_none());
        let next = picture(&mut t, VIDEO, &old);
        let redraw = picture(&mut t, b"LWO2\x01\0\0\0\0\0\0\0\0\0\0\x80", &next);
        assert!(!old.same_clip(&next));
        assert!(next.same_clip(&redraw));
        assert!(Arc::ptr_eq(
            old.app_controls().unwrap(),
            next.app_controls().unwrap()
        ));
        assert!(Arc::ptr_eq(next.video().unwrap(), redraw.video().unwrap()));
        assert!(!Arc::ptr_eq(old.video().unwrap(), redraw.video().unwrap()));
        assert_eq!(t.permit.state().fence, Some(4));
        assert_eq!(t.pictures, 5);
        Display.update(&t.permit, Some(2), 5, &tx);
        assert!(!t.permit.state().started);
        Display.update(&t.permit, Some(3), 5, &tx);
        assert!(t.permit.state().started);
        // A redraw referring to a previous sample cannot cross the fence.
        assert!(t.read(overlay().as_slice(), Some(&old)).is_err());
        assert!(!t.permit.live());
    }

    #[test]
    fn retained_surface_and_early_pcm_across_pause_resume_and_two_seeks() {
        let mut t = initial();
        let old = t.permit.state().pcm.clone().unwrap();
        t.permit.key(&Input::Key(b'O'));
        assert!(!old.active());
        send(&mut t, VIDEO).unwrap();
        send(&mut t, &packet(130, 0, 42_666, 1024)).unwrap();
        assert_eq!(t.pictures, 1);
        let (tx, _rx) = channel();
        assert!(Display::advance(
            &mut t.permit.state(),
            Some(1),
            1,
            &tx,
            Instant::now() + WAIT
        ));
        t.permit.key(&Input::Key(b'O'));
        send(&mut t, &packet(130, 0, 64_000, 1024)).unwrap();
        let resumed = active(&mut t, 2, 1_750_000, 651, 992, 20_666);
        t.permit.key(&Input::Key(b'R'));
        assert!(!resumed.active());
        let right = active(&mut t, 3, 8_000_000, 902, 1024, 21_333);
        t.permit.key(&Input::Key(b'L'));
        assert!(!right.active());
        let left = active(&mut t, 4, 3_000_000, 1086, 385, 8_000);
        assert_eq!(t.segment.pairs, 384 + 1024);
        send(&mut t, b"LPX1").unwrap();
        assert!(!t.permit.live() && !left.active());
    }

    #[test]
    fn rounded_first_running_time_is_bounded_to_one_microsecond() {
        for rounding in [1, 2] {
            let mut t = initial();
            t.permit.key(&Input::Key(b'O'));
            t.permit.key(&Input::Key(b'O'));
            send(&mut t, &boundary(2, 1_708_333)).unwrap();
            let mut first = packet(651, 1_708_333, 0, 1024);
            first[24] = rounding;
            assert_eq!(send(&mut t, &first).is_ok(), rounding == 1);
        }
    }

    #[test]
    fn repeated_keys_and_out_of_order_or_non_quiet_boundaries_are_terminal() {
        for (generation, at) in [(1, 0), (3, 8_000_000), (2, 3_000_000), (2, u64::MAX)] {
            let mut t = initial();
            t.permit.key(&Input::Key(b'R'));
            assert!(send(&mut t, &boundary(generation, at)).is_err());
            assert!(!t.permit.live());
        }
        for at in [1_500_000, 1_756_000, 11_041_667] {
            let mut t = initial();
            t.permit.key(&Input::Key(b'O'));
            t.permit.key(&Input::Key(b'O'));
            assert!(send(&mut t, &boundary(2, at)).is_err());
        }
        let mut t = initial();
        t.permit.key(&Input::Key(b'R'));
        active(&mut t, 2, 8_000_000, 902, 1024, 21_333);
        t.permit.key(&Input::Key(b'R'));
        assert!(!t.permit.live());
    }

    #[test]
    fn old_track_wrong_offset_and_multiple_extra_pairs_cannot_restart_audio() {
        for (seq, target, length) in [
            (130, 3_000_000, 385),
            (22, 3_500_000, 385),
            (22, 3_000_000, 386),
        ] {
            let mut t = initial();
            t.permit.key(&Input::Key(b'L'));
            send(&mut t, &boundary(2, 3_000_000)).unwrap();
            let mut records = packet(seq, target, 0, length);
            records.extend(packet(seq, target, 8_000, 1024));
            assert!(send(&mut t, &records).is_err());
            assert!(!t.permit.live());
        }
    }

    #[test]
    fn no_visible_progress_or_lost_renderer_cancels_even_an_armed_segment() {
        let (tx, _rx) = channel();
        let t = initial();
        Display.update(&t.permit, None, 1, &tx);
        assert!(!t.permit.live());
        let t = initial();
        t.permit.state().progress = Some(Instant::now() - Duration::from_millis(350));
        Display.update(&t.permit, Some(1), 1, &tx);
        assert!(!t.permit.live());
        let t = initial();
        t.permit.key(&Input::Key(b'L'));
        t.permit.state().until = Some(Instant::now());
        Display.update(&t.permit, Some(1), 1, &tx);
        assert!(!t.permit.live());
    }

    #[test]
    fn late_audio_or_ack_cannot_start_a_stalled_second_generation() {
        for late_audio in [false, true] {
            let (tx, _rx) = channel();
            let mut t = initial();
            t.permit.key(&Input::Key(b'L'));
            // The previous segment's last flip can finish after the key.
            Display.update(&t.permit, Some(2), 1, &tx);
            send(&mut t, &boundary(2, 3_000_000)).unwrap();
            assert!(matches!(
                t.read(VIDEO, Some(page())),
                Ok(Message::Picture(_))
            ));
            Display.update(&t.permit, Some(2), 2, &tx);
            assert!(t.permit.state().progress.is_none());
            let now = Instant::now();
            let shown = if late_audio { 2 } else { 1 };
            assert!(Display::advance(
                &mut t.permit.state(),
                Some(3),
                shown,
                &tx,
                now
            ));
            assert_eq!(t.permit.state().progress, Some(now));
            assert_eq!(t.permit.state().shown, late_audio);
            send(&mut t, &packet(123, 3_000_000, 0, 385)).unwrap();
            send(&mut t, &packet(123, 3_000_000, 8_000, 1024)).unwrap();
            assert!(!t.permit.state().started);
            t.permit.state().progress = Some(Instant::now() - Duration::from_millis(350));
            Display.update(&t.permit, Some(3), 2, &tx);
            assert!(!t.permit.live());
            assert!(!t.permit.state().started);
        }
    }

    #[test]
    fn picture_clear_cancels_a_play_but_a_valid_end_allows_only_the_tail() {
        for ended in [false, true] {
            let mut t = initial();
            if ended {
                // The last second fits exactly in the bounded queue. Exercise
                // real wire validation without a sink draining it concurrently.
                t.permit.key(&Input::Key(b'O'));
                t.permit.key(&Input::Key(b'O'));
                active(&mut t, 2, 11_000_000, 651, 1024, 21_333);
                while t.segment.pairs < SECOND {
                    let run = t.segment.pairs * 1_000_000 / SECOND;
                    let count = (SECOND - t.segment.pairs).min(4800) as u32;
                    send(&mut t, &packet(651, 11_000_000, run, count)).unwrap();
                }
                let mut end = packet(651, 0, 0, 0);
                end[8] = 4;
                end[16..].fill(0);
                send(&mut t, &end).unwrap();
                assert!(t.segment.ended);
            }
            let film = picture(&mut t, VIDEO, page());
            assert!(matches!(
                t.read(b"LWX1".as_slice(), Some(&film)),
                Ok(Message::Picture(frame)) if frame.video().is_none()
            ));
            assert_eq!(t.permit.live(), ended);
            assert_eq!(t.permit.state().cleared, ended);
            send(&mut t, b"LPX1").unwrap();
            assert!(!t.permit.live());
        }
        let mut t = initial();
        let film = picture(&mut t, VIDEO, page());
        t.segment.ended = true;
        t.read(b"LWX1".as_slice(), Some(&film)).unwrap();
        t.permit.key(&Input::Key(b'L'));
        assert!(!t.permit.live());
    }
}
