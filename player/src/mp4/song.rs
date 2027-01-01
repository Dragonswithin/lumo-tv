// SPDX-License-Identifier: GPL-2.0-or-later
//! One AAC track in an M4A. Use the same bounds, clear track checks,
//! sample index and ADTS writer as a movie, without needing pictures.
use super::description::is_sound;
use super::{
    Boxes, Brand, Check, Description, Format, Index, Input, Packet, bad, movie_scale, unsupported,
};
use crate::feed::sound::Sound;
use crate::library::{File, Song};
use lumo_line::cast::sound::Code;
use std::io::{Cursor, Read, Result};
use std::time::Duration;

struct Audio {
    input: Input,
    index: Index,
    sound: Sound,
    ready: Cursor<Vec<u8>>,
}

pub(crate) fn open(file: Box<dyn File>, length: u64, from: Duration) -> Result<Song> {
    let mut input = Input::new(file);
    let mut check = Check::default();
    let (data, media) = input.index(length, Brand::Iso, &mut check.step, &mut |_, _, _| false)?;
    let info = Boxes::read(&data)?;
    info.exclude(&[*b"mvex", *b"cmov"])?;
    let scale = movie_scale(&info)?;
    let mut chosen = None;
    for track in info.all(b"trak") {
        if is_sound(track)? && chosen.replace(track).is_some() {
            return Err(unsupported());
        }
    }
    let desc = Description::read(chosen.ok_or_else(unsupported)?, true, scale, &mut check)?
        .ok_or_else(unsupported)?;
    let (track, mut index) = Index::new(desc, &mut check.step)?;
    drop(data);
    if !matches!(track.format, Format::Sound(Code::Aac)) {
        return Err(unsupported());
    }
    let sound = Sound::new(&track)?;
    let mut end = media.start;
    while let Some(offset) = index.position() {
        if offset < end {
            return Err(bad());
        }
        (end, _) = index.check()?;
        if end > media.end {
            return Err(bad());
        }
    }
    index.reset()?;
    index.seek(from.as_nanos().try_into().map_err(|_| bad())?)?;
    let mut audio = Audio {
        input,
        index,
        sound,
        ready: Cursor::default(),
    };
    let first = audio.next()?.ok_or_else(bad)?;
    // The request may fall inside this frame. Base trims at the
    // requested clock. Keep counting from the actual packet boundary.
    Ok(Song::aac(
        Box::new(audio),
        Duration::from_micros(first.max(0) as u64),
    ))
}

impl Audio {
    fn next(&mut self) -> Result<Option<i64>> {
        while self.index.position().is_some() {
            let s = self.index.next()?;
            let data = self.input.take(s.at, s.len)?;
            let packet = Packet::whole(self.index.format, s.pts, s.key, data);
            if let Some(message) = self.sound.frame(0, &packet, 0)? {
                self.ready = Cursor::new(message.data);
                return Ok(Some(message.pts));
            }
        }
        Ok(None)
    }
}

impl Read for Audio {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        if !out.is_empty()
            && self.ready.position() == self.ready.get_ref().len() as u64
            && self.next()?.is_none()
        {
            return Ok(0);
        }
        self.ready.read(out)
    }
}
