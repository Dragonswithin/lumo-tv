// SPDX-License-Identifier: GPL-2.0-or-later
//! Lets a large download reach the receiver's pages in a few large pieces.
//!
//! One thread of the receiver reads everything from the network. It hands on whatever has come, over a
//! pipe of 512 KB to the process of the page. The page takes what lies there and looks again as long as
//! more came meanwhile (`response_body_loader.cc` of Chromium 84). Google's page loads the next part of
//! a film ahead, and for each such piece it copies all that it already has of that part
//! (`segment_prefetch.js` of Shaka Player 4.15). This TV copies 330 MB a second into fresh memory, and
//! no loop is faster. Both threads are then about equally fast, so the page goes on looking and takes
//! hundreds of small pieces. A part of 7 MB costs more time for its copies than for its way over the
//! wire, and one of 40 MB may never get ready.
//!
//! So that thread rests for a moment after each `BURST`, before it reads on. The packets wait in the
//! kernel, which has room for 2 MB. The page finds nothing more and works on what it has. An answer
//! smaller than that never waits. The connection to the phone belongs to another thread.
//!
//! `naming` says which thread it is. The receiver names this library before the C library, so its calls
//! of `read` come here first, in each of its processes. For all other threads they only go on to the
//! kernel.
use std::cell::RefCell;
use std::ffi::{c_int, c_void};
use std::thread;
use std::time::{Duration, Instant};

/// The receiver's name for the thread that reads from the network.
const READER: &[u8] = b"NetworkService";

/// The bytes between two rests. The pipe can take them at once, so the page may have them all in one
/// piece.
const BURST: usize = 448 * 1024;
/// Long enough for the page to find an empty pipe. The thread needs about 10 ms for a burst, so this
/// still leaves 13 MB a second, and the wire of this TV brings 11.7. In a browser made as slow as the
/// TV, bursts of 256 to 512 KB with 15 to 40 ms were all alike, and these two the most even.
const REST: Duration = Duration::from_millis(25);
/// A burst that took longer than this, 6 Mbit/s, gives the page all the time it needs. It is long
/// because a page with a large part takes a while for each piece, and the thread waits for it.
const SLOW: Duration = Duration::from_millis(500);

/// What the thread has read since its last rest, and since when.
#[derive(Default)]
struct Flow {
    bytes: usize,
    since: Option<Instant>,
}

impl Flow {
    /// The thread is about to read. How long should it rest first?
    fn before(&mut self, now: Instant) -> Option<Duration> {
        let since = *self.since.get_or_insert(now);
        if self.bytes < BURST {
            return None;
        }
        *self = Flow::default();
        (now - since < SLOW).then_some(REST)
    }
}

thread_local! {
    /// Only the thread that reads from the network has one.
    static FLOW: RefCell<Option<Flow>> = const { RefCell::new(None) };
}

/// A thread has got this name. Called on the thread itself.
pub fn named(name: &[u8]) {
    let flow = (name == READER).then(Flow::default);
    FLOW.with(|place| *place.borrow_mut() = flow);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn read(file: c_int, to: *mut c_void, most: usize) -> isize {
    let rest = FLOW.with(|flow| flow.borrow_mut().as_mut()?.before(Instant::now()));
    if let Some(rest) = rest {
        thread::sleep(rest);
    }
    // SAFETY: the caller answers for its own question to the kernel.
    let count = unsafe { libc::syscall(libc::SYS_read, file, to, most) } as isize;
    if count > 0 {
        FLOW.with(|flow| {
            if let Some(flow) = flow.borrow_mut().as_mut() {
                flow.bytes += count as usize;
            }
        });
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    const MS: Duration = Duration::from_millis(1);
    /// What the wire of the TV brings in one millisecond.
    const WIRE: usize = 11_700;

    /// A download of `total` bytes with `rate` bytes in each millisecond. The thread reads 64 KB at most
    /// and needs a millisecond for it. How often it rested, and the time of all.
    fn download(total: usize, rate: usize) -> (u32, Duration) {
        let begin = Instant::now();
        let (mut now, mut flow) = (begin, Flow::default());
        let (mut rests, mut taken) = (0, 0);
        while taken < total {
            if let Some(rest) = flow.before(now) {
                rests += 1;
                now += rest;
            }
            now += MS;
            let come = total.min((now - begin).as_millis() as usize * rate);
            let some = (come - taken).min(64 << 10);
            flow.bytes += some;
            taken += some;
        }
        (rests, now - begin)
    }

    #[test]
    fn a_large_part_comes_in_bursts_and_no_later() {
        let (rests, time) = download(8_000_000, WIRE);
        let most = 8_000_000 / BURST as u32;
        assert!(rests <= most && rests + 4 > most, "{rests}");
        assert!(time <= Duration::from_millis(8_000_000 / WIRE as u64) + REST + 2 * MS);
    }

    #[test]
    fn a_small_answer_and_a_slow_download_never_wait() {
        assert_eq!(download(BURST, WIRE).0, 0);
        assert_eq!(download(4_000_000, 700).0, 0);
    }

    #[test]
    fn a_page_that_is_late_gets_its_rest_too() {
        let begin = Instant::now();
        let mut flow = Flow::default();
        assert_eq!(flow.before(begin), None);
        flow.bytes = BURST;
        // The pipe was full, and the page has emptied it only now.
        assert_eq!(flow.before(begin + 300 * MS), Some(REST));
        assert_eq!(flow.before(begin + 320 * MS), None);
    }

    #[test]
    fn the_end_of_an_answer_does_not_delay_the_next_one() {
        let begin = Instant::now();
        let mut flow = Flow::default();
        flow.before(begin);
        flow.bytes = BURST;
        assert_eq!(flow.before(begin + 1000 * MS), None);
        assert_eq!(flow.bytes, 0);
    }

    /// How long one `read` of 100 bytes takes on a thread of this name that has had a burst.
    fn time(name: &'static [u8]) -> Duration {
        let run = move || {
            named(name);
            let (mut far, near) = UnixStream::pair().unwrap();
            far.write_all(&[7; 200]).unwrap();
            let mut place = [0_u8; 100];
            // SAFETY: the kernel writes into the place of this function only.
            let mut once = || unsafe { read(near.as_raw_fd(), place.as_mut_ptr().cast(), 100) };
            assert_eq!(once(), 100);
            FLOW.with(|flow| {
                if let Some(flow) = flow.borrow_mut().as_mut() {
                    assert_eq!(flow.bytes, 100);
                    flow.bytes = BURST;
                }
            });
            let before = Instant::now();
            assert_eq!(once(), 100);
            let time = before.elapsed();
            assert_eq!(place, [7; 100]);
            time
        };
        thread::spawn(run).join().unwrap()
    }

    #[test]
    fn only_the_reader_of_the_network_rests() {
        assert!(time(READER) >= REST);
        assert!(time(b"Chrome_IOThread") < REST);
    }

    #[test]
    fn an_error_of_the_kernel_comes_back() {
        // SAFETY: there is no such file, so the kernel writes nothing.
        let answer = unsafe { read(-1, std::ptr::null_mut(), 0) };
        assert_eq!(answer, -1);
        let error = std::io::Error::last_os_error().raw_os_error();
        assert_eq!(error, Some(libc::EBADF));
    }
}
