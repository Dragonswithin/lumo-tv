// SPDX-License-Identifier: GPL-2.0-or-later
// Included only for the offline publisher fixture.
use lumo_line::web::{AppControls, Frame};
use std::sync::{Arc, Weak};

#[derive(Clone, Debug, Default)]
pub(crate) struct Publisher {
    // The reader still validates controls against its original sample.
    // The GPU sees one stable identity and ordinal per accepted LWV1.
    latest: Option<Frame>,
    movie: Option<Frame>,
    // First video serial that may carry this replacement. A segment
    // boundary drops inherited artwork until the next explicit LWO.
    since: Option<u32>,
}

fn invalid() -> Error {
    Error::other("stale guest video or controls")
}

impl Publisher {
    pub(crate) fn receive(&mut self, frame: Frame) -> Result<Frame> {
        let Some(video) = frame.video() else {
            *self = Self::default();
            return Ok(frame);
        };
        if frame.serial() == 0 {
            return Err(invalid());
        }
        if let Some(last) = self.latest.as_ref() {
            if frame.serial() <= last.serial() {
                return Err(invalid());
            }
            if last.video().is_some_and(|v| Arc::ptr_eq(video, v)) {
                // LWO1/LWO2 can change or clear only a current sample.
                if !last.same_clip(&frame) || !last.same_page(&frame) {
                    return Err(invalid());
                }
                let movie = self.movie.as_ref().ok_or_else(invalid)?;
                self.since = frame.app_controls().map(|_| movie.serial());
                self.latest = Some(frame);
                return Ok(movie.clone());
            }
            let inherited = match (last.app_controls(), frame.app_controls()) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
            if !inherited || !last.same_page(&frame) {
                return Err(invalid());
            }
            if !last.same_clip(&frame) {
                self.since = None;
            }
        } else if frame.app_controls().is_some() {
            return Err(invalid());
        }
        let movie = frame.lower_plane();
        self.latest = Some(frame);
        self.movie = Some(movie.clone());
        Ok(movie)
    }
}

#[derive(Default)]
struct Upper {
    shown: Option<Weak<AppControls>>,
}

impl Layer {
    fn initial(&mut self, _: Instant) -> Result<()> {
        let hidden = self.frames.strips(None)?;
        self.upper_frame(hidden)?;
        state("clear")
    }

    fn apply_strips(&mut self, upper: Option<&Arc<AppControls>>) -> Result<()> {
        let next = upper.map(Arc::downgrade);
        match (&self.dual.upper.shown, &next) {
            (None, None) => return Ok(()),
            (Some(a), Some(b)) if a.ptr_eq(b) => return Ok(()),
            _ => (),
        }
        let hidden = self.frames.strips(upper.map(Arc::as_ref))?;
        self.upper_frame(hidden)?;
        let changed = self.dual.upper.shown.is_some() != next.is_some();
        self.dual.upper.shown = next;
        if changed {
            state(if upper.is_some() { "strips" } else { "clear" })?;
        }
        Ok(())
    }

    fn sync_upper(&mut self, source: &Publisher, current: &Frame, held: &Frame) -> Result<()> {
        if source.movie.as_ref() != Some(current) || held.serial() > current.serial() {
            return Err(invalid());
        }
        let Some(since) = source.since.filter(|_| current.same_clip(held)) else {
            return self.apply_strips(None);
        };
        // A new paint may precede its sample's first flip. Keep the
        // previous artwork until the GPU catches up. A hide never waits.
        if held.serial() < since {
            return Ok(());
        }
        let upper = source
            .latest
            .as_ref()
            .and_then(Frame::app_controls)
            .ok_or_else(invalid)?;
        self.apply_strips(Some(upper))
    }

    pub(crate) fn refresh(
        &mut self,
        source: Option<&Publisher>,
        current: Option<&Frame>,
        held: Option<&Frame>,
        canvas: &mut Canvas,
    ) -> Result<Option<Instant>> {
        if !self.dual.touched {
            return Ok(None);
        }
        let Some(current) = current.filter(|f| f.video().is_some()) else {
            self.primary(None, canvas)?;
            return Ok(None);
        };
        let result = match (source, held) {
            (Some(p), Some(h)) => self.sync_upper(p, current, h),
            _ => Err(invalid()),
        };
        if let Err(e) = result {
            self.dual.failed = true;
            self.primary(None, canvas)?;
            return Err(e);
        }
        Ok(None)
    }
}
