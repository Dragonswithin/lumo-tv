// SPDX-License-Identifier: GPL-2.0-or-later
//! Keeps the driver of the cable's chip in step with the chip.
//!
//! The chip writes the packets into a ring of 1024 places, and the driver follows it and
//! reads them. Both begin at the first place when the interface goes on. The driver looks
//! for a cable only two seconds later. When it finds one, it sends the chip back to the
//! first place, but it stays at its own. If packets have arrived until then, the two are
//! apart by as many places. The next packets, usually the answers that give the TV its
//! address, stay unread until the chip has caught up. After that the same number of
//! packets is late by a whole ring, again and again.
//!
//! The driver is a locked part of the TV. When somebody sets how it deals with pause
//! frames, it sends both to the first place, even if nothing about that is new. It also
//! takes the cable for plugged in then, without looking. So the question for the cable
//! comes first here, and the TV has its link two seconds sooner.
//!
//! The driver reads the packets while it handles an interrupt, and after each one it goes
//! on by a place. If it is sent to the first place while it still handles a packet, it goes
//! on from there and is one place ahead of the chip. Nothing in the driver prevents that,
//! but on the processor with the interrupts the two cannot happen at the same time.
use crate::system::{cable_register, on_first_processor, pause, set_pause};
use std::io::Result;

/// The state of the chip at the end of the cable, in the register that IEEE 802.3 gives
/// it, and the bit for a link in there.
const STATE: u16 = 1;
const LINK: u16 = 1 << 2;

/// Let the driver and the chip begin at the first place, if there is a cable. Packets that
/// are in the ring get lost. The answer is whether the two are in step now, and they stay
/// so until the interface is switched off. When a cable is pulled, the driver sends both
/// to the first place by itself.
pub fn start_over(interface: &str) -> Result<bool> {
    let same = match pause(interface) {
        // This is another driver, which does not need it.
        Err(e) if e.raw_os_error() == Some(libc::EOPNOTSUPP) => return Ok(true),
        same => same?,
    };
    let plugged_in = is_plugged_in(interface)?;
    if plugged_in {
        on_first_processor(|| set_pause(interface, same))??;
    }
    Ok(plugged_in)
}

fn is_plugged_in(interface: &str) -> Result<bool> {
    // A lost link stays in the register until somebody has read it.
    cable_register(interface, STATE)?;
    Ok(cable_register(interface, STATE)? & LINK != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_driver_is_left_alone() {
        assert!(start_over("lo").unwrap());
    }

    #[test]
    fn an_interface_that_is_not_there_is_an_error() {
        assert!(start_over("lumo-none").is_err());
        assert!(start_over("a-name-that-is-too-long").is_err());
    }
}
