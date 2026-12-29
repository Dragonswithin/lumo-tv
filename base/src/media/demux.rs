// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV's video decoder needs once, before the first movie: an input from the driver that
//! shares them out, and a place where both processors exchange its pictures.
//!
//! The driver keeps the memory that it got, and the decoder the place that it learned first, until
//! the TV starts again. Both outlive this program. A mark in the folder of `clients`, which is
//! gone after the next start of the TV, says that the driver has its memory, and where the place
//! is as soon as there is one. A new run of the base goes on with them, and so does another try.
use super::video::ask;
use super::{Turn, call};
use crate::chip::{Call, Chip};
use crate::clients;
use crate::driver::{Driver, Request};
use crate::memory::Shared;
use std::fs::{self, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;

const DEVICE: &str = "/dev/demux";
/// Where the decoder describes its pictures for the display, and counts them, see `Status`. The
/// decoder takes all of it. The display gets the address after the first two words, and a number
/// of its own.
const EXCHANGE: u32 = 0x4400;
const DISPLAY_AT: u32 = 8;
const DISPLAY_ARGUMENT: u32 = 16;
/// The driver wants memory for broadcasts, tables and recording, although a movie uses none of
/// them. It worked with these equal parts. With 64 KiB for each it did not start.
const AREA: u32 = 1024 * 1024;
/// Version 1.1 and the length that every request to the driver has. This one really has ten
/// words. The driver puts its status into the fourth.
const POOL: u32 = 0x10000;
// SAFETY: the driver reads and writes the five words, and the last one is no address.
const INIT: Request<[u32; 5]> = unsafe { Request::new(0x10001) };
const TAKE: u32 = 0x10033;
// SAFETY: on this way back the fifth word is a number and no address.
const RELEASE: Request<[u32; 6]> = unsafe { Request::new(0x10034) };
/// The numbers of all inputs for video. Nobody else in this system uses one.
const INPUTS: std::ops::RangeInclusive<u32> = 6..=8;
/// What the request to give one back has in the place of the kind. It is the same for all.
const ANY: u32 = 0;
/// How the driver says that it runs already.
const RUNS: u32 = 1;
/// In the mark: the driver has its memory, and the decoder no place yet.
const NOWHERE: u32 = 0;

/// The driver that has the inputs of the decoders. One for as long as the base runs.
pub(super) struct Demux(Driver);

/// What the decoder counts and how it stands, at any moment and without a call.
pub(super) struct Status {
    words: Shared,
    /// Where the counts of the present movie begin, see `restart`.
    before: [u32; COUNTS.len()],
}

fn status(code: u32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::other(format!("no video input ({code})")))
    }
}

/// The address of the exchange in the mark of an earlier run or try, or nothing after a start of
/// the TV.
fn marked(mark: &Path) -> Result<Option<u32>> {
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(mark)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let unexpected = || Error::other("unexpected mark of the video driver");
    let about = file.metadata()?;
    // SAFETY: this has no arguments and cannot fail.
    if !about.is_file() || about.uid() != unsafe { libc::geteuid() } || about.len() != 4 {
        return Err(unexpected());
    }
    let mut address = [0; 4];
    file.read_exact(&mut address)?;
    Ok(Some(u32::from_le_bytes(address)))
}

/// The mark is there with all its bytes or not at all.
fn set_mark(mark: &Path, address: u32) -> Result<()> {
    let new = mark.with_extension("new");
    let mut file = OpenOptions::new()
        .write(true)
        .mode(0o600)
        .create(true)
        .truncate(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&new)?;
    file.write_all(&address.to_le_bytes())?;
    fs::rename(new, mark)
}

impl Demux {
    pub fn open(chip: &Chip, turn: Turn) -> Result<Arc<Self>> {
        let device = turn.step("open the driver of the video input", || {
            Driver::open(DEVICE)
        })?;
        let mark = Path::new(clients::FOLDER).join("demux");
        let before = marked(&mark)?;
        if before.is_none() {
            Self::reserve(&device, chip, turn)?;
            // Another try must not give it more memory, whatever happens now.
            set_mark(&mark, NOWHERE)?;
        }
        let mut init = [1, 1, 20, 0, 0];
        turn.step("start the driver", || device.send(&INIT, &mut init))?;
        if init[3] != RUNS || before.is_none() {
            status(init[3])?;
        }
        let place = match before {
            Some(place) if place != NOWHERE => chip.lent(place, EXCHANGE as usize / 4)?.address(),
            _ => {
                let exchange =
                    turn.run("take the exchange", || chip.shared(EXCHANGE as usize / 4))?;
                let place = exchange.address();
                // From the first call on, a processor can have the address, whatever it answers.
                exchange.retain();
                set_mark(&mark, place)?;
                place
            }
        };
        turn.step("CommSetDecoderDispShareBuf", || {
            chip.call(Call::DECODER, &[place + DISPLAY_AT, DISPLAY_ARGUMENT])
        })?;
        ask(chip, "AVCore_SetShareBuf", &[place, EXCHANGE], turn)?;
        let demux = Self(device);
        if before.is_some() {
            // A run that ended in the middle of a movie has kept its input.
            INPUTS.for_each(|input| drop(demux.release(input)));
        }
        Ok(Arc::new(demux))
    }

    fn reserve(device: &Driver, chip: &Chip, turn: Turn) -> Result<()> {
        // Both addresses come from this kernel, and the driver runs in it.
        let [physical, kernel] = chip.pool();
        if physical == 0 || kernel == 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        let area = turn.step("take the driver's memory", || {
            chip.shared(3 * AREA as usize / 4)
        })?;
        let place = area.address();
        let mut pool = [1, 1, 20, 0, physical, kernel, place, AREA, AREA, AREA];
        turn.step("give it to the driver", || {
            // SAFETY: the driver reads these ten words and sets the status. It keeps the place in
            // the shared memory, and never the address of the words.
            let done =
                unsafe { libc::ioctl(device.as_fd().as_raw_fd(), POOL as _, pool.as_mut_ptr()) };
            match done {
                0.. => status(pool[3]),
                _ => Err(Error::last_os_error()),
            }
        })?;
        // It stays with the driver, for every movie until the next start of the TV.
        area.retain();
        Ok(())
    }

    /// An input for one movie, of the kind that its code needs, see `video::Numbers`. It has to go
    /// back with `release`.
    pub fn take(&self, kind: u32) -> Result<u32> {
        let mut handle = u32::MAX;
        let out = u32::try_from((&raw mut handle).addr()).map_err(|_| ErrorKind::Unsupported)?;
        let mut request = [1, 1, 24, 0, out, kind];
        // SAFETY: the driver writes one word to the address in the fifth, during this call only.
        let done =
            unsafe { libc::ioctl(self.0.as_fd().as_raw_fd(), TAKE as _, request.as_mut_ptr()) };
        if done < 0 {
            return Err(Error::last_os_error());
        }
        status(request[3])?;
        // SAFETY: the word is ours. The compiler does not know that the driver has written it.
        match unsafe { (&raw const handle).read_volatile() } {
            u32::MAX => Err(ErrorKind::InvalidData.into()),
            handle => Ok(handle),
        }
    }

    pub fn release(&self, handle: u32) -> Result<()> {
        let mut request = [1, 1, 24, 0, handle, ANY];
        self.0.send(&RELEASE, &mut request)?;
        status(request[3])
    }
}

/// The words of the decoder's record. It starts again from zero with every start of the decoder.
const WORDS: usize = 20;
/// The time of the last picture that was shown: the low half and then the high one, in ticks of
/// 90 kHz. All bits are set as long as there is none.
const LAST: usize = 0;
/// By how much the last picture was shown before its time, in ticks of 22.5 kHz.
const EARLY: usize = 2;
const SHOWN: usize = 9;
const LEFT_OUT: usize = 13;
const DECODED: usize = 14;
const WAITING: usize = 19;
const COUNTS: [usize; 3] = [SHOWN, LEFT_OUT, DECODED];

impl Status {
    pub fn open(chip: &Chip) -> Result<Self> {
        let answer = call(chip, "AVCore_GetVideoShareInfoAddr", &[0])?;
        match answer.values() {
            &[1, address, ..] => Ok(Self {
                words: chip.lent(address, WORDS)?,
                before: [0; COUNTS.len()],
            }),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    /// Count from here on. The next movie has begun without a new start, and the decoder itself
    /// only sets some of the numbers back then.
    pub fn restart(&mut self) {
        self.before = COUNTS.map(|word| self.words.get(word));
    }

    fn counts(&self) -> [u32; COUNTS.len()] {
        std::array::from_fn(|i| self.words.get(COUNTS[i]).wrapping_sub(self.before[i]))
    }

    pub fn decoded(&self) -> u32 {
        let [_, _, decoded] = self.counts();
        decoded
    }

    /// The pictures that have left for the display.
    pub fn shown(&self) -> u32 {
        let [shown, ..] = self.counts();
        shown
    }

    /// What the chip's clock had to show for the last one of them, in milliseconds.
    pub fn last(&self) -> Option<u64> {
        let [low, high] = [LAST, LAST + 1].map(|word| u64::from(self.words.get(word)));
        let ticks = high << 32 | low;
        (self.shown() != 0 && ticks != u64::MAX).then_some(ticks / 90)
    }

    /// The decoder was so late with these that it did not show them.
    pub fn left_out(&self) -> u32 {
        let [_, left_out, _] = self.counts();
        left_out
    }

    /// Finished pictures whose time has not come.
    pub fn waiting(&self) -> u32 {
        self.words.get(WAITING)
    }

    /// Milliseconds from the last picture to its time. Below zero it was late.
    pub fn early(&self) -> i32 {
        (self.words.get(EARLY) as i32) * 2 / 45
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mark_of_our_own_says_where_the_exchange_is() {
        let folder = std::env::temp_dir().join(format!("lumo-demux-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let mark = folder.join("demux");
        assert_eq!(marked(&mark).unwrap(), None);
        // The driver has its memory. Then the decoder gets its place.
        for address in [NOWHERE, 0x0f12_3400] {
            set_mark(&mark, address).unwrap();
            assert_eq!(marked(&mark).unwrap(), Some(address));
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::write(&mark, [0; 5]).unwrap();
        assert!(marked(&mark).is_err());
        fs::remove_file(&mark).unwrap();
        std::os::unix::fs::symlink("/dev/zero", &mark).unwrap();
        assert!(marked(&mark).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
