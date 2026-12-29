// SPDX-License-Identifier: GPL-2.0-or-later
//! Longer frames of AAC, so that the TV's decoder never waits for sound that has not come yet.
//!
//! That decoder looks ahead by bytes and not by frames. Before it takes one, up to three times as
//! much as the last one had must be there, and 128 bytes in any case. A loud frame can have a
//! thousand bytes and one of silence 26. Behind a loud scene it would wait for a second of silence
//! and more, but the receiver sends only a third of a second ahead of the clock. Then everything it
//! decodes is late, and the sound processor leaves out the beginning of the next sound.
//!
//! So `audio` has each frame of AAC filled up here to at least seven eighths of the one before it in
//! the queue. The four frames that follow are always enough then. An encoder that needs a longer frame
//! puts fill elements before the mark at its end, and so does this. Every decoder passes over them, so
//! nothing that somebody hears is changed. Bytes behind the mark would not do: the decoder stops
//! reading there, finds the rest of the frame at its next look, and gives a wrong time to the sound.
//! Dolby's formats need none of this: their frames keep their length.
use std::borrow::Cow;

/// No frame is decoded before so many bytes have come.
const LEAST: usize = 128;
/// The length in the head of a frame has 13 bits.
const MOST: usize = 0x1fff;
/// The bytes of a head without a checksum.
const HEAD: usize = 7;

/// An element begins with its kind. The last one of a frame is only that.
const KIND: usize = 3;
const FILL: usize = 0b110;
const END: usize = 0b111;
/// A fill element says in so many bits how many bytes follow. If it is the highest number, another
/// byte has the rest of it, plus one.
const COUNT: usize = 4;
const HIGHEST: usize = 15;
/// The most bytes behind the numbers.
const FILLED: usize = HIGHEST + 0xff - 1;

/// The frame as it goes into the queue. The one before it there had so many bytes, or 0 without one.
/// Whatever is more than one frame stays as it is, and so does a frame with a checksum, which covers
/// the length. Both are rare: Chromium writes heads without one.
pub(super) fn fill(frame: &[u8], before: usize) -> Cow<'_, [u8]> {
    let size = (before - before / 8).clamp(LEAST, MOST);
    let &[0xff, kind, _, high, middle, low, blocks, ..] = frame else {
        return Cow::Borrowed(frame);
    };
    let length = usize::from(high & 3) << 11 | usize::from(middle) << 3 | usize::from(low >> 5);
    let has_checksum = kind & 1 == 0;
    let has_one_block = blocks & 3 == 0;
    if length != frame.len() || length >= size || has_checksum || !has_one_block {
        return Cow::Borrowed(frame);
    }
    let Some(mut at) = end(frame) else {
        return Cow::Borrowed(frame);
    };
    let mut longer = Vec::with_capacity(size);
    longer.extend_from_slice(frame);
    longer.resize(size, 0);
    longer[3] = high & !3 | (size >> 11) as u8;
    longer[4] = (size >> 3) as u8;
    longer[5] = low & 0x1f | (size << 5) as u8;
    // The mark moves to the new end. Behind it are zeros up to the next byte, as before.
    clear(&mut longer, at, KIND);
    let last = size * 8 - KIND;
    while last - at >= 8 {
        let room = last - at - KIND - COUNT;
        write(&mut longer, &mut at, KIND, FILL);
        let bytes = if room / 8 < HIGHEST {
            let bytes = room / 8;
            write(&mut longer, &mut at, COUNT, bytes);
            bytes
        } else {
            let bytes = (room / 8 - 1).clamp(HIGHEST - 1, FILLED);
            write(&mut longer, &mut at, COUNT, HIGHEST);
            write(&mut longer, &mut at, 8, bytes + 1 - HIGHEST);
            bytes
        };
        // The kind 0 of what follows says that it is only there to fill.
        at += bytes * 8;
    }
    write(&mut longer, &mut at, KIND, END);
    Cow::Owned(longer)
}

/// A single silent AAC-LC block in the same ADTS layout. Use only the
/// channel configurations we can describe without a program config element.
/// Each channel uses a long window with zero scale factor bands. There are
/// no coefficients, prediction, pulses, temporal noise shaping or gain
/// control. A pair carries two independent channel streams.
pub(super) fn silence(head: [u8; HEAD]) -> Option<Vec<u8>> {
    let [sync, kind, form, high, _, _, blocks] = head;
    if sync != 0xff || kind & 0xf7 != 0xf1 || form >> 6 != 1 || blocks & 3 != 0 {
        return None;
    }
    let layout = (form & 1) << 2 | high >> 6;
    if !(1..=6).contains(&layout) {
        return None;
    }
    // One center, two pairs and an LFE channel fit in 24 payload bytes.
    let mut quiet = [0u8; HEAD + 24];
    quiet[..3].copy_from_slice(&head[..3]);
    let mut at = HEAD * 8;
    let mut element = |kind, tag| {
        write(&mut quiet, &mut at, KIND, kind);
        write(&mut quiet, &mut at, 4, tag);
        // A zero common_window bit for a pair, then 8 bits of gain,
        // 11 of window information and three tool flags per channel.
        at += if kind == 1 { 1 + 2 * 22 } else { 22 };
    };
    if layout != 2 {
        element(0, 0); // center
    }
    if layout >= 2 {
        element(1, 0); // left and right
    }
    if layout == 4 {
        element(0, 1); // rear center
    }
    if layout >= 5 {
        element(1, 1); // surrounds
    }
    if layout == 6 {
        element(3, 0); // low frequencies
    }
    write(&mut quiet, &mut at, KIND, END);
    let size = at.div_ceil(8);
    // Variable bit rate, one block, no checksum.
    quiet[3] = high & 0xc0;
    quiet[4] = (size >> 3) as u8;
    quiet[5] = ((size as u8) << 5) | 0x1f;
    quiet[6] = 0xfc;
    Some(quiet[..size].to_vec())
}

/// The bit where the mark at the end of the sound begins. Behind it are only zeros. No for a frame
/// without a mark.
fn end(frame: &[u8]) -> Option<usize> {
    let last = frame.iter().rposition(|byte| *byte != 0)?;
    let behind = (last + 1) * 8 - frame[last].trailing_zeros() as usize;
    let at = behind.checked_sub(KIND)?;
    let is_mark = (at..behind).all(|bit| frame[bit / 8] & 0x80 >> (bit % 8) != 0);
    (is_mark && at >= HEAD * 8).then_some(at)
}

fn clear(frame: &mut [u8], at: usize, bits: usize) {
    for bit in at..at + bits {
        frame[bit / 8] &= !(0x80 >> (bit % 8));
    }
}

/// Write so many bits of this value where there are only zeros, and go on behind them.
fn write(frame: &mut [u8], at: &mut usize, bits: usize, value: usize) {
    for bit in (0..bits).rev() {
        if value >> bit & 1 != 0 {
            frame[*at / 8] |= 0x80 >> (*at % 8);
        }
        *at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::cast::sound::Frame;

    /// A frame of 5.1 channels at 48 kHz with a head like the ones of Chromium. Its sound ends in the
    /// last bit.
    fn frame(length: usize) -> Vec<u8> {
        let mut frame = vec![0xff, 0xf1, 0x4d, 0x80, 0, 0x1f, 0xfc];
        frame.resize(length, 7);
        frame[3] |= (length >> 11) as u8;
        frame[4] = (length >> 3) as u8;
        frame[5] |= (length << 5) as u8;
        assert!(Frame::read(&frame).is_some(), "{length}");
        frame
    }

    #[test]
    fn a_silent_block_keeps_the_rate_and_layout_of_the_track() {
        for layout in 0..=7 {
            let mut head = [0xff, 0xf1, 0x50 | layout >> 2, layout << 6, 0, 0x1f, 0xfc];
            let quiet = silence(head);
            if !(1..=6).contains(&layout) {
                assert!(quiet.is_none());
                continue;
            }
            let quiet = quiet.unwrap();
            let parsed = Frame::read(&quiet).unwrap();
            assert_eq!((parsed.rate, parsed.samples), (44_100, 1024));
            assert_eq!((quiet[2] & 1) << 2 | quiet[3] >> 6, layout);
            assert!(end(&quiet).is_some());
            head[1] &= !1;
            assert!(silence(head).is_none());
            head[1] |= 1;
            head[6] |= 1;
            assert!(silence(head).is_none());
        }
    }

    #[test]
    fn a_short_frame_gets_longer_and_keeps_its_sound() {
        for (length, before, size) in [
            (26, 0, 128),
            (26, 100, 128),
            (26, 800, 700),
            (699, 800, 700),
            (300, 4097, 3585),
            // The next power of the length, and more than there can be.
            (26, 0x2000, 0x1c00),
            (26, 32 * 1024, 0x1fff),
        ] {
            let short = frame(length);
            let long = fill(&short, before);
            assert_eq!(long.len(), size, "{length} after {before}");
            assert_eq!(Frame::read(&long), Frame::read(&short));
            assert_eq!(long[7..length - 1], short[7..length - 1]);
            check_end(&long, length * 8 - KIND);
            // Everything else in the head stays, and so does the frame at the next look.
            assert_eq!((long[..3].to_vec(), long[6]), (short[..3].to_vec(), 0xfc));
            assert_eq!((long[3] & !3, long[5] & 0x1f), (0x80, 0x1f));
            assert!(matches!(fill(&long, before), Cow::Borrowed(_)));
        }
    }

    /// Read the frame from this bit on as a decoder does. There are only fill elements of the kind 0
    /// and the mark, which is in the last byte.
    fn check_end(frame: &[u8], mut at: usize) {
        let mut read = |bits: usize| {
            at += bits;
            (at - bits..at).fold(0, |value, bit| {
                value << 1 | usize::from(frame[bit / 8] >> (7 - bit % 8) & 1)
            })
        };
        loop {
            match read(KIND) {
                FILL => {
                    let count = match read(COUNT) {
                        HIGHEST => HIGHEST + read(8) - 1,
                        count => count,
                    };
                    assert!((0..count).all(|_| read(8) == 0));
                }
                kind => break assert_eq!(kind, END),
            }
        }
        assert_eq!(at.div_ceil(8), frame.len());
        assert_eq!(
            frame[frame.len() - 1].trailing_zeros() as usize,
            frame.len() * 8 - at
        );
    }

    #[test]
    fn a_frame_is_filled_wherever_its_sound_ends_and_by_any_number_of_bytes() {
        for zeros in 0..20 {
            let mut short = frame(40);
            short[36..].fill(0);
            let at = 40 * 8 - zeros - KIND;
            write(&mut short, &mut { at }, KIND, END);
            for size in 41..1400 {
                // Seven eighths of this are the size, and never less than 128.
                let long = fill(&short, size * 8 / 7);
                assert_eq!(long[7..at / 8], short[7..at / 8]);
                check_end(&long, at);
            }
        }
    }

    #[test]
    fn everything_else_stays_as_it_is() {
        let mut checked = frame(200);
        checked[1] = 0xf0;
        let mut blocks = frame(200);
        blocks[6] |= 1;
        let mut endless = frame(200);
        endless[199] = 0b1011;
        let mut empty = frame(200);
        empty[7..].fill(0);
        let two = [frame(200), frame(200)].concat();
        let long = [frame(700), frame(5000)];
        let odd = [checked, blocks, endless, empty, two, vec![0xff], vec![]];
        for data in long.iter().chain(&odd) {
            assert_eq!(fill(data, 800), Cow::Borrowed(&data[..]));
        }
    }

    /// How many frames behind this one must have come before the decoder takes it. It goes on in
    /// steps of 64 bytes.
    fn lead(sizes: &[usize], number: usize) -> usize {
        let last = sizes[number - 1];
        let wants = (3 * last).max(2 * last + 64).max(sizes[number] + 64);
        let mut ends = sizes[number..].iter().scan(0, |end, size| {
            *end += size;
            Some(*end)
        });
        ends.position(|end| end >= wants).unwrap()
    }

    #[test]
    fn the_decoder_never_waits_for_more_than_four_frames() {
        const END: usize = 600;
        // Silence behind something loud, short sounds in silence, and one frame as large as it gets
        // with 5.1 channels.
        let sound = [
            vec![1000; 20],
            vec![26; 50],
            [26, 700, 400, 26, 26, 26, 26, 26, 26, 26].repeat(9),
            vec![300, 4608, 26, 9, 300],
            vec![26; END],
        ]
        .concat();
        let mut filled = Vec::new();
        for &size in &sound {
            let before = filled.last().copied().unwrap_or(0);
            filled.push(fill(&frame(size), before).len());
        }
        let numbers = 1..sound.len() - END + 9;
        let longest = |sizes: &[usize]| numbers.clone().map(|i| lead(sizes, i)).max().unwrap();
        assert_eq!(longest(&filled), 4);
        // As it came, one second of 48 kHz would be 47 frames.
        assert!(longest(&sound) > 500);
    }
}
