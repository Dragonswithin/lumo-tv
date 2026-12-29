// SPDX-License-Identifier: GPL-2.0-or-later
// line/src/web.rs
impl Frame {
    // The clocked visit keeps only the latest picture during audio startup.
    // The movie slot still needs the ordinal of the underlying LWV1 when
    // one or more LWO paints replace that pending picture.
    pub fn stage_movie(&self, previous: Option<&Self>) -> Self {
        let sample = previous.and_then(|last| self.coalesced_sample(last));
        Self(self.0.clone(), self.serial(), sample.unwrap_or(0))
    }

    fn coalesced_sample(&self, last: &Self) -> Option<u32> {
        if last.serial() == 0
            || last.serial() >= self.serial()
            || !self.same_clip(last)
            || !self.same_page(last)
        {
            return None;
        }
        if Arc::ptr_eq(last.video()?, self.video()?) {
            // A replacement or clear leaves the exact sample in place.
            return Some(last.staged_sample().unwrap_or(last.serial()));
        }
        // A newer LWV1 can inherit a validated paint that has yet to
        // reach the publisher. It carries its own movie ordinal.
        let inherited = match (last.app_controls(), self.app_controls()) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        (inherited && last.staged_sample().is_some()).then_some(self.serial())
    }

    pub fn staged_sample(&self) -> Option<u32> {
        (self.2 != 0).then_some(self.2)
    }
}

// base/src/dual.rs
impl Publisher {
    // Only the first delivery of a withheld movie may carry an unseen
    // paint. Once released, the regular publisher checks every update.
    fn receive_staged(&mut self, frame: Frame, sample: u32) -> Result<Frame> {
        let video = frame.video().ok_or_else(invalid)?;
        if sample > frame.serial()
            || self.latest.as_ref().is_some_and(|last| {
                sample <= last.serial()
                    || !last.same_page(&frame)
                    || last.video().is_some_and(|v| Arc::ptr_eq(v, video))
            })
        {
            return Err(invalid());
        }
        let movie = frame.lower_plane().numbered(sample);
        self.since = frame.app_controls().map(|_| sample);
        self.latest = Some(frame);
        self.movie = Some(movie.clone());
        Ok(movie)
    }
}
