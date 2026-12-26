// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-cast pictures`: puts the frames of Google's receiver on the screen, and does nothing else.
//!
//! The picture processor has one layer between the picture and Lumo's menu. This program shows the
//! receiver's frames there. So the menu and the volume stay above them, and `lumo-base` does not
//! have to know. The graphics chip has written the frames already, so nothing is copied.
//!
//! The layer would also cover the picture of HDMI-1 to HDMI-4. So `main` says over the standard
//! output, which is a connection, when the TV shows Chromecast: one byte, 1 or 0. The frames go on
//! behind a hidden layer.
//!
//! `helper` starts this program with the screen device as its only one. The connection to the
//! receiver is the standard input, see `frames`. When the receiver is gone, it hides the layer and
//! ends. It must get to that, so nobody may kill it before.
use crate::frames::{COUNT, FRAME, HEIGHT, MEMORY, OFFSET, ROW, SHOWN, WIDTH};
use std::fs::{File, OpenOptions};
use std::io::{Error, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::FileExt;
use std::time::Duration;

/// What makes `lumo-cast` this program.
pub const ARGUMENT: &str = "pictures";
const DEVICE: &str = "/dev/hidtv2dge";
/// The layer above the picture and below the menu.
const LAYER: u32 = 1;
const DEPTH: u32 = 32;
/// Exchange the frames between two pictures, and wait for that.
const IN_STEP: u32 = 1;

/// Where the picture begins in what the mixer puts out: so many columns and rows after its start.
/// The layer has to begin at the same place. The chip has no register that tells it. These numbers
/// come from watching a TV, and a frame around the whole picture shows whether they are right.
const START: u32 = 256 | 12 << 16;
/// The driver keeps such a start for 16 kinds of picture and, in each, for its 4 layers.
const LAYERS: usize = 4;

/// The driver's calls, and how many words each of them reads.
const STARTS: (u32, usize) = (0x4670, 16 * LAYERS);
const DESCRIBE: (u32, usize) = (0x4631, 16);
const SHOW: (u32, usize) = (0x4632, 2);
const EXCHANGE: (u32, usize) = (0x4633, 8);

struct Layer {
    device: File,
    /// Whether it has a picture, whether `main` wants it on the screen, and whether it is there.
    has_picture: bool,
    is_wanted: bool,
    is_shown: bool,
}

pub fn run() -> Result<()> {
    let mut receiver = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let mut words = Some(File::from(std::io::stdout().as_fd().try_clone_to_owned()?));
    let mut layer = Layer::open()?;
    let mut said = false;
    let (mut frame, mut wanted) = ([0], [0]);
    loop {
        let files: Vec<_> = [Some(&receiver), words.as_ref()]
            .into_iter()
            .flatten()
            .map(AsFd::as_fd)
            .collect();
        let ready = lumo_line::wait(&files, Duration::MAX)?;
        if ready.get(1) == Some(&true) {
            // Without `main` the layer stays as it is, until the receiver ends, too.
            match words.as_mut().map(|words| words.read(&mut wanted)) {
                Some(Ok(1)) => layer.want(wanted == [1])?,
                _ => words = None,
            }
        }
        if !ready[0] {
            continue;
        }
        // The connection answers with no byte at all when the receiver is gone.
        if !matches!(receiver.read(&mut frame), Ok(1)) {
            break;
        }
        let shown = layer.exchange(u32::from(frame[0]));
        if let Err(error) = &shown
            && !said
        {
            eprintln!("lumo-cast: no picture: {error}");
            said = true;
        }
        let answer = if shown.is_ok() { SHOWN } else { !SHOWN };
        if receiver.write_all(&[answer]).is_err() {
            break;
        }
    }
    layer.show(false)
}

impl Layer {
    /// Take the layer, with empty frames. It stays hidden until the first picture.
    fn open() -> Result<Self> {
        let device = OpenOptions::new().read(true).write(true).open(DEVICE)?;
        let empty = [0; ROW as usize];
        for row in 0..COUNT * HEIGHT {
            device.write_all_at(&empty, u64::from(OFFSET + row * ROW))?;
        }
        let layer = Self {
            device,
            has_picture: false,
            is_wanted: false,
            is_shown: false,
        };
        // The menu's layer goes to the converter by itself and begins at 0.
        let starts: [u32; STARTS.1] = std::array::from_fn(|i| {
            if i % LAYERS == LAYER as usize {
                START
            } else {
                0
            }
        });
        layer.send(STARTS.0, starts)?;
        let mut form = [0; DESCRIBE.1];
        let place = MEMORY + OFFSET;
        form[..7].copy_from_slice(&[LAYER, 0, place, ROW, DEPTH, WIDTH, HEIGHT]);
        form[9] = u32::MAX;
        form[14] = place;
        layer.send(DESCRIBE.0, form)?;
        Ok(layer)
    }

    fn exchange(&mut self, frame: u32) -> Result<()> {
        if frame >= COUNT {
            return Err(Error::from_raw_os_error(libc::EINVAL));
        }
        let place = MEMORY + OFFSET + frame * FRAME;
        let words: [u32; EXCHANGE.1] = [LAYER, place, IN_STEP, WIDTH, HEIGHT, DEPTH, ROW, place];
        self.send(EXCHANGE.0, words)?;
        self.has_picture = true;
        self.follow()
    }

    fn want(&mut self, on: bool) -> Result<()> {
        self.is_wanted = on;
        self.follow()
    }

    fn follow(&mut self) -> Result<()> {
        let on = self.has_picture && self.is_wanted;
        if on != self.is_shown {
            self.show(on)?;
            self.is_shown = on;
        }
        Ok(())
    }

    fn show(&self, on: bool) -> Result<()> {
        let words: [u32; SHOW.1] = [LAYER, on.into()];
        self.send(SHOW.0, words)
    }

    fn send<const WORDS: usize>(&self, call: u32, mut words: [u32; WORDS]) -> Result<()> {
        // SAFETY: each call reads as many words as its constant says, and the types above make sure
        // of that. The driver stores the places in them and does not use them as addresses here.
        let result = unsafe { libc::ioctl(self.device.as_raw_fd(), call as _, words.as_mut_ptr()) };
        match result {
            0.. => Ok(()),
            -1 => Err(Error::last_os_error()),
            // The driver has some answers of its own, which the system does not know.
            own => Err(Error::other(format!("{call:04x} answers {own}"))),
        }
    }
}
