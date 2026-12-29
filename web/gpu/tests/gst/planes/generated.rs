// SPDX-License-Identifier: GPL-2.0-or-later
// Included only for the generated film-lab cards.
#[derive(Default)]
struct Upper {
    shown: Option<u8>,
    next: Option<Instant>,
}

impl Layer {
    // Complete one upper change only. The current picture, EGL grants,
    // video ordinals and audio clock are all independent of this operation.
    fn initial(&mut self, now: Instant) -> Result<()> {
        self.dual.upper.next = Some(now + std::time::Duration::from_millis(80));
        let n = wanted()?;
        if self.dual.upper.shown == Some(n) {
            return Ok(());
        }
        let hidden = self.frames.card(n)?;
        self.upper_frame(hidden)?;
        self.dual.upper.shown = Some(n);
        state(["0", "1", "2"][n as usize])
    }

    // A card still changes while the presenter has no new video work.
    pub(crate) fn refresh(&mut self, now: Instant, canvas: &mut Canvas) -> Result<Option<Instant>> {
        if self.dual.upper.next.is_some_and(|next| next <= now)
            && let Err(e) = self.initial(now)
        {
            self.dual.failed = true;
            self.primary(None, canvas)?;
            return Err(e);
        }
        Ok(self.dual.upper.next)
    }
}
