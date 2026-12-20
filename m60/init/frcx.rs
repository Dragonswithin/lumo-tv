// SPDX-License-Identifier: GPL-2.0-or-later
//! Frame converter on the M60-D1 emulator. Only unprotected test inputs.
//! Message format and reply sizes follow Lumo TV Emulator's lumo-frcx.h.
use crate::{
    Result, controller,
    i2c::{Bus, Target},
    video::{Audio, Color, Signal, Timing},
};
use std::rc::Rc;

const BOOT: u16 = 0x0105;
const EVENTS: u16 = 0x0126;
const COVER: u16 = 0x0402;
const TIMING: u16 = 0x0506;
const SOURCE: u16 = 0x050e;
const STATUS: u16 = 0x0512;
const SET_EDID: u16 = 0x0514;
const GET_EDID: u16 = 0x0515;
const PLL: u16 = 0x051c;
const HDMI_ON: u16 = 0x051d;
const SSR: u16 = 0x052e;
const VOLTAGE: u16 = 0x053f;
const MAX: usize = 260;

fn frame<'a>(out: &'a mut [u8; MAX + 8], seq: u8, cmd: u16, data: &[u8]) -> Result<&'a [u8]> {
    if cmd < 0x100 || data.len() > MAX {
        return Err("invalid converter command");
    }
    let end = 7 + data.len();
    out[..3].copy_from_slice(&[2, 0xfe, seq]);
    out[3..5].copy_from_slice(&cmd.to_le_bytes());
    out[5..7].copy_from_slice(&((data.len() + 1) as u16).to_le_bytes());
    out[7..end].copy_from_slice(data);
    out[end] = out[2..end].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    Ok(&out[..=end])
}

fn reply<const N: usize>(seq: u8, packet: &[u8]) -> Result<[u8; N]> {
    let [lo, hi] = (N as u16).to_le_bytes();
    if packet.len() != 4 + N || packet[..4] != [0xfe, seq, lo, hi] {
        return Err("unexpected converter reply");
    }
    Ok(packet[4..].try_into().unwrap())
}

fn decode(data: [u8; 13], status: [u8; 10]) -> Signal {
    if data[0] == 0 || status[..2] != [1, 1] {
        return Signal::Searching;
    }
    let width = u16::from_le_bytes([data[3], data[4]]);
    let field = u16::from_le_bytes([data[5], data[6]]);
    if field > 2160 || data[7] > 1 {
        return Signal::Unsupported;
    }
    let interlaced = data[7] == 0;
    let height = if interlaced { field * 2 } else { field };
    let color = match u32::from_le_bytes(status[6..10].try_into().unwrap()) {
        1 => Color::Rgb,
        3 => Color::Y422,
        2 => Color::Y444,
        _ => return Signal::Unsupported,
    };
    let rate = u32::from_le_bytes(status[2..6].try_into().unwrap());
    let audio = match rate {
        32 | 44 | 48 => Audio::RateKhz(rate as u8),
        _ => Audio::Unreported,
    };
    let timing = Timing {
        width,
        height,
        interlaced,
        millihz: u32::from(data[8]) * 1000,
        color,
    };
    if timing.vic().is_some() {
        Signal::Live(timing, audio)
    } else {
        Signal::Unsupported
    }
}

pub struct Converter {
    bus: Rc<Bus>,
    seq: u8,
    covered: bool,
    configured: bool,
    timing: [u8; 13],
}

impl Converter {
    pub fn open(bus: Rc<Bus>) -> Result<Self> {
        let mut dev = Self {
            bus,
            seq: 0,
            covered: false,
            configured: false,
            timing: [0; 13],
        };
        if dev.issue::<1>(BOOT, &[])? != [2] {
            return Err("converter not ready");
        }
        dev.cover(true)?;
        Ok(dev)
    }

    fn issue<const N: usize>(&mut self, cmd: u16, data: &[u8]) -> Result<[u8; N]> {
        const { assert!(N <= MAX) };
        self.seq = self.seq.wrapping_add(1);
        let mut packet = [0; MAX + 8];
        let message = frame(&mut packet, self.seq, cmd, data)?;
        self.bus.transfer(Target::Converter, message, &mut [])?;
        let mut status = [0];
        self.bus.transfer(Target::Converter, &[1], &mut status)?;
        if status != [2] {
            return Err("converter command not ready");
        }
        let response = &mut packet[..4 + N];
        self.bus.transfer(Target::Converter, &[0], response)?;
        reply(self.seq, response)
    }

    pub fn cover(&mut self, on: bool) -> Result<()> {
        if self.covered != on {
            self.issue::<0>(COVER, &[if on { 255 } else { 0 }, 0, 0, 0])?;
            self.covered = on;
        }
        Ok(())
    }

    pub fn select_hdmi5(&mut self) -> Result<()> {
        self.cover(true)?;
        if !self.configured {
            let mut payload = [0; MAX];
            payload[..4].copy_from_slice(&256u32.to_le_bytes());
            payload[4..].copy_from_slice(controller::converter_profile());
            self.issue::<0>(SET_EDID, &payload)?;
            if self.issue::<MAX>(GET_EDID, &[])? != payload {
                return Err("converter EDID mismatch");
            }
            self.issue::<0>(HDMI_ON, &[])?;
            self.configured = true;
        }
        self.issue::<0>(SOURCE, &[6, 0, 0, 0, 0])?;
        Ok(())
    }

    pub fn select_main(&mut self) -> Result<()> {
        self.cover(true)?;
        self.issue::<0>(SOURCE, &[5, 0, 0, 0, 0])?;
        Ok(())
    }

    pub fn show_main(&mut self, timing: Timing) -> Result<()> {
        if self.covered {
            // The converter takes a field height, not a frame height.
            let lines = timing.height >> u32::from(timing.interlaced);
            let mut size = [0; 10];
            size[6..8].copy_from_slice(&timing.width.to_le_bytes());
            size[8..].copy_from_slice(&lines.to_le_bytes());
            self.issue::<0>(SSR, &size)?;
            self.cover(false)?;
        }
        Ok(())
    }

    pub fn sample_hdmi5(&mut self) -> Result<Signal> {
        // Reading TIMING lets the model present that source immediately
        // if the cover is clear. Wait for the worker to cover on any of
        // the six latched cable/signal events, even after a quick replug.
        let events = self.issue::<32>(EVENTS, &[])?;
        if self.issue::<1>(VOLTAGE, &[])? != [1] {
            return Ok(Signal::Unplugged);
        }
        if events[..6] != [0; 6] || self.issue::<1>(PLL, &[])? != [1] {
            return Ok(Signal::Searching);
        }
        if self.covered {
            self.timing = self.issue(TIMING, &[0])?;
        }
        let status = self.issue(STATUS, &[])?;
        Ok(decode(self.timing, status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_and_readback() {
        let mut buffer = [0; MAX + 8];
        assert_eq!(
            frame(&mut buffer, 255, BOOT, &[]).unwrap(),
            [2, 254, 255, 5, 1, 1, 0, 6]
        );
        let msg = frame(&mut buffer, 0, SET_EDID, &[0xff; MAX]).unwrap();
        assert_eq!(&msg[5..7], &[5, 1]);
        assert_eq!(msg.len(), 268);
        assert_eq!(msg[267], 27);
        assert!(frame(&mut buffer, 0, GET_EDID, &[0; MAX + 1]).is_err());
        assert_eq!(reply::<1>(7, &[0xfe, 7, 1, 0, 2]), Ok([2]));
        for wrong in [
            &[0xfe, 6, 1, 0, 2][..],
            &[0xfe, 7, 2, 0, 2],
            &[0xfe, 7],
            &[],
        ] {
            assert!(reply::<1>(7, wrong).is_err());
        }
    }

    #[test]
    fn measurements_need_lock_and_a_complete_supported_mode() {
        let mut data = [133, 0, 0, 128, 7, 28, 2, 0, 60, 0, 0, 0, 0];
        let mut status = [1, 1, 48, 0, 0, 0, 3, 0, 0, 0];
        let Signal::Live(mode, audio) = decode(data, status) else {
            panic!()
        };
        assert_eq!(
            (mode.width, mode.height, mode.interlaced, mode.millihz),
            (1920, 1080, true, 60_000)
        );
        assert_eq!((audio, mode.color), (Audio::RateKhz(48), Color::Y422));
        status[2] = 0;
        assert_eq!(decode(data, status), Signal::Live(mode, Audio::Unreported));
        assert_eq!(decode([0; 13], status), Signal::Searching);
        assert_eq!(decode(data, [0; 10]), Signal::Searching);
        status[8] = 1;
        assert_eq!(decode(data, status), Signal::Unsupported);
        data[6] = 255;
        status[8] = 0;
        assert_eq!(decode(data, status), Signal::Unsupported);
    }
}
