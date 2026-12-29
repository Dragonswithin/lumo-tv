// SPDX-License-Identifier: GPL-2.0-or-later
//! Validate the actual headers on the first picture, on seek and
//! again on any sequence change. Library metadata is only a hint.
use super::{bad, unsupported};
use crate::matroska::{Format, Packet, Track};
use lumo_line::cast::{
    h264,
    media::{Kind, Message, SIDE},
    video::{Code, annex::AnnexB, hevc},
};
use lumo_line::player::FilmRate;
use std::io::Result;

pub(super) struct Video {
    pub code: Code,
    annex: AnnexB,
    shape: Option<[u16; 2]>,
    // Latest two presentation times in display order. File order
    // is insufficient when the last pictures are B frames.
    newest: Option<i64>,
    previous: Option<i64>,
    step: Option<i64>,
    film: Option<FilmRate>,
}

fn shape(size: [u16; 2], pixel: Option<(i32, i32)>) -> Result<[u16; 2]> {
    let (p, q) = pixel.unwrap_or((1, 1));
    if p <= 0 || q <= 0 {
        return Err(unsupported());
    }
    let mut width = (i64::from(size[0]) * i64::from(p) + i64::from(q) / 2) / i64::from(q);
    let mut height = i64::from(size[1]);
    if width > i64::from(*SIDE.end()) {
        let cap = i64::from(*SIDE.end());
        height = (height * cap + width / 2) / width;
        width = cap;
    }
    let side = |n| {
        u16::try_from(n)
            .ok()
            .filter(|v| SIDE.contains(v))
            .ok_or_else(unsupported)
    };
    Ok([side(width)?, side(height)?])
}

fn admission(code: Code, data: &[u8]) -> Result<Option<[u16; 2]>> {
    let mut size = None;
    match code {
        Code::H264 => {
            for set in h264::headers(data) {
                let set = set.filter(|s| s.fits()).ok_or_else(unsupported)?;
                size.get_or_insert(shape(set.visible, set.pixel)?);
            }
        }
        Code::Hevc => {
            for set in hevc::headers(data) {
                let set = set.ok_or_else(unsupported)?;
                let [w, h] = set.coded;
                let coded = [
                    u16::try_from(w).map_err(|_| unsupported())?,
                    u16::try_from(h).map_err(|_| unsupported())?,
                ];
                if code.rate(coded).is_none() || !matches!(set.depth, Some([8, 8] | [10, 10])) {
                    return Err(unsupported());
                }
                size.get_or_insert(shape(set.visible, set.pixel)?);
            }
        }
        _ => return Err(unsupported()),
    }
    Ok(size)
}

impl Video {
    pub fn new(track: &Track, file: bool) -> Result<Self> {
        let Format::Video(code, ..) = track.format else {
            return Err(bad());
        };
        let annex = AnnexB::open(code, &track.private).ok_or_else(unsupported)?;
        let step = track
            .duration
            .map(|ns| (ns / 1000) as i64)
            .filter(|us| (1000..=1_000_000).contains(us));
        Ok(Self {
            code,
            annex,
            shape: None,
            newest: None,
            previous: None,
            step,
            // An adaptive stream can change without warning. A single
            // open file has an independent track description.
            film: if file && code == Code::H264 {
                track.duration.and_then(FilmRate::from_ns)
            } else {
                None
            },
        })
    }
    pub fn started(&self) -> bool {
        self.shape.is_some()
    }

    pub fn end(&self) -> Result<i64> {
        let last = self.newest.ok_or_else(bad)?;
        let span = self.step.or_else(|| {
            last.checked_sub(self.previous?)
                .filter(|s| (1000..=1_000_000).contains(s))
        });
        Ok(last.saturating_add(span.unwrap_or(0)))
    }

    pub fn picture(
        &mut self,
        number: u32,
        packet: &Packet,
    ) -> Result<Option<(Option<Message>, Message)>> {
        let first = !self.started();
        if first && !packet.key {
            return Ok(None);
        }
        let [sets, frame] = self
            .annex
            .recorded(packet.bytes(), first)
            .ok_or_else(unsupported)?;
        let bytes = if sets.is_empty() {
            frame.into_owned()
        } else {
            let mut data = Vec::with_capacity(sets.len() + frame.len());
            data.extend_from_slice(&sets);
            data.extend_from_slice(&frame);
            data
        };
        let new = admission(self.code, &bytes)?;
        if first && new.is_none() {
            return Err(unsupported());
        }
        if first && self.code == Code::H264 && !h264::is_key(&bytes) {
            return Err(unsupported());
        }
        let announce = new.filter(|s| self.shape != Some(*s)).map(|s| {
            self.shape = Some(s);
            match self.film.take() {
                Some(rate) => rate.shape(number, s),
                None => Message::of_shape(number, s),
            }
        });
        let pts = packet.pts / 1000;
        if self.newest.is_none_or(|v| pts > v) {
            self.previous = self.newest.replace(pts);
        } else if self.newest != Some(pts) && self.previous.is_none_or(|v| pts > v) {
            self.previous = Some(pts);
        }
        let mut message = Message::new(number, Kind::Picture, pts);
        message.data = bytes;
        Ok(Some((announce, message)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_broken_record_cannot_be_treated_as_an_already_converted_picture() {
        let record = [1, 100, 0, 31, 255, 224, 0];
        let packet = [0, 0, 0, 1, 101, 42];
        let convert = AnnexB::open(Code::H264, &record).unwrap();
        assert!(convert.convert(&packet, true).is_some());
        assert!(convert.recorded(&packet, true).is_none());
        assert!(admission(Code::H264, &[0, 0, 1, 103, 0, 0, 1, 101]).is_err());
    }

    #[test]
    fn natural_size_never_wraps() {
        assert_eq!(shape([1440, 1080], Some((4, 3))).unwrap(), [1920, 1080]);
        assert_eq!(shape([3840, 2160], Some((2, 1))).unwrap(), [4096, 1152]);
        assert!(shape([100, 100], Some((1, 1000))).is_err());
        assert!(shape([100, 100], Some((0, 0))).is_err());
    }
}
