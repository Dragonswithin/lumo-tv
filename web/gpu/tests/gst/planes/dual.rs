// SPDX-License-Identifier: GPL-2.0-or-later
// Isolated, synthetic M60 guest only. Both exchanges stay on the screen thread.
use super::{
    DEPTH, DESCRIBE, EXCHANGE, FRAME, HEIGHT, IN_STEP, Layer, MEMORY, ROW, Request, SHOW, WIDTH,
};
use crate::canvas::Canvas;
use lumo_line::graphics::{self, Slot};
use std::fs;
use std::io::{Error, Read, Result, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::time::Instant;

const DIR: &str = "/tmp/lumo-dual";
const CARD: &str = "/tmp/lumo-dual/card";
const LOWER: u32 = 1;
// Same origin table and geometry as the existing lower-plane interface.
const STARTS: Request<[u32; 64]> = unsafe { Request::new(0x4670) };
const ORIGIN: u32 = 256 | (12 << 16);

fn wanted() -> Result<u8> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(CARD)?;
    let m = file.metadata()?;
    if m.is_file() && m.uid() == 0 && (1..=2).contains(&m.len()) {
        let mut data = [0; 2];
        let input = &mut data[..m.len() as usize];
        file.read_exact(input)?;
        match &*input {
            [n @ b'0'..=b'2'] | [n @ b'0'..=b'2', b'\n'] => return Ok(n - b'0'),
            _ => (),
        }
    }
    Err(Error::other("bad guest card"))
}

fn state(s: &str) -> Result<()> {
    let temp = "/tmp/lumo-dual/state.new";
    let mut file = fs::File::create_new(temp)?;
    let result = writeln!(file, "{s}").and_then(|_| fs::rename(temp, "/tmp/lumo-dual/state"));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn enabled() -> bool {
    std::env::var_os("LUMO_M60_DUAL").as_deref() == Some(std::ffi::OsStr::new("isolated-guest"))
        && fs::symlink_metadata(DIR)
            .is_ok_and(|m| m.is_dir() && m.uid() == 0 && m.mode() & 0o777 == 0o700)
        && matches!(wanted(), Ok(0))
        && state("idle").is_ok()
}

#[derive(Default)]
pub(super) struct Dual {
    touched: bool,
    upper: Upper,
    failed: bool,
}

impl Layer {
    // The clean fixture starts with a zero origin table and no other lower owner.
    fn origin(&self, position: u32) -> Result<()> {
        let mut table = [0u32; 64];
        for i in (1..64).step_by(4) {
            table[i] = position;
        }
        self.driver.send(&STARTS, &mut table).map(drop)
    }

    fn lower(&self, visible: bool) -> Result<()> {
        self.driver
            .send(&SHOW, &mut [LOWER, visible.into()])
            .map(drop)
    }

    pub(crate) fn dual_available(&self) -> bool {
        !self.dual.failed
    }

    fn upper_frame(&mut self, hidden: usize) -> Result<()> {
        self.exchange(MEMORY + (hidden * FRAME) as u32)?;
        self.frames.shown = hidden;
        self.graphics = false;
        Ok(())
    }

    // The first movie offer opens both planes. Every later movie offer
    // exchanges the lower plane alone, including after a pause.
    fn film(&mut self, slot: Slot, now: Instant) -> Result<()> {
        let p = slot.address();
        let first = !self.dual.touched;
        if first {
            if !graphics::board_matches() {
                return Err(Error::other("unexpected guest display layout"));
            }
            self.dual.touched = true;
            self.origin(ORIGIN)?;
            let mut form = [0; 16];
            form[..7].copy_from_slice(&[LOWER, 0, p, ROW, DEPTH, WIDTH as u32, HEIGHT as u32]);
            form[9] = u32::MAX;
            form[14] = p;
            self.driver.send(&DESCRIBE, &mut form)?;
        }
        let mut values = [
            LOWER,
            p,
            IN_STEP,
            WIDTH as u32,
            HEIGHT as u32,
            DEPTH,
            ROW,
            p,
        ];
        self.driver.send(&EXCHANGE, &mut values)?;
        if first {
            self.lower(true)?;
            self.initial(now)?;
        }
        Ok(())
    }

    // A successful handback precedes reuse of the GPU slot. The first
    // ordinary CPU draw sees every altered row as out of date.
    fn primary(&mut self, slot: Option<Slot>, canvas: &mut Canvas) -> Result<()> {
        let restoring = self.dual.touched;
        if restoring {
            self.lower(false)?;
            self.origin(0)?;
        }
        match slot {
            Some(s) => self.graphics(s)?,
            None => {
                self.update(canvas)?;
            }
        }
        if restoring {
            self.dual.touched = false;
            self.dual.upper = Upper::default();
            state(if self.dual.failed {
                "failed"
            } else {
                "restored"
            })?;
        }
        Ok(())
    }

    pub(crate) fn route(
        &mut self,
        slot: Option<Slot>,
        movie: bool,
        canvas: &mut Canvas,
        now: Instant,
    ) -> Result<()> {
        if movie && let Some(s) = slot {
            if let Err(e) = self.film(s, now) {
                self.dual.failed = true;
                return Err(e);
            }
            return Ok(());
        }
        self.primary(slot, canvas)
    }

    pub(crate) fn cleanup(&mut self, canvas: &mut Canvas) {
        if self.dual.touched {
            let _ = self.primary(None, canvas);
        }
    }
}
