// SPDX-License-Identifier: GPL-2.0-or-later
//! The screen layer that Lumo draws on.
//!
//! The picture processor lays this layer over the video. The driver shows any piece of
//! the screen memory in it. `Layer` uses three whole frames there: it writes into a hidden
//! one and then exchanges them between two pictures of the panel, so nobody sees a
//! half-drawn one. To write is slow. So a program draws on a `Canvas` in ordinary memory,
//! and `Frames` writes only what a frame does not have yet. `Pace` knows when the panel
//! takes its pictures. It says when the hidden frame can be written, when to exchange the
//! two, and whether the driver has to wait until the panel has taken the new one.
//!
//! With `turn`, a picture does not take the place of the old one at once but pushes it off
//! the screen, see `slide`. For that the layer only begins at another row in every picture.
//!
//! The layer has its own line to the frame converter. Before the driver stops or changes
//! what goes over it, the converter must stop showing it. The driver has no way to the
//! converter, so it asks a program: `Changes` waits for that. One thread must serve it
//! for as long as anything uses the layer.
use crate::canvas::Canvas;
use crate::clock::kernel;
use crate::driver::{Driver, Request};
use crate::frames::{COUNT, FRAME, Frames};
use crate::pace::{CanvasFrame, Pace};
use crate::refresh::Exchange;
use crate::slide::{self, Panel, Side, Slide};
use crate::{HEIGHT, WIDTH};
use lumo_line::graphics::{self as slots, Slot};
use std::io::Result;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

pub(crate) const DEVICE: &str = "/dev/hidtv2dge";
/// The number of the layer for menus. Its picture goes to the converter on a line of
/// its own.
const LAYER: u32 = 2;
/// Where the screen memory begins for the chips.
const MEMORY: u32 = 0x2570_0000;
const _: () = assert!(MEMORY == slots::MEMORY && COUNT * FRAME <= slots::CAST_OFFSET as usize);
const _: () = assert!(WIDTH == slots::WIDTH as usize && HEIGHT == slots::HEIGHT as usize);
const DEPTH: u32 = 32;
/// How long nothing has to be over the input before the page of the menu is prepared. Who
/// closes the menu often opens it again at once.
pub(crate) const SETTLE: Duration = Duration::from_millis(350);
const ROW: u32 = WIDTH as u32 * 4;

// SAFETY: The driver reads 64 bytes. The one address among them, where this program
// sees the frame, is 0. The driver only stores it.
const DESCRIBE: Request<[u32; 16]> = unsafe { Request::new(0x4631) };
// SAFETY: The driver reads 8 bytes.
const SHOW: Request<[u32; 2]> = unsafe { Request::new(0x4632) };
// SAFETY: The driver reads 32 bytes.
const EXCHANGE: Request<[u32; 8]> = unsafe { Request::new(0x4633) };
// SAFETY: The driver reads and writes 20 bytes.
const CHANGE: Request<[u32; 5]> = unsafe { Request::new(0xf010) };
// SAFETY: The driver reads and writes 8 bytes.
const CONFIRM: Request<[u32; 2]> = unsafe { Request::new(0xf011) };

/// The screen layer with its frames.
pub struct Layer {
    driver: Driver,
    frames: Frames,
    graphics: bool,
    pub pace: Pace,
    /// The way of the last picture, if it is still coming in.
    slide: Option<Slide>,
    /// Whether `update` has something left to do although the canvas stays as it is.
    again: bool,
    /// When the next rows of the menu's page are due, see `prepare_page`.
    page_after: Option<Instant>,
}

impl Layer {
    /// Ordinary file for the idle screen test. The unused driver
    /// rejects every exchange, so the test cannot accidentally show it.
    #[cfg(all(test, not(feature = "menu-gpu")))]
    pub(crate) fn idle(frames: Frames) -> Self {
        Self {
            driver: Driver::open("/dev/null").unwrap(),
            frames,
            graphics: false,
            pace: Pace::default(),
            slide: None,
            again: false,
            page_after: None,
        }
    }

    #[cfg(all(test, not(feature = "menu-gpu")))]
    pub(crate) fn into_frames(self) -> Frames {
        self.frames
    }

    /// Take the layer. It stays hidden until `show`.
    pub fn open() -> Result<Self> {
        let driver = Driver::open(DEVICE)?;
        let frames = Frames::new(driver.as_fd().try_clone_to_owned()?.into())?;
        let mut layer = Self {
            driver,
            frames,
            graphics: false,
            pace: Pace::default(),
            slide: None,
            again: false,
            page_after: None,
        };
        layer.pace.refresh.ticks(kernel::tick());
        // The driver refuses to exchange the frames of a layer without a form.
        layer.describe()?;
        Ok(layer)
    }

    /// Bring a canvas to the screen. If it has changed, this returns true. The panel takes
    /// the picture as soon as it can. This waits for that only after the last picture of a
    /// movement, for up to 27 ms, and before that only until the hidden frame is free. If
    /// the canvas is the same, that frame gets what it misses, and the next picture has less
    /// to write.
    pub fn update(&mut self, canvas: &mut Canvas) -> Result<bool> {
        self.update_at(canvas, false)
    }

    pub(crate) fn update_at(&mut self, canvas: &mut Canvas, idle: bool) -> Result<bool> {
        self.page_after = self.page_after.filter(|_| idle);
        let is_new = if self.slide.is_some() {
            let time = self.pace.time();
            let mut rows = Rows(&self.driver, &mut self.pace);
            slide::go_on(&mut self.slide, time, canvas, &mut self.frames, &mut rows)?;
            true
        } else {
            self.replace(canvas, idle)?
        };
        self.again = self.slide.is_some() || self.frames.needs_another(idle);
        Ok(is_new)
    }

    /// Like `update`, but the canvas comes in from one side and pushes the old picture off
    /// the screen. This ends when all of it is written, after the first pictures of the
    /// movement. `update` does the others. The screen moves by so many `rows`, see
    /// `Slide::new`: all of them, unless one of the two pictures is empty.
    pub fn turn(&mut self, canvas: &mut Canvas, side: Side, rows: usize) -> Result<bool> {
        if self.graphics {
            // Only a picture in the frames can be pushed away.
            return self.update(canvas);
        }
        self.page_after = None;
        let mut panel = Rows(&self.driver, &mut self.pace);
        let way = (side, rows);
        slide::turn(&mut self.slide, way, canvas, &mut self.frames, &mut panel)?;
        self.again = true;
        Ok(true)
    }

    /// Whether to call `update` again even if nothing is new. A picture is still
    /// coming in or its resting frame needs work. This says so only once after each
    /// `update`, because another program can take over the screen in between.
    pub fn again(&mut self) -> bool {
        std::mem::take(&mut self.again)
    }

    /// Whether a person sees more of the last canvas than of the one before.
    pub fn is_mostly_there(&self) -> bool {
        self.slide.is_none_or(|slide| slide.is_mostly_there())
    }

    fn replace(&mut self, canvas: &mut Canvas, idle: bool) -> Result<bool> {
        let painted = Instant::now();
        // SAFETY: only reads the processor of the calling thread.
        let core = unsafe { libc::sched_getcpu() };
        self.pace.free();
        let writable = Instant::now();
        let hidden = match self.frames.prepare(canvas, idle) {
            Some(hidden) => hidden,
            // The retained CPU image can be unchanged even though the
            // display is reading a different buffer (e.g. after video).
            None if self.graphics => self.frames.shown,
            None => {
                self.rest(self.frames.resting(idle))?;
                return Ok(false);
            }
        };
        let frame = CanvasFrame {
            painted,
            writable,
            ready: Instant::now(),
            core,
        };
        let waits = self.pace.turn();
        let end = exchange(&self.driver, place(hidden * HEIGHT), waits)?;
        self.pace.canvas_taken(frame, &end);
        self.frames.shown = hidden;
        self.graphics = false;
        Ok(true)
    }

    /// `prepare` has copied the picture to the other frame. Settle there
    /// if that leaves a better starting point for the next slide.
    fn rest(&mut self, target: usize) -> Result<()> {
        if self.frames.shown != target {
            let waits = self.pace.is_unsure();
            let exchange = exchange(&self.driver, place(target * HEIGHT), waits)?;
            self.pace.repeated(&exchange);
            self.frames.shown = target;
        }
        Ok(())
    }

    pub(crate) fn can_prepare_page(&self) -> bool {
        !self.graphics && self.slide.is_none() && self.frames.shown == 0 && self.frames.needs_page()
    }

    /// Write some rows of the page that the menu opens with into the lower frame, once per
    /// refresh and only while nothing is over the input. A slide can show a part of the frame
    /// beside it, so both others have to be hidden. `draw` draws the page. Returns when to go
    /// on.
    pub(crate) fn prepare_page(
        &mut self,
        now: Instant,
        canvas: &mut Canvas,
        draw: impl FnOnce(&mut Canvas),
    ) -> Option<Instant> {
        if !self.can_prepare_page() {
            return None;
        }
        let next = now + crate::refresh::PICTURE;
        let due = *self.page_after.get_or_insert(now + SETTLE);
        if now < due {
            return Some(due);
        }
        self.pace.free();
        let began = Instant::now();
        self.frames.stage(canvas, draw);
        let rows = self.frames.write_page();
        self.pace.slide.cleared_rows += rows as i64;
        if rows > 0 {
            self.pace.slide.preview.add(began.elapsed());
        }
        self.page_after = self.frames.needs_page().then_some(next);
        self.page_after
    }

    /// A new producer must never calibrate over the visible frame.
    pub(crate) fn on_canvas(&self) -> bool {
        !self.graphics
    }

    /// Keep both CPU frames intact. The renderer knows only three slots,
    /// never the display driver or the TV's menu layer. It draws into the
    /// old slot as soon as this returns, so the panel must have left it.
    pub(crate) fn graphics(&mut self, slot: Slot) -> Result<()> {
        self.exchange(slot.address(), true)?;
        self.graphics = true;
        self.slide = None;
        Ok(())
    }

    fn exchange(&mut self, place: u32, waits: bool) -> Result<()> {
        let exchange = exchange(&self.driver, place, waits)?;
        self.pace.taken(&exchange);
        Ok(())
    }

    /// Tell the driver the form of the layer's frames.
    fn describe(&self) -> Result<()> {
        let place = place(self.frames.shown * HEIGHT);
        let (width, height) = (WIDTH as u32, HEIGHT as u32);
        let mut form = [0; 16];
        form[..7].copy_from_slice(&[LAYER, 0, place, ROW, DEPTH, width, height]);
        form[9] = u32::MAX;
        form[14] = place;
        self.driver.send(&DESCRIBE, &mut form).map(drop)
    }

    /// Show the layer or hide it.
    pub fn show(&self, on: bool) -> Result<()> {
        self.driver.send(&SHOW, &mut [LAYER, on.into()]).map(drop)
    }
}

/// What moves the screen through the frames, while somebody else writes into them.
struct Rows<'a>(&'a Driver, &'a mut Pace);

impl Panel for Rows<'_> {
    fn free(&mut self) {
        self.1.free();
    }

    fn next(&mut self) -> Instant {
        self.1.begin(Instant::now())
    }

    fn prepared(&mut self, elapsed: std::time::Duration) {
        self.1.slide.prepare.add(elapsed);
    }

    fn waited(&mut self, elapsed: std::time::Duration) {
        self.1.slide.rows.add(elapsed);
    }

    fn show(&mut self, row: usize, goes_on: bool) -> Result<()> {
        if goes_on {
            self.1.go_on();
        }
        let waits = self.1.turn();
        let exchange = exchange(self.0, place(row), waits)?;
        self.1.slide.exchange(waits, exchange.back - exchange.call);
        self.1.taken(&exchange);
        Ok(())
    }
}

/// Where a row of the frames is for the chips.
fn place(row: usize) -> u32 {
    MEMORY + row as u32 * ROW
}

/// Let the layer begin at this place from the next picture of the panel on. If this `waits`,
/// the panel has taken it at the end. The driver answers nobody else until then.
fn exchange(driver: &Driver, place: u32, waits: bool) -> Result<Exchange> {
    let (width, height) = (WIDTH as u32, HEIGHT as u32);
    let waits_too = waits.into();
    let mut frame = [LAYER, place, waits_too, width, height, DEPTH, ROW, place];
    let before = kernel::sleeps();
    let call = Instant::now();
    driver.send(&EXCHANGE, &mut frame)?;
    let back = Instant::now();
    let sleeps = waits.then(|| kernel::sleeps().wrapping_sub(before));
    Ok(Exchange { call, back, sleeps })
}

/// What the converter must know about the layer's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// Whether to show what comes over the line, if that changes.
    pub visible: Option<bool>,
    /// Whether the line has another resolution than before.
    pub form: bool,
}

/// The driver's questions about the layer's line.
pub struct Changes(Driver);

impl Changes {
    pub fn open() -> Result<Self> {
        Driver::open(DEVICE).map(Self)
    }

    /// Wait for the next change. The caller passes it on to the converter and then
    /// calls `confirm`.
    pub fn wait(&self) -> Result<Change> {
        let mut words = [u32::MAX, 0, 0, 0, 0];
        self.0.send(&CHANGE, &mut words)?;
        Ok(Change::from_driver(words))
    }

    pub fn confirm(&self, change: Change) -> Result<()> {
        let Some(visible) = change.visible else {
            return Ok(());
        };
        let mut words = [MUTE, (!visible).into()];
        self.0.send(&CONFIRM, &mut words).map(drop)
    }
}

/// The parts of a change: hide or show the line, its resolution and its timing.
const MUTE: u32 = 1;
const RESOLUTION: u32 = 2;
const TIMING: u32 = 4;

impl Change {
    /// The driver's words are flags, whether to hide the line, width, height, timing.
    fn from_driver([flags, hidden, ..]: [u32; 5]) -> Self {
        Self {
            visible: (flags & MUTE != 0).then_some(hidden == 0),
            form: flags & (RESOLUTION | TIMING) != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_flagged_parts_of_a_change_count() {
        let change = |flags, hidden| Change::from_driver([flags, hidden, 1920, 1080, 0]);
        let expected = |visible, form| Change { visible, form };
        assert_eq!(change(7, 1), expected(Some(false), true));
        assert_eq!(change(1, 0), expected(Some(true), false));
        assert_eq!(change(6, 1), expected(None, true));
        assert_eq!(change(0, 1), expected(None, false));
    }
}
