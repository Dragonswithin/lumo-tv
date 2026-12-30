// SPDX-License-Identifier: GPL-2.0-or-later
//! Matroska stores raw AAC access units. The TV accepts complete
//! frames with their transport headers. Dolby tracks carry their own.
use super::{bad, unsupported};
use crate::matroska::{Format, Packet, Track};
use lumo_line::cast::{
    media::{Kind, Message},
    sound::{Code, Frame},
};
use std::io::Result;

pub(crate) struct Sound {
    code: Code,
    aac: Option<(u8, u8)>,
    pub end: Option<i64>,
}

impl Sound {
    pub fn new(track: &Track) -> Result<Self> {
        let Format::Sound(code) = track.format else {
            return Err(bad());
        };
        let aac = if code == Code::Aac {
            // AudioSpecificConfig, AAC LC, indexed sample rate and
            // a standard channel layout. Leave other forms to the server.
            let &[a, b, ..] = track.private.as_slice() else {
                return Err(unsupported());
            };
            let rate = (a & 7) << 1 | b >> 7;
            let channels = b >> 3 & 15;
            if a >> 3 != 2 || !(3..=5).contains(&rate) || !(1..=6).contains(&channels) || b & 7 != 0
            {
                return Err(unsupported());
            }
            Some((rate, channels))
        } else {
            None
        };
        Ok(Self {
            code,
            aac,
            end: None,
        })
    }
    pub fn frame(&mut self, number: u32, packet: &Packet, from: i64) -> Result<Option<Message>> {
        let pts = packet.pts / 1000;
        let payload = packet.bytes();
        let mut data = Vec::with_capacity(payload.len() + 7);
        if let Some((rate, channels)) = self.aac {
            let n = payload.len() + 7;
            if n > 8191 {
                return Err(unsupported());
            }
            // ADTS without CRC, one raw data block, variable bitrate.
            data.extend([
                0xff,
                0xf1,
                0x40 | (rate << 2) | (channels >> 2),
                (channels << 6) | ((n >> 11) as u8),
                (n >> 3) as u8,
                ((n as u8) << 5) | 0x1f,
                0xfc,
            ]);
        }
        data.extend_from_slice(payload);
        let frame = Frame::read(&data)
            .filter(|frame| frame.code == self.code)
            .ok_or_else(unsupported)?;
        let until = pts.saturating_add(frame.span());
        if until <= from {
            return Ok(None);
        }
        self.end = Some(self.end.unwrap_or(from).max(until));
        Ok(Some(Message {
            data,
            ..Message::new(number, Kind::Frame, pts)
        }))
    }
}
