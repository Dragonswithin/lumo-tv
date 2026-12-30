// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether a program of Lumo still hears anybody.
//!
//! `parts` starts a program again when it ends. One that hangs does not end, so its thread also asks
//! it something now and then, at the socket that it has for all others. The programs do everything
//! in one loop, so one that answers there still does its work. What it says does not matter.
//!
//! Nothing here waits: `parts` waits for `Hearing::file` together with everything else. The kernel
//! lines up only so many connections for a program that takes none. `connect` does not wait for a
//! free place either, because the thread that has to end the program would then hang with it.
use lumo_line::server::socket;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// No program has such an order, so none does anything because of it. All say that.
const QUESTION: &[u8] = b"{\"order\":\"alive\"}\n";

/// How often a program is asked, and how long it can be silent.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub every: Duration,
    pub silence: Duration,
}

impl Pace {
    /// A person who misses the phone control looks for the reason for about a minute. `lumo-phone`
    /// waits up to five seconds for each order to another program, and it can have several of them
    /// at once. So a shorter silence says nothing.
    pub const USUAL: Self = Self {
        every: Duration::from_secs(30),
        silence: Duration::from_secs(60),
    };
}

/// The questions for one run of a program.
#[derive(Debug)]
pub struct Hearing {
    folder: PathBuf,
    pace: Pace,
    /// The question without an answer.
    asked: Option<UnixStream>,
    /// First unanswered question, including the time spent waiting for the socket to exist.
    deadline: Option<Instant>,
    /// The end of the time for the answer, or the time for the next question.
    until: Instant,
}

impl Hearing {
    /// `folder` is the one with the socket of the program, which starts now.
    pub fn new(folder: PathBuf, pace: Pace, now: Instant) -> Self {
        Self {
            folder,
            pace,
            asked: None,
            deadline: None,
            until: now + pace.every,
        }
    }

    /// Where the answer arrives.
    pub fn file(&self) -> Option<BorrowedFd<'_>> {
        self.asked.as_ref().map(AsFd::as_fd)
    }

    /// When `hangs` has something to do.
    pub fn next(&self) -> Instant {
        self.until
    }

    /// Read at most one buffer per wake. A peer that hangs up or trickles out an
    /// unfinished line has not answered. Only a line resets the original deadline.
    pub fn answered(&mut self, now: Instant) {
        let Some(stream) = self.asked.as_mut() else {
            return;
        };
        let mut bytes = [0; 512];
        match stream.read(&mut bytes) {
            Ok(n @ 1..) if bytes[..n].contains(&b'\n') => {
                self.asked = None;
                self.deadline = None;
                self.until = now + self.pace.every;
            }
            Ok(1..) => {}
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            _ => {
                self.asked = None;
                self.until = self.until.min(now + self.pace.every);
            }
        }
    }

    /// Missing, refused, busy and connected sockets share one allowance. Give
    /// the phone time to make its first certificate without waiting forever.
    pub fn hangs(&mut self, now: Instant) -> bool {
        if now < self.until {
            return false;
        }
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            return true;
        }
        let deadline = *self.deadline.get_or_insert(now + self.pace.silence);
        self.asked = self.ask().ok();
        self.until = if self.asked.is_some() {
            deadline
        } else {
            deadline.min(now + self.pace.every)
        };
        false
    }

    fn ask(&self) -> Result<UnixStream> {
        let mut stream = connect(&socket(&self.folder))?;
        stream.write_all(QUESTION)?;
        Ok(stream)
    }
}

/// Connect without a wait. The error is `WouldBlock` if the line of the program is full.
pub fn connect(path: &Path) -> Result<UnixStream> {
    // SAFETY: All zeros are a valid address without a name.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let name = path.as_os_str().as_bytes();
    // The zero at the end has to stay.
    if name.len() >= address.sun_path.len() {
        return Err(ErrorKind::InvalidInput.into());
    }
    for (place, byte) in address.sun_path.iter_mut().zip(name) {
        *place = *byte as libc::c_char;
    }
    let kind = libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    // SAFETY: This takes only numbers.
    let file = unsafe { libc::socket(libc::AF_UNIX, kind, 0) };
    if file < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: The kernel has just made this file, and nobody else has it.
    let file = unsafe { OwnedFd::from_raw_fd(file) };
    let size = size_of_val(&address) as libc::socklen_t;
    // SAFETY: The kernel reads `size` bytes of `address`, which is all of it.
    if unsafe { libc::connect(file.as_raw_fd(), (&raw const address).cast(), size) } < 0 {
        return Err(Error::last_os_error());
    }
    Ok(file.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::server::Server;
    use lumo_line::wait;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixListener;

    const PACE: Pace = Pace {
        every: Duration::from_secs(3),
        silence: Duration::from_secs(5),
    };

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    fn folder(name: &str) -> PathBuf {
        let name = format!("lumo-hearing-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn missing_refused_and_pending_sockets_share_a_deadline() {
        let folder = folder("absent");
        let start = Instant::now();
        let mut hearing = Hearing::new(folder.clone(), PACE, start);
        assert!(!hearing.hangs(after(start, 2)));
        assert!(!hearing.hangs(after(start, 3)));
        assert!(hearing.file().is_none());
        assert_eq!(hearing.next(), after(start, 6));
        // A stale socket left by an earlier version. A program that a test beside this one is
        // starting has a copy of it until its exec, so closing alone doesn't end it at once.
        let stale = UnixListener::bind(socket(&folder)).unwrap();
        // SAFETY: this only changes the state of our own open socket.
        assert_eq!(
            unsafe { libc::shutdown(stale.as_raw_fd(), libc::SHUT_RDWR) },
            0
        );
        drop(stale);
        assert!(!hearing.hangs(after(start, 6)));
        assert!(hearing.file().is_none());
        assert!(hearing.hangs(after(start, 8)));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_late_server_can_answer_then_gets_a_new_deadline() {
        let folder = folder("silent");
        let start = Instant::now();
        let mut hearing = Hearing::new(folder.clone(), PACE, start);
        assert!(!hearing.hangs(after(start, 3)));
        let mut server = Server::open(&folder).unwrap();
        assert!(!hearing.hangs(after(start, 6)));
        assert_eq!(hearing.next(), after(start, 8));
        let lines = server.news().lines;
        assert_eq!(lines, [(1, "{\"order\":\"alive\"}".into())]);
        server.say(1, "{\"failed\":\"\"}");
        let answer = [hearing.file().unwrap()];
        assert!(wait(&answer, Duration::from_secs(5)).unwrap()[0]);
        hearing.answered(after(start, 7));
        assert_eq!(hearing.next(), after(start, 10));
        assert!(!hearing.hangs(after(start, 9)));
        assert!(!hearing.hangs(after(start, 10)));
        assert!(!hearing.hangs(after(start, 14)));
        assert!(!wait(&[hearing.file().unwrap()], Duration::ZERO).unwrap()[0]);
        assert!(hearing.hangs(after(start, 15)));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn closing_or_sending_part_of_a_line_does_not_gain_more_time() {
        let folder = folder("closed");
        let listener = UnixListener::bind(socket(&folder)).unwrap();
        let start = Instant::now();
        let mut hearing = Hearing::new(folder.clone(), PACE, start);
        assert!(!hearing.hangs(after(start, 3)));
        drop(listener.accept().unwrap());
        hearing.answered(after(start, 4));
        assert!(hearing.file().is_none());
        assert!(!hearing.hangs(after(start, 7)));
        let mut peer = listener.accept().unwrap().0;
        peer.write_all(b"{").unwrap();
        hearing.answered(after(start, 7));
        assert!(hearing.file().is_some());
        assert!(hearing.hangs(after(start, 8)));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_full_line_holds_nobody_up_and_counts_as_silence() {
        let folder = folder("full");
        let listener = UnixListener::bind(socket(&folder)).unwrap();
        // SAFETY: This changes only how many connections can wait at the file of `listener`.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
        let mut line = Vec::new();
        let error = loop {
            match connect(&socket(&folder)) {
                Ok(stream) => line.push(stream),
                Err(error) => break error,
            }
        };
        assert_eq!(error.kind(), ErrorKind::WouldBlock);

        let start = Instant::now();
        let mut hearing = Hearing::new(folder.clone(), PACE, start);
        assert!(!hearing.hangs(after(start, 3)));
        assert!(hearing.file().is_none());
        assert_eq!(hearing.next(), after(start, 6));
        // It was only busy, so it gets the question now.
        for _ in &line {
            listener.accept().unwrap();
        }
        assert!(!hearing.hangs(after(start, 6)));
        assert!(hearing.file().is_some());
        let mut peer = listener.accept().unwrap().0;
        peer.write_all(b"{}\n").unwrap();
        hearing.answered(after(start, 7));
        // Here nobody takes anything out of the line for the whole time.
        while let Ok(stream) = connect(&socket(&folder)) {
            line.push(stream);
        }
        assert!(!hearing.hangs(after(start, 10)));
        assert!(!hearing.hangs(after(start, 13)));
        assert!(hearing.hangs(after(start, 15)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
