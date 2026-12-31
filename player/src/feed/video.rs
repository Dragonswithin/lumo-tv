// SPDX-License-Identifier: GPL-2.0-or-later
//! Validate the actual headers on the first picture, on seek and
//! again on any sequence change. Library metadata is only a hint.
use super::{bad, unsupported};
use crate::matroska::{Format, Packet, Track};
use lumo_line::cast::{
    h264,
    media::{Kind, Message, SIDE},
    video::{Code, annex::AnnexB, hevc, vp9},
};
use lumo_line::player::FilmRate;
use std::io::{Error, ErrorKind, Result};

// A parsed sequence that the TV cannot decode can be converted by
// the server. A broken packet or a missing header has no such proof.
#[derive(Debug, Clone, Copy)]
pub struct DecoderLimit {
    pub at: i64,
    pub previous: Option<[u16; 2]>,
    pub next: [u16; 2],
}

impl std::fmt::Display for DecoderLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This picture exceeds the TV's decoder limits.")
    }
}

impl std::error::Error for DecoderLimit {}

impl DecoderLimit {
    /// Jellyfin can convert later sequences into the original fixed
    /// rectangle without adjusting the pixel aspect. Preserve a new
    /// server shape. Otherwise fit the known aspect into the TV frame.
    pub fn refit(self, output: [u16; 2]) -> Option<[u16; 2]> {
        use lumo_line::graphics::{HEIGHT, WIDTH};
        let [old_w, old_h] = output.map(u32::from);
        let [w, h] = self.next.map(u32::from);
        if self.previous != Some(output) || old_w * h == old_h * w {
            return None;
        }
        let fit = if w * HEIGHT > h * WIDTH {
            [WIDTH, (WIDTH * h + w / 2) / w]
        } else {
            [(HEIGHT * w + h / 2) / h, HEIGHT]
        }
        .map(|n| n as u16);
        fit.iter().all(|n| SIDE.contains(n)).then_some(fit)
    }
}

enum Framing {
    Annex(AnnexB),
    Vp9([u16; 2], Box<vp9::Kept>),
}

pub(super) struct Video {
    pub code: Code,
    framing: Framing,
    shape: Option<[u16; 2]>,
    // Latest two presentation times in display order. File order
    // is insufficient when the last pictures are B frames.
    pub(super) newest: Option<i64>,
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

fn admission(
    code: Code,
    data: &[u8],
    previous: Option<[u16; 2]>,
    at: i64,
) -> Result<Option<[u16; 2]>> {
    let limit = |next| Error::new(ErrorKind::Unsupported, DecoderLimit { previous, next, at });
    let mut size = None;
    match code {
        Code::H264 => {
            for set in h264::headers(data) {
                let set = set.ok_or_else(unsupported)?;
                let display = shape(set.visible, set.pixel)?;
                if !set.fits() {
                    return Err(limit(display));
                }
                size.get_or_insert(display);
            }
        }
        Code::Hevc => {
            for set in hevc::headers(data) {
                let set = set.ok_or_else(unsupported)?;
                let depth = set.depth.ok_or_else(unsupported)?;
                let display = shape(set.visible, set.pixel)?;
                let [w, h] = set.coded;
                let coded = [
                    u16::try_from(w).map_err(|_| limit(display))?,
                    u16::try_from(h).map_err(|_| limit(display))?,
                ];
                // Base asks the same two questions. Some encoders fill 2160 rows up to 2176.
                let fits = code.holds(coded) && code.rate(set.visible).is_some();
                if !fits || !matches!(depth, [8, 8] | [10, 10]) {
                    return Err(limit(display));
                }
                size.get_or_insert(display);
            }
        }
        _ => return Err(unsupported()),
    }
    Ok(size)
}

impl Video {
    pub fn new(track: &Track, file: bool) -> Result<Self> {
        let Format::Video(code, size) = track.format else {
            return Err(bad());
        };
        let framing = match code {
            Code::Vp9 => Framing::Vp9(size, Box::default()),
            _ => Framing::Annex(AnnexB::open(code, &track.private).ok_or_else(unsupported)?),
        };
        let step = track
            .duration
            .map(|ns| (ns / 1000) as i64)
            .filter(|us| (1000..=1_000_000).contains(us));
        Ok(Self {
            code,
            framing,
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
        packet: Packet,
    ) -> Result<Option<(Option<Message>, Message)>> {
        let first = !self.started();
        if first && !packet.key {
            return Ok(None);
        }
        let pts = packet.pts / 1000;
        let (bytes, new) = match &mut self.framing {
            Framing::Vp9(size, kept) => {
                // Keep a single coded size. An unsupported dependency, a changed
                // profile or an unexpected size needs the same server fallback as AVC.
                let limit = |next| {
                    Error::new(
                        ErrorKind::Unsupported,
                        DecoderLimit {
                            previous: self.shape,
                            next,
                            at: pts,
                        },
                    )
                };
                let actual = kept.check_block(packet.bytes()).map_err(|e| {
                    if e.kind() == ErrorKind::Unsupported {
                        limit(*size)
                    } else {
                        e
                    }
                })?;
                if actual != *size {
                    return Err(limit(actual));
                }
                (packet.into_bytes(), Some(actual))
            }
            Framing::Annex(annex) => {
                let ([sets, frame], vision) = annex
                    .recorded_video(packet.bytes(), first)
                    .ok_or_else(unsupported)?;
                if vision {
                    // Check before a missing sequence or excessive size could
                    // send a mislabeled picture down the server conversion path.
                    return Err(Error::new(ErrorKind::InvalidData, super::NeedsVision));
                }
                let bytes = if sets.is_empty() {
                    frame.into_owned()
                } else {
                    let mut data = Vec::with_capacity(sets.len() + frame.len());
                    data.extend_from_slice(&sets);
                    data.extend_from_slice(&frame);
                    data
                };
                let new = admission(self.code, &bytes, self.shape, pts)?;
                (bytes, new)
            }
        };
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
        let bad_header = admission(Code::H264, &[0, 0, 1, 103, 0, 0, 1, 101], None, 0).unwrap_err();
        assert!(!bad_header.get_ref().is_some_and(|e| e.is::<DecoderLimit>()));
    }

    #[test]
    fn rows_that_only_fill_the_last_blocks_do_not_make_a_picture_too_high() {
        // Main 10 from x265 with `min-cu-size=32`, 3840x2160 coded as 3840x2176.
        const UHD: [u8; 45] = [
            66, 1, 1, 2, 32, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 150, 160, 1, 224, 32, 2, 32,
            124, 75, 101, 149, 149, 169, 48, 188, 5, 160, 32, 0, 0, 3, 0, 32, 0, 0, 3, 3, 1,
        ];
        // The same with 4096 columns, which the decoder does not have.
        const WIDER: [u8; 46] = [
            66, 1, 1, 2, 32, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 150, 160, 0, 128, 8, 0, 136, 31,
            18, 217, 101, 101, 106, 76, 47, 1, 104, 8, 0, 0, 3, 0, 8, 0, 0, 3, 0, 192, 64,
        ];
        let read = |set: &[u8]| {
            // The set, and then a slice of a key picture.
            let data = [&[0, 0, 0, 1], set, &[0, 0, 0, 1, 38, 1, 175]].concat();
            let coded = hevc::headers(&data).next().unwrap().unwrap().coded;
            (coded, admission(Code::Hevc, &data, None, 0))
        };
        let (coded, size) = read(&UHD);
        assert_eq!((coded, size.unwrap()), ([3840, 2176], Some([3840, 2160])));
        let (coded, refused) = read(&WIDER);
        assert_eq!(coded, [4096, 2176]);
        assert!(refused.unwrap_err().get_ref().unwrap().is::<DecoderLimit>());
    }

    #[test]
    fn an_unannounced_profile_five_picture_cannot_reach_the_decoder() {
        let mut private = vec![0; 23];
        private[0] = 1;
        private[21] = 3;
        let format = Format::Video(Code::Hevc, [1920, 1080]);
        let track = Track {
            number: 1,
            format,
            private,
            duration: None,
            delay: 0,
        };
        let mut video = Video::new(&track, true).unwrap();
        video.shape = Some([1920, 1080]);
        // One slice followed by metadata, in a track with four-byte lengths.
        let picture = |sort| {
            Packet::whole(
                format,
                2_500_000_000,
                false,
                vec![
                    0, 0, 0, 3, 2, 1, 4, 0, 0, 0, 7, 124, 1, 0x19, 8, 9, sort, 128,
                ],
            )
        };
        assert!(video.picture(1, picture(8)).unwrap().is_some());
        let failed = video.picture(1, picture(0)).expect_err("profile 5 escaped");
        assert_eq!(failed.kind(), ErrorKind::InvalidData);
        assert_eq!(
            crate::feed::reason(&failed, "unreadable"),
            crate::feed::VISION
        );
        let mut opening = picture(0);
        opening.key = true;
        let failed = Video::new(&track, true)
            .unwrap()
            .picture(1, opening)
            .unwrap_err();
        assert!(failed.get_ref().unwrap().is::<crate::feed::NeedsVision>());
    }

    #[test]
    fn vp9_checks_each_block_and_starts_over_on_seek() {
        use vp9::samples::{key, later};
        let size = [416, 240];
        let track = Track {
            number: 1,
            format: Format::Video(Code::Vp9, size),
            private: Vec::new(),
            duration: Some(41_666_667),
            delay: 0,
        };
        let mut video = Video::new(&track, true).unwrap();
        let block = |is_key, bytes| Packet::whole(track.format, 250_000_000, is_key, bytes);
        let first = key(size);
        let (change, msg) = video
            .picture(9, block(true, first.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(change.unwrap().shape(), Some(size));
        assert_eq!(msg.data, first);
        let after = later(true, 20);
        video
            .picture(9, block(false, after.clone()))
            .unwrap()
            .unwrap();
        for changed in [key([480, 240]), vec![0x92], vec![0x88]] {
            let error = video.picture(9, block(true, changed)).unwrap_err();
            let limit = error
                .get_ref()
                .unwrap()
                .downcast_ref::<DecoderLimit>()
                .unwrap();
            assert_eq!(limit.at, 250_000);
        }
        let mut seek = Video::new(&track, true).unwrap();
        assert!(
            seek.picture(10, block(false, after.clone()))
                .unwrap()
                .is_none()
        );
        assert!(seek.picture(10, block(true, after)).is_err());
        let err = seek.picture(10, block(true, vec![0x82])).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert!(seek.picture(10, block(true, first)).unwrap().is_some());
    }

    #[test]
    fn natural_size_never_wraps() {
        assert_eq!(shape([1440, 1080], Some((4, 3))).unwrap(), [1920, 1080]);
        assert_eq!(shape([3840, 2160], Some((2, 1))).unwrap(), [4096, 1152]);
        assert!(shape([100, 100], Some((1, 1000))).is_err());
        assert!(shape([100, 100], Some((0, 0))).is_err());
    }
}
