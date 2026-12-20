// SPDX-License-Identifier: GPL-2.0-or-later
//! The lab file is a narrow RIFF/AVI subset. Each interleaved pair is
//! one independent RLE8 picture and 2,000 signed stereo sample pairs.
use crate::{
    Result, display,
    media::{Encoding, FPS, FRAMES, Pages, RATE, SAMPLES, SECONDS, Second, Video},
};
use std::{ops::Range, sync::Arc};

// The generated AVI has a fixed header, then interleaved pictures and
// samples, then two 16-byte index entries per frame. Only accept that layout.
pub const HEADER: usize = 1348;
pub const INDEX: usize = 8 + 2 * 16 * FRAMES;
pub const WIDTH: usize = 640;
pub const HEIGHT: usize = 360;
const SCALE: usize = 3;
const _: () = assert!(WIDTH * SCALE == display::WIDTH && HEIGHT * SCALE == display::HEIGHT);
const INVALID: &str = "unsupported lab AVI";

fn number(data: &[u8], offset: usize) -> Result<usize> {
    let bytes = data.get(offset..offset + 4).ok_or(INVALID)?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
}

fn chunk<'a>(input: &mut &'a [u8], tag: &[u8; 4]) -> Result<&'a [u8]> {
    let rest = input.strip_prefix(tag).ok_or(INVALID)?;
    let len = number(rest, 0)?;
    let data = &rest[4..];
    let body = data.get(..len).ok_or(INVALID)?;
    *input = data.get(len + (len & 1)..).ok_or(INVALID)?;
    Ok(body)
}

fn list<'a>(input: &mut &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8]> {
    chunk(input, b"LIST")?.strip_prefix(kind).ok_or(INVALID)
}

fn stream<'a>(input: &mut &'a [u8], kind: &[u8; 4], rate: usize, count: usize) -> Result<&'a [u8]> {
    let mut fields = list(input, b"strl")?;
    let header = chunk(&mut fields, b"strh")?;
    if !header.starts_with(kind)
        || number(header, 20)? != 1
        || number(header, 24)? != rate
        || number(header, 32)? != count
    {
        return Err(INVALID);
    }
    chunk(&mut fields, b"strf")
}

pub struct Layout {
    palette: [u32; 256],
    offsets: [usize; SECONDS + 1],
}

pub fn parse(data: &[u8]) -> Result<Video> {
    let head = data.get(..HEADER).ok_or(INVALID)?;
    let tail = data
        .get(data.len().saturating_sub(INDEX)..)
        .ok_or(INVALID)?;
    let video = layout(head, tail, data.len())?;
    for second in 0..SECONDS {
        video.supply(second, &data[video.span(second)?])?;
    }
    Ok(video)
}

pub fn layout(head: &[u8], mut tail: &[u8], bytes: usize) -> Result<Video> {
    if head.len() != HEADER
        || tail.len() != INDEX
        || bytes <= HEADER + INDEX
        || !head.starts_with(b"RIFF")
        || number(head, 4)? != bytes - 8
        || !head[8..].starts_with(b"AVI ")
    {
        return Err(INVALID);
    }
    let mut avi = &head[12..];
    let mut header = list(&mut avi, b"hdrl")?;
    let main = chunk(&mut header, b"avih")?;
    let bmp = stream(&mut header, b"vids", FPS, FRAMES)?;
    let pcm = stream(&mut header, b"auds", RATE, FRAMES * SAMPLES)?;
    if number(main, 16)? != FRAMES
        || number(main, 24)? != 2
        || number(main, 32)? != WIDTH
        || number(main, 36)? != HEIGHT
        || bmp.len() != 40 + 256 * 4
        || number(bmp, 0)? != 40
        || number(bmp, 4)? != WIDTH
        || number(bmp, 8)? != HEIGHT
        || number(bmp, 12)? != 0x00080001
        || number(bmp, 16)? != 1
        || number(pcm, 0)? != 0x00020001
        || number(pcm, 4)? != RATE
        || number(pcm, 8)? != RATE * 4
        || number(pcm, 12)? != 0x00100004
    {
        return Err(INVALID);
    }
    let mut palette = [0; 256];
    for (pixel, bytes) in palette.iter_mut().zip(bmp[40..].as_chunks::<4>().0) {
        *pixel = 0xff000000 | u32::from_le_bytes(*bytes);
    }
    if avi.len() != 12
        || &avi[0..4] != b"LIST"
        || &avi[8..] != b"movi"
        || number(avi, 4)? != bytes - INDEX - HEADER + 4
    {
        return Err(INVALID);
    }
    let entries = chunk(&mut tail, b"idx1")?;
    if !tail.is_empty() || entries.len() != INDEX - 8 {
        return Err(INVALID);
    }
    let mut offsets = [0; SECONDS + 1];
    let mut next = HEADER;
    for (n, entry) in entries.as_chunks::<16>().0.iter().enumerate() {
        let size = number(entry, 12)?;
        let picture = n % 2 == 0;
        if number(entry, 8)? != next - (HEADER - 4)
            || number(entry, 4)? != 16
            || (picture
                && (&entry[..4] != b"00dc" || size == 0 || size > 2 * (WIDTH + 1) * HEIGHT + 2))
            || (!picture && (&entry[..4] != b"01wb" || size != SAMPLES * 4))
        {
            return Err(INVALID);
        }
        if n % (2 * FPS) == 0 {
            offsets[n / (2 * FPS)] = next;
        }
        next += 8 + size + (size & 1);
    }
    if next != bytes - INDEX {
        return Err(INVALID);
    }
    offsets[SECONDS] = next;
    Ok(Video {
        bytes: bytes as u64,
        timeline: crate::media::Timeline::CLIP,
        encoding: Encoding::Rle(Arc::new(Layout { palette, offsets })),
        pages: Pages::local(),
    })
}

impl Video {
    pub fn span(&self, second: usize) -> Result<Range<usize>> {
        if second >= SECONDS {
            return Err(INVALID);
        }
        let Encoding::Rle(layout) = &self.encoding else {
            return Err(INVALID);
        };
        Ok(layout.offsets[second]..layout.offsets[second + 1])
    }

    pub fn supply(&self, second: usize, mut movie: &[u8]) -> Result<()> {
        if movie.len() != self.span(second)?.len() {
            return Err(INVALID);
        }
        let mut frames = Vec::with_capacity(FPS);
        let mut sound = Vec::with_capacity(RATE);
        for _ in 0..FPS {
            let frame = chunk(&mut movie, b"00dc")?;
            let samples = chunk(&mut movie, b"01wb")?;
            if frame.is_empty()
                || frame.len() > 2 * (WIDTH + 1) * HEIGHT + 2
                || samples.len() != SAMPLES * 4
            {
                return Err(INVALID);
            }
            frames.push(frame.to_vec());
            sound.extend(
                samples
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bytes| u32::from_le_bytes(*bytes)),
            );
        }
        if !movie.is_empty() {
            return Err(INVALID);
        }
        self.pages.put(second, Second { frames, sound })
    }
}

impl Layout {
    // Decode directly into the unlatched 1080p page. Reject literals
    // and incomplete scanlines outside the authored subset.
    pub fn draw_frame(&self, frame: &[u8], pixels: &mut [u32]) -> Result<()> {
        let stride = display::WIDTH;
        if pixels.len() != stride * display::HEIGHT {
            return Err(INVALID);
        }
        let (pairs, remainder) = frame.as_chunks::<2>();
        let mut runs = pairs.iter();
        for rows in pixels.rchunks_exact_mut(stride * SCALE) {
            let mut x = 0;
            loop {
                let pair = runs.next().ok_or(INVALID)?;
                let end = x + usize::from(pair[0]) * SCALE;
                if pair[0] == 0 {
                    if pair[1] != 0 || x != stride {
                        return Err(INVALID);
                    }
                    break;
                }
                if end > stride {
                    return Err(INVALID);
                }
                rows[x..end].fill(self.palette[usize::from(pair[1])]);
                x = end;
            }
            rows.copy_within(..stride, stride);
            rows.copy_within(..stride, 2 * stride);
        }
        if !remainder.is_empty() || runs.as_slice() != [[0, 1]] {
            return Err(INVALID);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &[u8] = include_bytes!(env!("M60_CLIP"));

    #[test]
    fn decode_all_pictures_and_match_lantern_to_stereo() {
        let clip = parse(FILE).unwrap();
        let mut pixels = vec![0; display::WIDTH * display::HEIGHT];
        for n in 0..FRAMES {
            clip.draw(n, &mut pixels).unwrap();
            let light = pixels[(114 * display::WIDTH + 501) * 3] == 0xffffffff;
            let part = clip.pages.get(n / FPS).unwrap();
            assert_eq!(part.sound.len(), RATE);
            let offset = n % FPS * SAMPLES;
            let pulse = part.sound[offset..offset + SAMPLES]
                .iter()
                .any(|&p| (p as i16).unsigned_abs() > 3500 && p as u16 == (p >> 16) as u16);
            assert_eq!(light, pulse, "frame {n}");
            assert_eq!(light, matches!(n, 12 | 96 | 180));
        }
        assert!(clip.draw(FRAMES, &mut pixels).is_err());
    }

    #[test]
    fn index_allows_bounded_ranges_in_any_order() {
        let mut index = FILE[FILE.len() - INDEX..].to_vec();
        let video = layout(&FILE[..HEADER], &index, FILE.len()).unwrap();
        for n in [4, 5, 3, 7] {
            let span = video.span(n).unwrap();
            assert!(video.supply(n, &FILE[span.start..span.end - 1]).is_err());
            video.supply(n, &FILE[span]).unwrap();
            video.pages.retain_near(n);
        }
        assert!(video.pages.get(4).is_none());
        assert!(video.pages.get(7).is_some());
        index[16] ^= 1;
        assert!(layout(&FILE[..HEADER], &index, FILE.len()).is_err());
    }

    #[test]
    fn reject_short_chunks_bad_rates_and_overlong_rows() {
        for len in [0, 1, 7, 11, FILE.len() - 1] {
            assert!(parse(&FILE[..len]).is_err());
        }
        let mut data = FILE.to_vec();
        let pos = data.windows(4).position(|w| w == b"vids").unwrap();
        data[pos + 24] = 25;
        assert!(parse(&data).is_err());
        let clip = parse(FILE).unwrap();
        let mut pixels = vec![0; display::WIDTH * display::HEIGHT];
        for broken in [
            vec![255, 0, 255, 0, 131, 0],
            vec![1, 0, 0, 0],
            vec![0, 2],
            vec![3],
        ] {
            let Encoding::Rle(layout) = &clip.encoding else {
                unreachable!()
            };
            assert!(layout.draw_frame(&broken, &mut pixels).is_err());
        }
    }
}
