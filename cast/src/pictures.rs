// SPDX-License-Identifier: GPL-2.0-or-later
//! A single private frame in RAM. The decoder hands ownership to the screen
//! with a six-byte description. Non-square or scheduled pictures append
//! the two u16s of sample aspect ratio. Scheduled pictures also append an
//! absolute exchange time. Only the return byte lets it write again.
//! After the last copy or upload it asks separately whether that frame
//! reached the layer. Preparation can overlap a previous frame's exchange.
//! No addresses, file names, strides or sizes chosen by the sender.
mod storage;

use crate::frames::{Aspect, HEIGHT, WIDTH};
use crate::helper;
use std::fs::File;
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
#[cfg(feature = "gpu-video")]
pub(crate) use storage::{Mapping, send_file};

/// Start copying and painting up to one 60 Hz refresh before submission.
/// The screen and decoder share the kernel's monotonic clock. No sender
/// timestamp can make the compositor sleep longer than this interval.
pub const PREPARE: Duration = Duration::from_micros(16_667);

fn monotonic_us() -> Option<u64> {
    let mut stamp = std::mem::MaybeUninit::uninit();
    // SAFETY: clock_gettime fills one timespec on success.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, stamp.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: the clock query succeeded.
    let stamp = unsafe { stamp.assume_init() };
    u64::try_from(stamp.tv_sec)
        .ok()?
        .checked_mul(1_000_000)?
        .checked_add(u64::try_from(stamp.tv_nsec).ok()? / 1_000)
}

fn until(target: u64, now: u64) -> Duration {
    let remaining = Duration::from_micros(target.saturating_sub(now));
    if remaining <= PREPARE {
        remaining
    } else {
        Duration::ZERO
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub width: usize,
    pub height: usize,
    pub full: bool,
    pub sd: bool,
    pub aspect: Aspect,
}

impl Shape {
    pub fn new([width, height, full, sd]: [i32; 4]) -> Option<Self> {
        // An upright picture has the long side of the screen from top to bottom.
        let [short, long] = [width.min(height), width.max(height)];
        if !(2..=HEIGHT as i32).contains(&short)
            || long > WIDTH as i32
            || (width | height) & 1 != 0
            || !matches!(full, 0 | 1)
            || !matches!(sd, 0 | 1)
        {
            return None;
        }
        Some(Self {
            width: width as usize,
            height: height as usize,
            full: full == 1,
            sd: sd == 1,
            aspect: Aspect::SQUARE,
        })
    }

    pub fn with_aspect(mut self, num: i32, den: i32) -> Self {
        self.aspect = Aspect::new(self.width, self.height, num, den);
        self
    }

    pub fn bytes(self) -> usize {
        self.width * self.height * 3 / 2
    }

    /// Only square-pixel HD can use fixed blocks and the ARM scaler.
    pub fn hd(self) -> bool {
        self.aspect == Aspect::SQUARE
            && matches!((self.width, self.height), (1280, 720) | (1920, 1080))
    }

    fn describe(self) -> [u8; 10] {
        let [x, y] = (self.width as u16).to_le_bytes();
        let [a, b] = (self.height as u16).to_le_bytes();
        let [n, m] = self.aspect.0.to_le_bytes();
        let [d, e] = self.aspect.1.to_le_bytes();
        [x, y, a, b, self.full.into(), self.sd.into(), n, m, d, e]
    }

    fn read([x, y, a, b, full, sd, n, m, d, e]: [u8; 10]) -> Result<Self> {
        Self::new([
            u16::from_le_bytes([x, y]).into(),
            u16::from_le_bytes([a, b]).into(),
            full.into(),
            sd.into(),
        ])
        .map(|shape| {
            shape.with_aspect(
                u16::from_le_bytes([n, m]).into(),
                u16::from_le_bytes([d, e]).into(),
            )
        })
        .ok_or(ErrorKind::InvalidData.into())
    }
}

const CONTROL: &str = "LUMO_PICTURE_CONTROL";
const PIXELS: &str = "LUMO_PICTURE_PIXELS";
const MAX: u64 = WIDTH as u64 * HEIGHT as u64 * 3 / 2;
const COPIED: u8 = 1;
const EXCHANGED: u8 = 2;
// Neither the all-zero clear nor a valid picture description.
const DRAIN: [u8; 6] = [0, 0, 0, 0, 0, EXCHANGED];

enum Header {
    Drain,
    Picture(Option<Shape>, Option<u64>),
}

#[derive(Clone, Copy)]
enum Waiting {
    Copy,
    Exchange,
    Cancel,
}

pub struct Channel {
    pub control: File,
    pixels: File,
    writer: Option<storage::Mapping>,
    waiting: Option<Waiting>,
    header: Option<Header>,
    exchange_at: Option<u64>,
    received: bool,
}

impl Channel {
    pub fn pair() -> Result<(Self, Self)> {
        Self::sides(Path::new("/dev/shm/lumo-picture"))
    }

    #[cfg(test)]
    pub fn test_pair() -> Result<(Self, Self)> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = std::env::temp_dir().join(format!(
            "lumo-frame-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let (mut screen, mut player) = Self::sides(&name)?;
        // Exercise the same shutdown as the two exec'd helpers. Other
        // concurrent test children can still have a duplicate until exec.
        screen.received = true;
        player.received = true;
        Ok((player.with_writer()?, screen))
    }

    /// The launcher starts the screen first. Both helpers inherit a
    /// read-only reference. Only the player has a queued write handle.
    fn sides(path: &Path) -> Result<(Self, Self)> {
        let (screen, player) = helper::connection()?;
        let screen = File::from(screen);
        let pixels = storage::create(path, &screen)?;
        let side = |control, pixels| Self {
            control,
            pixels,
            writer: None,
            waiting: None,
            header: None,
            exchange_at: None,
            received: false,
        };
        Ok((
            side(screen, pixels.try_clone()?),
            side(File::from(player), pixels),
        ))
    }

    pub fn prepare(&self, cmd: &mut Command) {
        cmd.env(CONTROL, self.control.as_raw_fd().to_string())
            .env(PIXELS, self.pixels.as_raw_fd().to_string());
    }

    pub fn inherit(&self) -> Result<()> {
        for file in [&self.control, &self.pixels] {
            // SAFETY: single-threaded helper child. Keep only these two
            // descriptors across this exec in addition to its standard I/O.
            super::check(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) })?;
        }
        Ok(())
    }

    pub fn receive() -> Result<Option<Self>> {
        let Some(first) = std::env::var_os(CONTROL) else {
            return Ok(None);
        };
        let parse = |s: std::ffi::OsString| {
            s.to_str()
                .and_then(|x| x.parse::<i32>().ok())
                .filter(|&x| x > 2)
                .ok_or(ErrorKind::InvalidInput)
        };
        let a = parse(first)?;
        let b = parse(std::env::var_os(PIXELS).ok_or(ErrorKind::InvalidInput)?)?;
        if a == b {
            return Err(ErrorKind::InvalidInput.into());
        }
        let copy = |fd| {
            // SAFETY: fcntl duplicates a valid descriptor or fails. Own
            // only the new descriptor, even on a standalone invocation.
            let n = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
            super::check(n)?;
            // SAFETY: n is a fresh, owned descriptor.
            Ok::<File, std::io::Error>(unsafe { File::from_raw_fd(n) })
        };
        let control = copy(a)?;
        let pixels = copy(b)?;
        storage::reader(&pixels)?;
        Ok(Some(Self {
            control,
            pixels,
            writer: None,
            waiting: None,
            header: None,
            exchange_at: None,
            received: true,
        }))
    }

    pub fn receive_writer() -> Result<Self> {
        Self::receive()?
            .ok_or(ErrorKind::NotConnected)?
            .with_writer()
    }

    fn with_writer(mut self) -> Result<Self> {
        self.writer = Some(storage::Mapping::receive(&self.control, &self.pixels)?);
        Ok(self)
    }

    pub fn reader(&self) -> Result<&File> {
        storage::reader(&self.pixels)
    }

    pub fn ready(&mut self) -> Result<bool> {
        while let Some(expected) = self.waiting {
            let mut ack = [0; 2];
            // SAFETY: receive one byte plus space to reject a longer
            // acknowledgement. Never block sound while the screen is busy.
            let n = unsafe {
                libc::recv(
                    self.control.as_raw_fd(),
                    ack.as_mut_ptr().cast(),
                    ack.len(),
                    libc::MSG_DONTWAIT,
                )
            };
            if n < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == ErrorKind::WouldBlock {
                    return Ok(false);
                }
                return Err(error);
            }
            if n != 1 {
                return Err(ErrorKind::BrokenPipe.into());
            }
            self.waiting = match (expected, ack[0]) {
                (Waiting::Copy | Waiting::Cancel, COPIED) | (Waiting::Exchange, EXCHANGED) => None,
                // The exchange completed just before the clear reached
                // the screen. Only the clear receipt releases this wait.
                (Waiting::Cancel, EXCHANGED) => Some(Waiting::Copy),
                _ => return Err(ErrorKind::BrokenPipe.into()),
            };
        }
        Ok(true)
    }

    pub fn send(&mut self, picture: Option<(Shape, &[u8])>) -> Result<()> {
        self.publish_mapped(picture.map(|(shape, _)| shape), Duration::ZERO, |pixels| {
            if let Some((_, bytes)) = picture {
                if bytes.len() != pixels.len() {
                    return Err(ErrorKind::InvalidInput.into());
                }
                pixels.copy_from_slice(bytes);
            }
            Ok(true)
        })
        .map(drop)
    }

    /// Do not lend the mapping until the reader released the previous
    /// picture. The decoder receives only this picture's packed extent.
    pub fn publish_mapped(
        &mut self,
        picture: Option<Shape>,
        ahead: Duration,
        fill: impl FnOnce(&mut [u8]) -> Result<bool>,
    ) -> Result<bool> {
        if self.waiting.is_some() {
            return Err(ErrorKind::WouldBlock.into());
        }
        if let Some(shape) = picture {
            // Charge the write, copy and composition to the same budget.
            let target = if !ahead.is_zero() && ahead <= PREPARE {
                monotonic_us().and_then(|t| t.checked_add(ahead.as_micros() as u64))
            } else {
                None
            };
            let writer = self.writer.as_mut().ok_or(ErrorKind::PermissionDenied)?;
            if !fill(writer.pixels(shape.bytes())?)? {
                return Ok(false);
            }
            let mut msg = [0; 18];
            msg[..10].copy_from_slice(&shape.describe());
            let length = if let Some(at) = target {
                msg[10..].copy_from_slice(&at.to_le_bytes());
                18
            } else if shape.aspect == Aspect::SQUARE {
                6
            } else {
                10
            };
            self.control.write_all(&msg[..length])?;
        } else {
            self.control.write_all(&[0; 6])?;
        }
        self.waiting = Some(Waiting::Copy);
        Ok(true)
    }

    /// Only once per clip, after the copy receipt for the final frame.
    pub fn drain(&mut self) -> Result<()> {
        if self.waiting.is_some() {
            return Err(ErrorKind::WouldBlock.into());
        }
        self.control.write_all(&DRAIN)?;
        self.waiting = Some(Waiting::Exchange);
        Ok(())
    }

    /// The old page may never arrive. A stop or seek can still clear a
    /// pending exchange because the RAM copy has already finished.
    pub fn cancel_drain(&mut self) -> Result<bool> {
        if !matches!(self.waiting, Some(Waiting::Exchange)) {
            return Ok(false);
        }
        self.control.write_all(&[0; 6])?;
        self.waiting = Some(Waiting::Cancel);
        Ok(true)
    }

    fn read_header(&mut self) -> Result<Header> {
        if let Some(header) = self.header.take() {
            return Ok(header);
        }
        // Leave the aspect bytes zero for a six-byte packet. The extra
        // byte catches oversized packets even on a truncating socket.
        let mut msg = [0; 19];
        match self.control.read(&mut msg)? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            6 if msg[..6] == DRAIN => Ok(Header::Drain),
            6 if msg[..6] == [0; 6] => Ok(Header::Picture(None, None)),
            n @ (6 | 10 | 18) => {
                let shape = Shape::read(msg[..10].try_into().unwrap())?;
                let at = (n == 18).then(|| u64::from_le_bytes(msg[10..18].try_into().unwrap()));
                Ok(Header::Picture(Some(shape), at))
            }
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    /// Consume a drain request or leave the picture ready for `take`.
    pub fn drain_requested(&mut self) -> Result<bool> {
        let header = self.read_header()?;
        if matches!(header, Header::Drain) {
            return Ok(true);
        }
        self.header = Some(header);
        Ok(false)
    }

    pub fn exchanged(&mut self) -> Result<()> {
        self.control.write_all(&[EXCHANGED])
    }

    pub fn take(&mut self, pixels: &mut Vec<u8>) -> Result<Option<Shape>> {
        self.consume(|shape, file| {
            pixels.resize(shape.bytes(), 0);
            file.read_exact_at(pixels, 0)
        })
    }

    /// Release the shared frame only after the CPU copy or GPU upload
    /// succeeds. The final display exchange still has a separate receipt.
    pub fn consume(
        &mut self,
        use_frame: impl FnOnce(Shape, &File) -> Result<()>,
    ) -> Result<Option<Shape>> {
        let Header::Picture(picture, at) = self.read_header()? else {
            return Err(ErrorKind::InvalidData.into());
        };
        if let Some(shape) = picture {
            use_frame(shape, self.reader()?)?;
        }
        self.control.write_all(&[COPIED])?;
        self.exchange_at = at;
        Ok(picture)
    }

    /// A delayed browser page or an ordinary redraw must never repeat a wait.
    pub fn wait_before_exchange(&mut self) {
        if let Some(at) = self.exchange_at.take()
            && let Some(now) = monotonic_us()
        {
            let delay = until(at, now);
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
        }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        if self.received {
            // A child may give up on video and keep showing the Cast page.
            // Shut down even the inherited copy of its socket so the other
            // child never waits for an acknowledgement that cannot arrive.
            // SAFETY: control is still open. Never do this in the launcher.
            unsafe { libc::shutdown(self.control.as_raw_fd(), libc::SHUT_RDWR) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_unbounded_or_fractional_planes() {
        for args in [
            [0, 2, 0, 0],
            [-4, 2, 0, 0],
            [640, 361, 0, 0],
            [1922, 1080, 0, 0],
            [1920, 1082, 0, 0],
            [1082, 1920, 0, 0],
            [1080, 1922, 0, 0],
            [2, 0, 0, 0],
            [2, 2, 1, 2],
        ] {
            assert!(Shape::new(args).is_none(), "{args:?}");
        }
        for size in [[1920, 1080], [1080, 1920]] {
            let max = Shape::new([size[0], size[1], 1, 0]).unwrap();
            assert_eq!(max.bytes() as u64, MAX);
            assert_eq!(Shape::read(max.describe()).unwrap(), max);
        }
        assert!(Shape::read([255; 10]).is_err());
    }

    #[test]
    fn sample_ratio_never_changes_the_storage_limit() {
        let shape = Shape::new([1920, 1080, 0, 0]).unwrap();
        for (n, d) in [
            (1, 0),
            (0, 1),
            (3, 3),
            (-1, 2),
            (1, -2),
            (i32::MAX, 8),
            (65535, 1),
            (1, 65535),
        ] {
            assert_eq!(shape.with_aspect(n, d), shape);
        }
        for (n, d, expected) in [
            (65535, 65534, (1920, 1080)),
            (65534, 32767, (1920, 540)),
            (32767, 65534, (960, 1080)),
        ] {
            let frame = shape.with_aspect(n, d);
            assert_eq!(frame.bytes() as u64, MAX);
            assert_eq!(Shape::read(frame.describe()).unwrap(), frame);
            assert_eq!(frame.aspect.fit(frame.width, frame.height), expected);
        }
    }

    #[test]
    fn untimed_packets_still_use_six_or_ten_bytes() -> Result<()> {
        let (mut sender, mut receiver) = Channel::test_pair()?;
        let square = Shape::new([16, 8, 0, 1]).unwrap();
        let sample = vec![124; square.bytes()];
        for (shape, length) in [(square, 6), (square.with_aspect(8, 9), 10)] {
            sender.send(Some((shape, &sample)))?;
            let mut msg = [0; 11];
            assert_eq!(receiver.control.read(&mut msg)?, length);
            receiver.control.write_all(&[COPIED])?;
            assert!(sender.ready()?);
            sender.control.write_all(&msg[..length])?;
            assert!(!receiver.drain_requested()?);
            let mut received = vec![];
            assert_eq!(receiver.take(&mut received)?, Some(shape));
            assert_eq!(received, sample);
            sender.control.read_exact(&mut msg[..1])?;
        }
        for length in [5, 7, 8, 9, 10, 11, 17, 18, 19, 22] {
            sender.control.write_all(&[0; 22][..length])?;
            assert_eq!(
                receiver.take(&mut vec![]).unwrap_err().kind(),
                ErrorKind::InvalidData
            );
        }
        Ok(())
    }

    #[test]
    fn scheduled_frames_charge_the_copy_and_never_hold_a_clear() -> Result<()> {
        assert_eq!(until(5, 8), Duration::ZERO);
        assert_eq!(until(8, 5), Duration::from_micros(3));
        assert_eq!(until(100_000, 83_333), PREPARE);
        assert_eq!(until(100_000, 83_332), Duration::ZERO);
        assert_eq!(until(u64::MAX, 0), Duration::ZERO);
        let (mut sender, mut receiver) = Channel::test_pair()?;
        let shape = Shape::new([16, 8, 0, 1]).unwrap();
        for shape in [shape, shape.with_aspect(8, 9)] {
            let before = monotonic_us().unwrap();
            let mut filling = 0;
            sender.publish_mapped(Some(shape), PREPARE, |_| {
                filling = monotonic_us().unwrap();
                Ok(true)
            })?;
            assert!(!receiver.drain_requested()?);
            assert_eq!(receiver.take(&mut vec![])?, Some(shape));
            let at = receiver.exchange_at.unwrap();
            assert!((before..=filling).contains(&(at - PREPARE.as_micros() as u64)));
            assert!(sender.ready()?);
            sender.send(None)?;
            assert!(receiver.take(&mut vec![])?.is_none());
            assert_eq!(receiver.exchange_at, None);
            assert!(sender.ready()?);
        }
        receiver.exchange_at = Some(u64::MAX);
        receiver.wait_before_exchange();
        assert_eq!(receiver.exchange_at, None);
        Ok(())
    }

    #[test]
    fn wait_for_the_screen_before_reusing_a_frame() {
        let (mut sender, mut receiver) = Channel::test_pair().unwrap();
        let shape = Shape::new([16, 8, 0, 1]).unwrap();
        let sample = vec![124; shape.bytes()];
        let mut bytes = vec![];
        sender.send(Some((shape, &sample))).unwrap();
        assert!(!sender.ready().unwrap());
        assert!(sender.send(None).is_err());
        assert_eq!(receiver.take(&mut bytes).unwrap(), Some(shape));
        assert_eq!(bytes, sample);
        assert!(sender.ready().unwrap());
        sender.send(None).unwrap();
        assert_eq!(receiver.take(&mut bytes).unwrap(), None);
        assert!(sender.ready().unwrap());
    }

    #[test]
    fn only_the_player_can_fill_and_the_reader_owns_the_frame_through_upload() -> Result<()> {
        let (mut player, mut screen) = Channel::test_pair()?;
        let shape = Shape::new([640, 480, 0, 0]).unwrap().with_aspect(4, 3);
        for channel in [&player, &screen] {
            let file = channel.reader()?;
            assert!(file.write_all_at(&[1], 0).is_err());
            assert!(file.set_len(MAX - 1).is_err());
        }
        assert!(
            screen
                .publish_mapped(Some(shape), Duration::ZERO, |_| {
                    panic!("screen obtained a mutable frame")
                })
                .is_err()
        );
        assert!(player.publish_mapped(Some(shape), PREPARE, |frame| {
            assert_eq!(frame.len(), shape.bytes());
            frame.fill(19);
            Ok(true)
        })?);
        let received = screen.consume(|description, file| {
            assert_eq!(description, shape);
            assert!(!player.ready()?);
            let mut last = [0];
            file.read_exact_at(&mut last, (shape.bytes() - 1) as u64)?;
            assert_eq!(last, [19]);
            Ok(())
        })?;
        assert_eq!(received, Some(shape));
        assert!(screen.exchange_at.is_some());
        assert!(player.ready()?);
        player.send(None)?;
        assert_eq!(
            screen.consume(|_, _| panic!("clear uploaded a frame"))?,
            None
        );
        assert!(player.ready()?);
        Ok(())
    }

    #[test]
    fn a_failed_upload_withholds_the_receipt_until_the_channel_closes() -> Result<()> {
        let (mut player, mut screen) = Channel::test_pair()?;
        // As in the helper after exec, an inherited duplicate can stay
        // open until process exit. Shutdown must wake the player now.
        let _inherited = screen.control.try_clone()?;
        let shape = Shape::new([2, 2, 0, 0]).unwrap();
        player.send(Some((shape, &[19; 6])))?;
        let failed = screen.consume(|_, _| Err(ErrorKind::InvalidData.into()));
        assert_eq!(failed.unwrap_err().kind(), ErrorKind::InvalidData);
        assert!(!player.ready()?);
        drop(screen);
        assert_eq!(player.ready().unwrap_err().kind(), ErrorKind::BrokenPipe);
        Ok(())
    }

    #[test]
    fn a_long_reply_cannot_masquerade_as_a_copy_receipt() -> Result<()> {
        let (mut player, mut screen) = Channel::test_pair()?;
        player.send(None)?;
        assert!(!screen.drain_requested()?);
        screen.control.write_all(&[COPIED, EXCHANGED])?;
        assert_eq!(player.ready().unwrap_err().kind(), ErrorKind::BrokenPipe);
        Ok(())
    }

    #[test]
    fn do_not_write_a_busy_slot_or_announce_an_incomplete_fill() -> Result<()> {
        let (mut sender, mut receiver) = Channel::test_pair()?;
        let shape = Shape::new([16, 8, 0, 1]).unwrap();
        assert!(!sender.publish_mapped(Some(shape), PREPARE, |_| Ok(false))?);
        assert!(sender.ready()?);
        sender.send(Some((shape, &vec![22; shape.bytes()])))?;
        let busy = sender.publish_mapped(Some(shape), Duration::ZERO, |_| {
            panic!("busy frame was overwritten")
        });
        assert_eq!(busy.unwrap_err().kind(), ErrorKind::WouldBlock);
        let mut bytes = vec![];
        assert_eq!(receiver.take(&mut bytes)?, Some(shape));
        assert!(bytes.iter().all(|&b| b == 22));
        assert!(sender.ready()?);
        Ok(())
    }

    #[test]
    fn a_late_exchange_receipt_cannot_release_a_pending_clear() -> Result<()> {
        let (mut sender, mut receiver) = Channel::test_pair()?;
        sender.drain()?;
        assert!(receiver.drain_requested()?);
        assert!(sender.cancel_drain()?);
        receiver.exchanged()?;
        assert!(!sender.ready()?);
        assert!(sender.send(None).is_err());
        assert!(receiver.take(&mut vec![])?.is_none());
        assert!(sender.ready()?);
        Ok(())
    }
}
