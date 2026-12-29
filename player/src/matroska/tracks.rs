// SPDX-License-Identifier: GPL-2.0-or-later
//! Identify tracks by Matroska track number. The server's selection
//! is an index among internal streams, including unselected tracks.
use super::ebml::{Fields, real};
use super::{bad, unsupported};
use lumo_line::cast::{sound, video};
use std::collections::HashSet;
use std::io::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Video(video::Code, [u16; 2]),
    Sound(sound::Code),
}

#[derive(Debug)]
pub struct Track {
    pub number: u64,
    pub format: Format,
    pub private: Vec<u8>,
    /// Nominal frame duration and codec delay in nanoseconds.
    pub duration: Option<u64>,
    pub delay: u64,
}

#[derive(Debug)]
pub struct Tracks {
    pub video: Track,
    pub sound: Option<Track>,
}

#[derive(Clone, Copy)]
pub(super) enum Selection {
    File(Option<usize>),
    Stream,
}

impl Track {
    fn read(number: u64, kind: u64, entry: &Fields<'_>) -> Result<Self> {
        // Compressed or encrypted tracks require a different reader.
        if entry.get(0x6d80).is_some()
            || entry.get(0xe2).is_some()
            || entry.get(0x23314f).map(real).transpose()?.unwrap_or(1.0) != 1.0
        {
            return Err(unsupported());
        }
        let codec = entry.need(0x86)?;
        let format = match (kind, codec) {
            (1, b"V_MPEG4/ISO/AVC" | b"V_MPEGH/ISO/HEVC") => {
                let v = Fields::read(entry.need(0xe0)?)?;
                let side = |id| {
                    u16::try_from(v.number(id)?)
                        .ok()
                        .filter(|s| *s > 0)
                        .ok_or_else(unsupported)
                };
                let size = [side(0xb0)?, side(0xba)?];
                let code = if codec == b"V_MPEG4/ISO/AVC" {
                    video::Code::H264
                } else {
                    video::Code::Hevc
                };
                let max = code.rate(size).ok_or_else(unsupported)?;
                if v.optional(0x9a)? == Some(1)
                    || entry
                        .optional(0x23e383)?
                        .is_some_and(|ns| ns.saturating_mul(u64::from(max)) < 999_000_000)
                {
                    return Err(unsupported());
                }
                Format::Video(code, size)
            }
            (2, b"A_AAC") => Format::Sound(sound::Code::Aac),
            (2, b"A_AC3") => Format::Sound(sound::Code::DolbyDigital),
            (2, b"A_EAC3") => Format::Sound(sound::Code::DolbyDigitalPlus),
            _ => return Err(unsupported()),
        };
        let private = entry.get(0x63a2).unwrap_or_default();
        if private.len() > 256 * 1024 {
            return Err(bad());
        }
        let duration = entry.optional(0x23e383)?.filter(|n| *n > 0);
        let delay = entry.optional(0x56aa)?.unwrap_or(0);
        Ok(Self {
            number,
            format,
            private: private.to_vec(),
            duration,
            delay,
        })
    }
}

impl Tracks {
    pub(super) fn read(data: &[u8], want: Selection) -> Result<Self> {
        let tracks = Fields::read(data)?;
        let mut numbers = HashSet::new();
        let mut video = None;
        let mut sound = None;
        for (pos, raw) in tracks.all(0xae).enumerate() {
            let entry = Fields::read(raw)?;
            let number = entry.number(0xd7)?;
            if number == 0 || !numbers.insert(number) {
                return Err(bad());
            }
            let kind = entry.number(0x83)?;
            let enabled = entry.optional(0xb9)?.unwrap_or(1) != 0;
            let asked = match want {
                Selection::File(index) => index == Some(pos),
                Selection::Stream => sound.is_none() && kind == 2 && enabled,
            };
            if asked {
                if kind != 2 || !enabled {
                    return Err(unsupported());
                }
                sound = Some(Track::read(number, kind, &entry)?);
            } else if kind == 1 && video.is_none() && enabled {
                video = Some(Track::read(number, kind, &entry)?);
            }
        }
        if matches!(want, Selection::File(Some(_))) && sound.is_none() {
            return Err(unsupported());
        }
        Ok(Self {
            video: video.ok_or_else(unsupported)?,
            sound,
        })
    }

    pub(super) fn named(&self, n: u64) -> Option<&Track> {
        if n == self.video.number {
            Some(&self.video)
        } else {
            self.sound.as_ref().filter(|t| t.number == n)
        }
    }
}
