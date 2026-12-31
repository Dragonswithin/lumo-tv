// SPDX-License-Identifier: GPL-2.0-or-later
//! Player's Matroska reader. RFC 9559 sections 5, 10 and 11.
//! Reads a file with byte ranges or a running stream without seeking.
//! At most one block and its laces await delivery. Attachments, chapters,
//! tags and tracks not chosen for this film do not enter the media path.
mod block;
mod ebml;
#[cfg(test)]
mod tests;
mod tracks;
use crate::library::{Data, File};
use crate::mp4::Step;
use crate::video::Preview;
pub use block::Packet;
use ebml::{Element, Fields, Reader, child, integer, real};
use lumo_line::cast::media::PICTURE;
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result};
use std::time::Duration;
pub use tracks::{Format, Track, Tracks};
use tracks::{Refused, Selection};

const SEGMENT: u32 = 0x18538067;
const INFO: u32 = 0x1549a966;
const TRACKS: u32 = 0x1654ae6b;
const SEEK_HEAD: u32 = 0x114d9b74;
const CLUSTER: u32 = 0x1f43b675;
const CUES: u32 = 0x1c53bb6b;
const MAX_INDEX: usize = 4 * 1024 * 1024;
/// Longer than any film. More is a mistake in the file.
const LONGEST: Duration = Duration::from_secs(48 * 3600);

fn bad() -> Error {
    ErrorKind::InvalidData.into()
}
fn unsupported() -> Error {
    ErrorKind::Unsupported.into()
}

struct Cluster {
    end: Option<u64>,
    time: Option<u64>,
}

pub struct Movie {
    input: Reader,
    segment: u64,
    end: Option<u64>,
    scale: u64,
    base: i64,
    first: u64,
    cues: Option<u64>,
    index: Vec<(u64, u64)>,
    /// What the head of the file says. A running stream does not know it.
    length: Option<Duration>,
    pub tracks: Tracks,
    cluster: Option<Cluster>,
    queued: VecDeque<Packet>,
}

fn cue_position(data: &[u8]) -> Result<Option<u64>> {
    for entry in Fields::read(data)?.all(0x4dbb) {
        let f = Fields::read(entry)?;
        if f.number(0x53ab)? == u64::from(CUES) {
            return Ok(Some(f.number(0x53ac)?));
        }
    }
    Ok(None)
}

fn index(mut data: &[u8], track: u64) -> Result<Vec<(u64, u64)>> {
    let mut found = Vec::new();
    while let Some((tag, contents)) = child(&mut data)? {
        if tag != 0xbb {
            continue;
        }
        let point = Fields::read(contents)?;
        for places in point.all(0xb7) {
            let place = Fields::read(places)?;
            if place.number(0xf7)? != track {
                continue;
            }
            let time = point.number(0xb3)?;
            if found.len() == 100_000 || found.last().is_some_and(|&(last, _)| time < last) {
                return Err(bad());
            }
            found.push((time, place.number(0xf1)?));
            break;
        }
    }
    Ok(found)
}

/// A drive or Immich offers a file with no track listing. The title
/// check distinguishes unsupported sound from a film with no sound.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HomeSound {
    Preview,
    First,
    None,
}

impl Movie {
    pub(crate) fn home(file: Box<dyn File>, sound: HomeSound) -> Result<(Self, bool)> {
        Self::read(Selection::Home(sound), 0, ebml::Input::File(file))
    }

    /// The same look at the headers as before Play. A length means that jumps have an index, so
    /// that one is read here, too. Without it the film still plays from its start.
    pub(crate) fn preview(file: Box<dyn File>, step: &mut Step) -> Result<Preview> {
        let (mut movie, only_picture) = Self::home(file, HomeSound::Preview).inspect_err(|e| {
            if let Some(Refused(why)) = e.get_ref().and_then(|e| e.downcast_ref()) {
                *step = *why;
            }
        })?;
        let has_index = movie.read_index().is_ok() && !movie.index.is_empty();
        let length = movie.length.filter(|_| has_index).unwrap_or_default();
        Preview::of(&movie.tracks.video, only_picture, length)
    }

    pub fn open(data: Data) -> Result<Self> {
        let (selection, base, input) = match data {
            Data::File { file, sound } => (Selection::File(sound), 0, ebml::Input::File(file)),
            Data::Stream { stream, zero, .. } => (
                Selection::Stream,
                i64::try_from(zero.as_nanos()).map_err(|_| bad())?,
                ebml::Input::Stream(stream),
            ),
            Data::Mp4(_) | Data::Matroska(_) => return Err(unsupported()),
        };
        Self::read(selection, base, input).map(|(movie, _)| movie)
    }

    fn read(selection: Selection, base: i64, input: ebml::Input) -> Result<(Self, bool)> {
        let mut input = Reader::new(input);
        let head = input
            .head(None)?
            .filter(|e| e.tag == 0x1a45dfa3)
            .ok_or_else(bad)?;
        let header = input.take(head, 4096)?;
        let doc = Fields::read(&header)?;
        let webm = match doc.need(0x4282)? {
            b"matroska" => false,
            b"webm" => true,
            _ => return Err(unsupported()),
        };
        if doc.optional(0x4285)?.is_some_and(|v| v > 4) {
            return Err(unsupported());
        }
        let segment = input
            .head(None)?
            .filter(|e| e.tag == SEGMENT)
            .ok_or_else(bad)?;
        let start = input.at;
        let mut tracks = None;
        let mut scale = 1_000_000;
        let mut length = None;
        let mut cues = None;
        for _ in 0..1024 {
            let field = input.head(segment.end)?.ok_or_else(bad)?;
            match field.tag {
                SEEK_HEAD => {
                    let data = input.take(field, 256 * 1024)?;
                    if let Some(position) = cue_position(&data)? {
                        cues = Some(start.checked_add(position).ok_or_else(bad)?);
                    }
                }
                INFO => {
                    let data = input.take(field, 256 * 1024)?;
                    let info = Fields::read(&data)?;
                    scale = info.optional(0x2ad7b1)?.unwrap_or(1_000_000);
                    if !(1..=1_000_000_000).contains(&scale) {
                        return Err(bad());
                    }
                    length = info
                        .get(0x4489)
                        .and_then(|ticks| real(ticks).ok())
                        .map(|ticks| ticks * scale as f64 / 1e9)
                        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
                        .filter(|length| !length.is_zero() && *length < LONGEST);
                }
                TRACKS => {
                    if tracks.is_some() {
                        return Err(bad());
                    }
                    let data = input.take(field, 1024 * 1024)?;
                    let (found, only_picture) = Tracks::read(&data, selection)?;
                    if webm
                        && !matches!(
                            found.video.format,
                            Format::Video(lumo_line::cast::video::Code::Vp9, _)
                        )
                    {
                        return Err(unsupported());
                    }
                    tracks = Some((found, only_picture));
                }
                CUES => {
                    cues = Some(field.start);
                    input.skip(field)?;
                }
                CLUSTER => {
                    let (tracks, only_picture) = tracks.ok_or_else(bad)?;
                    let movie = Self {
                        input,
                        segment: start,
                        end: segment.end,
                        scale,
                        base,
                        first: field.start,
                        cues,
                        index: Vec::new(),
                        length,
                        tracks,
                        cluster: Some(Cluster {
                            end: field.end,
                            time: None,
                        }),
                        queued: VecDeque::new(),
                    };
                    return Ok((movie, only_picture));
                }
                _ => input.skip(field)?,
            }
        }
        Err(bad())
    }

    pub fn can_seek(&self) -> bool {
        self.input.random()
    }

    /// Once, and only for a jump. It leaves the file at the end of the index.
    fn read_index(&mut self) -> Result<()> {
        let Some(at) = self.cues.take() else {
            return Ok(());
        };
        if at < self.segment || self.end.is_some_and(|end| at >= end) {
            return Err(bad());
        }
        self.input.jump(at)?;
        let field = self
            .input
            .head(self.end)?
            .filter(|f| f.tag == CUES)
            .ok_or_else(bad)?;
        let data = self.input.take(field, MAX_INDEX)?;
        self.index = index(&data, self.tracks.video.number)?;
        Ok(())
    }

    /// Start at the cluster containing the preceding keyframe. The
    /// decoder needs the intervening frames. Display waits for 'to'.
    pub fn seek(&mut self, to: Duration) -> Result<()> {
        if !self.input.random() {
            return Err(unsupported());
        }
        if !to.is_zero() {
            self.read_index()?;
        }
        let until = to.as_nanos() / u128::from(self.scale);
        let entries = self
            .index
            .partition_point(|(tick, _)| u128::from(*tick) <= until);
        let offset = match entries {
            0 if self.index.is_empty() && to > Duration::from_secs(10) => return Err(unsupported()),
            0 => self.first,
            n => self
                .segment
                .checked_add(self.index[n - 1].1)
                .ok_or_else(bad)?,
        };
        if offset < self.first || self.end.is_some_and(|end| offset >= end) {
            return Err(bad());
        }
        self.input.jump(offset)?;
        let field = self
            .input
            .head(self.end)?
            .filter(|e| e.tag == CLUSTER)
            .ok_or_else(bad)?;
        self.cluster = Some(Cluster {
            end: field.end,
            time: None,
        });
        self.queued.clear();
        Ok(())
    }

    fn top(&mut self, element: Element) -> Result<()> {
        self.cluster = None;
        match element.tag {
            CLUSTER => {
                self.cluster = Some(Cluster {
                    end: element.end,
                    time: None,
                })
            }
            TRACKS | INFO | SEGMENT => return Err(unsupported()),
            _ => self.input.skip(element)?,
        }
        Ok(())
    }

    pub fn packet(&mut self) -> Result<Option<Packet>> {
        if let Some(next) = self.queued.pop_front() {
            return Ok(Some(next));
        }
        for _ in 0..8192 {
            let outer = self.cluster.as_ref().and_then(|c| c.end);
            if outer == Some(self.input.at) {
                self.cluster = None;
                continue;
            }
            let Some(field) = self.input.head(outer.or(self.end))? else {
                return Ok(None);
            };
            let Some(group) = self.cluster.as_mut() else {
                self.top(field)?;
                continue;
            };
            match field.tag {
                0xe7 => {
                    if group.time.is_some() {
                        return Err(bad());
                    }
                    let bytes = self.input.take(field, 8)?;
                    group.time = Some(integer(&bytes)?);
                }
                0xa0 | 0xa3 => {
                    let clock = block::Clock {
                        base: self.base,
                        scale: self.scale,
                        cluster: group.time.ok_or_else(bad)?,
                    };
                    let bytes = self.input.take(field, PICTURE + 4096)?;
                    self.tracks
                        .packets(bytes, field.tag == 0xa0, clock, &mut self.queued)?;
                    if let Some(next) = self.queued.pop_front() {
                        return Ok(Some(next));
                    }
                }
                CLUSTER | TRACKS | INFO | SEGMENT | CUES | SEEK_HEAD | 0x1941a469 | 0x1043a770
                | 0x1254c367 => {
                    if outer.is_some() {
                        return Err(bad());
                    }
                    self.top(field)?;
                }
                _ => self.input.skip(field)?,
            }
        }
        Err(bad())
    }
}
