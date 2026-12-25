// SPDX-License-Identifier: GPL-2.0-or-later
//! The amplifier of the TV's own speakers, a TAS5707.
//!
//! It takes the digital sound of the audio processor and drives both speakers. Its
//! registers are on the `bus`. It has its power for as long as the TV is on. The line that
//! wakes it and its reset line belong to the power controller, which takes orders for them
//! in a byte of shared memory.
//!
//! Speakers click when the output of an amplifier starts, stops or jumps. This chip
//! avoids that by itself if it is asked in the right order. To end a sound, `fade` it
//! out, wait for `FADE` and then turn the `output` off. To begin one, turn the output
//! on, wait for `RISE` and fade in. Changes of the volume fade by themselves.
use crate::bus::Bus;
use crate::registers::{self, Register};
use std::io::{Error, Result};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

const CHIP: u8 = 0x1b;

mod register {
    pub const ID: u8 = 0x01;
    /// The faults that the chip has noticed. Each bit stays until somebody writes a 0 there.
    pub const FAULTS: u8 = 0x02;
    /// The form of the digital sound.
    pub const FORM: u8 = 0x04;
    /// `STOPPED` turns the output off.
    pub const SYSTEM: u8 = 0x05;
    /// `BOTH` fades both speakers out, 0 fades them in.
    pub const MUTE: u8 = 0x06;
    /// Half decibels down from +24 dB.
    pub const VOLUME: u8 = 0x07;
    /// When in a cycle each of the four output lines switches.
    pub const CYCLE: u8 = 0x11;
    /// `TRIMMED` says that the clock of the chip is ready.
    pub const TRIM: u8 = 0x1b;
    pub const OUTPUTS: u8 = 0x20;
}

const ID: u8 = 0x70;
const STOPPED: u8 = 0x40;
const BOTH: u8 = 3;
const TRIMMED: u8 = 0x40;
/// 24 bits, the first one at the edge of the clock. The audio processor sends this, by the
/// plan in `wiring`.
const FORM: u8 = 0x08;
/// Both lines of a speaker switch together, so that silence needs no filter. These are the
/// values of the chip's maker for that. After a reset the lines take turns.
const CYCLE: [u8; 4] = [0xb8, 0x60, 0xa0, 0x48];
const OUTPUTS: [u8; 4] = [0x00, 0x89, 0x77, 0x72];
/// The code for the full swing with a full signal, and the one for silence.
const FULL: u8 = 0x30;
const SILENT: u8 = 0xff;

/// Orders to the power controller: keep the amplifier awake, hold it in reset, let it run.
const STAY_AWAKE: u8 = 0xd0;
const RESET: u8 = 0xc1;
const RUN: u8 = 0xc0;

/// At a start of the TV the controller has woken the chip long before. If it had not, the chip
/// would be steady after this.
const STEADY: Duration = Duration::from_millis(100);
/// The chip needs a reset of 0.1 ms and answers 13.5 ms after it. The controller clears an
/// order first and moves the line some milliseconds later.
const HELD: Duration = Duration::from_millis(1);
const AWAKE: Duration = Duration::from_millis(20);
const ASLEEP: Duration = Duration::from_millis(200);
/// The clock of the chip is ready 50 ms after the order.
const TRIM: Duration = Duration::from_millis(50);

/// A fade is over after this. The chip takes 1024 steps for it, 85 ms at 48 kHz.
pub const FADE: Duration = Duration::from_millis(100);
/// The output has started after this: 1.3 times the 125.7 ms of the chip, and 1 ms.
pub const RISE: Duration = Duration::from_millis(165);

#[derive(Clone)]
pub struct Amplifier(Arc<Bus>);

impl Amplifier {
    /// Silence the amplifier. It may still play from an earlier start of this program.
    pub fn silence(bus: Arc<Bus>) -> Result<Self> {
        let amplifier = Self(bus);
        if amplifier.ready() {
            amplifier.fade(false)?;
            sleep(FADE);
            amplifier.output(false)?;
        }
        Ok(amplifier)
    }

    /// Get it ready, still silent. It stays as it is after an earlier start of this program,
    /// because a reset during a sound would click.
    ///
    /// Without the clocks of the digital sound the chip notices faults. They begin with the plan
    /// of the audio processor, so that comes first.
    pub fn start(self) -> Result<Self> {
        if !self.ready() {
            reset()?;
            self.set_up()?;
        }
        // What the chip has noticed so far may come from the beginning of its clocks. From here on
        // the register only has what really goes wrong.
        self.write(register::FAULTS, &[0])?;
        Ok(self)
    }

    /// Whether `set_up` got to its end since the chip has power.
    fn ready(&self) -> bool {
        let trim = self.read(register::TRIM);
        let last = || self.read(register::OUTPUTS);
        trim.is_ok_and(|[trim]| trim & TRIMMED != 0) && last().is_ok_and(|last| last == OUTPUTS)
    }

    /// The settings after a reset. The chip starts with its output off.
    fn set_up(&self) -> Result<()> {
        let end = Instant::now() + ASLEEP;
        let [id] = loop {
            match self.read(register::ID) {
                Err(_) if Instant::now() < end => sleep(AWAKE),
                answer => break answer?,
            }
        };
        if id != ID {
            return Err(Error::other(format!("not the known amplifier: {id:#x}")));
        }
        self.fade(false)?;
        self.write(register::TRIM, &[0])?;
        sleep(TRIM);
        self.write(register::FORM, &[FORM])?;
        for (i, line) in (0..).zip(CYCLE) {
            self.write(register::CYCLE + i, &[line])?;
        }
        self.write(register::OUTPUTS, &OUTPUTS)
    }

    /// Stay this many half decibels below the full swing, or be silent.
    pub fn volume(&self, quieter: Option<u8>) -> Result<()> {
        self.write(register::VOLUME, &[code(quieter)])
    }

    /// Fade both speakers in or out.
    pub fn fade(&self, audible: bool) -> Result<()> {
        self.write(register::MUTE, &[if audible { 0 } else { BOTH }])
    }

    /// Turn the output on or off.
    pub fn output(&self, on: bool) -> Result<()> {
        self.write(register::SYSTEM, &[if on { 0 } else { STOPPED }])
    }

    fn read<const N: usize>(&self, register: u8) -> Result<[u8; N]> {
        let mut value = [0; N];
        self.0.read(CHIP, register, &mut value)?;
        Ok(value)
    }

    fn write(&self, register: u8, value: &[u8]) -> Result<()> {
        self.0.write(CHIP, register, value)
    }
}

/// Have the amplifier begin anew. Its registers answer after that.
fn reset() -> Result<()> {
    let orders = registers::amplifier_orders()?;
    done(&orders)?;
    for (what, wait) in [(STAY_AWAKE, STEADY), (RESET, HELD), (RUN, AWAKE)] {
        orders.write(what);
        done(&orders)?;
        sleep(wait);
    }
    Ok(())
}

/// Wait for the controller. It clears an order when it is done with it.
fn done(orders: &Register<u8>) -> Result<()> {
    let end = Instant::now() + Duration::from_millis(200);
    while orders.read() != 0 {
        if Instant::now() > end {
            return Err(Error::other("the power controller takes no order"));
        }
        sleep(Duration::from_millis(2));
    }
    Ok(())
}

fn code(quieter: Option<u8>) -> u8 {
    quieter.map_or(SILENT, |halves| FULL + halves)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tone::quieter;

    #[test]
    fn the_amplifier_never_gets_louder_than_its_full_swing() {
        let codes = [0, 1, 79, 80, 100].map(|volume| code(quieter(volume)));
        assert_eq!(codes, [0xff, 0x7f, 0x31, 0x30, 0x30]);
        // The chip reserves the codes above this one.
        assert!((1..=100).all(|volume| code(quieter(volume)) <= 0xcf));
    }
}
