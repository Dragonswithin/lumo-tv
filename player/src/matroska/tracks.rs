// SPDX-License-Identifier: GPL-2.0-or-later
//! Identify tracks by Matroska track number. The server's selection
//! is an index among internal streams, including unselected tracks.
use super::ebml::{Fields, real};
use super::{HomeSound, bad, unsupported};
use crate::mp4::Step;
use lumo_line::cast::{sound, video};
use std::collections::HashSet;
use std::io::{Error, ErrorKind, Result};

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
    Home(HomeSound),
}

/// A refusal with the reason for the title page. To everybody else it is `Unsupported`.
#[derive(Debug)]
pub(super) struct Refused(pub Step);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl std::error::Error for Refused {}

fn refused(step: Step) -> Error {
    Error::new(ErrorKind::Unsupported, Refused(step))
}

/// The sound of a file that nobody has listed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    /// This entry, which has a decoder or does not even belong into such a file.
    Entry(usize),
    /// There is sound, and all of it is in formats without a decoder.
    Undecodable,
    Nothing,
}

/// The first sound track is the main one. A copy of a disc often has it in TrueHD or DTS, and the
/// same once more in AC-3 behind it. So the language counts, and a commentary never stands in.
fn home_sound(entries: &[Fields<'_>]) -> Result<Choice> {
    let mut sounds = Vec::new();
    for (pos, entry) in entries.iter().enumerate() {
        if entry.number(0x83)? == 2 && entry.optional(0xb9)?.unwrap_or(1) != 0 {
            sounds.push(pos);
        }
    }
    let Some(&main) = sounds.first() else {
        return Ok(Choice::Nothing);
    };
    // Encrypted or unknown tracks are nothing to choose around. `Track::read` refuses the file.
    let codec = entries[main].need(0x86)?;
    if has_decoder(codec) || !codec.starts_with(b"A_") || entries[main].get(0x6d80).is_some() {
        return Ok(Choice::Entry(main));
    }
    let language = |pos: usize| {
        let entry: &Fields<'_> = &entries[pos];
        entry.get(0x22b59c).unwrap_or(b"eng").to_ascii_lowercase()
    };
    let is_commentary = |pos: usize| {
        let entry = &entries[pos];
        let name = entry.get(0x536e).unwrap_or_default().to_ascii_lowercase();
        entry.get(0x55af).is_some_and(|flag| flag.ends_with(&[1]))
            || name.windows(7).any(|part| part == b"comment")
    };
    sounds.retain(|&pos| entries[pos].get(0x86).is_some_and(has_decoder) && !is_commentary(pos));
    let same = sounds.iter().find(|&&pos| language(pos) == language(main));
    Ok(match same.or(sounds.first()) {
        Some(&pos) => Choice::Entry(pos),
        None => Choice::Undecodable,
    })
}

fn has_decoder(codec: &[u8]) -> bool {
    matches!(codec, b"A_AAC" | b"A_AC3" | b"A_EAC3")
}

// Matroska Video and Colour elements (RFC 9559, section 5.1.4.1.28).
// We draw the full coded rectangle, with square pixels and SDR colour.
// Ask for conversion when a projection, crop or colour mapping is needed.
fn rectangle(v: &Fields<'_>, size: [u16; 2]) -> Result<()> {
    if v.optional(0x54b2)?.unwrap_or(0) != 0
        || v.optional(0x54b0)?.is_some_and(|n| n != u64::from(size[0]))
        || v.optional(0x54ba)?.is_some_and(|n| n != u64::from(size[1]))
        || v.get(0x7670).is_some()
    {
        return Err(unsupported());
    }
    for tag in [0x54aa, 0x54bb, 0x54cc, 0x54dd, 0x53b8] {
        if v.optional(tag)?.unwrap_or(0) != 0 {
            return Err(unsupported());
        }
    }
    Ok(())
}

fn vp9(v: &Fields<'_>, size: [u16; 2]) -> Result<video::Code> {
    rectangle(v, size)?;
    if let Some(raw) = v.get(0x55b0) {
        let color = Fields::read(raw)?;
        if !matches!(color.optional(0x55b2)?.unwrap_or(0), 0 | 8)
            || !matches!(color.optional(0x55ba)?.unwrap_or(2), 1 | 2 | 6)
            || !matches!(color.optional(0x55bb)?.unwrap_or(2), 1 | 2 | 5 | 6)
            || !matches!(color.optional(0x55b1)?.unwrap_or(2), 1 | 2 | 5 | 6)
            || color.get(0x55d0).is_some()
        {
            return Err(unsupported());
        }
    }
    Ok(video::Code::Vp9)
}

impl Track {
    fn read(number: u64, kind: u64, entry: &Fields<'_>, home: bool) -> Result<Self> {
        // Compressed or encrypted tracks require a different reader.
        if entry.get(0x6d80).is_some()
            || entry.get(0xe2).is_some()
            || entry.get(0x23314f).map(real).transpose()?.unwrap_or(1.0) != 1.0
        {
            return Err(unsupported());
        }
        let codec = entry.need(0x86)?;
        let format = match (kind, codec) {
            (1, b"V_MPEG4/ISO/AVC" | b"V_MPEGH/ISO/HEVC" | b"V_VP9") => {
                let v = Fields::read(entry.need(0xe0)?)?;
                let side = |id| {
                    u16::try_from(v.number(id)?)
                        .ok()
                        .filter(|s| *s > 0)
                        .ok_or_else(unsupported)
                };
                let size = [side(0xb0)?, side(0xba)?];
                let code = match codec {
                    b"V_MPEG4/ISO/AVC" => video::Code::H264,
                    b"V_MPEGH/ISO/HEVC" => video::Code::Hevc,
                    _ => vp9(&v, size)?,
                };
                if home && code != video::Code::Vp9 {
                    // No service conversion or rendering of a rotation on
                    // this path. Reject a view that would come out wrong.
                    rectangle(&v, size)?;
                }
                let max = code.rate(size).ok_or_else(|| {
                    refused(match code {
                        video::Code::H264 => Step::AvcSize,
                        video::Code::Hevc => Step::HevcSize,
                        _ => Step::Geometry,
                    })
                })?;
                if v.optional(0x9a)? == Some(1) {
                    return Err(unsupported());
                }
                if entry
                    .optional(0x23e383)?
                    .is_some_and(|ns| ns.saturating_mul(u64::from(max)) < 999_000_000)
                {
                    return Err(refused(Step::Rate));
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
    pub(super) fn read(data: &[u8], want: Selection) -> Result<(Self, bool)> {
        let tracks = Fields::read(data)?;
        let mut numbers = HashSet::new();
        let mut video = None;
        let mut sound = None;
        let entries = tracks
            .all(0xae)
            .map(Fields::read)
            .collect::<Result<Vec<_>>>()?;
        // The title may offer such a film without sound. Play never drops the sound by itself.
        let (home, choice) = match want {
            Selection::Home(HomeSound::None) => (true, Choice::Nothing),
            Selection::Home(_) => (true, home_sound(&entries)?),
            _ => (false, Choice::Nothing),
        };
        let only_picture = choice == Choice::Undecodable;
        if only_picture && matches!(want, Selection::Home(HomeSound::First)) {
            return Err(refused(Step::SoundCodec));
        }
        for (pos, entry) in entries.iter().enumerate() {
            let number = entry.number(0xd7)?;
            if number == 0 || !numbers.insert(number) {
                return Err(bad());
            }
            let kind = entry.number(0x83)?;
            let enabled = entry.optional(0xb9)?.unwrap_or(1) != 0;
            let asked = match want {
                Selection::File(index) => index == Some(pos),
                Selection::Home(_) => choice == Choice::Entry(pos),
                Selection::Stream => sound.is_none() && kind == 2 && enabled,
            };
            if asked {
                if kind != 2 || !enabled {
                    return Err(unsupported());
                }
                sound = Some(Track::read(number, kind, entry, home)?);
            } else if kind == 1 && video.is_none() && enabled {
                video = Some(Track::read(number, kind, entry, home)?);
            }
        }
        if matches!(want, Selection::File(Some(_))) && sound.is_none() {
            return Err(unsupported());
        }
        Ok((
            Self {
                video: video.ok_or_else(unsupported)?,
                sound,
            },
            only_picture,
        ))
    }

    pub(super) fn named(&self, n: u64) -> Option<&Track> {
        if n == self.video.number {
            Some(&self.video)
        } else {
            self.sound.as_ref().filter(|t| t.number == n)
        }
    }
}
