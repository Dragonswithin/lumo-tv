// SPDX-License-Identifier: GPL-2.0-or-later
//! Only self-contained sample descriptions with one fixed decoder
//! configuration. The server can still prepare other ordinary files.
use super::boxes::{Boxes, bytes, long, short, tail, word};
use super::{Brand, Check, Step, bad, unsupported};
use crate::matroska::{Format, Track};
use lumo_line::cast::{sound, video};
use std::io::Result;

pub(super) const SECOND: i64 = 1_000_000_000;
const UNIT: u32 = 1 << 16;
const LAST: u32 = 1 << 30; // The last column uses 2.30 fixed point.
const MATRIX: [u32; 9] = [UNIT, 0, 0, 0, UNIT, 0, 0, 0, LAST];

// A movie-wide transform or a non-orthogonal matrix cannot be
// reproduced by this player. A track turn can be sent to the server
// for conversion, but never to a path that only copies packets.
fn turned(data: &[u8], at: usize) -> Result<bool> {
    let mut values = [0; 9];
    for (i, v) in values.iter_mut().enumerate() {
        *v = word(data, at + 4 * i)?;
    }
    if values == MATRIX {
        return Ok(false);
    }
    const NEG: u32 = UNIT.wrapping_neg();
    // Track translations move an oriented frame back into the
    // positive quadrant. They do not change the rotation angle.
    let [a, b, 0, c, d, 0, _, _, LAST] = values else {
        return Err(bad());
    };
    match [a, b, c, d] {
        [0, UNIT, NEG, 0] | [NEG, 0, 0, NEG] | [0, NEG, UNIT, 0] => Ok(true),
        _ => Err(bad()),
    }
}

fn full(data: &[u8]) -> Result<bool> {
    match word(data, 0)? {
        0 => Ok(false),
        0x0100_0000 => Ok(true),
        _ => Err(unsupported()),
    }
}

fn scale(data: &[u8]) -> Result<u32> {
    let n = word(data, if full(data)? { 20 } else { 12 })?;
    if !(1..=1_000_000_000).contains(&n) {
        return Err(bad());
    }
    Ok(n)
}

pub(super) fn movie_scale(movie: &Boxes<'_>) -> Result<u32> {
    let header = movie.need(b"mvhd")?;
    let clock = scale(header)?;
    if turned(header, if full(header)? { 48 } else { 36 })? {
        return Err(bad());
    }
    if word(header, if full(header)? { 32 } else { 20 })? != UNIT {
        return Err(unsupported());
    }
    Ok(clock)
}

fn ns(ticks: i64, scale: u32) -> Result<i64> {
    let scale = i64::from(scale);
    if let Some(n) = ticks.checked_mul(SECOND) {
        return Ok(n / scale);
    }
    i64::try_from(i128::from(ticks) * i128::from(SECOND) / i128::from(scale)).map_err(|_| bad())
}

pub(super) struct Clock {
    pub(super) scale: u32,
    origin: i64,
    start: i64,
    pub(super) length: Option<i64>,
}

impl Clock {
    fn read(track: &Boxes<'_>, media: &Boxes<'_>, movie_scale: u32) -> Result<Self> {
        let mut clock = Self {
            scale: scale(media.need(b"mdhd")?)?,
            origin: 0,
            start: 0,
            length: None,
        };
        let Some(edits) = track.get(b"edts")? else {
            return Ok(clock);
        };
        let list = Boxes::read(edits)?.need(b"elst")?;
        let wide = full(list)?;
        let count = word(list, 4)?;
        let width = if wide { 20 } else { 12 };
        if !(1..=2).contains(&count) {
            return Err(unsupported());
        }
        if list.len() != 8 + count as usize * width {
            return Err(bad());
        }
        for (i, edit) in list[8..].chunks_exact(width).enumerate() {
            let (duration, origin) = if wide {
                (long(edit, 0)?, long(edit, 8)? as i64)
            } else {
                (u64::from(word(edit, 0)?), i64::from(word(edit, 4)? as i32))
            };
            if word(edit, width - 4)? != UNIT {
                return Err(unsupported());
            }
            let len = ns(duration.try_into().map_err(|_| bad())?, movie_scale)?;
            if i == 0 && count == 2 && origin == -1 && len <= 10 * SECOND {
                clock.start = len;
            } else if origin >= 0
                && i + 1 == count as usize
                && ns(origin, clock.scale)? <= 10 * SECOND
            {
                clock.origin = origin;
                clock.length = Some(len);
            } else {
                return Err(unsupported());
            }
        }
        Ok(clock)
    }
    pub(super) fn stamp(&self, tick: i64) -> Result<i64> {
        let time = ns(tick.checked_sub(self.origin).ok_or_else(bad)?, self.scale)?;
        self.start.checked_add(time).ok_or_else(bad)
    }
    pub(super) fn span(&self, ticks: i64) -> Result<i64> {
        ns(ticks, self.scale)
    }
    pub(super) fn end(&self) -> Option<i64> {
        self.length.map(|d| d.saturating_add(self.start))
    }
}

fn local(media: &Boxes<'_>) -> Result<()> {
    let refs = Boxes::read(media.need(b"dinf")?)?.need(b"dref")?;
    if long(refs, 0)? != 1 {
        return Err(unsupported());
    }
    let (name, url) = Boxes::read(&refs[8..])?.only()?;
    if &name != b"url " || url != [0, 0, 0, 1] {
        return Err(unsupported());
    }
    Ok(())
}

// ISO/IEC 14496-1 descriptors. Length has at most four groups
// of seven bits. Follow ES, DecoderConfig and DecoderSpecificInfo
// in order. Never search for a byte pattern in an unknown box.
fn descriptor(data: &[u8], tag: u8) -> Result<&[u8]> {
    if data.first() != Some(&tag) {
        return Err(unsupported());
    }
    let mut len = 0usize;
    for i in 1..=4 {
        let b = *data.get(i).ok_or_else(bad)?;
        len = (len << 7) | usize::from(b & 127);
        if b & 128 == 0 {
            return data.get(i + 1..i + 1 + len).ok_or_else(bad);
        }
    }
    Err(bad())
}

fn aac(esds: &[u8]) -> Result<&[u8]> {
    if word(esds, 0)? != 0 {
        return Err(unsupported());
    }
    let es = descriptor(&esds[4..], 3)?;
    if es.get(2).ok_or_else(bad)? & 0xe0 != 0 {
        return Err(unsupported());
    }
    let decoder = descriptor(&es[3..], 4)?;
    if bytes::<2>(decoder, 0)? != [0x40, 0x15] {
        return Err(unsupported());
    }
    descriptor(tail(decoder, 13)?, 5)
}

// QuickTime sound sample description version 1 has four extra
// packet fields. For AAC the decoder description is inside wave.
// Only accept the self-contained sequence described by Apple.
fn quicktime_aac(entry: &[u8]) -> Result<&[u8]> {
    let extra = Boxes::read(tail(entry, 44)?)?;
    extra.exclude(&[*b"esds"])?;
    let wave = Boxes::read(extra.need(b"wave")?)?;
    let [format, codec, esds, end] = wave.ordered([*b"frma", *b"mp4a", *b"esds", [0; 4]])?;
    if format != b"mp4a" || codec != [0; 4] || !end.is_empty() {
        return Err(unsupported());
    }
    aac(esds)
}

fn entry(data: &[u8], video: bool, id: u32, brand: Brand, step: &mut Step) -> Result<Track> {
    if long(data, 0)? != 1 {
        return Err(unsupported());
    }
    let (name, entry) = Boxes::read(&data[8..])?.only()?;
    if short(entry, 6)? != 1 {
        return Err(unsupported());
    }
    let (format, private) = if video {
        let extra = Boxes::read(tail(entry, 78)?)?;
        let (code, config) = match &name {
            b"avc1" => (video::Code::H264, extra.need(b"avcC")?),
            b"hvc1" | b"hev1" => (video::Code::Hevc, extra.need(b"hvcC")?),
            _ => return Err(unsupported()),
        };
        *step = Step::Geometry;
        extra.exclude(&[*b"clap", *b"dvcC", *b"dvvC", *b"st3d", *b"sv3d"])?;
        // The optional QuickTime field descriptor also explicitly
        // labels progressive material. No field pairing is needed.
        if extra.get(b"fiel")?.is_some_and(|fields| fields != [1, 0]) {
            return Err(unsupported());
        }
        if let Some(pasp) = extra.get(b"pasp")?
            && (pasp.len() != 8 || word(pasp, 0)? == 0 || word(pasp, 0)? != word(pasp, 4)?)
        {
            return Err(unsupported());
        }
        let size = [short(entry, 24)?, short(entry, 26)?];
        if size.contains(&0) {
            return Err(bad());
        }
        if code.rate(size).is_none() {
            *step = if code == video::Code::Hevc {
                Step::HevcSize
            } else if code.rate([size[0], 1]).is_none() {
                Step::AvcWidth
            } else {
                Step::AvcHeight
            };
            return Err(unsupported());
        }
        *step = Step::VideoFormat;
        if config.first() != Some(&1) {
            return Err(unsupported());
        }
        (Format::Video(code, size), config)
    } else if brand == Brand::QuickTime && &name == b"mp4a" && short(entry, 8)? == 1 {
        (Format::Sound(sound::Code::Aac), quicktime_aac(entry)?)
    } else {
        if short(entry, 8)? != 0 {
            return Err(unsupported());
        }
        let extra = Boxes::read(tail(entry, 28)?)?;
        extra.exclude(&[*b"wave"])?;
        match &name {
            b"mp4a" => (Format::Sound(sound::Code::Aac), aac(extra.need(b"esds")?)?),
            b"ac-3" if !extra.need(b"dac3")?.is_empty() => {
                (Format::Sound(sound::Code::DolbyDigital), &[][..])
            }
            b"ec-3" if !extra.need(b"dec3")?.is_empty() => {
                (Format::Sound(sound::Code::DolbyDigitalPlus), &[][..])
            }
            // No decoder on this path. Skip only a recognized clear
            // audio entry on the title check. Unknown boxes, malformed
            // descriptions and protected entries still stop the check.
            b"Opus" | b"fLaC" | b"alac" | b".mp3" | b"lpcm" | b"sowt" | b"twos" => {
                *step = Step::SoundCodec;
                return Err(unsupported());
            }
            _ => return Err(unsupported()),
        }
    };
    if private.len() > 256 * 1024 {
        return Err(unsupported());
    }
    Ok(Track {
        number: u64::from(id),
        format,
        private: private.to_vec(),
        duration: None,
        delay: 0,
    })
}

pub(super) struct Description<'a> {
    pub(super) track: Track,
    pub(super) clock: Clock,
    pub(super) samples: Boxes<'a>,
}

pub(super) fn is_sound(data: &[u8]) -> Result<bool> {
    let media = Boxes::read(Boxes::read(data)?.need(b"mdia")?)?;
    Ok(&bytes::<4>(media.need(b"hdlr")?, 8)? == b"soun")
}

impl<'a> Description<'a> {
    pub(super) fn read(
        data: &'a [u8],
        selected: bool,
        movie_scale: u32,
        check: &mut Check,
    ) -> Result<Option<Self>> {
        check.step = Step::Track;
        let track = Boxes::read(data)?;
        let media = Boxes::read(track.need(b"mdia")?)?;
        let kind: [u8; 4] = bytes(media.need(b"hdlr")?, 8)?;
        let video = &kind == b"vide";
        if selected && &kind != b"soun" {
            return Err(unsupported());
        }
        if !video && !selected {
            return Ok(None);
        }
        let header = track.need(b"tkhd")?;
        let wide = match word(header, 0)? >> 24 {
            0 => false,
            1 => true,
            _ => return Err(unsupported()),
        };
        if video && word(header, 0)? & 1 == 0 {
            return Ok(None);
        }
        let id = word(header, if wide { 20 } else { 12 })?;
        if id == 0 {
            return Err(bad());
        }
        check.step = Step::Rotation;
        check.turned |= video && turned(header, if wide { 52 } else { 40 })?;
        check.step = Step::Clock;
        let clock = Clock::read(&track, &media, movie_scale)?;
        check.step = Step::References;
        let info = Boxes::read(media.need(b"minf")?)?;
        local(&info)?;
        let samples = Boxes::read(info.need(b"stbl")?)?;
        samples.exclude(&[*b"saiz", *b"saio", *b"stz2", *b"cslg"])?;
        let entries = samples.need(b"stsd")?;
        check.step = if video {
            Step::VideoFormat
        } else {
            Step::SoundFormat
        };
        let track = entry(entries, video, id, check.brand, &mut check.step)?;
        Ok(Some(Self {
            track,
            clock,
            samples,
        }))
    }
}
