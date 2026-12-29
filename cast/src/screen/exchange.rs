// SPDX-License-Identifier: GPL-2.0-or-later
use super::{Display, Duration, Error, File, Instant, Result};

// One pending exchange at most. The renderer has three rotating slots.
// While A is visible and B is in the driver, only C may be prepared.
// Synchronize B before submitting C or granting a draw into A.
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

/// A completed page can otherwise cause a full redraw just before a new
/// picture. Wait only when that page woke the screen by itself. Keep the
/// player, the receiver and any visibility command in the wait. Nothing
/// consumes their messages here. Do not extend the page reader's deadline.
pub(super) fn together(
    mut files: Vec<std::os::fd::BorrowedFd<'_>>,
    ready: Vec<bool>,
    page: usize,
    left: Duration,
) -> Result<Vec<bool>> {
    if files.len() != page + 2
        || ready.len() != files.len()
        || !ready[page]
        || ready[..page].contains(&true)
        || ready[page + 1]
        || left < Duration::from_millis(1)
    {
        return Ok(ready);
    }
    // wait rounds up to the following millisecond. Sixteen milliseconds
    // fit one 60 Hz refresh. Avoid polling the already readable page.
    let time = left.min(Duration::from_millis(16)) - Duration::from_millis(1);
    files.remove(page);
    let mut merged = lumo_line::wait(&files, time)?;
    merged.insert(page, true);
    Ok(merged)
}

pub(super) struct Exchange {
    submit: SyncSender<u32>,
    results: Receiver<Result<Instant>>,
    flight: Option<(Instant, bool)>,
    pub(super) overlapped: u32,
}

impl Exchange {
    pub(super) fn start(device: &File, flip: fn(&File, u32) -> Result<()>) -> Result<Self> {
        let output = device.try_clone()?;
        let (submit, read) = sync_channel(1);
        let (write, results) = sync_channel(1);
        std::thread::Builder::new()
            .name("cast-exchange".into())
            .spawn(move || {
                while let Ok(offset) = read.recv() {
                    let result = flip(&output, offset).map(|()| Instant::now());
                    if write.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            submit,
            results,
            flight: None,
            overlapped: 0,
        })
    }

    pub(super) fn push(&mut self, offset: u32, fresh: bool) -> Result<()> {
        if self.flight.is_some() {
            return Err(Error::other("busy display"));
        }
        let start = Instant::now();
        self.submit
            .try_send(offset)
            .map_err(|_| Error::other("display channel"))?;
        self.flight = Some((start, fresh));
        Ok(())
    }

    pub(super) fn complete(
        &mut self,
        timing: &mut Display,
        preparation: Option<Instant>,
    ) -> Result<()> {
        if let Some((start, fresh)) = self.flight.take() {
            let done = self
                .results
                .recv_timeout(Duration::from_secs(2))
                .map_err(|_| Error::other("missing exchange"))??;
            if preparation.is_some_and(|time| time < done) {
                self.overlapped += 1;
            }
            timing
                .exchange
                .record(done.saturating_duration_since(start));
            if fresh {
                timing.exchanged(done);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_page_can_share_a_picture_but_never_hides_other_events() -> Result<()> {
        use std::io::Write;
        use std::os::fd::AsFd;
        use std::os::unix::net::UnixStream;
        // The reader's notification is still unread. It must not end
        // the extra wait. Only the movie or an external event can.
        for words in [false, true] {
            let page = 1 + usize::from(words);
            let n = page + 2;
            for alarm in 0..n {
                let (sockets, mut peers): (Vec<_>, Vec<_>) =
                    (0..n).map(|_| UnixStream::pair().unwrap()).unzip();
                let files = || sockets.iter().map(AsFd::as_fd).collect();
                let mut ready = vec![false; n];
                ready[page] = true;
                peers[page].write_all(b"P")?;
                if alarm != page {
                    peers[alarm].write_all(b"N")?;
                }
                let mut expected = ready.clone();
                expected[alarm] = true;
                assert_eq!(
                    together(files(), ready.clone(), page, Duration::ZERO)?,
                    ready
                );
                let mut already = ready.clone();
                already[page + 1] = true;
                assert_eq!(
                    together(files(), already.clone(), page, Duration::from_secs(1))?,
                    already
                );
                assert_eq!(
                    together(files(), ready, page, Duration::from_secs(1))?,
                    expected
                );
            }
        }
        Ok(())
    }

    #[test]
    fn one_pending_flip_even_when_the_device_answers_immediately() -> Result<()> {
        let device = File::open("/dev/null")?;
        let mut display = Display::default();
        let mut worker = Exchange::start(&device, |_, offset| {
            if offset == 77 {
                return Err(Error::other("failed display"));
            }
            Ok(())
        })?;
        let before = Instant::now();
        worker.push(1, true)?;
        assert!(worker.push(2, true).is_err());
        worker.complete(&mut display, Some(before))?;
        assert_eq!(worker.overlapped, 1);
        worker.push(77, true)?;
        let error = worker.complete(&mut display, None).unwrap_err();
        assert_eq!(error.to_string(), "failed display");
        assert_eq!(worker.overlapped, 1);
        Ok(())
    }
}
