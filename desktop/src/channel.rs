// SPDX-License-Identifier: GPL-2.0-or-later
//! The wall between the desktop's helper (`serve`) and `lumo-desktop` (`Control`), over
//! Session::channel(). `visit` passes on to Base what comes through. Use a dedicated Unix
//! stream. Only a read-only image FD, damage and typed seat reports cross it.
//! Local byte order. Start with a single 'L' plus one SCM_RIGHTS descriptor.
//! The owner sends a separate socket for seat requests (three u32s) with marker I.
//! Each unsolicited frame has a count and x,y,width,height tuples. The next
//! poll sends + to release the held frame. Only one may be outstanding.
//! The count ASKED is no frame: a program in the desktop asks for the browser. It can come
//! between any two frames, has nothing after it and needs no +.
//! Reports of the keyboard and the mouse never wait for a helper that is too busy to read
//! them. What it has no room for is lost, and it then lets go of all keys first. Only what
//! somebody types on a phone waits here, and then everything after it does too, in its order.
//! The owner answers over the seat socket: OPEN and then marker W with the new window's
//! socket, or SHOW for the window that is there.
//! Any I/O or validation error terminates the session.
#[cfg(feature = "inside")]
use crate::{Bridge, request::Requests, window::Window};
use crate::{HEIGHT, Input, Rect, WIDTH, invalid};
use lumo_line::desktop::{receive_file, send_file};
#[cfg(feature = "inside")]
use lumo_line::typing::Stroke;
use lumo_line::typing::Typed;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
#[cfg(feature = "inside")]
use std::time::Instant;

const ASKED: u32 = u32::MAX;
const CANCEL: u32 = 4;
const OPEN: u32 = 9;
const SHOW: u32 = 10;
const CHAR: u32 = 11;
const STROKE: u32 = 12;
/// Reports that can wait behind a text, more than Base has at a time.
const ROOM: usize = 4096;

fn number(stream: &mut &UnixStream) -> Result<u32> {
    let mut raw = [0; 4];
    stream.read_exact(&mut raw)?;
    Ok(u32::from_ne_bytes(raw))
}

#[cfg(feature = "inside")]
fn word(bytes: &mut Vec<u8>, num: u32) {
    bytes.extend(num.to_ne_bytes());
}

fn wait(fds: &mut [libc::pollfd], millis: i32) -> Result<bool> {
    loop {
        // SAFETY: poll writes only the initialized pollfd slice.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, millis) };
        if n >= 0 {
            return Ok(n != 0);
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}
fn watch(fd: i32) -> libc::pollfd {
    libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    }
}

/// Inside the desktop. Only this client owns the Wayland connection. A frame
/// in the owner's hands prevents further writes to the image, never seat events.
#[cfg(feature = "inside")]
pub fn serve(mut stream: &UnixStream, mut bridge: Bridge) -> Result<()> {
    send_file(stream, b"L", Some(bridge.layer.reader.as_fd()))?;
    let input = receive_file(stream, b'I', false)?;
    let mut input = &UnixStream::from(std::os::fd::OwnedFd::from(input));
    let mut requests = Requests::open()?;
    let mut window = Window::default();
    let mut wakes = 0u32;
    let mut ready = true;
    loop {
        if ready {
            // Drain bytes already buffered in Wire before sleeping. No timer.
            if let Some(frame) = bridge.poll(Duration::ZERO)? {
                let mut reply = Vec::with_capacity(4 + 16 * frame.damage.len());
                word(&mut reply, frame.damage.len() as u32);
                for d in frame.damage {
                    for v in [d.x, d.y, d.width, d.height] {
                        word(&mut reply, v)
                    }
                }
                stream.write_all(&reply)?;
                ready = false;
            }
        }
        let mut fds = [
            watch(input.as_raw_fd()),
            watch(stream.as_raw_fd()),
            watch(if ready { bridge.wire.fd() } else { -1 }),
            watch(requests.socket.as_raw_fd()),
        ];
        wait(&mut fds, -1)?;
        wakes = wakes.wrapping_add(1);
        if fds[0].revents != 0 {
            let (op, a, b) = (
                number(&mut input)?,
                number(&mut input)?,
                number(&mut input)?,
            );
            match op {
                0 => {
                    stream.write_all(&0u32.to_ne_bytes())?;
                    return Ok(());
                }
                1 if a < 768 && b <= 2 => bridge.input(Input::Key {
                    code: a as u16,
                    value: b as i32,
                })?,
                2 => bridge.input(Input::Motion {
                    dx: a as i32,
                    dy: b as i32,
                })?,
                3 => bridge.input(Input::Wheel {
                    x: a as i32,
                    y: b as i32,
                })?,
                CANCEL => bridge.input(Input::Cancel)?,
                CHAR | STROKE => bridge.typed(typed(op, a, b)?)?,
                6 => {
                    bridge.input(Input::Cancel)?;
                    bridge.wire.sync()?;
                    input.write_all(&1u32.to_ne_bytes())?;
                }
                7 => input.write_all(&wakes.to_ne_bytes())?,
                8 => {
                    let closed = crate::windows::close_all(Duration::from_secs(2)).unwrap_or(false);
                    input.write_all(&u32::from(closed).to_ne_bytes())?;
                }
                OPEN => {
                    let line = receive_file(input, b'W', false)?;
                    // Without the program the other end closes, and that says enough.
                    let _ = window.open(line);
                }
                SHOW => {
                    let _ = window.show();
                }
                _ => return Err(invalid("bad desktop input")),
            }
        }
        if fds[3].revents != 0 && requests.browser(Instant::now())? {
            stream.write_all(&ASKED.to_ne_bytes())?;
        }
        if fds[1].revents != 0 {
            let mut ack = [0];
            stream.read_exact(&mut ack)?;
            if ready || ack != *b"+" {
                return Err(invalid("unexpected frame acknowledgement"));
            }
            ready = true;
        }
    }
}

/// Split after attach. No mutex, response or picture wait in the input path.
pub struct Control<'s> {
    keys: Sender,
    frames: Receiver<'s>,
}
pub struct Sender {
    failed: bool,
    /// The helper has missed a report and still has to let go of all keys.
    lost: bool,
    /// Typed on a phone, and whatever came after it.
    waiting: VecDeque<[u8; 12]>,
    hidden: Arc<AtomicBool>,
    stream: UnixStream,
}
pub struct Receiver<'s> {
    hidden: Arc<AtomicBool>,
    stream: &'s UnixStream,
    pixels: File,
    held: bool,
    asked: bool,
}

impl<'s> Control<'s> {
    pub fn attach(stream: &'s UnixStream) -> Result<Self> {
        Self::attach_inner(stream, Arc::default())
    }
    pub fn for_session(session: &'s crate::session::Session) -> Result<Self> {
        Self::attach_inner(session.channel(), session.hidden.clone())
    }
    fn attach_inner(stream: &'s UnixStream, hidden: Arc<AtomicBool>) -> Result<Self> {
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        let pixels = receive_file(stream, b'L', true)?;
        let (keys, other) = UnixStream::pair()?;
        send_file(stream, b"I", Some(other.as_fd()))?;
        let timeout = Some(Duration::from_secs(2));
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        keys.set_write_timeout(Some(Duration::from_millis(250)))?;
        keys.set_read_timeout(Some(Duration::from_millis(2250)))?;
        Ok(Self {
            keys: Sender {
                failed: false,
                lost: false,
                waiting: VecDeque::new(),
                stream: keys,
                hidden: hidden.clone(),
            },
            frames: Receiver {
                hidden,
                stream,
                pixels,
                held: false,
                asked: false,
            },
        })
    }
    pub fn split(self) -> (Sender, Receiver<'s>) {
        (self.keys, self.frames)
    }
    pub fn input(&mut self, event: Input) -> Result<()> {
        self.keys.input(event)
    }
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<Update<'_>>> {
        self.frames.poll(timeout)
    }
    pub fn stop(self) -> Result<()> {
        let (keys, mut frames) = self.split();
        keys.stop()?;
        // Drain one outstanding frame, a request and the stop marker, so a fixture
        // can safely reuse its original stream for a second connection.
        for _ in 0..3 {
            let n = number(&mut frames.stream)?;
            if n != ASKED && frames.read_frame(n)?.is_none() {
                return Ok(());
            }
        }
        Err(invalid("missing desktop stop marker"))
    }
}
#[cfg(feature = "inside")]
fn typed(op: u32, a: u32, b: u32) -> Result<Typed> {
    let known = match (op, b) {
        (CHAR, 0) => Typed::char(a),
        (STROKE, _) => match (a.try_into(), b.try_into()) {
            (Ok(code), Ok(mods)) => Stroke::new(code, mods).map(Typed::Stroke),
            _ => None,
        },
        _ => None,
    };
    known.ok_or_else(|| invalid("bad typing"))
}
fn words(op: u32, a: i32, b: i32) -> [u8; 12] {
    let mut bytes = [0; 12];
    bytes[..4].copy_from_slice(&op.to_ne_bytes());
    bytes[4..8].copy_from_slice(&a.to_ne_bytes());
    bytes[8..].copy_from_slice(&b.to_ne_bytes());
    bytes
}
impl Sender {
    fn request(&mut self, op: u32, a: i32, b: i32) -> Result<()> {
        if self.failed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let result = self.stream.write_all(&words(op, a, b));
        self.failed = result.is_err();
        result
    }
    pub fn input(&mut self, event: Input) -> Result<()> {
        if self.hidden.load(Ordering::Acquire) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let (op, a, b) = match event {
            Input::Key { code, value } if code < 768 && (0..=2).contains(&value) => {
                (1, i32::from(code), value)
            }
            Input::Motion { dx, dy } => (2, dx, dy),
            Input::Wheel { x, y } => (3, x, y),
            Input::Cancel => (CANCEL, 0, 0),
            _ => return Ok(()),
        };
        if event == Input::Cancel {
            // The TV has taken the keys. What it has sent before is not for later.
            self.waiting.clear();
        }
        self.catch_up()?;
        if !self.waiting.is_empty() {
            self.keep(words(op, a, b));
            return Ok(());
        }
        self.lost = self.lost || !self.offer(words(op, a, b))?;
        Ok(())
    }
    /// From a phone, which has already heard that it is done. So this waits for room.
    pub fn typed(&mut self, typed: Typed) -> Result<()> {
        if self.hidden.load(Ordering::Acquire) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let words = match typed {
            Typed::Char(char) => words(CHAR, u32::from(char) as i32, 0),
            Typed::Stroke(stroke) => words(STROKE, stroke.code().into(), stroke.mods().into()),
        };
        self.catch_up()?;
        if self.lost || !self.waiting.is_empty() || !self.offer(words)? {
            self.keep(words);
        }
        Ok(())
    }
    fn keep(&mut self, words: [u8; 12]) {
        if self.waiting.len() < ROOM {
            self.waiting.push_back(words);
        } else {
            self.waiting.clear();
            self.lost = true;
        }
    }
    /// Whether something was lost or waits. `catch_up` has to run again soon then, also
    /// without another report: the lost one can be the release of a key.
    pub fn is_behind(&self) -> bool {
        self.lost || !self.waiting.is_empty()
    }
    /// If there is room again, lets go of all keys after a loss and sends what waits.
    pub fn catch_up(&mut self) -> Result<()> {
        if self.hidden.load(Ordering::Acquire) {
            return Ok(());
        }
        self.lost = self.lost && !self.offer(words(CANCEL, 0, 0))?;
        while !self.lost
            && let Some(&words) = self.waiting.front()
            && self.offer(words)?
        {
            self.waiting.pop_front();
        }
        Ok(())
    }
    /// False if there is no room now. A stream socket takes twelve bytes whole or not at all.
    fn offer(&mut self, bytes: [u8; 12]) -> Result<bool> {
        if self.failed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        // SAFETY: the kernel reads only this array during the call.
        let sent = unsafe {
            libc::send(
                self.stream.as_raw_fd(),
                bytes.as_ptr().cast(),
                bytes.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            )
        };
        if sent == bytes.len() as isize {
            return Ok(true);
        }
        let error = match sent {
            0.. => io::ErrorKind::WriteZero.into(),
            _ => io::Error::last_os_error(),
        };
        if error.kind() == io::ErrorKind::WouldBlock {
            return Ok(false);
        }
        self.failed = true;
        Err(error)
    }
    /// Starts the browser's window in the desktop, with `line` for its requests and replies.
    pub fn open_window(&mut self, line: &UnixStream) -> Result<()> {
        self.request(OPEN, 0, 0)?;
        let sent = send_file(&self.stream, b"W", Some(line.as_fd()));
        self.failed = sent.is_err();
        sent
    }
    /// Brings that window to the front.
    pub fn show_window(&mut self) -> Result<()> {
        self.request(SHOW, 0, 0)
    }
    pub fn stop(mut self) -> Result<()> {
        self.request(0, 0, 0)
    }
    fn query(&mut self, op: u32) -> Result<u32> {
        self.request(op, 0, 0)?;
        // A late release reply must never authorize a close on a later query.
        let result = number(&mut &self.stream);
        self.failed = result.is_err();
        result
    }
    pub fn wakeups(&mut self) -> Result<u32> {
        self.query(7)
    }
    pub fn release(&mut self) -> Result<()> {
        self.waiting.clear();
        if self.query(6)? != 1 {
            return Err(invalid("no seat release"));
        }
        Ok(())
    }
    pub fn close_windows(&mut self) -> Result<bool> {
        Ok(self.query(8)? == 1)
    }
}
impl Receiver<'_> {
    /// The checked, read-only picture file for another process of Lumo.
    pub fn picture(&self) -> Result<File> {
        self.pixels.try_clone()
    }
    /// Whether somebody has asked for the browser since the last call. `poll` finds out.
    pub fn browser_asked(&mut self) -> bool {
        std::mem::take(&mut self.asked)
    }
    /// Acknowledge only after all reads of the previous Update have ended.
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<Update<'_>>> {
        if self.hidden.load(Ordering::Acquire) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        if self.held {
            self.stream.write_all(b"+")?;
            self.held = false;
        }
        if !wait(
            &mut [watch(self.stream.as_raw_fd())],
            timeout.as_millis().min(i32::MAX as u128) as i32,
        )? {
            return Ok(None);
        }
        if self.hidden.load(Ordering::Acquire) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = number(&mut self.stream)?;
        if n == ASKED {
            self.asked = true;
            return Ok(None);
        }
        self.read_frame(n)?
            .map(Some)
            .ok_or(io::ErrorKind::UnexpectedEof.into())
    }
    /// On return to the desktop repaint the retained image immediately,
    /// before waiting for fresh damage. Only valid while the owner holds the frame.
    pub fn retained(&self) -> Result<Update<'_>> {
        if self.hidden.load(Ordering::Acquire) || !self.held {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(Update {
            pixels: &self.pixels,
            damage: vec![Rect {
                x: 0,
                y: 0,
                width: WIDTH,
                height: HEIGHT,
            }],
        })
    }
    fn read_frame(&mut self, n: u32) -> Result<Option<Update<'_>>> {
        if n == 0 {
            return Ok(None);
        }
        self.held = true;
        if n > 4096 {
            return Err(invalid("excessive damage"));
        }
        let mut damage = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let d = Rect {
                x: number(&mut self.stream)?,
                y: number(&mut self.stream)?,
                width: number(&mut self.stream)?,
                height: number(&mut self.stream)?,
            };
            if d.x >= WIDTH
                || d.y >= HEIGHT
                || d.width == 0
                || d.height == 0
                || d.width > WIDTH - d.x
                || d.height > HEIGHT - d.y
            {
                return Err(invalid("invalid desktop damage"));
            }
            damage.push(d);
        }
        Ok(Some(Update {
            damage,
            pixels: &self.pixels,
        }))
    }
}

pub struct Update<'a> {
    pub damage: Vec<Rect>,
    pixels: &'a File,
}

impl Update<'_> {
    /// Read into a row of the owner's ordinary memory. Never mmap a file supplied
    /// by the less privileged process. A shortened file returns an error.
    pub fn row(&self, x: u32, y: u32, out: &mut [u32]) -> Result<()> {
        if x >= WIDTH || y >= HEIGHT || out.len() > (WIDTH - x) as usize {
            return Err(invalid("row outside frame"));
        }
        // SAFETY: Identical byte length. All bit patterns are valid u32s.
        let dst = unsafe {
            std::slice::from_raw_parts_mut(out.as_mut_ptr().cast(), std::mem::size_of_val(out))
        };
        self.pixels
            .read_exact_at(dst, u64::from((y * WIDTH + x) * 4))
    }

    /// More than half of nine rows is black, so there is no wallpaper yet.
    pub fn is_bare(&self) -> Result<bool> {
        let (mut row, mut black) = ([0; WIDTH as usize], 0);
        for part in 0..9 {
            self.row(0, HEIGHT / 9 * part + HEIGHT / 18, &mut row)?;
            black += row.iter().filter(|&&p| p & 0x00f8_f8f8 == 0).count();
        }
        Ok(black > row.len() * 9 / 2)
    }
}

#[cfg(all(test, feature = "inside"))]
mod tests {
    use super::*;
    use crate::FRAME_BYTES;
    use std::os::unix::fs::FileExt;

    #[test]
    fn read_only_frame_and_bounded_rows() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let (writer, reader) =
            crate::layer::private_file(&std::env::temp_dir(), FRAME_BYTES as u64)?;
        writer.write_all_at(&0xff812345u32.to_ne_bytes(), 4)?;
        send_file(&a, b"L", Some(reader.as_fd()))?;
        let mut owner = Control::attach(&b)?;
        owner.input(Input::Key {
            code: 102,
            value: 1,
        })?;
        let peer = UnixStream::from(std::os::fd::OwnedFd::from(receive_file(&a, b'I', false)?));
        let mut s = &peer;
        assert_eq!(
            (number(&mut s)?, number(&mut s)?, number(&mut s)?),
            (1, 102, 1)
        );
        let mut reply = vec![];
        for field in [1, 1, 0, 1, 1] {
            word(&mut reply, field);
        }
        let (line, mut window) = UnixStream::pair()?;
        owner.keys.open_window(&line)?;
        drop(line);
        for expected in [OPEN, 0, 0] {
            assert_eq!(number(&mut s)?, expected);
        }
        writeln!(receive_file(&peer, b'W', false)?, "x")?;
        let mut said = [0; 2];
        window.read_exact(&mut said)?;
        assert_eq!(&said, b"x\n", "the window has the other end");
        // A request comes between two frames and changes nothing about them.
        (&a).write_all(&ASKED.to_ne_bytes())?;
        assert!(owner.poll(Duration::ZERO)?.is_none());
        assert!(owner.frames.browser_asked() && !owner.frames.browser_asked());
        (&a).write_all(&reply)?;
        let frame = owner.poll(Duration::ZERO)?.unwrap();
        assert_eq!(frame.damage[0].x, 1);
        let mut pixel = [0];
        frame.row(1, 0, &mut pixel)?;
        assert_eq!(pixel, [0xff812345]);
        assert!(frame.row(WIDTH, 0, &mut pixel).is_err());
        // Black with a pointer or a panel, and then with a dark wallpaper.
        let wide = WIDTH as usize * 4;
        writer.write_all_at(&vec![0xff; wide * 200], (wide * 880) as u64)?;
        assert!(frame.is_bare()?);
        writer.write_all_at(&vec![0x18; wide * 600], (wide * 100) as u64)?;
        assert!(!frame.is_bare()?);
        writer.set_len(0)?;
        assert_eq!(
            frame.row(1, 0, &mut pixel).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        Ok(())
    }

    #[test]
    fn a_busy_helper_loses_reports_and_then_lets_go_of_the_keys() -> Result<()> {
        let (stream, mut helper) = UnixStream::pair()?;
        let mut keys = Sender {
            failed: false,
            lost: false,
            waiting: VecDeque::new(),
            hidden: Arc::default(),
            stream,
        };
        let press = Input::Key { code: 30, value: 1 };
        let mut sent = 0;
        while !keys.is_behind() {
            keys.input(press)?;
            sent += 1;
        }
        // Still no room, and no error that would end the desktop.
        keys.input(Input::Key { code: 30, value: 0 })?;
        keys.catch_up()?;
        assert!(keys.is_behind());
        let mut read = |count: usize| -> Result<Vec<u8>> {
            let mut bytes = vec![0; 12 * count];
            helper.read_exact(&mut bytes)?;
            Ok(bytes)
        };
        assert_eq!(read(sent - 1)?, words(1, 30, 1).repeat(sent - 1));
        keys.input(press)?;
        assert!(!keys.is_behind());
        assert_eq!(read(2)?, [words(CANCEL, 0, 0), words(1, 30, 1)].concat());
        drop(helper);
        assert!(keys.input(press).is_err(), "nobody is there any more");
        Ok(())
    }

    #[test]
    fn a_text_waits_for_a_busy_helper_and_a_click_waits_behind_it() -> Result<()> {
        let (stream, mut helper) = UnixStream::pair()?;
        let mut keys = Sender {
            failed: false,
            lost: false,
            waiting: VecDeque::new(),
            hidden: Arc::default(),
            stream,
        };
        let mut chars = ('a'..='z').cycle();
        let mut sent = Vec::new();
        while keys.waiting.len() < 20 {
            let char = chars.next().unwrap();
            keys.typed(Typed::Char(char))?;
            sent.extend(words(CHAR, char as i32, 0));
        }
        keys.input(Input::Key {
            code: 272,
            value: 1,
        })?;
        keys.typed(Typed::Stroke(Stroke::named("TAB", 0).unwrap()))?;
        sent.extend([words(1, 272, 1), words(STROKE, 15, 0)].concat());
        assert!(keys.is_behind() && !keys.lost);
        let mut read = vec![0; sent.len()];
        let half = sent.len() / 24 * 12;
        helper.read_exact(&mut read[..half])?;
        keys.catch_up()?;
        assert!(!keys.is_behind());
        helper.read_exact(&mut read[half..])?;
        assert_eq!(read, sent);
        for (op, a, b) in [
            (CHAR, 10, 0),
            (CHAR, 97, 1),
            (STROKE, 14, 3),
            (STROKE, 1 << 16, 0),
        ] {
            assert!(typed(op, a, b).is_err());
        }
        // The TV takes the keys, and nothing is typed into what comes next.
        while !keys.is_behind() {
            keys.typed(Typed::Char('x'))?;
        }
        keys.input(Input::Cancel)?;
        assert!(keys.waiting.is_empty() && keys.lost);
        Ok(())
    }

    #[test]
    fn delayed_release_is_never_a_close_vote() -> Result<()> {
        let (stream, mut peer) = UnixStream::pair()?;
        stream.set_nonblocking(true)?;
        let mut keys = Sender {
            stream,
            hidden: Arc::default(),
            failed: false,
            lost: false,
            waiting: VecDeque::new(),
        };
        assert_eq!(
            keys.release().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        peer.write_all(&1u32.to_ne_bytes())?;
        assert_eq!(
            keys.close_windows().unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
        Ok(())
    }
    #[test]
    fn reject_mutable_frame() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let (writer, _) = crate::layer::private_file(&std::env::temp_dir(), FRAME_BYTES as u64)?;
        send_file(&a, b"L", Some(writer.as_fd()))?;
        assert!(Control::attach(&b).is_err());
        Ok(())
    }
}
