// SPDX-License-Identifier: GPL-2.0-or-later
//! Low-delay HEVC for the optional emulator model only. A submitted
//! access unit is decoded into a separate 10-bit surface. The ARGB
//! overlay remains independent. No physical memory layout is inferred.
//!
//! `Plane` is driven from the transport loop in player.rs and never
//! blocks it behind a busy decoder during playback. A late picture is
//! replaced by the newest decoded one, possibly a repeat, and the
//! caller logs only newly latched frames so lab checks count drops.
//! Surfaces named by either overlay page are never queued for reuse.
//! Only a decoder that completes nothing for STALL with work queued,
//! falls more than a second behind, or reports an invalid picture ends
//! playback. Starts and seeks restart at the second's IDR and blank the
//! video plane during preroll. A slow preroll is not an error: `prepare`
//! returns `None` after at most ATTEMPT and resumes the same restart on
//! the next call, so the transport loop keeps serving Home and volume.
use crate::{
    Result,
    media::{FPS, Video},
    uio::{Device, Region},
};
use std::{
    sync::atomic::{Ordering, fence},
    thread,
    time::{Duration, Instant},
};

pub const MAX_PACKET: usize = 2 << 20;
const SLOTS: usize = 8;
const HEADER: usize = 4096;
const LOOKAHEAD: usize = 4;
// Wait at most this long in one call for an exact picture outside
// continuous playback. Preroll that takes longer continues on the next
// call. Only STALL bounds how long a restart may take overall.
const ATTEMPT: Duration = Duration::from_millis(250);
// Wait at most this long past the draw deadline for a steady-state
// picture. It is close to the 12 ms transport lead in player.rs.
const LATE: Duration = Duration::from_millis(10);
// A decoder that completes nothing for this long while work is queued
// is treated as failed rather than slow.
const STALL: Duration = Duration::from_millis(2000);
const FAILED: &str = "The virtual HDR10 decoder is unavailable.";
const BEHIND: &str = "The virtual HDR10 decoder cannot keep up.";
const SUBMITTED: usize = 8;
const COMPLETED: usize = 12;
const ERROR: usize = 16;
const OVERLAY: usize = 20;

fn capability(ram: &Region) -> Option<u64> {
    let cap = ram.word(4);
    (ram.word(0) == u32::from_le_bytes(*b"UHD1") && matches!(cap, 40 | 100))
        .then_some(u64::from(cap) * 1_000_000)
}

pub fn limit() -> Option<u64> {
    let ram = Device::open("virtual-uhd").ok()?.map(0, HEADER).ok()?;
    capability(&ram)
}

pub struct Plane {
    ram: Region,
    submitted: u32,
    first: u32,
    // The frame and serial most recently latched to an overlay page.
    shown: Option<(usize, u32)>,
    // Serials named by each overlay page. Their surfaces must not be
    // reused while either page can still be scanned out.
    latched: [u32; 2],
    next: usize,
    // The frame of a restart whose preroll has not finished.
    preroll: Option<usize>,
    // The last completion count and when it changed, or when work was
    // first queued to an idle decoder.
    progress: (u32, Instant),
}

impl Plane {
    pub fn open() -> Result<Self> {
        Self::attach(Device::open("virtual-uhd")?.map(0, HEADER + SLOTS * MAX_PACKET)?)
    }

    fn attach(ram: Region) -> Result<Self> {
        capability(&ram).ok_or(FAILED)?;
        let submitted = ram.word(SUBMITTED);
        Ok(Self {
            progress: (ram.word(COMPLETED), Instant::now()),
            submitted,
            ram,
            first: 0,
            shown: None,
            latched: [0; 2],
            next: 0,
            preroll: None,
        })
    }

    // A slow decoder is tolerated. One that finishes nothing for
    // STALL while work is queued is reported as unavailable.
    fn completed(&mut self) -> Result<u32> {
        let done = self.ram.word(COMPLETED);
        let now = Instant::now();
        if done != self.progress.0 || done == self.submitted {
            self.progress = (done, now);
        } else if now - self.progress.1 >= STALL {
            return Err(FAILED);
        }
        fence(Ordering::Acquire);
        if self.ram.word(ERROR) >= self.first {
            return Err("The stream failed HDR10 validation.");
        }
        Ok(done)
    }

    fn wait(&mut self, serial: u32, deadline: Instant) -> Result<u32> {
        loop {
            let done = self.completed()?;
            if done >= serial || Instant::now() >= deadline {
                return Ok(done);
            }
            thread::sleep(Duration::from_micros(500));
        }
    }

    // Queue one access unit when the model has a free input slot and
    // its output surface is not latched. Returns false instead of
    // blocking the transport loop behind a busy decoder.
    fn submit(&mut self, data: &[u8]) -> Result<bool> {
        if !(1..=MAX_PACKET).contains(&data.len()) {
            return Err(FAILED);
        }
        let done = self.completed()?;
        let serial = self.submitted.checked_add(1).ok_or(FAILED)?;
        let held = self.latched.iter().filter(|&&s| s != 0).min();
        if serial - done > SLOTS as u32 || held.is_some_and(|&s| serial - s >= SLOTS as u32) {
            return Ok(false);
        }
        if done == self.submitted {
            self.progress = (done, Instant::now());
        }
        let slot = self.submitted as usize % SLOTS;
        let offset = 64 + slot * 16;
        self.ram.put_word(offset, data.len() as u32);
        self.ram.put_word(offset + 4, self.next as u32);
        self.ram
            .put_word(offset + 8, u32::from(serial == self.first));
        // SAFETY: This is reserved virtual packet RAM. The model has
        // finished with the old slot and cannot see this request until
        // the release fence and the submission counter update.
        unsafe {
            self.ram.copy_to_ram(HEADER + slot * MAX_PACKET, data);
        }
        fence(Ordering::Release);
        self.ram.put_word(SUBMITTED, serial);
        self.submitted = serial;
        self.next += 1;
        Ok(true)
    }

    fn latch(&mut self, overlay: usize, frame: usize, serial: u32) -> usize {
        self.ram.put_word(OVERLAY + overlay * 4, serial);
        self.latched[overlay] = serial;
        self.shown = Some((frame, serial));
        frame
    }

    /// Latch `frame` to an overlay page and return the frame latched.
    ///
    /// A start, a backward step, or a seek past the queue restarts at
    /// the second's IDR. Outside continuous playback (start, seek,
    /// resume or a paused redraw) only the exact picture is latched.
    /// If it is not ready within ATTEMPT this returns `None`, with the
    /// video plane blank during a restart. Call again with the same
    /// frame to continue. During continuous playback a late decoder
    /// instead yields the newest decoded picture after the one already
    /// shown, possibly the same one, so the caller can count drops.
    pub fn prepare(
        &mut self,
        video: &Video,
        frame: usize,
        overlay: usize,
        continuous: bool,
    ) -> Result<Option<usize>> {
        if overlay > 1 || frame >= video.timeline.frames() {
            return Err(FAILED);
        }
        let shown = self
            .shown
            .filter(|&(n, _)| frame >= n && (continuous || frame <= self.next));
        if shown.is_some_and(|(n, _)| frame / FPS > n / FPS + 1) {
            return Err(BEHIND);
        }
        let resuming = shown.is_none() && self.preroll == Some(frame);
        if shown.is_none() && !resuming {
            // Blank both pages so preroll can reuse every surface.
            // Preroll stays hidden.
            for page in 0..2 {
                self.ram.put_word(OVERLAY + page * 4, 0);
            }
            self.latched = [0; 2];
            self.shown = None;
            self.next = frame / FPS * FPS;
            self.first = self.submitted.checked_add(1).ok_or(FAILED)?;
            self.preroll = Some(frame);
        }
        let late = continuous && shown.is_some();
        let deadline = Instant::now() + if late { LATE } else { ATTEMPT };
        let end = (frame + LOOKAHEAD + 1).min(video.timeline.frames());
        loop {
            let queued = self.next < end
                && match video.pages.get(self.next / FPS) {
                    Some(page) => self.submit(&page.frames[self.next % FPS])?,
                    // A late decoder can still need a page the ring has
                    // already released.
                    None if self.next / FPS < frame / FPS => return Err(BEHIND),
                    None => false,
                };
            // Preroll can need more pictures than the model has slots.
            // Wait for completions until the requested one is queued.
            if !queued {
                if late || self.next > frame || Instant::now() >= deadline {
                    break;
                }
                self.wait((self.submitted + 1).saturating_sub(SLOTS as u32), deadline)?;
            }
        }
        let target = if self.next > frame {
            self.submitted - (self.next - 1 - frame) as u32
        } else {
            u32::MAX
        };
        let done = self.wait(target, deadline)?;
        match shown {
            _ if done >= target => {
                self.preroll = None;
                Ok(Some(self.latch(overlay, frame, target)))
            }
            // Serials and frames advance together without a restart.
            Some((n, s)) if late => {
                let newest = done.max(s);
                Ok(Some(self.latch(overlay, n + (newest - s) as usize, newest)))
            }
            // Not ready yet. completed() fails a decoder that stops.
            _ => Ok(None),
        }
    }
}

impl Drop for Plane {
    fn drop(&mut self) {
        self.ram.put_word(OVERLAY, 0);
        self.ram.put_word(OVERLAY + 4, 0);
    }
}

#[test]
fn only_supported_labs_enable_hdr() {
    let ram = Region::anonymous(HEADER);
    assert_eq!(capability(&ram), None);
    ram.put_word(4, 100);
    assert_eq!(capability(&ram), None);
    ram.put_word(0, u32::from_le_bytes(*b"UHD1"));
    assert_eq!(capability(&ram), Some(100_000_000));
    ram.put_word(4, 40);
    assert_eq!(capability(&ram), Some(40_000_000));
    ram.put_word(4, 80);
    assert_eq!(capability(&ram), None);
}

#[cfg(test)]
mod late_decoder {
    use super::*;
    use crate::media::{Encoding, Pages, RATE, Second, Timeline};
    use std::sync::{Arc, atomic::AtomicBool};

    // Completes every submission unless paused, like the lab model at
    // full speed. The pointer is a private anonymous test mapping.
    struct Model {
        paused: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        worker: Option<thread::JoinHandle<()>>,
    }

    impl Model {
        fn start(ram: &mut Region) -> Self {
            // SAFETY: anonymous test RAM, read only through volatile words.
            let base = unsafe { ram.framebuffer(0, HEADER / 4) }.as_mut_ptr() as usize;
            let paused = Arc::new(AtomicBool::new(false));
            let stop = Arc::new(AtomicBool::new(false));
            let (p, s) = (Arc::clone(&paused), Arc::clone(&stop));
            let worker = thread::spawn(move || {
                let word = |offset: usize| (base + offset) as *mut u32;
                while !s.load(Ordering::Relaxed) {
                    if !p.load(Ordering::Relaxed) {
                        // SAFETY: aligned words inside the live mapping.
                        unsafe { word(COMPLETED).write_volatile(word(SUBMITTED).read_volatile()) };
                    }
                    thread::sleep(Duration::from_micros(200));
                }
            });
            Self {
                paused,
                stop,
                worker: Some(worker),
            }
        }

        fn pause(&self, paused: bool) {
            self.paused.store(paused, Ordering::Relaxed);
            // Let the worker observe the change.
            thread::sleep(Duration::from_millis(2));
        }
    }

    impl Drop for Model {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.worker.take().map(thread::JoinHandle::join);
        }
    }

    fn fixture() -> (Plane, Model, Video) {
        let mut ram = Region::anonymous(HEADER + SLOTS * MAX_PACKET);
        ram.put_word(0, u32::from_le_bytes(*b"UHD1"));
        ram.put_word(4, 40);
        let model = Model::start(&mut ram);
        let pages = Pages::compressed();
        for n in 0..4 {
            let frames = vec![vec![1]; FPS];
            pages
                .put(
                    n,
                    Second {
                        frames,
                        sound: vec![0; RATE],
                    },
                )
                .unwrap();
        }
        let video = Video {
            bytes: 0,
            timeline: Timeline::from_ticks(100_000_000).unwrap(),
            encoding: Encoding::Mp4(crate::avc::Resolution::Uhd),
            pages,
        };
        (Plane::attach(ram).unwrap(), model, video)
    }

    fn held_surfaces_are_never_requeued(plane: &Plane) {
        for &s in plane.latched.iter().filter(|&&s| s != 0) {
            assert!(plane.submitted - s < SLOTS as u32);
        }
    }

    // Returns each latched frame, checking that none goes backward,
    // runs ahead of the clock or reuses a surface still on screen.
    fn play(
        plane: &mut Plane,
        video: &Video,
        frames: std::ops::Range<usize>,
        from: usize,
    ) -> usize {
        let mut last = from;
        for frame in frames {
            let shown = plane
                .prepare(video, frame, frame % 2, true)
                .unwrap()
                .unwrap();
            assert!((last..=frame).contains(&shown));
            held_surfaces_are_never_requeued(plane);
            last = shown;
        }
        last
    }

    #[test]
    fn a_slow_decoder_repeats_then_skips_instead_of_failing() {
        let (mut plane, model, video) = fixture();
        assert_eq!(plane.prepare(&video, 0, 0, false), Ok(Some(0)));
        model.pause(true);
        let begin = Instant::now();
        let stuck = play(&mut plane, &video, 1..20, 0);
        assert!(stuck < 19);
        assert!(begin.elapsed() < Duration::from_millis(500));
        model.pause(false);
        // Catching up takes a few pictures while held surfaces drain,
        // then every requested picture is latched again.
        let caught = play(&mut plane, &video, 20..32, stuck);
        assert_eq!(caught, 31);
        for frame in 32..48 {
            assert_eq!(
                plane.prepare(&video, frame, frame % 2, true),
                Ok(Some(frame))
            );
        }
        assert_eq!(plane.ram.word(OVERLAY + 4), plane.shown.unwrap().1);
        held_surfaces_are_never_requeued(&plane);
    }

    #[test]
    fn a_decoder_that_finishes_nothing_is_reported() {
        let (mut plane, model, video) = fixture();
        assert_eq!(plane.prepare(&video, 0, 0, false), Ok(Some(0)));
        model.pause(true);
        assert!(plane.prepare(&video, 1, 1, true).is_ok());
        assert!(plane.submitted > plane.ram.word(COMPLETED));
        plane.progress.1 -= STALL;
        assert_eq!(plane.prepare(&video, 2, 0, true), Err(FAILED));
    }

    #[test]
    fn more_than_a_second_behind_is_reported() {
        let (mut plane, model, video) = fixture();
        assert_eq!(plane.prepare(&video, 0, 0, false), Ok(Some(0)));
        model.pause(true);
        assert!(plane.prepare(&video, 30, 1, true).unwrap().unwrap() < 30);
        assert_eq!(plane.prepare(&video, 48, 0, true), Err(BEHIND));
        // A seek restarts instead of reporting the backlog.
        model.pause(false);
        assert_eq!(plane.prepare(&video, 50, 0, false), Ok(Some(50)));
    }

    #[test]
    fn a_slow_restart_continues_without_blocking_or_showing_preroll() {
        let (mut plane, model, video) = fixture();
        assert_eq!(plane.prepare(&video, 0, 0, false), Ok(Some(0)));
        model.pause(true);
        // Picture 30 needs the IDR at 24 and five more before it.
        let begin = Instant::now();
        assert_eq!(plane.prepare(&video, 30, 1, false), Ok(None));
        assert!(begin.elapsed() < ATTEMPT + Duration::from_millis(100));
        assert_eq!(
            (plane.ram.word(OVERLAY), plane.ram.word(OVERLAY + 4)),
            (0, 0)
        );
        let first = plane.first;
        assert_eq!(plane.prepare(&video, 30, 0, false), Ok(None));
        model.pause(false);
        assert_eq!(plane.prepare(&video, 30, 0, false), Ok(Some(30)));
        // The same restart finished. It was not started again.
        assert_eq!(plane.first, first);
        assert_eq!(plane.ram.word(OVERLAY), plane.shown.unwrap().1);
        assert_eq!(plane.prepare(&video, 31, 1, true), Ok(Some(31)));
    }

    #[test]
    fn a_restart_that_finishes_nothing_is_reported() {
        let (mut plane, model, video) = fixture();
        model.pause(true);
        assert_eq!(plane.prepare(&video, 30, 0, false), Ok(None));
        plane.progress.1 -= STALL;
        assert_eq!(plane.prepare(&video, 30, 0, false), Err(FAILED));
    }
}
