// SPDX-License-Identifier: GPL-2.0-or-later
//! The worker reads its own calibration pixels, then closes the read-only
//! file. The verified renderer owns EGL. Only the TV loop can switch layers.
use super::{Controls, Draw, Job, Release, Report, Wake};
use lumo_line::graphics::Slot;
use lumo_line::web::{AppControls, Bounds, Frame, HEIGHT, PROGRAM, PictureFormat, WIDTH};
use std::fs::File;
use std::io::{self, Error, IoSlice, Read, Result, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

pub(crate) mod panel;
#[cfg(test)]
mod tests;

const LIMIT: Duration = Duration::from_millis(950);
// The first swap also waits for the previous producer's lock (up to
// 300 ms) and a cold EGL start. Stay below the TV's 2 s job deadline.
const FIRST: Duration = Duration::from_millis(1500);
const FULL: Bounds = (0, 0, WIDTH, HEIGHT);
const EMPTY: Bounds = (0, 0, 0, 0);
const ONE: i32 = 65536;

struct Output {
    reports: SyncSender<Report>,
    wake: Wake,
}

impl Output {
    fn send(&self, report: Report) -> Result<()> {
        self.reports
            .send(report)
            .map_err(|_| Error::other("TV closed"))?;
        (self.wake)();
        Ok(())
    }
}

/// The session owns the only long-lived strong reference. The worker
/// borrows it just to publish both shutdown handles before spawning.
/// Dropping the session interrupts even a blocked upload or first flip.
#[derive(Default)]
pub(super) struct Interrupt(OnceLock<[UnixStream; 2]>);

impl Interrupt {
    fn arm(session: &Weak<Self>, wire: &UnixStream, flips: &UnixStream) -> Result<()> {
        let pipes = [wire.try_clone()?, flips.try_clone()?];
        session
            .upgrade()
            .ok_or_else(|| Error::other("TV closed"))?
            .0
            .set(pipes)
            .map_err(|_| Error::other("graphics sockets already set"))
    }

    fn stop(&self) {
        if let Some(pipes) = self.0.get() {
            for pipe in pipes {
                let _ = pipe.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Drop for Interrupt {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(super) fn run(
    input: Receiver<Job>,
    reports: SyncSender<Report>,
    wake: Wake,
    interrupt: Weak<Interrupt>,
    turns: bool,
) -> Result<()> {
    let output = Output { reports, wake };
    launch(interrupt, |wire, flips| {
        serve(wire, flips, input, output, turns)
    })
}

fn launch(
    interrupt: Weak<Interrupt>,
    service: impl FnOnce(&mut UnixStream, &mut Flips) -> Result<()>,
) -> Result<()> {
    if !lumo_line::graphics::board_matches() {
        return Err(Error::other("unexpected display layout"));
    }
    // The window never receives this descriptor. The only reads are
    // four fixed pixel positions in each of its own completed buffers.
    let screen = File::open(crate::layer::DEVICE)?;
    let (mut wire, socket) = UnixStream::pair()?;
    let (flips, adapter) = UnixStream::pair()?;
    wire.set_read_timeout(Some(LIMIT))?;
    wire.set_write_timeout(Some(LIMIT))?;
    flips.set_read_timeout(Some(FIRST))?;
    flips.set_write_timeout(Some(LIMIT))?;
    let mut command = Command::new(PROGRAM);
    command
        .arg("render")
        .env_clear()
        .current_dir("/")
        .stdin(OwnedFd::from(socket))
        .stdout(OwnedFd::from(adapter))
        .stderr(Stdio::null());
    let parent = std::process::id();
    // SAFETY: only integer arguments to async-signal-safe system calls.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) < 0
                || libc::getppid() as u32 != parent
            {
                return Err(Error::from_raw_os_error(libc::EPIPE));
            }
            Ok(())
        });
    }
    Interrupt::arm(&interrupt, &wire, &flips)?;
    let mut child = command.spawn()?;
    drop(command);
    let mut flips = Flips {
        socket: flips,
        previous: None,
    };
    let result = flips
        .qualify(&mut wire, |offset| {
            let mut bgra = [0; 4];
            screen.read_exact_at(&mut bgra, offset)?;
            Ok(u32::from_le_bytes(bgra))
        })
        .and_then(|()| {
            drop(screen);
            service(&mut wire, &mut flips)
        });
    // On renderer failure the TV may still own the shutdown handles.
    // Always signal EOF before the grace period, even in that case.
    if let Some(session) = interrupt.upgrade() {
        session.stop();
    }
    drop(flips);
    drop(wire);
    // Give EGL a bounded opportunity to release its own resources on
    // ordinary EOF. A dead worker must not retain the producer lock.
    for _ in 0..25 {
        if child.try_wait()?.is_some() {
            return result;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // SAFETY: our own unreaped child. The supervisor must retain both
    // leases until it has killed and reaped the EGL process. This wait
    // is on the detached worker, never the TV event loop.
    unsafe {
        libc::kill(child.id() as i32, libc::SIGTERM);
    }
    child.wait()?;
    result
}

fn byte(wire: &mut UnixStream) -> Result<u8> {
    let mut data = [0];
    wire.read_exact(&mut data)?;
    Ok(data[0])
}

fn expect(wire: &mut UnixStream, value: u8) -> Result<()> {
    match byte(wire)? {
        got if value == got => Ok(()),
        _ => Err(Error::other("unexpected graphics reply")),
    }
}

fn header(op: i32, (x, y, w, h): Bounds, (a, b): (i32, i32)) -> [u8; 32] {
    let mut data = [0; 32];
    data[..4].copy_from_slice(b"LGP1");
    let words = [op, x as i32, y as i32, w as i32, h as i32, a, b];
    for (dest, n) in data[4..].as_chunks_mut::<4>().0.iter_mut().zip(words) {
        dest.copy_from_slice(&n.to_le_bytes());
    }
    data
}

fn upload(
    wire: &mut UnixStream,
    frame: &Frame,
    op: i32,
    area: Bounds,
    delta: (i32, i32),
) -> Result<()> {
    let (x, y, w, h) = area;
    wire.write_all(&header(op, area, delta))?;
    // The target is little-endian. Gather the rows directly from the
    // retained page, without a second full-screen staging allocation.
    let mut batch = [IoSlice::new(&[]); 64];
    for first in (y..y + h).step_by(batch.len()) {
        let count = (y + h - first).min(batch.len());
        let mut rows = &mut batch[..count];
        for (i, dest) in rows.iter_mut().enumerate() {
            let row = frame.row(x, first + i, w);
            // SAFETY: all bytes in the borrowed u32 row are initialized,
            // immutable and live for the duration of this send.
            *dest = IoSlice::new(unsafe {
                std::slice::from_raw_parts(row.as_ptr().cast::<u8>(), w * 4)
            });
        }
        while !rows.is_empty() {
            match wire.write_vectored(rows) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => IoSlice::advance_slices(&mut rows, n),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }
    expect(wire, b'K')
}

// Compare only with the page actually staged in the renderer. A skipped
// paint can make damage_since cover the screen. Small focus changes cost
// less to send directly, so start comparing at one MiB of page pixels.
fn page_patch(previous: Option<&Frame>, target: &Frame, area: Bounds) -> Option<Bounds> {
    let (x, y, w, h) = area;
    let Some(previous) = previous.filter(|_| w * h * size_of::<u32>() >= 1 << 20) else {
        return Some(area);
    };
    let same = |row| {
        let a = previous.row(x, row, w);
        let b = target.row(x, row, w);
        std::ptr::eq(a, b) || a == b
    };
    let top = (y..y + h).find(|&row| !same(row))?;
    let bottom = (top + 1..y + h).rfind(|&row| !same(row)).unwrap_or(top) + 1;

    // Compare only the margins still eligible for removal. Once both
    // horizontal edges have changed, all remaining rows are covered.
    let (mut left, mut right) = (w, 0);
    for row in top..bottom {
        let a = previous.row(x, row, w);
        let b = target.row(x, row, w);
        if std::ptr::eq(a, b) {
            continue;
        }
        if a[..left] != b[..left] {
            left = (0..left).find(|&i| a[i] != b[i]).unwrap_or(left);
        }
        if a[right..] != b[right..] {
            right = (right..w).rfind(|&i| a[i] != b[i]).map_or(right, |i| i + 1);
        }
        if left == 0 && right == w {
            break;
        }
    }
    Some((x + left, top, right - left, bottom - top))
}

/// Difference of two bounded rectangles. For example, a movie title
/// outside the scrolling shelf may have changed in the same paint.
fn outside((x, y, w, h): Bounds, (l, t, cw, ch): Bounds) -> Vec<Bounds> {
    let (left, top) = (l.max(x), t.max(y));
    let (right, bottom) = ((l + cw).min(x + w), (t + ch).min(y + h));
    if left >= right || top >= bottom {
        return vec![(x, y, w, h)];
    }
    [
        (x, y, w, top - y),
        (x, bottom, w, y + h - bottom),
        (x, top, left - x, bottom - top),
        (right, top, x + w - right, bottom - top),
    ]
    .into_iter()
    .filter(|&(_, _, w, h)| w > 0 && h > 0)
    .collect()
}

struct Flips {
    socket: UnixStream,
    previous: Option<Slot>,
}

impl Flips {
    fn next(&mut self) -> Result<Slot> {
        let slot = Slot::new(byte(&mut self.socket)?)
            .filter(|slot| self.previous.is_none_or(|previous| slot.follows(previous)))
            .ok_or_else(|| Error::other("invalid graphics buffer sequence"))?;
        self.previous = Some(slot);
        Ok(slot)
    }

    fn qualify(
        &mut self,
        wire: &mut UnixStream,
        mut pixel: impl FnMut(u64) -> Result<u32>,
    ) -> Result<()> {
        let colors = [0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff];
        for pass in 0..4 {
            let slot = self.next()?;
            if pass == 0 {
                self.socket.set_read_timeout(Some(LIMIT))?;
            }
            for i in 0..4 {
                let x = [WIDTH / 4, WIDTH * 3 / 4][i % 2];
                let y = [HEIGHT / 4, HEIGHT * 3 / 4][i / 2];
                let offset = u64::from(slot.offset()) + ((y * WIDTH + x) * 4) as u64;
                if pixel(offset)? != colors[(pass + i) % 4] {
                    return Err(Error::other("unexpected window pixels"));
                }
            }
            self.socket.write_all(&[0])?;
            // The Flip callback and EGL drawing thread can run independently.
            // Authorize either to proceed only after the slot passed inspection.
            wire.write_all(b"Q")?;
        }
        Ok(())
    }
}

fn present(
    wire: &mut UnixStream,
    flips: &mut Flips,
    output: &Output,
    last: bool,
    timing: Option<(Instant, Option<Duration>)>,
) -> Result<Release> {
    let slot = flips.next()?;
    let (reply, receipt) = sync_channel(1);
    let timing = timing.map(|(start, upload)| {
        let ready = Instant::now();
        Draw {
            upload,
            draw: ready.duration_since(start),
            ready,
        }
    });
    output.send(Report::Offer(slot, last, reply, timing))?;
    let release = receipt
        .recv_timeout(LIMIT)
        .map_err(|_| Error::other("no presentation"))?;
    // The byte permits the next buffer. The TV counts a presentation
    // only after its own successful layer exchange.
    flips.socket.write_all(&[0])?;
    expect(wire, b'K')?;
    Ok(release)
}

fn progress(elapsed: Duration) -> i32 {
    // A short ease-out. Advance by time, so busy frames are dropped
    // instead of extending the animation behind the next key.
    let t = elapsed.as_millis().min(150) as i32;
    ONE - (150 - t).pow(2) * ONE / (150 * 150)
}

/// With no pending replies, a hangup or unexpected input means the
/// protocol is over. Reap the process even if the image is paused.
fn connected(wire: &UnixStream, flips: &Flips) -> Result<()> {
    let mut fds = [wire, &flips.socket].map(|socket| libc::pollfd {
        fd: socket.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    });
    // SAFETY: both descriptors and the complete array remain live.
    match unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 0) } {
        0 => Ok(()),
        -1 if Error::last_os_error().kind() == io::ErrorKind::Interrupted => Ok(()),
        _ => Err(Error::other("renderer connection lost")),
    }
}

fn overlays(wire: &mut UnixStream, previous: &Controls, next: &Controls) -> Result<()> {
    for (i, picture) in next.0.iter().enumerate() {
        if next.same(previous, i) {
            continue;
        }
        let area = picture.as_ref().map_or(EMPTY, |p| p.area);
        wire.write_all(&header(10, area, (i as i32, 0)))?;
        if let Some(p) = picture {
            write_pixels(wire, &p.pixels)?;
        }
        expect(wire, b'K')?;
    }
    Ok(())
}

fn write_pixels(wire: &mut UnixStream, pixels: &[u32]) -> Result<()> {
    // SAFETY: the slice holds initialized, immutable native BGRA words
    // for the duration of this write on little-endian ARM.
    let data = unsafe {
        std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), std::mem::size_of_val(pixels))
    };
    wire.write_all(data)
}

// The app can only replace its own bands. They are staged separately
// from the two trusted TV overlays and never trigger a flip by themselves.
fn app_controls(
    wire: &mut UnixStream,
    staged: &mut Option<Weak<AppControls>>,
    next: Option<&Arc<AppControls>>,
) -> Result<()> {
    let id = next.map(Arc::downgrade);
    match (&*staged, &id) {
        (None, None) => return Ok(()),
        (Some(a), Some(b)) if a.ptr_eq(b) => return Ok(()),
        _ => {}
    }
    let heights = next.map_or((0, 0), |p| (i32::from(p.top), i32::from(p.bottom)));
    let op = if next.is_some_and(|p| p.spans) {
        13
    } else {
        12
    };
    wire.write_all(&header(op, EMPTY, heights))?;
    if let Some(bands) = next {
        wire.write_all(&bands.payload)?;
    }
    expect(wire, b'K')?;
    *staged = id;
    Ok(())
}

fn serve(
    wire: &mut UnixStream,
    flips: &mut Flips,
    input: Receiver<Job>,
    output: Output,
    turns: bool,
) -> Result<()> {
    expect(wire, b'R')?;
    if turns {
        // Take away a control that is not there. A program that knows only the two of web apps ends
        // at this, before it could get a picture that it does not understand.
        wire.write_all(&header(10, EMPTY, (2, 0)))?;
        expect(wire, b'K')?;
        output.send(Report::Turns)?;
    }
    let mut page: Option<Frame> = None;
    // Track staged textures even if the TV declines a flip. Weak
    // identities let the old CPU-side planes and bands go immediately.
    let mut movie = Weak::new();
    let mut app = None;
    let mut controls = Controls::default();
    loop {
        let job = match input.recv_timeout(Duration::from_millis(250)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                connected(wire, flips)?;
                continue;
            }
        };
        if job.cancelled() && !job.presents() {
            // Only session teardown can cancel a texture-only upload.
            break;
        }
        let frame = &job.target;
        let changed = page.as_ref().map_or(FULL, |p| frame.damage_since(p));
        if let Some(video) = frame.video() {
            if !job.cancelled() {
                overlays(wire, &controls, &job.controls)?;
                controls = job.controls;
                app_controls(wire, &mut app, frame.app_controls())?;
                let sample = Arc::downgrade(video);
                let plain = frame.plain();
                let mut timing = plain.map(|_| (Instant::now(), None));
                if movie.ptr_eq(&sample) {
                    wire.write_all(&header(11, EMPTY, (0, 0)))?;
                } else {
                    let op = match video.format {
                        PictureFormat::Limited601 => 6,
                        PictureFormat::Limited709 => 7,
                        PictureFormat::Full601 => 8,
                        PictureFormat::Full709 => 9,
                    };
                    let size = (video.width as i32, video.height as i32);
                    // Commands 16 to 31 are the same four kinds of color, once
                    // for each quarter turn. Web apps and Cast cannot ask for them.
                    let (op, area) = match plain {
                        Some((area, angle)) => (16 + 4 * i32::from(angle / 90) + (op - 6), area),
                        None => (op, video.fit()),
                    };
                    wire.write_all(&header(op, area, size))?;
                    wire.write_all(&video.planes)?;
                    if let Some((start, _)) = timing {
                        // Texture uploads returned. Swap can now proceed
                        // asynchronously on the separate flip socket.
                        expect(wire, b'U')?;
                        let draw = Instant::now();
                        timing = Some((draw, Some(draw.duration_since(start))));
                    }
                    movie = sample;
                }
                if present(wire, flips, &output, true, timing)? == Release::Advance {
                    // The TV already replaced its busy job. A Done for
                    // the previous sample would retire the new one.
                    continue;
                }
            }
        } else {
            // Closing a movie can restore the unchanged retained page
            // without sending any page upload to reset renderer state.
            app_controls(wire, &mut app, None)?;
            movie = Weak::new();
            if controls != Controls::default() {
                let clear = Controls::default();
                overlays(wire, &controls, &clear)?;
                controls = clear;
            }
            if let Some(m) = job.motion {
                for part in outside(changed, m.area) {
                    if let Some(area) = page_patch(page.as_ref(), frame, part) {
                        upload(wire, frame, 1, area, (0, 0))?;
                    }
                }
                let op = if m.delta == (0, 0) { 3 } else { 2 };
                upload(wire, frame, op, m.area, m.delta)?;
                let refresh = Duration::from_micros(16_683);
                let mut earliest = Duration::ZERO;
                while !job.cancelled() {
                    // Count the upload in the budget. A speculative draw
                    // can only reach the panel after the preceding one,
                    // even when its flip hasn't finished waiting for sync.
                    let at = (job.start.elapsed() + refresh).max(earliest);
                    let p = progress(at);
                    wire.write_all(&header(4, EMPTY, (p, 0)))?;
                    match present(wire, flips, &output, p == ONE, None)? {
                        Release::Advance => {
                            return Err(Error::other("cannot advance a transition"));
                        }
                        Release::Step if p != ONE => earliest = at + refresh,
                        Release::Shown if p != ONE => earliest = Duration::ZERO,
                        _ => break,
                    }
                }
                wire.write_all(&header(5, EMPTY, (0, 0)))?;
                expect(wire, b'K')?;
            } else if !page.as_ref().is_some_and(|p| frame.same_page(p))
                && let Some(area) = page_patch(page.as_ref(), frame, changed)
            {
                upload(wire, frame, 1, area, (0, 0))?;
            }
            page = Some(job.target);
        }
        output.send(Report::Done)?;
    }
    Ok(())
}

#[cfg(test)]
mod startup {
    use super::*;
    use crate::graphics::Session;
    use std::sync::Arc;

    #[test]
    fn closing_before_registration_prevents_a_launch() {
        let (session, _, _) = Session::pair();
        let interrupted = Arc::downgrade(&session.interrupt);
        drop(session);
        let (wire, flips) = UnixStream::pair().unwrap();
        assert!(Interrupt::arm(&interrupted, &wire, &flips).is_err());
    }

    #[test]
    fn either_end_of_a_visit_interrupts_both_socket_waits() {
        for worker_error in [false, true] {
            let (session, _, _) = Session::pair();
            let (wire, mut peer) = UnixStream::pair().unwrap();
            let (flips, mut adapter) = UnixStream::pair().unwrap();
            let interrupted = Arc::downgrade(&session.interrupt);
            Interrupt::arm(&interrupted, &wire, &flips).unwrap();
            assert!(Interrupt::arm(&interrupted, &wire, &flips).is_err());
            let waiting = [wire, flips].map(|mut socket| {
                socket.set_read_timeout(Some(FIRST)).unwrap();
                std::thread::spawn(move || {
                    // A mere timeout returns WouldBlock. Shutdown gives
                    // EOF and prevents a late write to the old renderer.
                    assert_eq!(
                        byte(&mut socket).unwrap_err().kind(),
                        io::ErrorKind::UnexpectedEof
                    );
                    assert!(socket.write_all(b"K").is_err());
                })
            });
            if worker_error {
                session.interrupt.stop();
            } else {
                drop(session);
            }
            for wait in waiting {
                wait.join().unwrap();
            }
            for socket in [&mut peer, &mut adapter] {
                socket.set_nonblocking(true).unwrap();
                assert_eq!(socket.read(&mut [0]).unwrap(), 0);
            }
        }
    }

    #[test]
    fn isolated_calibration_pixels_detect_a_wrong_pitch() {
        // A stride of 2160 maps the same columns to rows 240 and 720.
        // The original solid quadrants gave all the expected colors.
        for pitch in [WIDTH - 1, WIDTH, WIDTH + 1, 2160] {
            let (mut adapter, socket) = UnixStream::pair().unwrap();
            let (mut wire, _drawer) = UnixStream::pair().unwrap();
            socket.set_read_timeout(Some(FIRST)).unwrap();
            adapter.write_all(&[0, 1, 2, 0]).unwrap();
            let mut flips = Flips {
                socket,
                previous: None,
            };
            let mut samples = 0;
            let result = flips.qualify(&mut wire, |at| {
                let pass = samples / 4;
                samples += 1;
                let base = Slot::new((pass % 3) as u8).unwrap().offset();
                let i = (at as usize - base as usize) / 4;
                let markers = [(480, 270), (1440, 270), (480, 810), (1440, 810)];
                let color = markers.iter().position(|&p| p == (i % pitch, i / pitch));
                Ok(color.map_or(0xff000000, |n| {
                    [0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff][(pass + n) % 4]
                }))
            });
            assert_eq!(result.is_ok(), pitch == WIDTH);
            assert_eq!(samples, if pitch == WIDTH { 16 } else { 1 });
            // Socket deadlines can be rounded up to a kernel tick.
            let timeout = flips.socket.read_timeout().unwrap().unwrap();
            assert!((LIMIT..FIRST).contains(&timeout));
        }
    }
}
