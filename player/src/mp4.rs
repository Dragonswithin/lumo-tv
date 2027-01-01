// SPDX-License-Identifier: GPL-2.0-or-later
//! A single clear ISO base media file. Preserve file order for range
//! reads and decode order within each track, reporting composition
//! times on the movie clock. Fragmented streams stay with the server.
//! Pictures that lie on their side stay so. `Movie::rotation` says how far
//! the TV has to turn them.
mod boxes;
mod description;
pub(crate) mod song;
mod table;
#[cfg(test)]
pub(crate) mod tests;
use crate::library::File;
use crate::matroska::{Format, Packet, Tracks};
use crate::video::Preview;
use boxes::{Boxes, Input};
use description::{Description, SECOND, has_decoder, is_sound, movie_scale, sound_choice};
use std::io::{Error, ErrorKind, Result};
use std::time::Duration;
use table::Index;

fn bad() -> Error {
    ErrorKind::InvalidData.into()
}
fn unsupported() -> Error {
    ErrorKind::Unsupported.into()
}
fn protected() -> Error {
    // Delivery distinguishes protected files from unsupported layouts.
    ErrorKind::InvalidInput.into()
}

pub struct Movie {
    pub tracks: Tracks,
    rotation: u16,
    input: Input,
    video: Index,
    sound: Option<Index>,
}

// Choose the next physical packet, including after seeking either
// track. No repeated HTTP jumps between interleaved sample tables.
fn next<'a>(video: &'a mut Index, sound: Option<&'a mut Index>) -> Option<(usize, &'a mut Index)> {
    let picture = video.position();
    if let Some(track) = sound
        && let Some(at) = track.position()
        && picture.is_none_or(|p| at < p)
    {
        return Some((1, track));
    }
    picture.map(|_| (0, video))
}

/// The file type identifies the sound description used by the writer.
/// Only a home video may opt into QuickTime. A server's direct MP4
/// request and a music file still require an ISO file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Brand {
    #[default]
    Iso,
    QuickTime,
}

/// Which track to hear, by its ordinal over all of them.
#[derive(Clone, Copy)]
enum Sound {
    Ordinal(Option<usize>),
    /// The server has not listed the tracks. The first one that the TV can
    /// decode, or none in a file without sound.
    First,
    /// The title of a home video can still offer the picture alone
    /// when no audio format has a decoder.
    Preview,
}

/// A fixed step is safe to report even with a private file or server.
/// Never keep the HTTP error, URL or any bytes of the movie in a report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Step {
    #[default]
    Container,
    /// The first box, which names the kind of the file.
    FileType,
    /// Its media are in several pieces.
    Pieces,
    /// The file ends before its index and its media are complete.
    Ending,
    Movie,
    Track,
    Rotation,
    Clock,
    References,
    VideoFormat,
    Geometry,
    AvcSize,
    HevcSize,
    /// The colours of the picture need Dolby Vision.
    Vision,
    Rate,
    SoundFormat,
    SoundCodec,
    Samples,
    Interleave,
    Playback,
}

#[derive(Default)]
struct Check {
    brand: Brand,
    step: Step,
    rotation: u16,
    only_picture: bool,
}

impl Movie {
    /// Base turns the pictures of the TV's decoder only for H.264.
    fn can_present(&self) -> bool {
        self.rotation == 0
            || matches!(
                self.tracks.video.format,
                Format::Video(lumo_line::cast::video::Code::H264, _)
            )
    }

    /// How far the pictures have to be turned clockwise, in degrees.
    pub(crate) fn rotation(&self) -> u16 {
        self.rotation
    }

    /// Read the coded size and timing of a clear home video even when
    /// its pictures cannot be admitted to the TV decoder. No packets.
    pub(crate) fn video_info(
        file: Box<dyn File>,
        length: u64,
        brand: Brand,
    ) -> Result<crate::library::VideoInfo> {
        // This also looks at the format of every sound track.
        let (data, _) =
            Input::new(file).index(length, brand, &mut Step::default(), &mut |_, _, _| false)?;
        let info = Boxes::read(&data)?;
        info.exclude(&[*b"mvex", *b"cmov"])?;
        description::video_info(&info, brand)
    }

    /// The caller has a fresh range starting at byte zero and its
    /// total file length. Select sound by internal stream ordinal.
    pub fn open(file: Box<dyn File>, length: u64, selected: Option<usize>) -> Result<Self> {
        Self::direct(file, length, selected)?.ok_or_else(unsupported)
    }

    /// None means an otherwise valid, turned track has no local display path.
    pub(crate) fn direct(
        file: Box<dyn File>,
        length: u64,
        selected: Option<usize>,
    ) -> Result<Option<Self>> {
        Self::upright(file, length, Brand::Iso, Sound::Ordinal(selected))
    }

    /// Use the first sound track when the viewer asks for sound.
    pub(crate) fn home(
        file: Box<dyn File>,
        length: u64,
        brand: Brand,
        video_only: bool,
    ) -> Result<Option<Self>> {
        let sound = if video_only {
            Sound::Ordinal(None)
        } else {
            Sound::First
        };
        Self::upright(file, length, brand, sound)
    }

    /// Read the same tables as Play. Report the end of the indexed
    /// pictures, not the duration of one frame or an unverified header.
    pub(crate) fn preview(
        file: Box<dyn File>,
        length: u64,
        brand: Brand,
        step: &mut Step,
    ) -> Result<Option<Preview>> {
        let mut check = Check {
            brand,
            ..Check::default()
        };
        let movie = Self::index(file, length, Sound::Preview, &mut check);
        *step = check.step;
        let movie = movie?;
        if !movie.can_present() {
            return Ok(None);
        }
        let end = Duration::from_micros(movie.video_end()?.max(0) as u64);
        Preview::of(&movie.tracks.video, check.only_picture, end).map(Some)
    }

    fn upright(
        file: Box<dyn File>,
        length: u64,
        brand: Brand,
        sound: Sound,
    ) -> Result<Option<Self>> {
        let mut check = Check {
            brand,
            ..Check::default()
        };
        match Self::index(file, length, sound, &mut check) {
            Ok(movie) if !movie.can_present() => Ok(None),
            // A second, unsupported feature cannot make packet copy
            // safe once a turn is known. Incomplete validation also
            // rules out a conversion request for this track.
            Err(e) if check.rotation != 0 && e.kind() == ErrorKind::Unsupported => Err(bad()),
            other => other.map(Some),
        }
    }

    fn index(file: Box<dyn File>, length: u64, wanted: Sound, check: &mut Check) -> Result<Self> {
        let mut input = Input::new(file);
        // Only the pictures and one sound track are played, and nothing below needs the tables of
        // another track. Of a file that nobody has listed, `sound_choice` takes the first sound with
        // a decoder, so no sound track behind that one counts.
        let mut unused = |number: usize, kind: &[u8; 4], before: &[u8]| {
            kind != b"vide"
                && match wanted {
                    Sound::Ordinal(selected) => selected != Some(number),
                    Sound::First | Sound::Preview => Boxes::read(before).is_ok_and(|movie| {
                        movie.all(b"trak").any(|t| {
                            is_sound(t).unwrap_or(false) && has_decoder(t).unwrap_or(false)
                        })
                    }),
                }
        };
        let (data, media) = input.index(length, check.brand, &mut check.step, &mut unused)?;
        check.step = Step::Movie;
        let info = Boxes::read(&data)?;
        info.exclude(&[*b"mvex", *b"cmov"])?;
        let scale = movie_scale(&info)?;
        let selected = match wanted {
            Sound::Ordinal(selected) => selected,
            Sound::First | Sound::Preview => {
                check.step = Step::Track;
                sound_choice(&info)?
            }
        };
        let mut video = None;
        let mut sound = None;
        for (i, track) in info.all(b"trak").enumerate() {
            let description = match Description::read(track, selected == Some(i), scale, check) {
                Ok(Some(d)) => d,
                Ok(None) => continue,
                // Only a refused sound format. A damaged index, a
                // protected entry, or a refusal about the picture still
                // rejects the title. Play must never drop sound silently.
                Err(e)
                    if matches!(wanted, Sound::Preview)
                        && selected == Some(i)
                        && check.step == Step::SoundCodec
                        && e.kind() == ErrorKind::Unsupported =>
                {
                    check.only_picture = true;
                    continue;
                }
                Err(e) => return Err(e),
            };
            check.step = Step::Samples;
            let target = match description.track.format {
                Format::Video(..) => &mut video,
                Format::Sound(_) => &mut sound,
            };
            if target.is_some() {
                return Err(unsupported());
            }
            *target = Some(Index::new(description, &mut check.step)?);
        }
        drop(data);
        check.step = Step::Track;
        let (picture, mut video) = video.ok_or_else(unsupported)?;
        let (audio, mut sound) = match sound {
            Some((a, s)) if picture.number != a.number => (Some(a), Some(s)),
            None if selected.is_none() || check.only_picture => (None, None),
            _ => return Err(unsupported()),
        };

        // Check every range and the interleave before issuing the
        // first decoder command. A track far ahead of the other
        // would fill the bounded queue before playback could start.
        check.step = Step::Interleave;
        let mut end = media.start;
        let mut through = [0i64; 2];
        let paired = sound.is_some();
        while let Some((which, index)) = next(&mut video, sound.as_mut()) {
            if index.position().is_none_or(|p| p < end) {
                return Err(bad());
            }
            let (at, time) = index.check()?;
            if at > media.end {
                return Err(bad());
            }
            end = at;
            through[which] = through[which].max(time);
            // Once every picture has been delivered, sound no longer
            // has to leave room for another picture in the input queue.
            if paired
                && !(which == 1 && video.position().is_none())
                && through[0].abs_diff(through[1]) > 2 * SECOND as u64
            {
                return Err(unsupported());
            }
        }
        video.reset()?;
        if let Some(s) = &mut sound {
            s.reset()?;
        }
        Ok(Self {
            tracks: Tracks {
                video: picture,
                sound: audio,
            },
            rotation: check.rotation,
            input,
            video,
            sound,
        })
    }

    /// End of the indexed picture track on the movie clock, in
    /// microseconds for the link to Base. Seeking keeps this timeline.
    pub(crate) fn video_end(&self) -> Result<i64> {
        Ok(self.video.end()? / 1000)
    }

    /// Microseconds on Base's clock. Read this from the full index
    /// because a later B frame can have an earlier display time.
    pub(crate) fn last_picture(&self) -> i64 {
        self.video.last_pts / 1000
    }

    /// The decoder receives the preceding sync sample and the
    /// pictures between it and the target. Base suppresses preroll.
    pub fn seek(&mut self, to: Duration) -> Result<()> {
        let to = i64::try_from(to.as_nanos()).map_err(|_| bad())?;
        self.video.seek(to)?;
        if let Some(sound) = &mut self.sound {
            sound.seek(to)?;
        }
        Ok(())
    }

    pub fn packet(&mut self) -> Result<Option<Packet>> {
        let Some((_, index)) = next(&mut self.video, self.sound.as_mut()) else {
            return Ok(None);
        };
        let sample = index.next()?;
        let data = self.input.take(sample.at, sample.len)?;
        Ok(Some(Packet::whole(
            index.format,
            sample.pts,
            sample.key,
            data,
        )))
    }
}
