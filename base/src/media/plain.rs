// SPDX-License-Identifier: GPL-2.0-or-later
//! The way of a turned film's pictures from the thread of the chips to the thread of the screen.
//!
//! The first one owns the film and copies its pictures (`Stream`, with `planes::Reader`). The second
//! one owns the menu's layer and the GPU (`screen` with `Display`). They share only the newest picture
//! and what the GPU has done with the last ones. If the GPU is slow, pictures are left out, and none
//! of them outlives a seek.
use super::{STALLED, planes::Reader, video::Decoder};
use crate::graphics::{LOCAL, PlainFrame, Status};
use crate::note;
use lumo_line::cast::h264::Colors;
use lumo_line::cast::video::Code;
use lumo_line::web::Frame;
use std::fmt;
use std::io::{Error, ErrorKind, Result};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the GPU's program may take to start. It loads its driver and shows four test pictures.
const START: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Slot {
    /// The stream that has the layer now.
    id: Option<u64>,
    picture: Option<Frame>,
    status: Status,
    has_failed: bool,
}

/// The end for the screen. Each connection of Player has its own.
#[derive(Clone)]
pub struct Display {
    slot: Arc<Mutex<Slot>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl fmt::Debug for Display {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Player display")
    }
}

impl Display {
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            slot: Arc::default(),
            wake,
        }
    }

    /// The stream that needs the layer, and its newest picture.
    pub(crate) fn current(&self) -> Option<(u64, Option<Frame>)> {
        let slot = self.slot.lock().ok()?;
        Some((slot.id?, slot.picture.clone()))
    }

    /// Tell the stream `id` how far the GPU is.
    pub(crate) fn report(&self, id: u64, status: Status, has_failed: bool) {
        if let Ok(mut slot) = self.slot.lock()
            && slot.id == Some(id)
        {
            slot.has_failed |= has_failed
                || status.visit != Some(id)
                || matches!(status.phase, None | Some("unavailable"));
            slot.status = status;
        }
    }
}

/// The end for the film.
pub(super) struct Stream {
    display: Display,
    id: u64,
    start: Instant,
    degrees: u16,
    reader: Option<Reader>,
    colors: Option<Colors>,
    /// The decoder's number of the last picture that was copied.
    seen: u32,
    /// How many were handed over.
    serial: u32,
    /// Since when the decoder has shown a picture without having one to copy.
    missing: Option<Instant>,
}

impl Stream {
    pub fn start(display: &Display, degrees: u16) -> Result<Self> {
        // A seek needs a number of its own, even if it shows the very same picture again.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = LOCAL | u64::from(NEXT.fetch_add(1, Ordering::Relaxed));
        *display.slot.lock().map_err(|_| ErrorKind::BrokenPipe)? = Slot {
            id: Some(id),
            ..Slot::default()
        };
        (display.wake)();
        Ok(Self {
            display: display.clone(),
            id,
            start: Instant::now(),
            degrees,
            reader: None,
            colors: None,
            seen: 0,
            serial: 0,
            missing: None,
        })
    }

    fn status(&self) -> Result<Status> {
        let slot = self.display.slot.lock();
        let slot = slot.map_err(|_| ErrorKind::BrokenPipe)?;
        if slot.id != Some(self.id) || slot.has_failed {
            return Err(Error::other("no graphics that can turn a film"));
        }
        Ok(slot.status)
    }

    /// Whether the layer covers the decoder, and the GPU's program has said that it can turn pictures.
    /// No picture may go to the decoder before that, or it would be seen on its side.
    pub fn is_ready(&self) -> Result<bool> {
        let is_ready = self.status()?.phase == Some("ready");
        if !is_ready && self.start.elapsed() >= START {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(is_ready)
    }

    fn publish(&mut self, mut picture: PlainFrame) -> Result<()> {
        let serial = self.serial.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        picture.serial = serial;
        let previous = self.display.current().ok_or(ErrorKind::BrokenPipe)?.1;
        let frame = picture.into_frame(previous.as_ref())?;
        let slot = self.display.slot.lock();
        let mut slot = slot.map_err(|_| ErrorKind::BrokenPipe)?;
        if slot.id != Some(self.id) {
            return Err(ErrorKind::BrokenPipe.into());
        }
        slot.picture = Some(frame);
        self.serial = serial;
        drop(slot);
        (self.display.wake)();
        Ok(())
    }

    /// Take what the pictures say about their colors. The GPU knows the two usual kinds. Other ones,
    /// or a change in the middle, would be shown wrong, so they end the film.
    pub fn colors(&mut self, colors: Colors) -> Result<()> {
        if !matches!(colors.matrix, None | Some(1 | 2 | 5 | 6))
            || self.colors.is_some_and(|old| old != colors)
        {
            return Err(ErrorKind::Unsupported.into());
        }
        self.colors = Some(colors);
        Ok(())
    }

    /// Copy the picture that the decoder has just shown and hand it over. `shown` is how many it has
    /// shown, and how many of them one copy is for. `budget` is the time that is left for that.
    pub fn capture(
        &mut self,
        decoder: &Decoder,
        (shown, step): (u32, u32),
        visible: [u16; 2],
        budget: Duration,
    ) -> Result<()> {
        if shown <= self.seen || self.serial != 0 && shown - self.seen < step {
            return Ok(());
        }
        if self.reader.is_none() {
            let (chip, clear) = (decoder.chip()?, false);
            let reader = Reader::open(chip, true, Code::H264, clear, self.degrees, visible)?;
            self.reader = Some(reader);
        }
        let reader = self.reader.as_mut().ok_or(ErrorKind::NotConnected)?;
        let mut pixels = Vec::new();
        let Some([w, h]) = reader.take(&mut pixels, budget)? else {
            if self.missing.get_or_insert_with(Instant::now).elapsed() >= STALLED {
                return Err(ErrorKind::TimedOut.into());
            }
            return Ok(());
        };
        self.missing = None;
        let [x, y] = visible.map(usize::from);
        let colors = self.colors.ok_or(ErrorKind::InvalidData)?;
        self.publish(PlainFrame {
            serial: 0,
            width: w.into(),
            height: h.into(),
            visible: (x, y),
            clockwise: self.degrees,
            full_range: colors.full_range,
            sd: match colors.matrix {
                Some(1) => false,    // BT.709
                Some(5 | 6) => true, // BT.470BG or SMPTE 170M
                _ => y <= 576,       // The film does not say it.
            },
            pixels,
        })?;
        self.seen = shown;
        Ok(())
    }

    /// How many pictures of the decoder never got to the screen. One counts only when a later one is
    /// there. What the decoder itself leaves out is counted in `losses`.
    pub fn omitted(&self) -> u32 {
        let by_graphics = self.status().map_or(0, |s| {
            let shown = s.video.saturating_sub(s.redraws);
            s.video_serial.saturating_sub(shown)
        });
        self.seen
            .saturating_sub(self.serial)
            .saturating_add(by_graphics)
    }

    /// Whether the newest picture is on the screen.
    pub fn is_presented(&self) -> bool {
        self.serial != 0 && self.status().is_ok_and(|s| s.video_serial == self.serial)
    }

    /// Write down once how long everything took.
    pub fn sum_up(&self) {
        if let Some(reader) = &self.reader {
            let s = reader.stats();
            note!(
                "media: turned {:?} from {:?}, {} copied, {} late, get/copy/release totals {}/{}/{} us",
                s.visible,
                s.sampled,
                s.held,
                s.late,
                s.get_us,
                s.copy_us,
                s.release_us
            );
        }
        if let Ok(status) = self.status() {
            let s = status.plain;
            note!(
                "media: turned {} submitted, {} shown, {} missed after decode, upload/draw/wait/exchange totals {}/{}/{}/{} us, {} overdue, {} timed out",
                self.serial,
                status.video.saturating_sub(status.redraws),
                self.omitted(),
                s.upload.total,
                s.draw.total,
                s.wait.total,
                s.exchange.total,
                s.overdue,
                s.timed_out
            );
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.display.slot.lock()
            && slot.id == Some(self.id)
        {
            *slot = Slot::default();
            drop(slot);
            (self.display.wake)();
        }
    }
}
