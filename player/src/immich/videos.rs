// SPDX-License-Identifier: GPL-2.0-or-later
//! The videos of a photo server, one file each.
//!
//! Immich makes a copy of a video that a browser could not play, and it sends that one or else the
//! original. It does not say which, and what it knows about a video is always about the original. So
//! `title` already opens the file. It tells the size of what the TV gets, and refuses a video that
//! cannot play before somebody presses Play.
//!
//! A phone that somebody holds upright writes the pictures lying on their side, with a note to turn them.
//! The TV cannot do that. Immich does it in every copy, but it makes none if the form of the original
//! is good enough for a browser.
//!
//! The server does not remember where somebody has stopped, and it converts nothing on demand. Its live
//! conversion is a trial that is off in a new server, so nothing here uses it.
use super::catalog::taken;
use super::names::Name;
use super::*;
use crate::library::{Data, File, Kind, Picture, Range, Title, Wish};
use crate::matroska::{self, Format, HomeSound};
use crate::mp4::{Movie, Step};
use std::io::{BufReader, Read};

pub(super) const TURNED: &str = "This video needs a rotated copy from Immich to play upright.";
pub(crate) const UNFIT: &str = "This TV cannot play the form in which the server has this video.";

/// Look at the returned bytes. The name and MIME type in the catalog
/// describe the original, which can be a completely different container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Container {
    #[default]
    Unknown,
    Mp4,
    Matroska,
    QuickTime,
    Avi,
}

impl Container {
    fn read(data: &[u8; 12]) -> Self {
        match (&data[..4], &data[4..8], &data[8..]) {
            (b"\x1a\x45\xdf\xa3", _, _) => Self::Matroska,
            (b"RIFF", _, b"AVI ") => Self::Avi,
            (_, b"ftyp", b"qt  ") => Self::QuickTime,
            (_, b"ftyp", _) => Self::Mp4,
            _ => Self::Unknown,
        }
    }

    fn preview(
        self,
        file: Box<dyn File>,
        length: u64,
        step: &mut Step,
    ) -> io::Result<Option<(Format, bool)>> {
        match self {
            Self::Mp4 => Movie::preview(file, length, step),
            Self::Matroska => {
                let (movie, only_picture) = matroska::Movie::home(file, HomeSound::Preview)?;
                Ok(Some((movie.tracks.video.format, only_picture)))
            }
            _ => Err(ErrorKind::Unsupported.into()),
        }
    }

    fn play(self, file: Box<dyn File>, length: u64, video_only: bool) -> io::Result<Option<Data>> {
        match self {
            Self::Mp4 => {
                let movie = if video_only {
                    Movie::direct(file, length, None)?
                } else {
                    Movie::first_sound(file, length)?
                };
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

fn explanation(step: Step) -> &'static str {
    match step {
        Step::AvcHeight => "This H.264 video is too tall. Use a copy no taller than 1088 pixels.",
        Step::AvcWidth => "This H.264 video is too wide. Use a copy no wider than 1920 pixels.",
        Step::HevcSize => "This HEVC video is too large. Use a smaller copy from Immich.",
        Step::Rate => "This video is too fast for the TV. Use a copy with a lower frame rate.",
        _ => UNFIT,
    }
}

/// One fixed label per step. No request, filename, response text or
/// movie metadata is written into the TV log.
fn failed(stage: &str, e: &io::Error) {
    let reason = match Denial::of(e) {
        Some(d) => format!("{d:?}"),
        None => format!("{:?}", e.kind()),
    };
    eprintln!("video check: {stage} {reason}");
}

impl Active {
    /// Both the title and Play check the file Immich actually serves.
    /// Looking at a title never sends packets or saves a file reference.
    fn movie<T>(
        &self,
        id: &str,
        until: Instant,
        parse: impl FnOnce(Container, Box<dyn File>, u64, &mut Step) -> io::Result<Option<T>>,
    ) -> Result<T> {
        let path = format!("/api/assets/{id}/video/playback");
        let file = self.client.file(&path, until).map_err(|e| {
            failed("Request", &e);
            error(e)
        })?;
        let mut step = Step::Container;
        let mut kind = Container::Unknown;
        let movie = file.index(until, |file, length| {
            // Keep the prefix in the read buffer so the ordinary open
            // still uses the first range request. A split across shorter
            // reads can safely seek on the same checked file.
            let mut file = BufReader::with_capacity(256, file);
            let mut header = [0; 12];
            file.read_exact(&mut header)?;
            kind = Container::read(&header);
            file.seek_relative(-(header.len() as i64))?;
            parse(kind, Box::new(file), length, &mut step)
        });
        match movie {
            Ok(Some(movie)) => Ok(movie),
            Ok(None) => {
                eprintln!("video check: Rotation Required");
                Err(TURNED)
            }
            Err(e) => {
                let which = match kind {
                    Container::Mp4 => format!("{step:?}"),
                    _ => format!("{kind:?}"),
                };
                failed(&which, &e);
                Err(match e.kind() {
                    ErrorKind::Unsupported | ErrorKind::InvalidInput | ErrorKind::InvalidData
                        if Denial::of(&e).is_none() =>
                    {
                        match kind {
                            Container::Avi => "This TV needs an MP4 copy of this AVI video.",
                            Container::QuickTime => {
                                "This TV needs an MP4 copy of this QuickTime video."
                            }
                            _ => explanation(step),
                        }
                    }
                    _ => error(e),
                })
            }
        }
    }

    fn title(&self, name: &str, until: Instant) -> Result<Title> {
        let Some(Name::Video(id)) = Name::read(name) else {
            return Err(GONE);
        };
        let path = format!("/api/assets/{id}");
        let asset = self.client.read(&path, until).map_err(|e| {
            failed("Details", &e);
            error(e)
        })?;
        let item = taken(&asset)
            .filter(|item| item.kind == Kind::Video && item.id == name)
            .ok_or_else(|| {
                eprintln!("video check: Details Unavailable");
                GONE
            })?;
        let (format, only_picture) = self.movie(id, until, Container::preview)?;
        let Format::Video(_, [width, height]) = format else {
            return Err(UNFIT);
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
}

impl Immich {
    pub fn title(&mut self, name: &str) -> Result<Title> {
        self.with(|active, until| active.title(name, until))
    }

    pub fn open(&mut self, wish: &Wish) -> Result<Data> {
        self.with(|active, until| match Name::read(&wish.id) {
            Some(Name::Video(id)) => active.movie(id, until, |kind, file, length, step| {
                *step = Step::Playback;
                kind.play(file, length, wish.video_only)
            }),
            _ => Err(GONE),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bytes_choose_the_reader_even_if_the_name_or_mime_type_is_wrong() {
        for (header, expected) in [
            (*b"\x00\x00\x00\x20ftypisom", Container::Mp4),
            (*b"\x00\x00\x00\x20ftypqt  ", Container::QuickTime),
            (*b"\x1a\x45\xdf\xa3abcdefgh", Container::Matroska),
            (*b"RIFF\x20\x00\x00\x00AVI ", Container::Avi),
            (*b"abcdefghijkl", Container::Unknown),
        ] {
            assert_eq!(Container::read(&header), expected);
        }
        for reason in [Step::Rate, Step::AvcWidth, Step::AvcHeight, Step::HevcSize] {
            assert!(explanation(reason).len() <= 80);
            assert_ne!(explanation(reason), UNFIT);
        }
    }
}
