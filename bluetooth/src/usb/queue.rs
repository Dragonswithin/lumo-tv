// SPDX-License-Identifier: GPL-2.0-or-later
//! Linux usbfs gives both endpoints one list of completions. This thread
//! alone owns their storage, submits each read again before handing the
//! bytes to the host, and cancels and reaps both pipes before returning.
use super::{Reader, USB, checked};
#[path = "pipe.rs"]
mod pipe;
use lumo_bluetooth::{diagnostics, wire::Inbox};
use lumo_line::radio::end::Reason;
use pipe::Pipe;
use std::cell::UnsafeCell;
use std::fs::File;
use std::io::{self, Error, ErrorKind, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::ptr;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const EVENTS: usize = 16;
const COUNT: usize = EVENTS + 4;
const MAX: usize = 512;

// Linux UAPI usbdevice_fs.h, non-isochronous requests. The pointer
// returned by REAPURBNDELAY points to the request, not its data.
#[repr(C)]
struct Urb {
    kind: u8,
    endpoint: u8,
    status: i32,
    flags: u32,
    buffer: *mut u8,
    length: i32,
    actual: i32,
    frame: i32,
    packets: i32,
    errors: i32,
    signal: u32,
    context: *mut (),
}
pub(crate) const SUBMIT: u32 = libc::_IOR::<Urb>(USB, 10) as u32;
pub(crate) const DISCARD: u32 = libc::_IO(USB, 11) as u32;
pub(crate) const REAP: u32 = libc::_IOW::<*mut Urb>(USB, 13) as u32;
#[cfg(target_arch = "arm")]
const _: () = {
    assert!(std::mem::size_of::<Urb>() == 44);
    assert!(std::mem::offset_of!(Urb, buffer) == 12);
    assert!(std::mem::offset_of!(Urb, actual) == 20);
    assert!(SUBMIT == 0x802c550a && DISCARD == 0x550b && REAP == 0x4004550d);
};

struct Slot {
    urb: UnsafeCell<Urb>,
    data: UnsafeCell<[u8; MAX]>,
    limit: i32,
    pending: bool,
    order: u64,
}

impl Slot {
    fn new(events: bool, event_bytes: usize) -> Self {
        let limit = (if events { event_bytes } else { MAX }) as i32;
        Self {
            urb: UnsafeCell::new(Urb {
                kind: if events { 1 } else { 3 }, // interrupt or bulk IN
                endpoint: if events { 0x81 } else { 0x82 },
                status: 0,
                flags: 0,
                buffer: ptr::null_mut(),
                length: limit,
                actual: 0,
                frame: 0,
                packets: 0,
                errors: 0,
                signal: 0,
                context: ptr::null_mut(),
            }),
            data: UnsafeCell::new([0; MAX]),
            limit,
            pending: false,
            order: 0,
        }
    }

    fn take(&mut self) -> io::Result<Vec<u8>> {
        // This slot has been reaped. Copy only the valid bytes before the
        // next submission gives the kernel access to this memory again.
        let urb = self.urb.get_mut();
        if urb.status < 0 {
            return Err(Error::from_raw_os_error(urb.status.saturating_neg()));
        }
        if urb.status != 0 || urb.length != self.limit || !(0..=self.limit).contains(&urb.actual) {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(self.data.get_mut()[..urb.actual as usize].to_vec())
    }
}

#[test]
fn completion_cannot_exceed_or_change_its_requested_length() {
    for event_bytes in [16, 64] {
        for events in [true, false] {
            let mut slot = Slot::new(events, event_bytes);
            let limit = if events { event_bytes } else { MAX };
            slot.urb.get_mut().actual = limit as i32;
            assert_eq!(slot.take().unwrap().len(), limit);
            slot.urb.get_mut().actual += 1;
            assert_eq!(slot.take().unwrap_err().kind(), ErrorKind::InvalidData);
            slot.urb.get_mut().actual = 1;
            slot.urb.get_mut().length = if limit == 16 { 64 } else { 16 };
            assert_eq!(slot.take().unwrap_err().kind(), ErrorKind::InvalidData);
        }
    }
}

struct Queue<'a> {
    file: &'a File,
    // Never resize or move an outstanding request, even during cleanup.
    slots: Box<[Slot]>,
    issued: [u64; 2],
}

impl<'a> Queue<'a> {
    fn new(file: &'a File, event_bytes: usize) -> Self {
        let slots = (0..COUNT)
            .map(|i| Slot::new(i < EVENTS, event_bytes))
            .collect();
        Self {
            file,
            slots,
            issued: [0; 2],
        }
    }

    fn submit(&mut self, i: usize) -> io::Result<()> {
        let slot = &mut self.slots[i];
        debug_assert!(!slot.pending);
        let urb = slot.urb.get_mut();
        urb.status = 0;
        urb.length = slot.limit;
        urb.actual = 0;
        urb.buffer = slot.data.get().cast();
        // SAFETY: slots are in a fixed allocation. Only the kernel can
        // write the URB and its buffer until we reap this exact pointer.
        checked(unsafe { libc::ioctl(self.file.as_raw_fd(), SUBMIT as _, slot.urb.get()) })?;
        slot.pending = true;
        let issued = &mut self.issued[usize::from(i >= EVENTS)];
        slot.order = *issued;
        *issued += 1;
        Ok(())
    }

    fn reap(&mut self) -> io::Result<Option<usize>> {
        let mut done: *mut Urb = ptr::null_mut();
        loop {
            // SAFETY: REAP writes one pointer to this local. Match by
            // identity before inspecting data, never follow the result.
            let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), REAP as _, &raw mut done) };
            match checked(rc) {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e),
                Ok(_) => break,
            }
        }
        let i = self
            .slots
            .iter()
            .position(|s| s.pending && s.urb.get() == done)
            .ok_or(ErrorKind::InvalidData)?;
        self.slots[i].pending = false;
        Ok(Some(i))
    }

    fn drain(&mut self) -> io::Result<()> {
        for slot in self.slots.iter().filter(|s| s.pending) {
            // SAFETY: DISCARD identifies one of this queue's live URBs.
            // A transfer that already completed can return EINVAL here.
            // In either case the completion still needs to be reaped.
            loop {
                let rc =
                    unsafe { libc::ioctl(self.file.as_raw_fd(), DISCARD as _, slot.urb.get()) };
                if rc >= 0 || Error::last_os_error().kind() != ErrorKind::Interrupted {
                    break;
                }
            }
        }
        let until = Instant::now() + Duration::from_millis(500);
        while self.slots.iter().any(|s| s.pending) {
            if self.reap()?.is_none() {
                if Instant::now() >= until {
                    return Err(ErrorKind::TimedOut.into());
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(())
    }
}

impl Queue<'_> {
    fn close(&mut self) -> io::Result<()> {
        if let Err(e) = self.drain() {
            // A removed device may no longer allow a reap. The worker
            // exits on this fault. Retain the fixed block until process
            // exit so no outstanding storage is ever reused.
            diagnostics::failed(Reason::Cleanup);
            std::mem::forget(std::mem::take(&mut self.slots));
            return Err(e);
        }
        Ok(())
    }
}

impl Drop for Queue<'_> {
    fn drop(&mut self) {
        if self.slots.iter().any(|s| s.pending) {
            let _ = self.close();
        }
    }
}

fn receive(
    queue: &mut Queue<'_>,
    stop: &File,
    out: &Inbox,
    ready: mpsc::Sender<()>,
) -> io::Result<()> {
    for i in 0..COUNT {
        queue.submit(i)?;
    }
    ready.send(()).map_err(|_| ErrorKind::BrokenPipe)?;
    let mut pipes = [Pipe::new(true), Pipe::new(false)];
    // USBFS signals completed IN transfers as writable, even when all
    // reads are idle. Off always wakes the poll, including with no traffic.
    let mut fds = [
        libc::pollfd {
            fd: queue.file.as_raw_fd(),
            events: libc::POLLOUT,
            revents: 0,
        },
        libc::pollfd {
            fd: stop.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    loop {
        let timeout = pipe::timeout(&pipes, Instant::now());
        // SAFETY: two initialized poll records and two live descriptors.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
        if let Err(e) = checked(n) {
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if fds[1].revents & libc::POLLIN != 0 {
            return Ok(());
        }
        if fds
            .iter()
            .any(|fd| fd.revents & (libc::POLLERR | libc::POLLNVAL | libc::POLLHUP) != 0)
        {
            return Err(ErrorKind::NotConnected.into());
        }
        // Even a poll timeout can be followed by a completion before
        // this thread runs again. Only an empty reap establishes idle
        // time, and only up to the instant before that check. A full
        // batch returns to poll so that shutdown still takes priority.
        for _ in 0..COUNT {
            let seen = Instant::now();
            let Some(i) = queue.reap()? else {
                for pipe in &mut pipes {
                    if !pipe.expire(seen, out)? {
                        return Ok(());
                    }
                }
                break;
            };
            let order = queue.slots[i].order;
            let data = queue.slots[i].take();
            let reason = if i < EVENTS {
                Reason::EventRead
            } else {
                Reason::AclRead
            };
            // Refill before any host processing, including a full inbox.
            queue
                .submit(i)
                .inspect_err(|_| diagnostics::failed(reason))?;
            if !pipes[usize::from(i >= EVENTS)]
                .deliver(order, data, out, Instant::now())
                .inspect_err(|_| diagnostics::failed(reason))?
            {
                return Ok(());
            }
        }
    }
}

pub(super) fn signal() -> io::Result<File> {
    // SAFETY: eventfd returns a new private fd on success. We write once.
    let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
    checked(fd)?;
    // SAFETY: this is the only owner of the new descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

pub struct ReaderThread {
    stop: Arc<File>,
    worker: Option<JoinHandle<io::Result<()>>>,
}
impl ReaderThread {
    fn end(&mut self) -> io::Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        (&*self.stop).write_all(&1u64.to_ne_bytes())?;
        worker.join().map_err(|_| ErrorKind::ConnectionAborted)?
    }
    pub fn finish(mut self) -> io::Result<()> {
        self.end()
    }
}
impl Drop for ReaderThread {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

pub(super) fn start(
    file: Arc<File>,
    signal: File,
    out: Inbox,
    event_bytes: usize,
) -> io::Result<ReaderThread> {
    let stop = Arc::new(signal);
    let wake = stop.clone();
    let (ready, armed) = mpsc::channel();
    let worker = thread::Builder::new()
        .stack_size(96 * 1024)
        .spawn(move || {
            let mut queue = Queue::new(&file, event_bytes);
            let result = receive(&mut queue, &wake, &out, ready);
            let result = result.and(queue.close());
            if result.is_err() {
                diagnostics::failed(Reason::EventRead);
                out.put(None);
            }
            result
        })?;
    let reader = ReaderThread {
        stop,
        worker: Some(worker),
    };
    if armed.recv().is_err() {
        reader.finish()?;
        return Err(ErrorKind::NotConnected.into());
    }
    Ok(reader)
}
