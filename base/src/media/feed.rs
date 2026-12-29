// SPDX-License-Identifier: GPL-2.0-or-later
//! The queue from which the video decoder reads a movie, in the form that its code needs.
//!
//! `pictures` has the list with a time for each picture of H.264 and HEVC. `vp8` uses that as well and
//! adds its heads. `stream` is the one stream of VP9 with the times inside. `video` puts the pictures
//! in here and only knows how many there are. All forms use the same memory, so there is never more
//! than one queue.
//!
//! Normalize the first H.264 or HEVC start code at an access-unit boundary. An earlier emulator
//! miscounted a zero when the queue ran dry between pictures. The model is fixed. No physical
//! failure was confirmed, so retain the already tested framing pending comparison on the TV.
//!
//! A protected movie can only be in H.264 or HEVC. In a VP9 movie the last word of a picture is written
//! again together with the next one, which would put encrypted bytes over decrypted ones.
use super::pictures::{Order, Pictures, Place, Store};
use super::stream::Stream;
use super::vp8::Vp8;
use lumo_line::cast::video::Code;
use std::io::{Error, ErrorKind, Result};

/// The start codes in front of the parts of a picture.
const SHORT: [u8; 3] = [0, 0, 1];
const LONG: [u8; 4] = [0, 0, 0, 1];

/// Let a picture of H.264 or HEVC begin as the decoder needs it. The picture can come again after
/// this, if there was no room for it. The answer is how many bytes are new in front of it.
pub(super) fn lengthen(data: &mut Vec<u8>, clear: usize) -> Result<usize> {
    let head = data.get(..clear).ok_or(ErrorKind::InvalidData)?;
    if head.starts_with(&SHORT) {
        data.insert(0, 0);
        Ok(1)
    } else if head.starts_with(&LONG) {
        Ok(0)
    } else {
        Err(ErrorKind::InvalidData.into())
    }
}

pub(super) enum Feed {
    Pictures(Pictures),
    Vp8(Vp8),
    Stream(Box<Stream>),
}

impl Feed {
    /// The decoder has to be configured.
    pub fn open(code: Code) -> Result<Self> {
        Ok(match code {
            Code::H264 => Self::Pictures(Pictures::open(Order::Display)?),
            Code::Hevc => Self::Pictures(Pictures::open(Order::Stream)?),
            Code::Vp8 => Self::Vp8(Vp8::new(Pictures::open(Order::Display)?)),
            Code::Vp9 => Self::Stream(Box::new(Stream::new(Store::open()?))),
        })
    }

    /// One picture with its time, for VP9 one whole message from the net. `decoded` is as for
    /// `counts`. The answer is false if there is no room for it now, or if only a part of it is
    /// there, see `is_writing`. It has to come again then.
    pub fn put(&mut self, data: &mut Vec<u8>, ticks: u64, decoded: u32) -> Result<bool> {
        match self {
            Self::Stream(stream) => stream.put(data, ticks, decoded),
            Self::Vp8(movie) => movie.put(data, ticks),
            Self::Pictures(pictures) => {
                lengthen(data, data.len())?;
                pictures.put(data, ticks)
            }
        }
    }

    /// Write one picture of a protected movie, see `Pictures::write`. It has been through `lengthen`,
    /// because its seal has to know about that.
    pub fn write(&mut self, data: &mut Vec<u8>) -> Result<Option<Place>> {
        match data.starts_with(&LONG) {
            true => self.pictures()?.write(data),
            false => Err(ErrorKind::InvalidData.into()),
        }
    }

    /// The oldest picture from `write` is clear now.
    pub fn publish(&mut self, place: Place, ticks: u64) -> Result<()> {
        self.pictures()?.publish(place, ticks);
        Ok(())
    }

    /// The first and the last address of the queue as our processor counts them.
    pub fn queue(&mut self) -> Result<[u32; 2]> {
        Ok(self.pictures()?.queue())
    }

    /// The form that a protected movie can have.
    fn pictures(&mut self) -> Result<&mut Pictures> {
        match self {
            Self::Pictures(pictures) => Ok(pictures),
            Self::Vp8(_) | Self::Stream(_) => {
                let what = "no protected movie in this code";
                Err(Error::new(ErrorKind::Unsupported, what))
            }
        }
    }

    /// No picture comes after this. The answer is false if there is no room now for what the queue
    /// needs at its end.
    pub fn end(&mut self) -> Result<bool> {
        match self {
            Self::Pictures(_) | Self::Stream(_) => Ok(true),
            Self::Vp8(movie) => movie.end(),
        }
    }

    /// Whether the last picture is only partly there. It can go on at once.
    pub fn is_writing(&self) -> bool {
        match self {
            Self::Pictures(pictures) | Self::Vp8(Vp8 { pictures, .. }) => pictures.is_writing(),
            Self::Stream(stream) => stream.is_writing(),
        }
    }

    /// How many pictures come per second from now on. Only VP9 has it here. The answer is whether
    /// the decoder hears something new.
    pub fn set_rate(&mut self, rate: u32, has_started: bool) -> bool {
        match self {
            Self::Pictures(_) | Self::Vp8(_) => false,
            Self::Stream(stream) => stream.set_rate(rate, has_started),
        }
    }

    /// How many pictures of this movie have gone in, and how many of them have come out of the
    /// decoder. By its own count it has finished `decoded`.
    pub fn counts(&self, decoded: u32) -> [u32; 2] {
        match self {
            Self::Pictures(pictures) | Self::Vp8(Vp8 { pictures, .. }) => pictures.counts(decoded),
            Self::Stream(stream) => [stream.written(), decoded],
        }
    }

    /// How many pictures the decoder has got, and how many of them it is done with. By its own count
    /// it has finished `decoded`. The hidden ones of VP8 are work as well, and one that is finished
    /// comes out of it only after the next one. So this is not the same as `counts` there.
    pub fn work(&self, decoded: u32) -> [u32; 2] {
        match self {
            Self::Pictures(_) | Self::Stream(_) => self.counts(decoded),
            Self::Vp8(movie) => [movie.written(), decoded],
        }
    }

    /// Whether the decoder has finished more than the first `count` pictures of this movie. By its
    /// own count these are `decoded`. That has the hidden ones of VP8 in it, which `counts` leaves
    /// out. All others come out of it in the order in which they went in.
    pub fn is_past(&self, count: u32, decoded: u32) -> bool {
        match self {
            Self::Pictures(_) | Self::Stream(_) => decoded > count,
            Self::Vp8(Vp8 { pictures, .. }) => {
                let [_, taken] = pictures.counts(decoded);
                taken > count
            }
        }
    }

    /// Whether so many pictures that have not come out yet had their time already.
    pub fn are_late(&self, decoded: u32, count: u32, ticks: u64) -> bool {
        match self {
            Self::Pictures(pictures) | Self::Vp8(Vp8 { pictures, .. }) => {
                pictures.are_late(decoded, count, ticks)
            }
            Self::Stream(stream) => stream.are_late(decoded, count as usize, ticks),
        }
    }

    /// Another movie begins, and nothing of the last one is left in the decoder.
    pub fn restart(&mut self) {
        match self {
            Self::Pictures(pictures) => pictures.restart(),
            Self::Vp8(movie) => movie.restart(),
            Self::Stream(stream) => stream.restart(),
        }
    }

    /// Whether nothing is in the queue and the next picture goes to its start. The decoder leaves
    /// it like that when it has thrown everything away.
    pub fn is_at_start(&self) -> bool {
        match self {
            Self::Pictures(pictures) | Self::Vp8(Vp8 { pictures, .. }) => pictures.is_at_start(),
            Self::Stream(stream) => stream.is_at_start(),
        }
    }

    /// How many pictures never went in, because the decoder would count their memory as taken for
    /// good.
    pub fn left_out(&self) -> u32 {
        match self {
            Self::Pictures(_) | Self::Vp8(_) => 0,
            Self::Stream(stream) => stream.repeats(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pictures::tests::{bytes, finish, pictures};
    use super::*;

    #[test]
    fn every_picture_begins_with_the_long_start_code() {
        let (queue, seen) = pictures(20, 1, Order::Display);
        let mut feed = Feed::Pictures(queue);
        // As Google's receiver sends the first one and all others.
        let first = [0, 0, 0, 1, 103, 9, 0, 0, 1, 101, 9, 9];
        assert!(feed.put(&mut first.to_vec(), 1, 0).unwrap());
        assert_eq!(bytes(&seen, 0, 12), first);
        // There is no room for the next one yet, so it comes again.
        let mut next = [&SHORT[..], &[65, 7, 7, 7]].concat();
        assert!(!feed.put(&mut next, 2, 0).unwrap() && !feed.put(&mut next, 2, 0).unwrap());
        assert_eq!(next, [0, 0, 0, 1, 65, 7, 7, 7]);
        let Feed::Pictures(queue) = &feed else {
            unreachable!()
        };
        finish(queue, 1);
        assert!(feed.put(&mut next, 2, 0).unwrap());
        assert_eq!(bytes(&seen, 12, 8), next);
        // Lengths in front of the parts, or no picture at all.
        for other in [&[0, 0, 0, 3, 65, 1, 1][..], &[0, 1, 65], &[]] {
            assert!(feed.put(&mut other.to_vec(), 3, 0).is_err());
        }
    }
}
