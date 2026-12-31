// SPDX-License-Identifier: GPL-2.0-or-later
//! What `lumo-streaming` does while the browser runs: it passes on the keys, tells the base when the
//! first picture is on the screen, and ends the visit.
//!
//! A visit of `lumo_line::streaming` ends politely when standard input ends or SIGTERM comes. The
//! browser then gets SIGTERM, or Cobalt the letter X, and a moment to write what a service keeps in it.
//! A browser that has
//! crashed, or that leaves a key unread for `STUCK`, ends the visit with an error. A trial from the
//! login ends after its time only, whether or not there is more input.
use crate::look::Look;
use crate::shared::screen::TAKE;
use std::fs::File;
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, ExitStatus};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The letters that are passed on.
const LETTERS: &[u8] = b"UDLROB";
/// How long one look for keys lasts, and so how late anything else is noticed.
const MOMENT: Duration = Duration::from_millis(100);
/// How long a key may wait in the pipe before the browser counts as hanging.
const STUCK: Duration = Duration::from_secs(10);
/// How long the browser has for its end. The base kills this program after 3 seconds.
const PATIENCE: Duration = Duration::from_secs(2);

static TOLD_TO_END: AtomicBool = AtomicBool::new(false);
/// The process that `pass_on` tells to end.
static BROWSER: AtomicI32 = AtomicI32::new(0);

extern "C" fn note(_: libc::c_int) {
    TOLD_TO_END.store(true, Relaxed);
}

extern "C" fn pass_on(signal: libc::c_int) {
    // SAFETY: one system call, which a signal handler may make.
    unsafe { libc::kill(BROWSER.load(Relaxed), signal) };
}

/// Notice SIGTERM instead of dying of it.
pub fn watch_for_the_end() {
    let handler: extern "C" fn(libc::c_int) = note;
    // SAFETY: the handler only writes one atomic value.
    unsafe { libc::signal(libc::SIGTERM, handler as libc::sighandler_t) };
}

/// In the first process of the browser's namespace, which gets no signal that it has no handler for:
/// give SIGTERM on to `browser`.
pub fn pass_the_end_to(browser: u32) {
    BROWSER.store(browser as i32, Relaxed);
    let handler: extern "C" fn(libc::c_int) = pass_on;
    // SAFETY: the handler makes one system call. `signal` restarts the `wait` that it interrupts.
    unsafe { libc::signal(libc::SIGTERM, handler as libc::sighandler_t) };
}

pub struct Visit {
    /// The writing end of the pipe for keys.
    pub keys: File,
    /// Whether the letter X among the keys asks the program to end. Otherwise SIGTERM does.
    pub ends_by_key: bool,
    /// The connection to the screen helper, which sends a byte with the first picture.
    pub screen: File,
    /// What somebody who cannot see the TV has asked for.
    pub look: Option<Look>,
    /// Of a trial: when it ends. A visit of the base has none.
    pub until: Option<Instant>,
}

/// Until the visit is over. An error if the browser ended badly or hangs.
pub fn run(mut visit: Visit, browser: &mut Child) -> Result<()> {
    let mut typing = true;
    let mut shown = false;
    let mut waiting = None;
    loop {
        if let Some(status) = browser.try_wait()? {
            return ended(status);
        }
        if TOLD_TO_END.load(Relaxed) || visit.until.is_some_and(|end| Instant::now() >= end) {
            break;
        }
        let [key, picture] = wait(typing, (!shown).then_some(&visit.screen))?;
        if key {
            typing = pass_keys(&mut visit.keys)?;
            if !typing && visit.until.is_none() {
                break;
            }
        }
        if picture {
            shown = true;
            if visit.screen.read(&mut [0])? == 1 && visit.until.is_none() {
                // What `lumo_line::web::Message::Below` is read from.
                std::io::stdout().write_all(b"LWS1")?;
                std::io::stdout().flush()?;
            }
        }
        if visit.look.as_mut().is_some_and(Look::is_asked) {
            visit.screen.write_all(&[TAKE])?;
        }
        waiting = still_waiting(waiting, unread(&visit.keys)?);
        if shown && waiting.is_some_and(|(_, since): (usize, Instant)| since.elapsed() > STUCK) {
            return Err(std::io::Error::other("the browser does not read its keys"));
        }
    }
    // The pipe can be full or gone, and then the signal has to do.
    let is_asked = visit.ends_by_key && visit.keys.write_all(b"X\x01").is_ok();
    if !is_asked {
        // SAFETY: the child has not been waited for, so its number is its own.
        unsafe { libc::kill(browser.id() as i32, libc::SIGTERM) };
    }
    let late = Instant::now() + PATIENCE;
    while browser.try_wait()?.is_none() && Instant::now() < late {
        sleep(MOMENT);
    }
    Ok(())
}

fn ended(status: ExitStatus) -> Result<()> {
    match status.success() {
        true => Ok(()),
        false => Err(std::io::Error::other(format!(
            "the browser ended: {status}"
        ))),
    }
}

/// How many bytes of keys are unread, and since when none of them has been taken.
fn still_waiting(before: Option<(usize, Instant)>, count: usize) -> Option<(usize, Instant)> {
    match before {
        _ if count == 0 => None,
        Some((earlier, since)) if count >= earlier => Some((count, since)),
        _ => Some((count, Instant::now())),
    }
}

fn unread(keys: &File) -> Result<usize> {
    let mut count: libc::c_int = 0;
    // SAFETY: the kernel writes one number.
    let result = unsafe { libc::ioctl(keys.as_raw_fd(), libc::FIONREAD as _, &raw mut count) };
    crate::cage::check(result)?;
    Ok(count as usize)
}

/// Wait a moment. Whether there is input for keys, and whether the screen helper has said something.
fn wait(typing: bool, screen: Option<&File>) -> Result<[bool; 2]> {
    // A negative number is left out of the wait.
    let numbers = [
        if typing { 0 } else { -1 },
        screen.map_or(-1, AsRawFd::as_raw_fd),
    ];
    let mut files = numbers.map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    // SAFETY: two entries are given.
    let ready = unsafe { libc::poll(files.as_mut_ptr(), 2, MOMENT.as_millis() as i32) };
    if ready < 0 && std::io::Error::last_os_error().kind() != ErrorKind::Interrupted {
        return Err(std::io::Error::last_os_error());
    }
    Ok(files.map(|file| ready > 0 && file.revents != 0))
}

/// Pass the letters that have come on to the browser. False when no more can come.
fn pass_keys(keys: &mut File) -> Result<bool> {
    let mut typed = [0; 64];
    // Not through `stdin()`, which would read ahead of what `poll` sees.
    // SAFETY: at most as many bytes are written as `typed` has.
    let count = unsafe { libc::read(0, typed.as_mut_ptr().cast(), typed.len()) };
    crate::cage::check(count as libc::c_int)?;
    let count = count as usize;
    for letter in typed[..count].iter().filter(|it| LETTERS.contains(it)) {
        keys.write_all(&[*letter, 1])?;
        keys.write_all(&[*letter, 0])?;
    }
    Ok(count > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_wait_from_the_last_time_that_one_was_taken() {
        let first = still_waiting(None, 2).unwrap();
        assert_eq!(still_waiting(Some(first), 4), Some((4, first.1)));
        sleep(Duration::from_millis(2));
        assert!(still_waiting(Some(first), 1).unwrap().1 > first.1);
        assert_eq!(still_waiting(Some(first), 0), None);
    }
}
