// SPDX-License-Identifier: GPL-2.0-or-later
//! Home videos from a server or a removable volume use the same
//! container checks. There is no server conversion on either path.
use crate::library::{Data, File, Item, Picture, Range, Result, Title};
use crate::matroska::{self, Format, HomeSound};
use crate::mp4::{Brand, Movie, Step};
use std::io::{self, BufReader, ErrorKind, Read};
use std::time::Duration;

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
    ) -> io::Result<Option<(Format, bool, Duration)>> {
        match self {
            Self::Mp4(brand) => Movie::preview(file, length, brand, step),
            Self::Matroska => {
                let (movie, only_picture) = matroska::Movie::home(file, HomeSound::Preview)?;
                // The Matroska reader does not know the end or validate cues at preview.
                Ok(Some((
                    movie.tracks.video.format,
                    only_picture,
                    Duration::ZERO,
                )))
            }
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

pub(crate) fn title(
    item: Item,
    format: Format,
    only_picture: bool,
    unfit: &'static str,
) -> Result<Title> {
    let Format::Video(_, [width, height]) = format else {
        return Err(unfit);
    };
    Ok(Title {
        only_picture,
        about: item.note.clone().unwrap_or_default(),
        item,
        picture: Picture {
            width: width.into(),
            height: height.into(),
            // The copies are. Nothing here says it of an original.
            range: Range::Sdr,
            is_original: true,
        },
        tracks: Vec::new(),
        parts: Vec::new(),
        next: None,
        marks: Vec::new(),
        skips: Vec::new(),
    })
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
