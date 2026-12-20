// SPDX-License-Identifier: GPL-2.0-or-later
//! HDMI 1–4 on the virtual board. One ARM worker owns the display
//! mailbox. Only the MIPS program in receiver.S touches the shared PHY.
use crate::{
    Result,
    controller::HDMI_CHANNELS,
    uio::{Device, Region},
    video::{Audio, Color, Signal, Timing},
};
use std::sync::atomic::{Ordering, fence};

const CODE: &[u8] = include_bytes!(env!("M60_RECEIVER"));
const PAGE: usize = 4096;
const _: () = assert!(CODE.len() > 0x180 && CODE.len() <= PAGE && CODE.len().is_multiple_of(4));
const REQUEST: usize = 0x58;
const REPLY: usize = 0x30;
const ENTRY: usize = 0xd8;
const START: u32 = 0xabc00000;
const PENDING: u32 = 1 << 31;
const DISCONNECT: u8 = 0xff;

// receiver.S publishes the last status and selected channel *after*
// all variable windows so a torn measurement cannot establish a lock.
type Sample = [u8; 68];

pub struct Receiver {
    device: Device,
    inbox: Region,
    display: Region,
    ram: Region,
    tag: u32,
    pending: bool,
}

impl Receiver {
    pub fn start() -> Result<Self> {
        let device = Device::open("virtual-rx")?;
        let inbox = device.map(0, PAGE)?;
        let display = device.map(1, PAGE)?;
        let ram = device.map(2, 2 * PAGE)?;
        if display.word(ENTRY) != 0 || inbox.word(REQUEST) != 0 || display.word(REPLY) != 0 {
            return Err("display core already active");
        }
        device.enable()?;
        for (i, &word) in CODE.as_chunks::<4>().0.iter().enumerate() {
            ram.put_word(i * 4, u32::from_le_bytes(word));
        }
        fence(Ordering::SeqCst);
        // This lab starts just the display core on a verified upload.
        // No AV program or joint display/AV reset is involved.
        display.put_word(ENTRY, START);
        Ok(Self {
            device,
            inbox,
            display,
            ram,
            tag: 0,
            pending: false,
        })
    }

    fn finish(&mut self) -> Result<()> {
        if !self.device.wait(750)? {
            return Err("display reply timeout");
        }
        let reply = self.display.word(REPLY);
        self.display.put_word(REPLY, 0);
        self.pending = false;
        self.device.enable()?;
        if reply != self.tag || self.inbox.word(REQUEST) != 0 {
            return Err("unexpected display reply");
        }
        fence(Ordering::Acquire);
        Ok(())
    }

    fn request(&mut self, channel: u8) -> Result<()> {
        // On timeout reap the delayed reply before reusing either page.
        if self.pending {
            self.finish()?;
        }
        if self.inbox.word(REQUEST) != 0 || self.display.word(REPLY) != 0 {
            return Err("display mailbox busy");
        }
        self.tag = PENDING | (self.tag.wrapping_add(256) & 0x7fff_ff00) | u32::from(channel);
        self.pending = true;
        self.inbox.put_word(REQUEST, self.tag);
        self.finish()
    }

    pub fn disconnect(&mut self) -> Result<()> {
        self.request(DISCONNECT)
    }

    pub fn sample(&mut self, input: usize) -> Result<Signal> {
        let channel = *HDMI_CHANNELS.get(input).ok_or("invalid receiver channel")?;
        self.request(channel)?;
        let data = std::array::from_fn(|i| self.ram.byte(PAGE + i));
        Ok(decode(channel, &data))
    }
}

fn packet(bytes: &[u8], header: [u8; 3]) -> bool {
    bytes.starts_with(&header) && bytes.iter().copied().fold(0u8, u8::wrapping_add) == 0
}

fn audio(data: &Sample, clock: u64) -> Audio {
    let info = &data[52..66];
    if data[5] & 8 == 0 || !packet(info, [0x84, 1, 10]) || info[4] != 0x11 || info[6..] != [0; 8] {
        return Audio::Unreported;
    }
    let rate = info[5] >> 2;
    let (hz, code) = match rate {
        1 => (32_000, 3),
        2 => (44_100, 0),
        3 => (48_000, 2),
        _ => return Audio::Unreported,
    };
    let depth = info[5] & 3;
    if depth == 0 || data[6] & 15 != code || (data[7] >> 4) & 7 != rate {
        return Audio::Unreported;
    }
    // Cross-check the InfoFrame, rate detector and IEC channel status
    // with the recovered clock. Both 20-bit counters are little endian.
    let counter = |i| {
        u64::from(u32::from_le_bytes([
            data[i],
            data[i + 1],
            data[i + 2] & 15,
            0,
        ]))
    };
    let (n, cts) = (counter(46), counter(49));
    let expected = 128 * cts * u64::from(hz);
    // Allow for integer CTS and a rounded reciprocal link clock.
    if n == 0 || cts == 0 || (clock * n).abs_diff(expected) > expected / 10_000 {
        return Audio::Unreported;
    }
    Audio::Stereo {
        hz,
        bits: 12 + depth * 4,
    }
}

fn decode(channel: u8, data: &Sample) -> Signal {
    if data[0] != channel || data[3] != 0xc1 {
        return Signal::Searching;
    }
    if data[1] & (1 << channel) == 0 {
        return Signal::Unplugged;
    }
    // A new HDMI detection means even the same timing needs a fresh
    // lock. The main route needs an explicit uncover after reacquisition.
    if data[2] & 0x70 != 0x70
        || data[66] & 0x70 != 0x70
        || data[67] != channel
        || data[4] & 8 != 0
        || data[5] & 2 == 0
    {
        return Signal::Searching;
    }
    let avi = &data[29..46];
    if !packet(avi, [0x82, 2, 13]) {
        return Signal::Searching;
    }
    let color = match avi[4] >> 5 {
        0 => Color::Rgb,
        1 => Color::Y422,
        2 => Color::Y444,
        _ => return Signal::Unsupported,
    };
    // Clock count is little endian. The four raster counters are big
    // endian and include both fields for interlaced sources.
    let count = u32::from_le_bytes(data[8..12].try_into().unwrap());
    let read = |i| u16::from_be_bytes([data[i], data[i + 1]]);
    let (columns, lines, width, height) = (read(12), read(14), read(16), read(18));
    let interlaced = data[28] & 0x80 != 0;
    if count == 0 || width == 0 || height == 0 || width >= columns || height >= lines {
        return Signal::Searching;
    }
    let clock = 6_553_600_000_000 / u64::from(count);
    let period = (u64::from(columns) * u64::from(lines)) >> u32::from(interlaced);
    if clock > 300_000_000 {
        return Signal::Unsupported;
    }
    // Match the measured clock to within 100 ppm. This separates the
    // 1000/1001 family even with rounding in the reciprocal counter.
    let Some(millihz) = [
        23_976, 24_000, 25_000, 29_970, 30_000, 50_000, 59_940, 60_000,
    ]
    .into_iter()
    .find(|&rate| (clock * 1000).abs_diff(period * u64::from(rate)) <= clock / 10) else {
        return Signal::Unsupported;
    };
    let timing = Timing {
        width,
        height,
        interlaced,
        millihz,
        color,
    };
    let aspect = if width == 640 { 1 } else { 2 };
    if timing.vic() != Some(avi[7]) || (avi[5] >> 4) & 3 != aspect || avi[8] & 15 != 0 {
        return Signal::Unsupported;
    }
    Signal::Live(timing, audio(data, clock))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checksum(packet: &mut [u8]) {
        packet[3] = 0;
        packet[3] = packet.iter().fold(0u8, |a, &b| a.wrapping_sub(b));
    }

    fn sample() -> Sample {
        let mut data = [0; 68];
        data[..8].copy_from_slice(&[2, 4, 0x70, 0xc1, 0, 10, 2, 0x30]);
        data[8..12].copy_from_slice(&44132u32.to_le_bytes()); // 148.5 MHz
        data[12..20].copy_from_slice(&[8, 152, 4, 101, 7, 128, 4, 56]);
        data[29..37].copy_from_slice(&[0x82, 2, 13, 0, 0x10, 0x28, 0, 16]);
        checksum(&mut data[29..46]);
        data[46..49].copy_from_slice(&6144u32.to_le_bytes()[..3]);
        data[49..52].copy_from_slice(&148500u32.to_le_bytes()[..3]);
        data[52..58].copy_from_slice(&[0x84, 1, 10, 0, 0x11, 13]);
        checksum(&mut data[52..66]);
        data[66..].copy_from_slice(&[0x70, 2]);
        data
    }

    #[test]
    fn receiver_needs_fresh_matching_status_and_a_complete_avi() {
        let data = sample();
        let Signal::Live(t, a) = decode(2, &data) else {
            panic!()
        };
        assert_eq!(
            (t.width, t.height, t.millihz, t.color),
            (1920, 1080, 60_000, Color::Rgb)
        );
        assert_eq!(
            a,
            Audio::Stereo {
                hz: 48_000,
                bits: 16
            }
        );
        assert_eq!(decode(1, &data), Signal::Searching);
        for (index, value) in [
            (3, 0xc0),
            (2, 0x10),
            (4, 8),
            (5, 8),
            (66, 0),
            (67, 3),
            (29, 1),
            (45, 1),
        ] {
            let mut other = data;
            other[index] = value;
            assert_eq!(decode(2, &other), Signal::Searching);
        }
        let mut lost = data;
        lost[1] = 0b1011;
        assert_eq!(decode(2, &lost), Signal::Unplugged);
        for range in [8..12, 12..14, 14..16, 16..18, 18..20] {
            let mut torn = data;
            torn[range].fill(0);
            assert_eq!(decode(2, &torn), Signal::Searching);
        }
    }

    #[test]
    fn interlace_uses_field_rate_and_matches_the_avi_code() {
        let mut data = sample();
        data[8..12].copy_from_slice(&88353u32.to_le_bytes()); // 74.176 MHz
        data[28] = 128;
        data[33] = 0x50;
        data[36] = 5;
        checksum(&mut data[29..46]);
        let Signal::Live(t, _) = decode(2, &data) else {
            panic!()
        };
        assert_eq!(
            (t.interlaced, t.millihz, t.height, t.color),
            (true, 59_940, 1080, Color::Y444)
        );
        for (index, value) in [(36, 16), (33, 0x70), (34, 0x18), (37, 1), (28, 0)] {
            let mut wrong = data;
            wrong[index] = value;
            checksum(&mut wrong[29..46]);
            assert_eq!(decode(2, &wrong), Signal::Unsupported);
        }
    }

    #[test]
    fn clocks_between_60_and_5994_cannot_lock() {
        let mut data = sample();
        data[8..12].copy_from_slice(&44154u32.to_le_bytes());
        assert_eq!(decode(2, &data), Signal::Unsupported);
    }

    #[test]
    fn inconsistent_audio_cannot_hide_video_or_claim_a_rate() {
        let data = sample();
        for (index, value) in [(5, 2), (6, 3), (7, 0), (47, 0), (51, 0), (53, 2), (65, 1)] {
            let mut wrong = data;
            wrong[index] = value;
            assert!(matches!(
                decode(2, &wrong),
                Signal::Live(_, Audio::Unreported)
            ));
        }
    }
}
