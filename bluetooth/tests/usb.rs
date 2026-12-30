// SPDX-License-Identifier: GPL-2.0-or-later
//! Host controller for the USB queues and Bluetooth worker.
//! No hardware, loader or process sandbox. Only this test crate resolves
//! usb.rs's ioctl calls to an in-memory controller, never to the kernel.
//! Run each minute separately with --test usb -- --ignored --exact
//! traffic or interleaved_traffic.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
extern crate libc as system;
extern crate self as libc;
pub use system::*;
#[path = "../src/usb.rs"]
mod usb;
use bt_hci::{FromHciBytes, event::Event};
use lumo_bluetooth::{Mode, diagnostics, transport};
use lumo_line::radio::{Issue, Kind, News, end};
use std::{
    collections::VecDeque,
    fs::{self, DirBuilder},
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::{fs::DirBuilderExt, net::UnixStream},
    },
    process::{Command, Stdio},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

// Linux usbdevfs_urb, with no isochronous descriptors.
#[repr(C)]
struct Urb {
    kind: u8,
    endpoint: u8,
    status: i32,
    flags: u32,
    data: *mut u8,
    len: i32,
    actual: i32,
    start: i32,
    packets: i32,
    errors: i32,
    signal: u32,
    context: *mut system::c_void,
}
#[repr(C)]
struct Control {
    kind: u8,
    request: u8,
    value: u16,
    interface: u16,
    len: u16,
    timeout: u32,
    data: *const u8,
}
type Packet = Result<Vec<u8>, i32>;
struct Bus {
    case: String,
    queue: Mutex<Queue>,
    started: AtomicBool,
}
static BUS: OnceLock<Bus> = OnceLock::new();

// Only the submitting/reaping thread dereferences request addresses.
// Other threads simulate incoming transfers by assigning packets in FIFO
// order. All completions stay owned by the controller until reaped.
#[derive(Default)]
struct Queue {
    posted: [VecDeque<usize>; 2],
    ready: VecDeque<(usize, Packet)>,
    submitted: usize,
    cancelled: usize,
    reaped: usize,
    fragments: usize,
    replies: u32,
}

impl Queue {
    fn complete(&mut self, id: usize, packet: Packet) {
        if self.ready.is_empty() {
            let one = 1u64;
            // SAFETY: fd 3 is the child fixture's nonblocking eventfd.
            assert_eq!(unsafe { system::write(3, (&raw const one).cast(), 8) }, 8);
        }
        self.ready.push_back((id, packet));
    }

    fn arrival(&mut self, packet: Packet) -> bool {
        let Some(id) = self.posted[0].pop_front() else {
            return false;
        };
        self.complete(id, packet);
        true
    }

    fn drained(&self, expected: usize) {
        assert_eq!(self.cancelled, expected);
        assert_eq!(self.reaped, self.submitted);
        assert!(self.posted.iter().all(VecDeque::is_empty) && self.ready.is_empty());
    }
}

impl Bus {
    fn event_bytes(&self) -> usize {
        if self.case == "four_packets" { 64 } else { 16 }
    }

    fn send(&self, packet: Packet) {
        assert!(
            self.queue.lock().unwrap().arrival(packet),
            "no request waiting"
        );
    }
}

// A burst is one controller turn. No chance to post another read
// between fragments, no buffering at the controller without a request.
fn burst(mut accept: impl FnMut(Vec<u8>) -> bool) -> usize {
    let mut lost = 0;
    for peer in 1..=8 {
        for part in event(32, false, peer).chunks(16) {
            if !accept(part.to_vec()) {
                lost += 1;
            }
        }
    }
    lost
}

fn event(size: usize, response: bool, peer: u8) -> Vec<u8> {
    // One or two legacy reports in a single HCI event. Individual
    // advertising data never exceed 31 bytes.
    let reports = if size == 48 { 2 } else { 1 };
    let len = (size - 4) / reports - 10;
    let mut e = vec![0x3e, (size - 2) as u8, 2, reports as u8];
    for n in 0..reports {
        let kind = if response || n > 0 { 4 } else { 0 };
        e.extend([kind, 1, peer, 0, 0, 0, 0, 0xc0, len as u8]);
        // A mouse marks the very last event, verifying recovery.
        let ad = if peer == 2 {
            [3, 25, 0xc2, 3]
        } else {
            [3, 3, 18, 24]
        };
        let end = e.len() + len;
        if len >= 4 {
            e.extend(ad);
        }
        e.resize(end, 0);
        e.push(190);
    }
    assert_eq!(e.len(), size);
    e
}

fn interleaved_count(case: &str) -> Option<u32> {
    match case {
        "interleaved" => Some(4),
        "interleaved_traffic" => Some(12_000),
        _ => None,
    }
}

fn interleave(bus: &Bus, count: u32) {
    // One handle, zero packets completed. No command credit, status
    // or opcode: this event cannot stand in for a controller reply.
    let short = [0x13, 5, 1, 1, 0, 0, 0];
    assert!(matches!(
        Event::from_hci_bytes_complete(&short),
        Ok(Event::NumberOfCompletedPackets(_))
    ));
    // Alternating advertisements and scan responses. The last pair
    // identifies a different peer, without adding an extra report.
    let reports = [
        event(45, false, 1),
        event(45, true, 1),
        event(45, false, 2),
        event(45, true, 2),
    ];
    for bytes in &reports {
        assert!(matches!(
            Event::from_hci_bytes_complete(bytes),
            Ok(Event::Le(_))
        ));
    }
    let start = Instant::now();
    for i in 0..count {
        let report = &reports[2 * usize::from(i >= count - 2) + (i % 2) as usize];
        // A genuine reply to a search refresh can precede or follow this
        // group, but cannot make the insertion point nondeterministic.
        {
            let mut queue = bus.queue.lock().unwrap();
            for part in [&report[..16], &short, &report[16..32], &report[32..]] {
                assert!(queue.arrival(Ok(part.to_vec())), "no request waiting");
            }
        }
        let due = start + Duration::from_millis(5 * u64::from(i + 1));
        thread::sleep(due.saturating_duration_since(Instant::now()));
    }
}

fn inject(bus: &Bus) {
    let send = |e: &[u8]| {
        for part in e.chunks(16) {
            bus.send(Ok(part.to_vec()))
        }
    };
    thread::sleep(Duration::from_millis(50));
    if let Some(count) = interleaved_count(&bus.case) {
        return interleave(bus, count);
    }
    match bus.case.as_str() {
        "burst" | "reverse" => {
            let mut queue = bus.queue.lock().unwrap();
            assert_eq!(queue.posted.each_ref().map(VecDeque::len), [16, 4]);
            assert_eq!(burst(|packet| queue.arrival(Ok(packet))), 0);
            if bus.case == "reverse" {
                queue.ready.make_contiguous().reverse();
            }
            return;
        }
        "empty16" | "empty32" | "empty48" => {
            let n = bus.case[5..].parse().unwrap();
            send(&event(n, false, 1));
            bus.send(Ok(vec![]));
        }
        "interrupt" => {
            let e = event(32, false, 1);
            send(&e[..16]);
            bus.send(Err(system::EINTR));
            bus.send(Err(system::ETIMEDOUT));
            send(&e[16..]);
        }
        "missing" => {
            // The 6-byte reply to Cancel would fill the missing tail
            // exactly. Only the idle deadline can separate them.
            send(&event(22, false, 1)[..16]);
            return;
        }
        "unknown" => send(&[0xfe, 0]),
        "control" => {
            for n in [16, 32, 48] {
                send(&event(n, false, 1));
            }
        }
        "traffic" => {
            let start = Instant::now();
            for i in 0..12_000 {
                send(&event(32, i % 2 != 0, 1));
                thread::sleep(
                    (start + Duration::from_millis(5 * (i + 1)))
                        .saturating_duration_since(Instant::now()),
                );
            }
        }
        _ => panic!(),
    }
    send(&event(32, false, 2));
}

fn failed(errno: i32) -> i32 {
    // SAFETY: only the calling reader's own thread-local error.
    unsafe {
        *system::__errno_location() = errno;
    }
    -1
}
/// # Safety
/// The caller passes the USB and stop poll descriptors as a writable array.
pub unsafe fn poll(fds: *mut system::pollfd, n: system::nfds_t, timeout: i32) -> i32 {
    // USB signals completions with POLLOUT. Translate only its event
    // to eventfd readiness, leaving the real shutdown signal untouched.
    assert!(n >= 1);
    // SAFETY: the first descriptor is valid for the duration of poll.
    unsafe {
        assert_eq!((*fds).fd, 3);
        let requested = (*fds).events;
        assert_ne!(requested & system::POLLOUT, 0);
        (*fds).events = system::POLLIN;
        let result = system::poll(fds, n, timeout);
        (*fds).events = requested;
        if (*fds).revents & system::POLLIN != 0 {
            (*fds).revents = ((*fds).revents & !system::POLLIN) | system::POLLOUT;
        }
        result
    }
}

/// # Safety
/// Same argument lifetimes and layouts as the selected usbfs ioctl.
pub unsafe fn ioctl<T>(fd: i32, request: system::c_ulong, arg: *mut T) -> i32 {
    assert_eq!(fd, 3);
    let bus = BUS.get().unwrap();
    if request == usb::CONTROL as system::c_ulong {
        // SAFETY: the only caller is usb.rs, passing its repr(C) Control.
        let c = unsafe { &*arg.cast::<Control>() };
        assert_eq!((c.kind, c.interface, c.request), (32, 0, 0));
        // SAFETY: command bytes live for the whole synchronous transfer.
        let data = unsafe { std::slice::from_raw_parts(c.data, c.len as usize) };
        let mut reply = vec![14, 4, 1, data[0], data[1], 0];
        let op = u16::from_le_bytes([data[0], data[1]]);
        match op {
            0x0c01 | 0x0c63 | 0x2001 | 0x0c33 | 0x2005 | 0x200e => {}
            0x200f => reply.push(4),
            0x2002 => reply.extend([27, 0, 15]),
            0x200b if bus.case == "refused" => reply[5] = 0x12,
            0x200c if data[3] != 0 && bus.case == "disabled" => reply[5] = 0x0c,
            0x200b | 0x200c => {}
            _ => panic!("unexpected controller operation"),
        }
        reply[1] = (reply.len() - 2) as u8;
        {
            let mut queue = bus.queue.lock().unwrap();
            assert!(queue.arrival(Ok(reply)), "no request for command reply");
            queue.replies += 1;
        }
        if op == 0x200c
            && data[3] != 0
            && bus.case != "disabled"
            && !bus.started.swap(true, Ordering::Relaxed)
        {
            thread::spawn(move || inject(bus));
        }
        return c.len as i32;
    }
    assert_ne!(
        request,
        usb::BULK as system::c_ulong,
        "unexpected synchronous transfer"
    );
    let mut queue = bus.queue.lock().unwrap();
    let id = arg.expose_provenance();
    if request == usb::SUBMIT as system::c_ulong {
        if bus.case == "partial" && queue.submitted == 19 {
            return failed(system::ENOMEM);
        }
        assert!(queue.posted.iter().all(|pipe| !pipe.contains(&id)));
        assert!(queue.ready.iter().all(|(other, _)| *other != id));
        // SAFETY: the submitter supplies a usbdevfs_urb until completion.
        let req = unsafe { &*arg.cast::<Urb>() };
        assert_eq!(req.signal, 0);
        let pipe = match (req.kind, req.endpoint, req.len) {
            (1, 0x81, length) if length == bus.event_bytes() as i32 => 0,
            (3, 0x82, 512) => 1,
            _ => panic!("unexpected USB request"),
        };
        assert!(queue.posted[pipe].len() < [16, 4][pipe]);
        queue.posted[pipe].push_back(id);
        queue.submitted += 1;
        if bus.case == "busy" && (1..=24).contains(&queue.reaped) {
            let number = queue.reaped + 16;
            assert!(queue.arrival(Ok(busy::piece(number))));
        }
    } else if request == usb::DISCARD as system::c_ulong {
        for pipe in &mut queue.posted {
            if let Some(index) = pipe.iter().position(|other| *other == id) {
                pipe.remove(index);
                queue.complete(id, Err(system::ECONNRESET));
                queue.cancelled += 1;
                return 0;
            }
        }
        return failed(system::EINVAL);
    } else {
        assert_eq!(request, usb::REAP as system::c_ulong);
        let Some((id, packet)) = queue.ready.pop_front() else {
            return failed(system::EAGAIN);
        };
        if queue.ready.is_empty() {
            let mut signal = 0u64;
            // SAFETY: fd 3 is our eventfd, set when the first packet arrived.
            assert_eq!(unsafe { system::read(3, (&raw mut signal).cast(), 8) }, 8);
            assert_eq!(signal, 1);
        }
        let pointer = std::ptr::with_exposed_provenance_mut::<Urb>(id);
        // SAFETY: the request and receive buffer are still posted, and
        // the caller supplies an output pointer for the completed request.
        unsafe {
            let req = &mut *pointer;
            match packet {
                Ok(bytes) => {
                    if bytes.len() == 16 {
                        queue.fragments += 1;
                    }
                    assert!(bytes.len() <= req.len as usize);
                    req.data
                        .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
                    req.actual = bytes.len() as i32;
                    req.status = 0;
                }
                Err(errno) => {
                    req.actual = 0;
                    req.status = -errno;
                }
            }
            arg.cast::<*mut Urb>().write(pointer);
        }
        queue.reaped += 1;
    }
    0
}

#[test]
#[ignore = "spawned by the USB test only"]
fn usb_child() {
    let Ok(case) = std::env::var("LUMO_USB_CASE") else {
        return;
    };
    // A private, empty working directory takes the place of both
    // persistent and volatile storage. Our eventfd stands in for USB.
    assert!(fs::read_dir(".").unwrap().next().is_none());
    // SAFETY: create the descriptor that usb::open takes ownership of.
    assert_eq!(
        unsafe { system::eventfd(0, system::EFD_CLOEXEC | system::EFD_NONBLOCK) },
        3
    );
    assert_eq!(
        usb::SUBMIT as system::c_ulong,
        system::_IOR::<Urb>(b'U' as u32, 10)
    );
    assert_eq!(
        usb::DISCARD as system::c_ulong,
        system::_IO(b'U' as u32, 11)
    );
    assert_eq!(
        usb::REAP as system::c_ulong,
        system::_IOW::<*mut Urb>(b'U' as u32, 13)
    );
    assert!(
        BUS.set(Bus {
            case,
            queue: Mutex::default(),
            started: AtomicBool::new(false)
        })
        .is_ok()
    );
    let bus = BUS.get().unwrap();
    let opened = usb::open(|| Ok(()), bus.event_bytes());
    if bus.case == "partial" {
        assert!(matches!(opened, Err(e) if e.raw_os_error() == Some(system::ENOMEM)));
        bus.queue.lock().unwrap().drained(19);
        std::process::exit(0);
    }
    let (wire, reader) = opened.unwrap();
    if bus.case == "four_packets" {
        mixed_reads(bus, &wire);
        reader.finish().unwrap();
        bus.queue.lock().unwrap().drained(20);
        diagnostics::finish(true, None);
        std::process::exit(0);
    }
    if bus.case == "busy" {
        busy::run(bus, &wire, || reader.finish().unwrap());
        std::process::exit(0);
    }
    let control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned().unwrap());
    let (mut parent, remote) = UnixStream::pair().unwrap();
    let flags = transport::Frame::Mode(transport::INPUTS | transport::AWAKE);
    transport::write(&mut parent, &flags).unwrap();
    let root = std::path::Path::new(".");
    let result = lumo_bluetooth::run(control, wire, Mode::Remote(remote), root);
    reader.finish().unwrap();
    let queue = bus.queue.lock().unwrap();
    queue.drained(20);
    if bus.case == "traffic" {
        // Two fragments per report, plus the final, distinct peer.
        assert_eq!(queue.fragments, 2 * (12_000 + 1));
    }
    if let Some(count) = interleaved_count(&bus.case) {
        assert_eq!(queue.fragments, 2 * count as usize);
    }
    if interleaved_count(&bus.case).is_some() || bus.case == "missing" {
        // Only this child's private pipe receives the fixed exit report
        // and count of genuine controller replies. No per-packet logging.
        diagnostics::finish(result.is_ok(), None);
        io::stderr()
            .write_all(&queue.replies.to_le_bytes())
            .unwrap();
    }
    match result {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("worker {:?}", e.kind());
            std::process::exit(1)
        }
    }
}

fn check_delivery(mut pipe: impl Read, count: u32, idle: u32) {
    let mut report = [0; end::SIZE];
    let mut replies = [0; 4];
    pipe.read_exact(&mut report).unwrap();
    pipe.read_exact(&mut replies).unwrap();
    let totals = report[12..end::HEADER].as_chunks::<4>().0;
    let total = |index: usize| u32::from_le_bytes(totals[index]);
    assert_eq!(report[0], end::Reason::Done as u8);
    assert_eq!(total(0), 0, "command retries");
    assert_eq!(
        total(1),
        u32::from_le_bytes(replies) + 2 * count,
        "framed events"
    );
    assert_eq!(
        [total(2), total(3), total(4)],
        [0, idle, 0],
        "empty, partial, skipped"
    );
    assert_eq!(total(9), count, "interleaved short events");
    assert_eq!([total(10), total(11)], [0, idle], "wrong length, idle");
    assert_eq!(
        report[end::LENGTHS..end::HEADER],
        [0; 24],
        "interleaved or idle counted as a length mismatch"
    );
}

fn check(case: &str) {
    let path = std::env::temp_dir().join(format!("synthetic-usb-{}-{case}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&path).unwrap();
    let (base, worker) = UnixStream::pair().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "usb_child", "--nocapture"])
        .env("LUMO_USB_CASE", case)
        .current_dir(&path)
        .stdin(Stdio::from(OwnedFd::from(worker)))
        .stdout(Stdio::null())
        .stderr(
            if interleaved_count(case).is_some()
                || matches!(case, "missing" | "busy" | "four_packets")
            {
                Stdio::piped()
            } else {
                Stdio::inherit()
            },
        )
        .spawn()
        .unwrap();
    base.set_read_timeout(Some(Duration::from_millis(40)))
        .unwrap();
    let mut rx = BufReader::new(base);
    let start = Instant::now();
    let (mut searched, mut listening, mut failed, mut stopped) = (false, false, false, false);
    let (mut first, mut last) = (false, false);
    let mut seen = 0;
    let mut refresh = 20;
    let mut cancelled = false;
    let end = match case {
        "traffic" | "interleaved_traffic" => 62,
        "missing" => 2,
        _ => 1,
    };
    let enforce_deadline = |child: &mut std::process::Child| {
        if start.elapsed() >= Duration::from_secs(end + 4) {
            child.kill().unwrap();
            child.wait().unwrap();
            fs::remove_dir_all(&path).unwrap();
            panic!("{case}: worker did not stop");
        }
    };
    loop {
        let mut line = String::new();
        match rx.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => match News::read(line.trim_end_matches('\n')).unwrap() {
                News::State(s) => {
                    seen = seen.max(s.devices.len());
                    failed |= s.issue == Some(Issue::Failed);
                    first |= s.devices.iter().any(|d| d.kind == Kind::Unknown);
                    last |= s.devices.iter().any(|d| d.kind == Kind::Mouse);
                }
                News::Listening(750) => listening = true,
                _ => {}
            },
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => panic!("unexpected read error"),
        }
        if matches!(case, "busy" | "four_packets") {
            enforce_deadline(&mut child);
            continue;
        }
        if case != "partial" && !searched && start.elapsed() >= Duration::from_millis(250) {
            rx.get_mut().write_all(b"search\n").unwrap();
            searched = true;
        }
        if matches!(case, "traffic" | "interleaved_traffic")
            && start.elapsed().as_secs() >= refresh
            && refresh <= 40
        {
            rx.get_mut().write_all(b"search\n").unwrap();
            refresh += 20;
        }
        if case == "missing" && !cancelled && start.elapsed() >= Duration::from_millis(1000) {
            rx.get_mut().write_all(b"cancel\n").unwrap();
            cancelled = true;
        }
        if !stopped && start.elapsed().as_secs() >= end {
            rx.get_mut().write_all(b"stop\n").unwrap();
            stopped = true;
        }
        enforce_deadline(&mut child);
    }
    // The control stream can close before the USB reader has joined.
    let eof = start.elapsed().as_millis();
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code().unwrap();
        }
        enforce_deadline(&mut child);
        thread::sleep(Duration::from_millis(5));
    };
    let active = path.join("active").exists();
    fs::remove_dir_all(&path).unwrap();
    println!(
        "{case} listen={listening} failed={failed} stop={stopped} EOF_ms={eof} exit={code} active={active}"
    );
    if matches!(case, "busy" | "four_packets") {
        let mut report = [0; end::SIZE];
        child
            .stderr
            .take()
            .unwrap()
            .read_exact(&mut report)
            .unwrap();
        assert_eq!(
            &report[56..60],
            &0u32.to_le_bytes(),
            "idle despite a waiting completion"
        );
        assert_eq!(code, 0, "incomplete report");
        if case == "four_packets" {
            let totals = report[12..end::HEADER].as_chunks::<4>().0;
            let total = |index: usize| u32::from_le_bytes(totals[index]);
            assert_eq!([total(1), total(2), total(3), total(4)], [6, 1, 0, 0]);
            assert_eq!([total(9), total(10), total(11)], [1, 0, 0]);
        }
    } else if case == "partial" {
        assert!(!listening && !stopped && !active && code == 0);
    } else if matches!(case, "refused" | "disabled") {
        assert!(failed && !listening && !stopped && code == 1);
    } else {
        assert!(listening && stopped && !failed && !active && code == 0);
        if let Some(count) = interleaved_count(case) {
            check_delivery(child.stderr.take().unwrap(), count, 0);
            assert!(first && last, "lost a complete input advertisement");
        }
        if case == "missing" {
            check_delivery(child.stderr.take().unwrap(), 0, 1);
        }
        if matches!(case, "burst" | "reverse") {
            assert_eq!(seen, 8, "lost a fragment of the burst");
        }
        assert!(if case == "missing" { cancelled } else { last });
        if matches!(
            case,
            "interrupt" | "control" | "empty32" | "empty48" | "traffic"
        ) {
            assert!(first, "lost a complete input advertisement");
        }
    }
}

#[test]
fn a_burst_that_overruns_a_single_read_reaches_the_worker_intact() {
    // A single synchronous interrupt read accepts just the first part.
    let mut waiting = true;
    assert_eq!(burst(|_| std::mem::take(&mut waiting)), 15);
    check("burst");
    check("reverse");
}

#[test]
fn failed_startup_drains_the_first_nineteen_requests() {
    check("partial");
}

#[test]
fn complete_events_allow_a_following_empty_transfer() {
    for case in ["control", "empty16", "empty32", "empty48"] {
        check(case)
    }
}

#[test]
fn timeout_may_be_followed_by_a_tail_or_by_a_new_command_complete() {
    check("interrupt");
    check("missing");
}

#[test]
fn an_unknown_event_is_ignored_but_scan_refusals_are_reported() {
    check("unknown");
    check("refused");
    check("disabled");
}

#[test]
#[ignore = "sixty seconds at 200 reports per second, half scan responses"]
fn traffic() {
    check("traffic")
}

#[test]
fn interleaved_events() {
    check("interleaved");
}

#[test]
#[ignore = "sixty seconds at 200 split reports and 200 short events per second"]
fn interleaved_traffic() {
    check("interleaved_traffic");
}

#[path = "usb/busy.rs"]
mod busy;

fn mixed_reads(bus: &Bus, wire: &lumo_bluetooth::wire::Wire) {
    use bt_hci::{ControllerToHostPacket, transport::Transport};
    use lumo_bluetooth::wire::wait;

    let ad = event(32, false, 1);
    let response = event(45, true, 1);
    let reply = &[14, 4, 1, 1, 32, 0][..];
    {
        let mut q = bus.queue.lock().unwrap();
        assert_eq!(q.posted.each_ref().map(VecDeque::len), [16, 4]);
        // A full-packet event and the subsequent command reply arrive in
        // one request. The next full 64 bytes end inside a scan response.
        // Then a short reply interrupts the following response.
        for data in [
            vec![],
            [ad.as_slice(), reply].concat(),
            [ad.as_slice(), &response[..32]].concat(),
            response[32..].to_vec(),
            [&response[..16], reply].concat(),
            response[16..].to_vec(),
        ] {
            assert!(q.arrival(Ok(data)));
        }
        q.ready.make_contiguous().reverse();
    }
    for bytes in [ad.as_slice(), reply, &ad, &response, reply, &response] {
        let mut buffer = [0; 259];
        let packet = wait(wire.read::<ControllerToHostPacket>(&mut buffer)).unwrap();
        assert!(matches!(packet, ControllerToHostPacket::Event(e)
            if e.kind.0 == bytes[0] && e.data == &bytes[2..]));
    }
}

#[test]
fn four_packet_reads_preserve_mixed_event_order_and_short_tails() {
    check("four_packets");
}

#[test]
fn a_full_inbox_must_not_expire_a_ready_completion() {
    check("busy");
}
