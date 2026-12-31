// SPDX-License-Identifier: GPL-2.0-or-later
//! The helper inside the desktop account, with exactly one headless output. It copies the
//! compositor's picture into the shared `Layer` and gives it one virtual seat. The
//! compositor draws the cursor.
//!
//! Hand over the read-only file of the first frame. For each later one, transfer the
//! rectangles and wait until they are consumed before calling poll again. Never expose the
//! Wayland socket. Dropping `Bridge` closes the connection and all its virtual devices,
//! even mid-capture. After any transport error, discard it with its pending frame.
use crate::layer::{Frame, Layer, Source};
use crate::typing::Typing;
use crate::wire::{COPY, OUTPUT, SHM, Wire};
use crate::{Input, Rect, input::Devices, invalid};
use lumo_line::typing::Typed;
use std::env;
use std::fs;
use std::io::{self, Result};
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) fn display() -> Result<PathBuf> {
    let dir = PathBuf::from(
        env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| invalid("missing runtime directory"))?,
    );
    let meta = fs::symlink_metadata(&dir)?;
    // SAFETY: geteuid has no arguments and cannot fail.
    if !dir.is_absolute()
        || !meta.is_dir()
        || meta.mode() & 0o077 != 0
        || meta.uid() != unsafe { libc::geteuid() }
    {
        return Err(invalid("private runtime directory required"));
    }
    let display = env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
    if Path::new(&display).file_name() != Some(display.as_os_str()) {
        return Err(invalid("expected a local Wayland socket name"));
    }
    Ok(dir.join(display))
}

pub struct Bridge {
    pub(crate) wire: Wire,
    dir: PathBuf,
    devices: Devices,
    typing: Typing,
    clock: Instant,
    pub(crate) layer: Layer,
    source: Option<Source>,
    pool: u32,
    frame: u32,
    buffer: u32,
    damage: Vec<Rect>,
    invert: bool,
    first: bool,
}

impl Bridge {
    /// Connect only to a socket in the desktop account's own runtime directory.
    pub fn connect() -> Result<Self> {
        let layout = env::var("XKB_DEFAULT_LAYOUT").unwrap_or_else(|_| "us".into());
        let variant = env::var("XKB_DEFAULT_VARIANT").unwrap_or_default();
        Self::with_layout(&layout, &variant)
    }

    /// Use the person's XKB layout and variant, e.g. ("de", "nodeadkeys").
    /// Provide only the validated preference, never a path or a keymap file.
    pub fn with_layout(layout: &str, variant: &str) -> Result<Self> {
        let path = display()?;
        let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
        let mut wire = Wire::connect(&path)?;
        let devices = Devices::new(&mut wire, &dir, layout, variant)?;
        let typing = Typing::new(&mut wire, &dir)?;
        let layer = Layer::new(&dir)?;
        Ok(Self {
            wire,
            dir,
            devices,
            typing,
            clock: Instant::now(),
            layer,
            source: None,
            pool: 0,
            frame: 0,
            buffer: 0,
            damage: vec![],
            invert: false,
            first: true,
        })
    }

    /// One logical seat. Cancel on a lost input stream. Never log key data.
    pub fn input(&mut self, event: Input) -> Result<()> {
        self.devices.input(
            &mut self.wire,
            self.clock.elapsed().as_millis() as u32,
            event,
        )
    }

    /// From a phone. Like `input`, never log it.
    pub fn typed(&mut self, typed: Typed) -> Result<()> {
        let time = self.clock.elapsed().as_millis() as u32;
        self.typing.typed(&self.wire, time, typed)
    }

    /// No background threads. A timeout leaves one request outstanding.
    /// Use short timeouts to interleave input or to notice cancellation.
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<Frame<'_>>> {
        if self.frame == 0 {
            self.frame = self.wire.id()?;
            self.wire.send(COPY, 0, &[self.frame, 1, OUTPUT])?;
            self.invert = false;
            self.damage.clear();
        }
        let end = Instant::now() + timeout.min(Duration::from_secs(30));
        // Bound work even if a server floods the connection.
        for _ in 0..8192 {
            let Some(ev) = self.wire.event(end)? else {
                return Ok(None);
            };
            if ev.object != self.frame {
                continue;
            }
            match ev.op {
                0 => {
                    let (format, w, h, stride) = (ev.arg(0)?, ev.arg(1)?, ev.arg(2)?, ev.arg(3)?);
                    if let Some(source) = &self.source {
                        if (format, w, h, stride)
                            != (source.format, source.w, source.h, source.stride)
                        {
                            return Err(invalid("output changed; reconnect"));
                        }
                    } else {
                        let source = Source::new(&self.dir, format, w, h, stride)?;
                        self.pool = self.wire.id()?;
                        self.wire.request(
                            SHM,
                            0,
                            &[self.pool, h * stride],
                            Some(source.file.as_fd()),
                        )?;
                        self.source = Some(source);
                    }
                }
                1 => self.invert = ev.arg(0)? & 1 != 0,
                2 => {
                    if self.buffer == 0 {
                        return Err(invalid("early frame"));
                    }
                    let source = self.source.as_ref().ok_or_else(|| invalid("no SHM"))?;
                    self.wire.send(self.buffer, 0, &[])?;
                    self.wire.send(self.frame, 1, &[])?;
                    self.buffer = 0;
                    self.frame = 0;
                    self.layer
                        .paint(source, &self.damage, self.invert, self.first)?;
                    self.first = false;
                    return Ok(Some(self.layer.view(source)));
                }
                3 => return Err(invalid("compositor refused capture")),
                4 => {
                    if self.damage.len() >= 4096 {
                        return Err(invalid("excessive damage"));
                    }
                    self.damage.push(Rect {
                        x: ev.arg(0)?,
                        y: ev.arg(1)?,
                        width: ev.arg(2)?,
                        height: ev.arg(3)?,
                    });
                }
                5 => {} // CPU path. Ignore DMA-BUF offers.
                6 => {
                    if self.buffer != 0 {
                        return Err(invalid("duplicate buffer offer"));
                    }
                    let s = self
                        .source
                        .as_ref()
                        .ok_or_else(|| invalid("no SHM offered"))?;
                    self.buffer = self.wire.id()?;
                    self.wire.send(
                        self.pool,
                        0,
                        &[self.buffer, 0, s.w, s.h, s.stride, s.format],
                    )?;
                    self.wire
                        .send(self.frame, if self.first { 0 } else { 2 }, &[self.buffer])?;
                }
                _ => return Err(invalid("unknown screencopy event")),
            }
        }
        Err(invalid("excessive Wayland events"))
    }
}

#[cfg(test)]
mod tests;
