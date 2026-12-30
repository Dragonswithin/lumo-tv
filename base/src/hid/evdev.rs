// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the kernel's input devices. No raw HID, receiver commands or
//! Bluetooth access. Closing a file gives up its EVIOCGRAB automatically.
use super::{Local, Queue, keys::Keys};
use lumo_line::hid::Input;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

const E: u32 = b'E' as u32;
const USB: u16 = 3;
const FOLDER: &str = "/dev/input";
const DEVICES: usize = 16;
// The kernel ABI uses two native longs, even on ARM with 64-bit time_t.
const RECORD: usize = size_of::<usize>() * 2 + 8;

#[derive(Default)]
struct Report {
    dx: i32,
    dy: i32,
    wheel: [i32; 2],
    fine: [Option<i32>; 2],
}

impl Report {
    fn relative(&mut self, code: u16, value: i32) {
        let sum = match code {
            0 => &mut self.dx,
            1 => &mut self.dy,
            6 => &mut self.wheel[0],
            8 => &mut self.wheel[1],
            11 => self.fine[1].get_or_insert(0),
            12 => self.fine[0].get_or_insert(0),
            _ => return,
        };
        *sum = sum.saturating_add(value);
    }

    fn end(self, keys: &mut Keys, out: &mut Vec<Local>) {
        let Self {
            dx,
            dy,
            wheel,
            fine,
        } = self;
        if (dx, dy) != (0, 0) {
            out.extend(keys.accept(Input::Motion { dx, dy }));
        }
        // A modern mouse may send both for the very same detent.
        let [x, y] = [0, 1].map(|i| fine[i].unwrap_or_else(|| wheel[i].saturating_mul(120)));
        if (x, y) != (0, 0) {
            out.extend(keys.accept(Input::Wheel { x, y }));
        }
    }
}

#[derive(Default)]
struct State {
    keys: Keys,
    report: Report,
    lost: bool,
}

impl State {
    fn feed(&mut self, kind: u16, code: u16, value: i32, out: &mut Vec<Local>) {
        match (kind, code) {
            (0, 0) => {
                self.lost = false;
                std::mem::take(&mut self.report).end(&mut self.keys, out);
            }
            _ if self.lost => {}
            // SYN_DROPPED. Ignore the incomplete report. Only a fresh
            // press can start a repeat once the stream is in sync again.
            (0, 3) => {
                *self = Self::default();
                self.lost = true;
                out.push(Input::Cancel.into());
            }
            (1, _) => out.extend(self.keys.accept(Input::Key { code, value })),
            (2, _) => self.report.relative(code, value),
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Controls,
    Media,
}

fn role(bus: u16, bolt: bool, keys: &[u8; 40], axes: u8) -> Option<Role> {
    if bus != USB {
        return None;
    }
    let has = |n: usize| keys[n / 8] & (1 << (n % 8)) != 0;
    // Letters across the keyboard, shift, enter and space. A few
    // navigation or volume buttons on a remote are not sufficient.
    let keyboard = [16, 28, 30, 42, 44, 57].into_iter().all(has);
    let mouse = has(272) && axes & 3 == 3;
    if keyboard || mouse {
        Some(Role::Controls)
    } else if bolt && has(164) && has(115) {
        Some(Role::Media)
    } else {
        None
    }
}

// A receiver may present consumer controls as their own input node.
// Match the USB physical port before the kernel's /inputN suffix.
fn port(phys: &[u8]) -> Option<&[u8]> {
    let text = std::str::from_utf8(phys.split(|&c| c == 0).next()?).ok()?;
    let (usb, interface) = text.strip_prefix("usb-")?.rsplit_once("/input")?;
    interface.parse::<u16>().ok()?;
    (!usb.is_empty()).then_some(usb.as_bytes())
}

struct Node {
    file: File,
    inode: u64,
    port: Option<Vec<u8>>,
    role: Role,
    state: State,
}

fn query<const N: usize>(file: &File, number: u32) -> [u8; N] {
    let mut bytes = [0; N];
    let request = libc::_IOR::<[u8; N]>(E, number);
    // SAFETY: these evdev read requests copy at most N bytes, the size
    // encoded in the request. EVIOCGID below has its fixed size of 8.
    if unsafe { libc::ioctl(file.as_raw_fd(), request, bytes.as_mut_ptr()) } < 0 {
        return [0; N];
    }
    bytes
}

fn event_node(info: &Metadata) -> bool {
    info.file_type().is_char_device() && libc::major(info.rdev()) == 13
}

impl Node {
    fn open(path: &Path) -> Option<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)
            .ok()?;
        let info = file.metadata().ok()?;
        if !event_node(&info) {
            return None;
        }
        let [bus, vendor, product, _] = query::<8>(&file, 2)
            .as_chunks::<2>()
            .0
            .first_chunk::<4>()?
            .map(u16::from_ne_bytes);
        if bus != USB {
            return None;
        }
        let bolt = (vendor, product) == (0x046d, 0xc548);
        let role = role(bus, bolt, &query(&file, 0x21), query::<4>(&file, 0x22)[0])?;
        let port = if bolt {
            port(&query::<128>(&file, 7)).map(<[u8]>::to_vec)
        } else {
            None
        };
        Some(Self {
            file,
            inode: info.ino(),
            role,
            port,
            state: State::default(),
        })
    }

    fn grab(&self) -> bool {
        // SAFETY: EVIOCGRAB takes a scalar flag, never an address.
        unsafe { libc::ioctl(self.file.as_raw_fd(), libc::_IOW::<i32>(E, 0x90), 1) == 0 }
    }

    fn disconnected(&self, out: &mut Vec<Local>) {
        if self.state.keys.active() {
            out.push(Input::Cancel.into());
        }
    }

    /// Bound the work of a single busy device per turn.
    fn read(&mut self, out: &mut Vec<Local>) -> bool {
        let mut bytes = [0u8; RECORD * 32];
        let count = match self.file.read(&mut bytes) {
            Ok(0) => return false,
            Ok(n) if n % RECORD == 0 => n,
            Ok(_) => return false,
            Err(e) => return matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        };
        for record in bytes[..count].as_chunks::<RECORD>().0 {
            let [a, b, c, d, e, f, g, h] = *record.last_chunk::<8>().unwrap();
            let code = u16::from_ne_bytes([c, d]);
            let kind = u16::from_ne_bytes([a, b]);
            // Do not interpret arbitrary keyboard reports on the media sibling.
            if self.role == Role::Media
                && kind != 0
                && !(kind == 1
                    && matches!(code, 113..=115 | 163..=166 | 168 | 200 | 201 | 207 | 208))
            {
                continue;
            }
            self.state
                .feed(kind, code, i32::from_ne_bytes([e, f, g, h]), out);
        }
        true
    }
}

fn sibling(nodes: &[Node], media: &Node) -> bool {
    media.port.is_some()
        && nodes
            .iter()
            .any(|n| n.role == Role::Controls && n.port == media.port)
}

fn discover(nodes: &mut Vec<Node>, out: &mut Vec<Local>) {
    // A detached receiver can lose its siblings in any order.
    for i in (0..nodes.len()).rev() {
        if nodes[i].role == Role::Media && !sibling(nodes, &nodes[i]) {
            let node = nodes.swap_remove(i);
            node.disconnected(out);
        }
    }
    let Ok(folder) = fs::read_dir(FOLDER) else {
        return;
    };
    let mut media = Vec::new();
    for entry in folder.flatten() {
        if nodes.len() == DEVICES {
            break;
        }
        if !entry.file_name().to_str().is_some_and(|s| {
            s.strip_prefix("event")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }) {
            continue;
        }
        if let Ok(info) = entry.metadata()
            && event_node(&info)
            && !nodes.iter().any(|n| n.inode == info.ino())
            && let Some(node) = Node::open(&entry.path())
        {
            if node.role == Role::Media {
                if media.len() < DEVICES {
                    media.push(node);
                }
            } else if node.grab() {
                nodes.push(node);
            }
        }
    }
    for node in media {
        if nodes.len() < DEVICES && sibling(nodes, &node) && node.grab() {
            nodes.push(node);
        }
    }
}

fn watch() -> Result<File> {
    // Watch before enumeration to catch arrivals during the scan. Early
    // startup can precede the first input node or even its directory.
    // SAFETY: no pointers are passed. The new descriptor is owned here.
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: inotify_init1 returned a fresh valid descriptor above.
    let file = unsafe { File::from_raw_fd(fd) };
    let mask = libc::IN_CREATE
        | libc::IN_MOVED_TO
        | libc::IN_ATTRIB
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF
        | libc::IN_ONLYDIR;
    let add = |path: &std::ffi::CStr| {
        // SAFETY: the path stays terminated and readable for the whole call.
        unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) >= 0 }
    };
    if !add(c"/dev/input") {
        if !add(c"/dev") {
            return Err(Error::last_os_error());
        }
        add(c"/dev/input");
    }
    Ok(file)
}

fn poll(file: &impl AsRawFd) -> libc::pollfd {
    libc::pollfd {
        fd: file.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    }
}

pub(super) fn listen(
    mut ack: UnixStream,
    shared: &Mutex<Queue>,
    wake: &impl Fn() -> bool,
) -> Result<()> {
    let mut changes = watch()?;
    let mut nodes = Vec::new();
    let mut waiting = false;
    let mut fds = Vec::with_capacity(DEVICES + 2);
    let mut batch = Vec::new();
    discover(&mut nodes, &mut batch);
    // Every other node is a sibling of one with controls.
    shared.lock().unwrap().attach(!nodes.is_empty());
    loop {
        let timeout = if waiting {
            -1
        } else if let Some(ms) = shared.lock().unwrap().wait(Instant::now()) {
            ms
        } else {
            if !wake() {
                return Ok(());
            }
            waiting = true;
            -1
        };

        fds.clear();
        fds.extend([poll(&ack), poll(&changes)]);
        fds.extend(nodes.iter().map(|node| poll(&node.file)));
        // SAFETY: fds is writable for exactly this count and all files
        // remain open until the call returns.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) } < 0 {
            let error = Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if fds[0].revents != 0 {
            if ack.read(&mut [0])? == 0 {
                return Ok(());
            }
            waiting = false;
        }
        let mut ready = fds[2..].iter();
        let mut changed = fds[1].revents != 0;
        nodes.retain_mut(|node| {
            let events = ready.next().unwrap().revents;
            if events == 0 || (events == libc::POLLIN && node.read(&mut batch)) {
                return true;
            }
            node.disconnected(&mut batch);
            changed = true;
            false
        });
        if changed {
            changes = watch()?;
            discover(&mut nodes, &mut batch);
            shared.lock().unwrap().attach(!nodes.is_empty());
        }
        if !batch.is_empty() {
            let mut queue = shared.lock().unwrap();
            for event in batch.drain(..) {
                queue.push(event);
            }
            if std::mem::take(&mut queue.overrun) {
                for node in &mut nodes {
                    node.state = State::default();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Press;
    use crate::hid::{Button, Event, Key};
    use std::io::Write;
    use std::os::fd::OwnedFd;

    fn events(out: &[Local]) -> Vec<Event> {
        out.iter().filter_map(|local| local.event).collect()
    }

    #[test]
    fn only_external_complete_controls_and_a_matching_sibling() {
        let mask = |codes: &[usize]| {
            let mut keys = [0; 40];
            for &i in codes {
                keys[i / 8] |= 1 << (i % 8);
            }
            keys
        };
        let full = mask(&[16, 28, 30, 42, 44, 57]);
        assert!(role(USB, false, &full, 0) == Some(Role::Controls));
        assert!(role(5, true, &full, 3).is_none());
        assert!(role(0x19, true, &full, 3).is_none());
        assert!(role(USB, false, &mask(&[103, 113, 114, 115, 116, 164]), 0).is_none());
        assert!(role(USB, false, &mask(&[272]), 1).is_none());
        assert!(role(USB, false, &mask(&[272]), 3) == Some(Role::Controls));
        assert!(role(USB, true, &mask(&[115, 164]), 0) == Some(Role::Media));

        let (_, mut combined) = fake_node(Role::Controls);
        let (_, mut media) = fake_node(Role::Media);
        assert!(!sibling(std::slice::from_ref(&combined), &media));
        combined.port = port(b"usb-port-1/input0\0").map(<[u8]>::to_vec);
        media.port = port(b"usb-port-2/input1").map(<[u8]>::to_vec);
        assert!(!sibling(std::slice::from_ref(&combined), &media));
        media.port = port(b"usb-port-1/input2").map(<[u8]>::to_vec);
        assert!(sibling(&[combined], &media));
    }

    fn fake_node(role: Role) -> (UnixStream, Node) {
        let (writer, reader) = UnixStream::pair().unwrap();
        (
            writer,
            Node {
                file: File::from(OwnedFd::from(reader)),
                inode: 0,
                port: None,
                role,
                state: State::default(),
            },
        )
    }

    #[test]
    fn native_records_filter_the_separate_consumer_and_forget_an_unplugged_press() {
        let (mut writer, mut node) = fake_node(Role::Media);
        let mut out = Vec::new();
        for (code, value) in [(30u16, 1i32), (115, 1), (115, 2), (115, 2)] {
            let mut bytes = [0u8; RECORD];
            bytes[RECORD - 8..RECORD - 6].copy_from_slice(&1u16.to_ne_bytes());
            bytes[RECORD - 6..RECORD - 4].copy_from_slice(&code.to_ne_bytes());
            bytes[RECORD - 4..].copy_from_slice(&value.to_ne_bytes());
            writer.write_all(&bytes).unwrap();
        }
        drop(writer);
        while node.read(&mut out) {}
        node.disconnected(&mut out);
        assert!(events(&out) == [Event::Key(Key::Louder, Press::Down), Event::Cancel]);
        let (_, mut fresh) = fake_node(Role::Media);
        assert!(fresh.state.keys.key(115, 2).is_none());
        assert!(fresh.state.keys.key(115, 0).is_none());
        assert!(fresh.state.keys.key(115, 1).is_some());
    }

    #[test]
    fn an_incomplete_report_cancels_holds_and_waits_for_a_fresh_press() {
        let mut state = State::default();
        let mut out = Vec::new();
        for (kind, code, value) in [
            (1, 275, 1),
            (2, 0, 23),
            (0, 3, 0),
            (2, 0, 51),
            (1, 275, 1),
            (0, 0, 0),
            (1, 275, 2),
            (1, 275, 0),
            (1, 276, 1),
            (1, 276, 0),
            (0, 0, 0),
        ] {
            state.feed(kind, code, value, &mut out);
        }
        assert!(
            events(&out)
                == [
                    Event::Button(Button::Back, Press::Down),
                    Event::Cancel,
                    Event::Button(Button::Forward, Press::Down),
                    Event::Button(Button::Forward, Press::Up),
                ]
        );
    }

    #[test]
    fn paired_fine_and_coarse_reports_count_once() {
        let mut state = State::default();
        let mut out = Vec::new();
        for (code, value) in [
            (0, 9),
            (0, -3),
            (1, -7),
            (6, 1),
            (8, -1),
            (11, -18),
            (11, -4),
        ] {
            state.feed(2, code, value, &mut out);
        }
        assert!(out.is_empty());
        state.feed(0, 0, 0, &mut out);
        state.feed(2, 8, -2, &mut out);
        state.feed(0, 0, 0, &mut out);
        assert!(
            events(&out)
                == [
                    Event::Motion { dx: 6, dy: -7 },
                    Event::Wheel { x: 120, y: -22 },
                    Event::Wheel { x: 0, y: -240 }
                ]
        );
    }
}
