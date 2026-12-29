// SPDX-License-Identifier: GPL-2.0-or-later
//! Calls to the processors that make the picture and the sound.
//!
//! The main chip has two more processors with firmware of their own. The loader starts
//! them, so they should be ready before any program of Lumo's. The driver refuses a call to
//! one that is not, see `wait_for`. They offer functions by name. The driver sends a call
//! with up to ten numbers to the processor that registered it, and hands back up to ten
//! numbers. A function with a longer answer writes it into a piece of `memory` that both
//! sides see.
//!
//! A call goes in two steps: send it, then wait for its answer. The driver could do
//! both at once, but then a signal during the wait would hang the program for good
//! inside the kernel. A processor that never answers blocks its caller. The program's
//! sign of life must therefore depend on the thread that calls.
use crate::driver::{Driver, Request};
use crate::memory::{Memory, Shared};
use crate::note;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

const DEVICE: &str = "/dev/cpu_comm";
/// How often to look whether a processor is ready.
const PAUSE: Duration = Duration::from_millis(10);

/// One message in the driver's form, as its 22 words:
/// 0 the channel and the processor, 1 index and attribute, 2 the count of values and a
/// state, 3 the session, 4 to 8 owners, 9 the function, 10 to 19 the values.
type Words = [u32; 22];
const SESSION: usize = 3;
const FUNCTION: usize = 9;
const VALUES: usize = 10;
const COUNT: usize = 10;
/// The count of values in an answer to a call that the processor does not have.
const UNKNOWN: u32 = 15;

// SAFETY: The driver copies 88 bytes in and out.
const SEND: Request<Words> = unsafe { Request::new(0xc004_7f01) };
// SAFETY: The driver copies 8 bytes in and 88 bytes out.
const WAIT: Request<Words> = unsafe { Request::new(0xc004_7f04) };
// SAFETY: The driver copies 8 bytes in and 4 bytes out.
const READY: Request<[u32; 2]> = unsafe { Request::new(0xc004_7f21) };

/// The two processors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processor {
    Sound = 1,
    Picture = 2,
}

/// The number of a function of a processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call(u32);

impl Call {
    /// A function of the picture processor, for example `SetOSD3Channel`.
    pub const fn picture(name: &str) -> Self {
        let number = add(START, "DisplayMips_Thal_Svp_");
        Self(add(add(number, name), "_2_000"))
    }

    /// Tells the picture processor where the decoder describes its pictures. This one
    /// function of that processor has a name of another form.
    pub(crate) const DECODER: Self =
        Self(add(START, "DisplayMips_CommSetDecoderDispShareBuf_2_000"));

    /// A function of the sound and video processor, for example `Thal_Audio_Init`.
    pub const fn sound(name: &str) -> Self {
        Self(add(add(START, name), "_1_000"))
    }
}

/// The firmware registers each function under its name, the number of its processor and
/// `000`, joined by underscores. The number of the function is a checksum of that text.
const START: u32 = 0x0012_3456;
const fn add(mut sum: u32, text: &str) -> u32 {
    let (bytes, mut i) = (text.as_bytes(), 0);
    while i < bytes.len() {
        sum ^= bytes[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            sum = (sum >> 1) ^ (0xedb8_8320 & (sum & 1).wrapping_neg());
            bit += 1;
        }
        i += 1;
    }
    sum
}

/// What a processor answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    count: usize,
    values: [u32; COUNT],
}

impl Answer {
    pub fn values(&self) -> &[u32] {
        &self.values[..self.count]
    }
}

/// The connection to both processors.
pub struct Chip {
    driver: Arc<Driver>,
    memory: Memory,
}

impl Chip {
    pub fn open() -> Result<Self> {
        let driver = Arc::new(Driver::open(DEVICE)?);
        let memory = Memory::open(driver.clone())?;
        Ok(Self { driver, memory })
    }

    /// A piece of memory for a function that takes an address.
    pub fn shared(&self, words: usize) -> Result<Shared> {
        self.memory.take(words)
    }

    /// See `Memory::pool`.
    pub(crate) fn pool(&self) -> [u32; 2] {
        self.memory.pool()
    }

    pub(crate) fn audio_descriptor(&self, address: u32) -> Result<Shared> {
        self.memory.audio_descriptor(address)
    }

    /// See `Memory::lent`.
    pub(crate) fn lent(&self, address: u32, words: usize) -> Result<Shared> {
        self.memory.lent(address, words)
    }

    /// Whether a processor has started and accepts calls.
    pub fn ready(&self, processor: Processor) -> Result<bool> {
        let mut words = [(processor as u32) << 16, 1];
        self.driver.send(&READY, &mut words)?;
        Ok(words[0] as i16 > 0)
    }

    /// Wait until a processor accepts calls, but not longer than this. After that, trying them is
    /// better than no picture at all.
    pub fn wait_for(&self, processor: Processor, limit: Duration) {
        let begin = Instant::now();
        let answer = loop {
            match self.ready(processor) {
                Ok(false) if begin.elapsed() < limit => sleep(PAUSE),
                answer => break answer,
            }
        };
        match (answer, begin.elapsed()) {
            (Ok(true), time) if time < PAUSE => {}
            (Ok(true), time) => note!("the processor for {processor:?} was ready after {time:?}"),
            (Ok(false), _) => note!("the processor for {processor:?} is not ready"),
            (Err(error), _) => note!("is the processor for {processor:?} ready? {error}"),
        }
    }

    /// Call a function and wait until it is done.
    pub fn call(&self, function: Call, values: &[u32]) -> Result<Answer> {
        if values.len() > COUNT {
            return Err(Error::new(ErrorKind::InvalidInput, "too many values"));
        }
        let mut sent: Words = [0; 22];
        sent[2] = values.len() as u32;
        sent[4] = std::process::id();
        sent[FUNCTION] = function.0;
        sent[VALUES..VALUES + values.len()].copy_from_slice(values);
        self.driver.send(&SEND, &mut sent)?;
        let mut answer: Words = [0; 22];
        loop {
            answer[0] = sent[0] >> 16;
            answer[1] = sent[SESSION];
            match self.driver.send(&WAIT, &mut answer) {
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
                Ok(_) => break,
            }
        }
        match answer[2] & 0xffff {
            UNKNOWN => Err(Error::new(ErrorKind::NotFound, "unknown to the processor")),
            count => Ok(Answer {
                count: COUNT.min(count as usize),
                values: std::array::from_fn(|i| answer[VALUES + i]),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_gives_the_number_that_the_firmware_uses() {
        // Read from the driver's own list of functions.
        for (call, number) in [
            (Call::sound("AVCore_SetShareBuf"), 0xe5d5_67aa),
            (Call::sound("Thal_Audio_Init"), 0x5827_89b4),
            (Call::picture("InitLogLevel"), 0x4dd9_4b20),
            (Call::DECODER, 0xbf0a_7dbb),
        ] {
            assert_eq!(call, Call(number));
        }
    }
}
