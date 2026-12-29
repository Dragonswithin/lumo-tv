// SPDX-License-Identifier: GPL-2.0-or-later
//! A call into the threaded H.264 decoder can wait for a reference
//! picture. Keep the display and audio clock responsive during that
//! wait. Permit one compressed packet in flight, with no read-ahead
//! past an unseen receiver control.
use super::decoder::{Decoder, Frame};
use lumo_line::cast::priority;
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub type Packet = Option<(Vec<u8>, i64)>;

pub enum Answer {
    Picture(Frame),
    Complete { end: bool, time: Duration },
}

// SAFETY: the worker transfers sole ownership of a completed software
// frame. Only it uses the AVCodecContext. Each returned AVFrame owns
// references to immutable YUV planes. FFmpeg permits AVBuffer references
// to be released on a different thread (libavutil/buffer.h). There are
// no application callbacks or hardware handles in these frames.
unsafe impl Send for Answer {}

struct Mail {
    input: SyncSender<(Packet, bool)>,
    output: Receiver<Answer>,
}

/// Only the operation that failed crosses the thread boundary. The
/// decoder's own errors may contain data from the sender.
type Outcome = std::result::Result<(), &'static str>;

pub struct Worker {
    mail: Option<Mail>,
    wake: UnixStream,
    thread: Option<JoinHandle<Outcome>>,
    active: bool,
}

impl Worker {
    pub fn open() -> Result<Self> {
        let (input, jobs) = sync_channel(1);
        let (send, output) = sync_channel(1);
        let (wake, mut notify) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        let thread = thread::Builder::new()
            .name("cast-decode".into())
            .spawn(move || {
                // Decoding here takes all processors, and nothing else could go on beside it.
                priority::go_along().map_err(|_| "priority")?;
                let mut answer = |item| -> Result<()> {
                    send.send(item).map_err(|_| ErrorKind::BrokenPipe)?;
                    notify.write_all(&[1])
                };
                // Closing the notification socket reports any decoder error
                // to the player. The player then fails just this timeline.
                decode(jobs, &mut answer)
            })?;
        Ok(Self {
            mail: Some(Mail { input, output }),
            wake,
            thread: Some(thread),
            active: false,
        })
    }

    /// A late packet gets less work.
    pub fn push(&mut self, packet: Packet, is_late: bool) -> Result<()> {
        if self.active {
            return Err(ErrorKind::InvalidInput.into());
        }
        self.mail
            .as_ref()
            .unwrap()
            .input
            .try_send((packet, is_late))
            .map_err(|_| ErrorKind::BrokenPipe)?;
        self.active = true;
        Ok(())
    }

    pub fn pending(&self) -> Option<BorrowedFd<'_>> {
        self.active.then(|| self.wake.as_fd())
    }

    pub fn take(&mut self) -> Result<Option<Answer>> {
        match self.wake.read(&mut [0]) {
            Ok(1) => {}
            Ok(_) => return Err(ErrorKind::UnexpectedEof.into()),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        }
        let item = self
            .mail
            .as_ref()
            .unwrap()
            .output
            .try_recv()
            .map_err(|_| ErrorKind::BrokenPipe)?;
        if matches!(item, Answer::Complete { .. }) {
            self.active = false;
        }
        Ok(Some(item))
    }

    pub fn finish(&mut self) -> Option<&'static str> {
        // Release a sender waiting to deliver a reordered picture, or a
        // receiver waiting for input, before joining. No abandoned decoder
        // or notification socket may survive a seek.
        drop(self.mail.take());
        self.thread.take()?.join().unwrap_or(Err("worker")).err()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.finish();
    }
}

fn decode(
    jobs: Receiver<(Packet, bool)>,
    answer: &mut impl FnMut(Answer) -> Result<()>,
) -> Outcome {
    let mut decoder = Decoder::open().map_err(|_| "open")?;
    while let Ok((packet, is_late)) = jobs.recv() {
        let at = Instant::now();
        decoder.hurry(is_late);
        decoder
            .push(packet.as_ref().map(|(bytes, pts)| (bytes.as_slice(), *pts)))
            .map_err(|_| if packet.is_some() { "packet" } else { "flush" })?;
        let mut time = at.elapsed();
        let end = packet.is_none();
        drop(packet);
        // A drain can produce several pictures. Waiting for the player
        // to empty the one-slot mailbox must not inflate decoder time.
        loop {
            let at = Instant::now();
            let next = decoder.take().map_err(|_| "picture")?;
            time = time.saturating_add(at.elapsed());
            let Some(frame) = next else { break };
            answer(Answer::Picture(frame)).map_err(|_| "mail")?;
        }
        answer(Answer::Complete { end, time }).map_err(|_| "mail")?;
        if end {
            break;
        }
    }
    Ok(())
}
