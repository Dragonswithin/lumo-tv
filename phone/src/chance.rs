// SPDX-License-Identifier: GPL-2.0-or-later
//! Random numbers for keys and PINs, which nobody can guess.
//!
//! They come from the kernel, which makes them from events that happen by chance. A few
//! seconds after the TV has started, there have hardly been any. Its certificate for all
//! time is made at such a moment, and the kernel can even keep a program waiting then. So
//! `stir` adds events of its own: how long short pauses take exactly. That depends on
//! everything else that the processor does, and the clock counts it in steps of 5 ns.
use crate::system;
use ring::digest::{Context, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use std::fs::File;
use std::io::{Error, Result, Write};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Enough even if each of them held only half a bit. They take less than a tenth of a
/// second together.
const PAUSES: usize = 512;
const PAUSE: Duration = Duration::from_micros(50);
/// The bits of a SHA-256.
const BITS: i32 = 256;

/// Add chance events to those of the kernel. To be called once, before `random`.
pub fn stir() -> Result<()> {
    let mut sum = Context::new(&SHA256);
    let start = Instant::now();
    for _ in 0..PAUSES {
        sleep(PAUSE);
        sum.update(&start.elapsed().as_nanos().to_ne_bytes());
    }
    let sum = sum.finish();
    // This goes directly into the pool that random numbers come from.
    let mut pool = File::options().write(true).open("/dev/urandom")?;
    pool.write_all(sum.as_ref())?;
    // Only this one ends the waiting, and only root may do it. The kernel's own events do
    // the same a little later.
    let _ = system::add_chance(&pool, sum.as_ref(), BITS);
    Ok(())
}

pub fn random<const SIZE: usize>() -> Result<[u8; SIZE]> {
    let mut bytes = [0; SIZE];
    let filled = SystemRandom::new().fill(&mut bytes);
    filled.map_err(|_| Error::other("the system has no random numbers"))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_do_not_repeat() {
        stir().unwrap();
        let numbers: [[u8; 16]; 3] = std::array::from_fn(|_| random().unwrap());
        assert!(numbers[0] != numbers[1] && numbers[1] != numbers[2]);
    }
}
