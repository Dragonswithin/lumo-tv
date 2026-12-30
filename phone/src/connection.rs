// SPDX-License-Identifier: GPL-2.0-or-later
//! The connection with one phone: encryption, one request after the other, and how long
//! each step may take.
//!
//! Phones keep a connection open and use it again, because a new one takes much longer.
//! A request is taken only after the answer to the one before has left. So a phone that
//! does not read its answers cannot fill the memory, and keys stay in their order.
//!
//! Nothing here waits. `go_on` does what is possible at once, and `server` calls it again
//! when there is more to read or to write.
use crate::bluetooth::Counts;
use crate::http::{self, Request, Unclear};
use crate::reply::{Delivery, Pending, Refusal, Reply};
use rustls::{ServerConfig, ServerConnection};
use std::io::{Error, ErrorKind, Read, Result, Write, sink};
use std::net::TcpStream;
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// For each step but the rest between two requests.
const PATIENCE: Duration = Duration::from_secs(10);
/// Android keeps a connection for five minutes. If the TV ended it first, a key could be
/// on its way at that moment and get lost.
const REST: Duration = Duration::from_secs(360);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Agreeing on the encryption.
    Greeting,
    /// Between two requests.
    Rest,
    /// A part of a request has arrived.
    Request,
    /// A part of the answer has not left yet.
    Answer,
}

pub struct Connection<S = TcpStream> {
    stream: S,
    tls: ServerConnection,
    /// What has arrived and is not used yet.
    input: Vec<u8>,
    /// Keep HTTP order on this connection while others can still send keys.
    waiting: Option<(Request, Pending)>,
    /// Whether the phone will not send any more.
    has_left: bool,
    /// Whether the connection ends as soon as everything is sent.
    last: bool,
    step: Step,
    since: Instant,
}

impl Connection {
    pub fn new(stream: TcpStream, config: Arc<ServerConfig>, now: Instant) -> Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        Self::with_stream(stream, config, now)
    }
}

impl<S: Read + Write + AsFd> Connection<S> {
    pub(crate) fn with_stream(stream: S, config: Arc<ServerConfig>, now: Instant) -> Result<Self> {
        let mut tls = ServerConnection::new(config).map_err(Error::other)?;
        // The size of an answer is the only limit for what waits to be sent.
        tls.set_buffer_limit(None);
        Ok(Self {
            stream,
            tls,
            input: Vec::new(),
            waiting: None,
            has_left: false,
            last: false,
            step: Step::Greeting,
            since: now,
        })
    }

    /// The file to wait for, and whether it is for writing.
    pub fn file(&self) -> (BorrowedFd<'_>, bool) {
        (self.stream.as_fd(), self.tls.wants_write())
    }

    /// When the phone has had enough time.
    pub fn deadline(&self) -> Instant {
        self.since + if self.is_resting() { REST } else { PATIENCE }
    }

    pub(crate) fn next(&self) -> Instant {
        self.waiting.as_ref().map_or(self.deadline(), |(_, wait)| {
            self.deadline().min(wait.next())
        })
    }

    pub fn is_resting(&self) -> bool {
        self.step == Step::Rest
    }

    /// When the present step has begun.
    pub fn since(&self) -> Instant {
        self.since
    }

    /// Read, answer and write as far as possible. After an error the connection is over.
    /// `answer` can also ask how the two ends have agreed on their encryption.
    pub(crate) fn go_on(
        &mut self,
        now: Instant,
        mut radio: Option<&mut Counts>,
        answer: &mut impl FnMut(&Request, Option<Pending>, &ServerConnection) -> Delivery,
    ) -> Result<()> {
        let mut has_answered = false;
        self.receive()?;
        while self.send(radio.as_deref_mut()) {
            if self.last {
                return Err(ErrorKind::ConnectionAborted.into());
            }
            let (request, pending) = if let Some((request, wait)) = self.waiting.take() {
                if self.has_left {
                    return Err(ErrorKind::ConnectionAborted.into());
                }
                if wait.next() > now {
                    self.waiting = Some((request, wait));
                    break;
                }
                (request, Some(wait))
            } else {
                let next = http::take(&mut self.input);
                if !matches!(next, Ok(None))
                    && let Some(counts) = radio.as_deref_mut()
                {
                    counts.start();
                }
                match next {
                    Ok(None) if self.has_left => return Err(ErrorKind::UnexpectedEof.into()),
                    Ok(None) => break,
                    Ok(Some(request)) => (request, None),
                    Err(Unclear(code)) => {
                        self.last = true;
                        self.say(
                            &Reply::bare(code, Refusal::INVALID_PARAMETER),
                            radio.as_deref_mut(),
                        )?;
                        continue;
                    }
                }
            };
            match answer(&request, pending, &self.tls) {
                Delivery::Now(reply) => {
                    self.last = request.last;
                    self.say(&reply, radio.as_deref_mut())?;
                }
                #[cfg(feature = "bluetooth-setup")]
                Delivery::Last(reply) => {
                    self.last = true;
                    self.say(&reply, radio.as_deref_mut())?;
                }
                Delivery::Later(wait) => {
                    self.waiting = Some((request, wait));
                    break;
                }
            }
            has_answered = true;
        }
        let step = if self.tls.is_handshaking() {
            Step::Greeting
        } else if self.tls.wants_write() {
            Step::Answer
        } else if self.input.is_empty() && self.waiting.is_none() {
            Step::Rest
        } else {
            Step::Request
        };
        if step != self.step || has_answered {
            (self.step, self.since) = (step, now);
        }
        Ok(())
    }

    /// Take in what has arrived, up to the size of one request.
    fn receive(&mut self) -> Result<()> {
        let has_room = |input: &Vec<u8>| input.len() <= http::LONGEST;
        while !self.has_left && !self.tls.wants_write() && has_room(&self.input) {
            match self.tls.read_tls(&mut self.stream) {
                Ok(0) => self.has_left = true,
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                // The phone has broken off. What it said before that counts all the same.
                Err(_) => self.has_left = true,
            }
            let state = match self.tls.process_new_packets() {
                Ok(state) => state,
                Err(why) => {
                    // The phone hears what was wrong, if that is possible at once.
                    self.send(None);
                    return Err(Error::other(why));
                }
            };
            self.has_left |= state.peer_has_closed();
            let length = state.plaintext_bytes_to_read() as u64;
            self.tls
                .reader()
                .take(length)
                .read_to_end(&mut self.input)?;
        }
        Ok(())
    }

    fn say(&mut self, reply: &Reply, radio: Option<&mut Counts>) -> Result<()> {
        let answer = match radio {
            Some(counts) => counts.answer(reply, self.last),
            None => http::answer(reply.code, &reply.body, self.last),
        };
        self.tls.writer().write_all(&answer)?;
        if self.last {
            self.tls.send_close_notify();
        }
        Ok(())
    }

    /// Send what waits. The answer is whether nothing waits any more.
    fn send(&mut self, mut radio: Option<&mut Counts>) -> bool {
        while self.tls.wants_write() {
            match self.tls.write_tls(&mut self.stream) {
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return false,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                // Nobody hears it any more. The connection is over once everything that
                // the phone has said is read.
                Err(_) => {
                    if let Some(counts) = radio.take() {
                        counts.flushed(false);
                    }
                    drop(self.tls.write_tls(&mut sink()));
                }
            }
        }
        if let Some(counts) = radio {
            counts.flushed(true);
        }
        true
    }
}
