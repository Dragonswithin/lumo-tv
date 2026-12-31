// SPDX-License-Identifier: GPL-2.0-or-later
//! Home videos from a server or a removable volume use the same
//! container checks. There is no server conversion on either path.
use crate::library::{Data, File, Item, Picture, Range, Title};
use crate::matroska::{self, Format, HomeSound, Track};
use crate::mp4::{Brand, Movie, Step};
use lumo_line::cast::video::{Code, annex::AnnexB, hevc};
use std::io::{self, BufReader, ErrorKind, Read};
use std::time::Duration;

/// Nobody converts these files. So the title page names the way out, within its 80 letters.
pub(crate) const AVC_SIZE: &str =
    "This TV plays H.264 only up to 1920 x 1088. Use an HEVC copy for 4K.";

/// What the headers of a file tell before somebody presses Play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Preview {
    size: [u16; 2],
    range: Range,
    /// The TV has no decoder for any of its sound.
    pub only_picture: bool,
    /// Zero if it is unknown or if the file has no index for jumps.
    pub length: Duration,
}

impl Preview {
    pub fn of(track: &Track, only_picture: bool, length: Duration) -> io::Result<Self> {
        let Format::Video(_, size) = track.format else {
            return Err(ErrorKind::InvalidData.into());
        };
        Ok(Self {
            size,
            range: range(track),
            only_picture,
            length,
        })
    }
}

/// The decoder of the TV takes the colours from the sequence header, whatever the container says.
fn range(track: &Track) -> Range {
    if !matches!(track.format, Format::Video(Code::Hevc, _)) {
        return Range::Sdr;
    }
    let framing = AnnexB::open(Code::Hevc, &track.private);
    let curve = framing.and_then(|f| hevc::headers(f.parameter_sets()).flatten().next()?.transfer);
    match curve {
        Some(16) => Range::Hdr10,
        Some(18) => Range::Hlg,
        _ => Range::Sdr,
    }
}

/// Look at the returned bytes. The name and MIME type in the catalog
/// describe the original, which can be a completely different container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Container {
    #[default]
    Unknown,
    Mp4(Brand),
    Matroska,
    Avi,
}

impl Container {
    fn read(data: &[u8; 12]) -> Self {
        match (&data[..4], &data[4..8], &data[8..]) {
            (b"\x1a\x45\xdf\xa3", _, _) => Self::Matroska,
            (b"RIFF", _, b"AVI ") => Self::Avi,
            (_, b"ftyp", b"qt  ") => Self::Mp4(Brand::QuickTime),
            (_, b"ftyp", _) => Self::Mp4(Brand::Iso),
            _ => Self::Unknown,
        }
    }

    pub(crate) fn preview(
        self,
        file: Box<dyn File>,
        length: u64,
        step: &mut Step,
    ) -> io::Result<Option<Preview>> {
        match self {
            Self::Mp4(brand) => Movie::preview(file, length, brand, step),
            Self::Matroska => matroska::Movie::preview(file, step).map(Some),
            _ => Err(ErrorKind::Unsupported.into()),
        }
    }

    pub(crate) fn play(
        self,
        file: Box<dyn File>,
        length: u64,
        video_only: bool,
    ) -> io::Result<Option<Data>> {
        match self {
            Self::Mp4(brand) => {
                let movie = Movie::home(file, length, brand, video_only)?;
                Ok(movie.map(|m| Data::Mp4(Box::new(m))))
            }
            Self::Matroska => {
                let sound = if video_only {
                    HomeSound::None
                } else {
                    HomeSound::First
                };
                let (movie, _) = matroska::Movie::home(file, sound)?;
                Ok(Some(Data::Matroska(Box::new(movie))))
            }
            _ => Err(ErrorKind::Unsupported.into()),
        }
    }
}

pub(crate) fn identify(file: impl File + 'static) -> io::Result<(Container, Box<dyn File>)> {
    // Keep the prefix in the read buffer so the ordinary open still
    // uses the first range request. Even split reads seek on this file.
    let mut file = BufReader::with_capacity(256, file);
    let mut header = [0; 12];
    file.read_exact(&mut header)?;
    file.seek_relative(-(header.len() as i64))?;
    Ok((Container::read(&header), Box::new(file)))
}

pub(crate) fn title(item: Item, file: &Preview) -> Title {
    let [width, height] = file.size.map(u32::from);
    Title {
        only_picture: file.only_picture,
        about: item.note.clone().unwrap_or_default(),
        item,
        picture: Picture {
            width,
            height,
            range: file.range,
            is_original: true,
        },
        tracks: Vec::new(),
        parts: Vec::new(),
        next: None,
        marks: Vec::new(),
        skips: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bytes_choose_the_reader_even_if_the_name_or_mime_type_is_wrong() {
        for (header, expected) in [
            (*b"\x00\x00\x00\x20ftypisom", Container::Mp4(Brand::Iso)),
            (
                *b"\x00\x00\x00\x20ftypqt  ",
                Container::Mp4(Brand::QuickTime),
            ),
            (*b"\x1a\x45\xdf\xa3abcdefgh", Container::Matroska),
            (*b"RIFF\x20\x00\x00\x00AVI ", Container::Avi),
            (*b"abcdefghijkl", Container::Unknown),
        ] {
            assert_eq!(Container::read(&header), expected);
        }
    }
}
