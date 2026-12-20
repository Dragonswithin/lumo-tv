// SPDX-License-Identifier: GPL-2.0-or-later
//! TAS5707 control requests for the 488 emulator. The model has no
//! serial audio stream, DSP, speakers or connection to host audio.
use crate::{
    Result,
    i2c::{Bus, Target},
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

const ID: u8 = 1;
const SYSTEM: u8 = 5;
const MUTE: u8 = 6;
const MASTER: u8 = 7;
const TRIM: u8 = 0x1b;
const SHUTDOWN: u8 = 0x40;
const BOTH: u8 = 3;
const SILENT: u8 = 0xff;
const STANDBY: [u8; 3] = [SHUTDOWN, BOTH, SILENT];

// Lab volume curve, independent of physical speakers. Map 1..100
// monotonically onto -79..0 dB in the model's half-dB codes. Never
// request positive gain or a reserved code. Zero closes the master.
fn master(volume: u8) -> u8 {
    match volume {
        0 => SILENT,
        1..=100 => 0x30 + ((u16::from(100 - volume) * 158 + 49) / 99) as u8,
        _ => SILENT,
    }
}

#[derive(Clone, Copy)]
enum State {
    New,
    Trimming(Instant),
    Ready([u8; 3]),
    Disabled,
}

pub struct Amplifier {
    bus: Rc<Bus>,
    state: State,
}

impl Amplifier {
    pub fn new(bus: Rc<Bus>) -> Self {
        Self {
            bus,
            state: State::New,
        }
    }

    fn read<const N: usize>(&self, reg: u8) -> Result<[u8; N]> {
        let mut reply = [0; N];
        self.bus.transfer(Target::Amplifier, &[reg], &mut reply)?;
        Ok(reply)
    }

    fn write(&self, request: &[u8]) -> Result<()> {
        self.bus.transfer(Target::Amplifier, request, &mut [])
    }

    // No first transfer until the guest has locked a source with audio.
    // A failed control port must leave the picture and phone responsive.
    pub fn apply(&mut self, setting: Option<(u8, bool)>) {
        let desired = match setting {
            Some((volume, muted)) => [0, if muted { BOTH } else { 0 }, master(volume)],
            None => STANDBY,
        };
        if let Err(reason) = self.update(desired) {
            if matches!(self.state, State::Ready(_)) {
                let _ = self.write(&[SYSTEM, SHUTDOWN, BOTH, SILENT]);
            }
            self.state = State::Disabled;
            println!("LUMO amplifier error {reason}");
        }
    }

    fn update(&mut self, goal: [u8; 3]) -> Result<()> {
        let last = match self.state {
            State::Disabled => return Ok(()),
            State::New | State::Trimming(_) if goal == STANDBY => return Ok(()),
            State::New => {
                if self.read::<1>(ID)? != [0x70] {
                    return Err("unexpected amplifier model");
                }
                match self.read::<3>(SYSTEM)? {
                    [SHUTDOWN, 0, SILENT] => self.write(&[MUTE, BOTH])?,
                    // Reopening the bus after a converter error can find
                    // the amplifier already in the guest's standby state.
                    STANDBY => {}
                    _ => return Err("unexpected amplifier initial state"),
                }
                if self.read::<1>(TRIM)?[0] & 0x40 == 0 {
                    self.write(&[TRIM, 0])?;
                }
                // Let the next poll check completion without blocking
                // detection of another source or an unplug.
                self.state = State::Trimming(Instant::now() + Duration::from_secs(1));
                return Ok(());
            }
            State::Trimming(deadline) => {
                if self.read::<1>(TRIM)?[0] & 0x40 == 0 {
                    return if Instant::now() < deadline {
                        Ok(())
                    } else {
                        Err("trim timeout")
                    };
                }
                self.state = State::Ready(STANDBY);
                STANDBY
            }
            State::Ready(values) if values == goal => return Ok(()),
            State::Ready(values) => values,
        };
        // Mute before entering standby. Always set the new gain before
        // leaving standby or unmuting. Never rewrite unchanged controls.
        if last[1] != goal[1] && goal[1] == BOTH {
            self.write(&[MUTE, BOTH])?;
        }
        if last[2] != goal[2] {
            self.write(&[MASTER, goal[2]])?;
        }
        if last[0] != goal[0] {
            self.write(&[SYSTEM, goal[0]])?;
        }
        if last[1] != goal[1] && goal[1] == 0 {
            self.write(&[MUTE, 0])?;
        }
        if self.read::<3>(SYSTEM)? != goal {
            return Err("amplifier readback mismatch");
        }
        self.state = State::Ready(goal);
        Ok(())
    }
}

#[test]
fn volume_never_requests_boost_or_reserved_codes() {
    assert_eq!((master(0), master(1), master(100)), (SILENT, 0xce, 0x30));
    for level in 1..=100 {
        assert!((0x30..=0xce).contains(&master(level)));
        assert!(master(level) < master(level - 1));
    }
    for level in 101..=255 {
        assert_eq!(master(level), SILENT);
    }
}
