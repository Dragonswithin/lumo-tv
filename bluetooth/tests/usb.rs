// SPDX-License-Identifier: GPL-2.0-or-later
//! Host controller for the unchanged USB readers and Bluetooth worker.
//! No hardware, loader or process sandbox. Only this test crate resolves
//! usb.rs's ioctl calls to an in-memory controller, never to the kernel.
//! Run the one-minute stress separately with --test usb -- --ignored --exact traffic.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
extern crate libc as system;
extern crate self as libc;
pub use system::{_IOWR, F_GETFD, fcntl};
#[path = "../src/usb.rs"]
mod usb;
use lumo_bluetooth::{Mode, transport};
use lumo_line::radio::{Issue, Kind, News};
use std::{
    fs::{self, DirBuilder, File},
    io::{self, BufRead, BufReader, Write},
    os::{
        fd::{AsFd, IntoRawFd, OwnedFd},
        unix::{fs::DirBuilderExt, net::UnixStream},
    },
    process::{Command, Stdio, exit},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[repr(C)]
struct Transfer {
    endpoint: u32,
    len: u32,
    timeout: u32,
    data: *mut u8,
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
    tx: mpsc::SyncSender<Packet>,
    rx: Mutex<mpsc::Receiver<Packet>>,
    started: AtomicBool,
}
static BUS: OnceLock<Bus> = OnceLock::new();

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
fn inject(bus: &Bus) {
    let send = |e: &[u8]| {
        for part in e.chunks(16) {
            bus.tx.send(Ok(part.to_vec())).unwrap()
        }
    };
    thread::sleep(Duration::from_millis(50));
    match bus.case.as_str() {
        "empty16" | "empty32" | "empty48" => {
            let n = bus.case[5..].parse().unwrap();
            send(&event(n, false, 1));
            bus.tx.send(Ok(vec![])).unwrap();
        }
        "interrupt" => {
            let e = event(32, false, 1);
            send(&e[..16]);
            bus.tx.send(Err(system::EINTR)).unwrap();
            bus.tx.send(Err(system::ETIMEDOUT)).unwrap();
            send(&e[16..]);
        }
        "missing" => {
            // No more data. The next USB read expires after 500 ms.
            // Cancel causes a proper 6-byte Command Complete, which
            // would overrun this truncated 20-byte advertisement.
            send(&event(20, false, 1)[..16]);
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
unsafe fn ioctl<T>(fd: i32, request: system::c_ulong, arg: *mut T) -> i32 {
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
        bus.tx.send(Ok(reply)).unwrap();
        if op == 0x200c
            && data[3] != 0
            && bus.case != "disabled"
            && !bus.started.swap(true, Ordering::Relaxed)
        {
            thread::spawn(move || inject(bus));
        }
        return c.len as i32;
    }
    assert_eq!(request, usb::BULK as system::c_ulong);
    // SAFETY: the only caller is usb.rs, passing its repr(C) Transfer.
    let req = unsafe { &*arg.cast::<Transfer>() };
    assert_eq!(req.timeout, 500);
    if req.endpoint == 0x82 {
        thread::sleep(Duration::from_millis(500));
        return failed(system::ETIMEDOUT);
    }
    assert_eq!((req.endpoint, req.len), (0x81, 16));
    let rx = bus.rx.lock().unwrap();
    match rx.recv_timeout(Duration::from_millis(500)) {
        Ok(Ok(packet)) => {
            assert!(packet.len() <= req.len as usize);
            // SAFETY: usb.rs's private IN buffer spans the requested length.
            unsafe {
                req.data
                    .copy_from_nonoverlapping(packet.as_ptr(), packet.len());
            }
            packet.len() as i32
        }
        Ok(Err(errno)) => failed(errno),
        Err(_) => failed(system::ETIMEDOUT),
    }
}

#[test]
#[ignore = "spawned by the USB test only"]
fn usb_child() {
    let Ok(case) = std::env::var("LUMO_USB_CASE") else {
        return;
    };
    // A private, empty working directory takes the place of both
    // persistent and volatile storage. Its inert fd stands in for USB.
    assert!(fs::read_dir(".").unwrap().next().is_none());
    assert_eq!(File::open(".").unwrap().into_raw_fd(), 3);
    let (tx, rx) = mpsc::sync_channel(64);
    assert!(
        BUS.set(Bus {
            case,
            tx,
            rx: Mutex::new(rx),
            started: AtomicBool::new(false)
        })
        .is_ok()
    );
    let wire = usb::open().unwrap();
    let control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned().unwrap());
    let (mut parent, remote) = UnixStream::pair().unwrap();
    let flags = transport::Frame::Mode(transport::INPUTS | transport::AWAKE);
    transport::write(&mut parent, &flags).unwrap();
    let root = std::path::Path::new(".");
    match lumo_bluetooth::run(control, wire, Mode::Remote(remote), root) {
        Ok(()) => exit(0),
        Err(e) => {
            eprintln!("worker {:?}", e.kind());
            exit(1)
        }
    }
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
        .spawn()
        .unwrap();
    base.set_read_timeout(Some(Duration::from_millis(40)))
        .unwrap();
    let mut rx = BufReader::new(base);
    let start = Instant::now();
    let (mut searched, mut listening, mut failed, mut stopped) = (false, false, false, false);
    let (mut first, mut last) = (false, false);
    let mut refresh = 20;
    let mut cancelled = false;
    let end = match case {
        "traffic" => 62,
        "missing" => 2,
        _ => 1,
    };
    loop {
        let mut line = String::new();
        match rx.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => match News::read(line.trim_end_matches('\n')).unwrap() {
                News::State(s) => {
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
        if !searched && start.elapsed() >= Duration::from_millis(250) {
            rx.get_mut().write_all(b"search\n").unwrap();
            searched = true;
        }
        if case == "traffic" && start.elapsed().as_secs() >= refresh && refresh <= 40 {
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
        if start.elapsed().as_secs() > end + 4 {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("no EOF")
        }
    }
    let code = child.wait().unwrap().code().unwrap();
    let active = path.join("active").exists();
    fs::remove_dir_all(&path).unwrap();
    println!(
        "{case} listen={listening} failed={failed} stop={stopped} EOF_ms={} exit={code} active={active}",
        start.elapsed().as_millis()
    );
    if matches!(case, "refused" | "disabled") {
        assert!(failed && !listening && !stopped && code == 1);
    } else {
        assert!(listening && stopped && !failed && !active && code == 0);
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
