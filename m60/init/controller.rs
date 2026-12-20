// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    Result,
    uio::{Device, Region},
};

static CODE: &[u8] = include_bytes!(env!("M60_CONTROLLER"));
// The assembler output is followed by four C52 profiles in receiver
// order and the HDMI 5 profile for the ARM converter driver.
const _: () = assert!(CODE.len() == 0x200 + 5 * 256);
// Inverse of the four receiver banks in edid.py, indexed by HDMI socket.
pub const HDMI_CHANNELS: [u8; 4] = [2, 0, 1, 3];

pub fn converter_profile() -> &'static [u8] {
    &CODE[0x600..]
}

#[test]
fn built_profiles_match_the_socket_wiring() {
    for (i, bank) in HDMI_CHANNELS.into_iter().chain([4]).enumerate() {
        let start = 0x200 + usize::from(bank) * 256;
        let profile = &CODE[start..start + 256];
        for block in profile.as_chunks::<128>().0 {
            assert_eq!(block.iter().copied().fold(0u8, u8::wrapping_add), 0);
        }
        assert_eq!(&profile[12..16], &[0; 4]); // no device serial
        assert_eq!(profile[24] & 0x18, 8); // RGB display
        assert_eq!(profile[126], 1);
        assert_eq!(&profile[128..130], &[2, 3]); // CTA extension
        let address = ((i + 1) as u8) << 4;
        assert!(
            profile[132..]
                .windows(6)
                .any(|w| w == [0x67, 3, 12, 0, address, 0])
        );
        if i == 4 {
            assert_eq!(profile, converter_profile());
        }
    }
}

pub struct Controller {
    device: Device,
    regs: Region,
    sequence: u8,
}

impl Controller {
    pub fn start() -> Result<Self> {
        let device = Device::open("controller")?;
        let regs = device.map(0, 4096)?;
        if regs.byte(0x20) != 0 {
            return Err("refusing to replace a running controller");
        }
        regs.put_byte(0, 2);
        for &byte in CODE {
            regs.put_byte(3, byte);
        }
        regs.put_byte(0, 1);
        if regs.byte(0x20) != 1 || regs.byte(0x3f) != 0x4c {
            return Err("controller did not start");
        }
        Ok(Self {
            device,
            regs,
            sequence: 0,
        })
    }

    pub fn event(&mut self, timeout: i32) -> Result<Option<(u8, u8)>> {
        if !self.device.wait(timeout)? {
            return Ok(None);
        }
        let sequence = self.regs.byte(0x30);
        let command = self.regs.byte(0x31);
        let inverse = self.regs.byte(0x32);
        let source = self.regs.byte(0x33);
        let stable = self.regs.byte(0x30) == sequence;
        self.device.enable()?;
        if !stable || self.sequence == sequence || inverse != !command || !matches!(source, 1 | 2) {
            return Ok(None);
        }
        self.sequence = sequence;
        Ok(Some((source, command)))
    }
}
