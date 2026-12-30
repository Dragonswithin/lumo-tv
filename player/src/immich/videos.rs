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
use crate::library::{Data, File, Kind, Title, VideoInfo, Wish};
use crate::mp4::{Brand, Step};
use crate::video::{self, Container};

pub(super) const TURNED: &str = "This video needs a rotated copy from Immich to play upright.";
pub(crate) const UNFIT: &str = "This TV cannot play the form in which the server has this video.";

fn explanation(step: Step) -> &'static str {
    match step {
        Step::AvcHeight => "This H.264 video is too tall. Use a copy no taller than 1088 pixels.",
        Step::AvcWidth => "This H.264 video is too wide. Use a copy no wider than 1920 pixels.",
        Step::HevcSize => "This HEVC video is too large. Use a smaller copy from Immich.",
        Step::Ending => "The video ends before its index or picture data is complete.",
        Step::Pieces => "This TV needs a copy with the video data in one piece.",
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
            let (reader, file) = video::identify(file)?;
            kind = reader;
            parse(kind, file, length, &mut step)
        });
        match movie {
            Ok(Some(movie)) => Ok(movie),
            Ok(None) => {
                eprintln!("video check: Rotation Required");
                Err(TURNED)
            }
            Err(e) => {
                let which = match kind {
                    Container::Mp4(Brand::Iso) => format!("{step:?}"),
                    Container::Mp4(Brand::QuickTime) => format!("QuickTime {step:?}"),
                    _ => format!("{kind:?}"),
                };
                failed(&which, &e);
                Err(match e.kind() {
                    ErrorKind::Unsupported | ErrorKind::InvalidInput | ErrorKind::InvalidData
                        if Denial::of(&e).is_none() =>
                    {
                        match kind {
                            Container::Avi => "This TV needs an MP4 copy of this AVI video.",
                            Container::Mp4(Brand::QuickTime) if explanation(step) == UNFIT => {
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
        let (format, only_picture, _) = self.movie(id, until, Container::preview)?;
        video::title(item, format, only_picture, UNFIT)
    }
}

impl Immich {
    pub(crate) fn video_info(&mut self, list: &str, offset: usize) -> Result<VideoInfo> {
        if !matches!(list, "pm-videos" | "pm-short") {
            return Err(GONE);
        }
        self.with(|active, until| {
            // Use the same list and ordering as the TV. Share a single time
            // limit between selecting the entry and inspecting its headers.
            let items = active.list(list, None, until)?;
            let item = items.get(offset).ok_or(GONE)?;
            let Some(Name::Video(id)) = Name::read(&item.id) else {
                return Err(GONE);
            };
            active.movie(id, until, |kind, file, length, _| {
                let Container::Mp4(brand) = kind else {
                    return Err(ErrorKind::Unsupported.into());
                };
                crate::mp4::Movie::video_info(file, length, brand).map(Some)
            })
        })
    }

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

#[test]
fn the_reason_fits_the_title_page() {
    for reason in [
        Step::Ending,
        Step::Pieces,
        Step::Rate,
        Step::AvcWidth,
        Step::AvcHeight,
        Step::HevcSize,
    ] {
        assert!(explanation(reason).len() <= 80);
        assert_ne!(explanation(reason), UNFIT);
    }
}
