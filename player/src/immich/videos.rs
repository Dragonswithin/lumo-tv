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
use crate::library::{Data, Kind, Picture, Range, Title, Wish};
use crate::matroska::Format;
use crate::mp4::Movie;

pub(super) const TURNED: &str = "This TV cannot turn videos. Set Immich to transcode all of them.";
pub(crate) const UNFIT: &str = "This TV cannot play the form in which the server has this video.";

impl Active {
    fn movie(&self, id: &str, until: Instant, video_only: bool) -> Result<Movie> {
        let path = format!("/api/assets/{id}/video/playback");
        let file = self.client.file(&path, until).map_err(error)?;
        let movie = file.index(until, |file, length| {
            if video_only {
                Movie::direct(Box::new(file), length, None)
            } else {
                Movie::first_sound(Box::new(file), length)
            }
        });
        match movie {
            Ok(Some(movie)) => Ok(movie),
            Ok(None) => Err(TURNED),
            Err(e) => Err(match e.kind() {
                // Another container has nothing that looks like an index.
                ErrorKind::Unsupported | ErrorKind::InvalidInput | ErrorKind::InvalidData
                    if Denial::of(&e).is_none() =>
                {
                    UNFIT
                }
                _ => error(e),
            }),
        }
    }

    fn title(&self, name: &str, until: Instant) -> Result<Title> {
        let Some(Name::Video(id)) = Name::read(name) else {
            return Err(GONE);
        };
        let item = taken(&self.ask(&format!("/assets/{id}"), until)?);
        let item = item.filter(|item| item.kind == Kind::Video).ok_or(GONE)?;
        let Format::Video(_, [width, height]) = self.movie(id, until, false)?.tracks.video.format
        else {
            return Err(UNFIT);
        };
        Ok(Title {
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
            Some(Name::Video(id)) => Ok(Data::Mp4(Box::new(active.movie(
                id,
                until,
                wish.video_only,
            )?))),
            _ => Err(GONE),
        })
    }
}
