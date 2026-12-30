// SPDX-License-Identifier: GPL-2.0-or-later
//! A VP9 movie in the queue of the main video decoder: one stream of bytes, without a list of times.
//!
//! For this code the decoder reads the memory of `pictures::Store` like an IVF file, the form in
//! which the tools of libvpx keep such movies: a head, then every message from the net behind its
//! length and its time. There is no gap between them, so one can end within a word. Our processor
//! writes only whole words and cannot read any back. So the bytes of the last one stay here, and
//! it is written again with what follows.
//!
//! The decoder takes the number of pictures per second from the head alone. Below the true one it
//! leaves pictures out. Nobody knows it before some pictures have come, so `set_rate` corrects the
//! head before the start. If it changes later, another head goes in front of the next picture, as if
//! a second file began there: the decoder looks for one before every picture. The last head also
//! counts for the movies after this one.
//!
//! The display runs at that number and covers the picture for a second when it changes. The most
//! usual change is that of the quality, from 480p with 30 to 720p with 60. So half of what the
//! screen can do counts as the whole, and each picture then stays for two turns. `video` lets the
//! decoder do the same for the other codes.
//!
//! A picture that only shows an earlier one again never gets into the queue: for each of them the
//! decoder counts the memory of a picture as taken and never gives it back. After some it has none
//! left and stops for good, and the TV started again after one such movie. What is missing on the
//! screen then is one step of a movement. `vp9` tells the kinds of pictures apart, and `kept` knows
//! what a later picture can ask the decoder for.
use super::pictures::Store;
use lumo_line::cast::video::vp9::{self, Kept};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::io::Result;

/// The words of a head: the name and the length of this form, the code, the size, pictures per
/// second in two numbers, and how many there are, which nobody asks for.
pub(super) const HEAD: usize = 8;
const RATE: usize = 4;
/// Until somebody knows better. With this the decoder shows a slower movie at its own times.
const USUAL: u32 = 60;
/// The decoder begins with a message when it has memory for so many pictures. If one more is in it,
/// it waits for that in a way that lets nobody else work. In a pause no memory comes back, so not
/// even the end of the pause would reach it.
const TOGETHER: usize = 3;

/// Bytes and reference changes for exactly one message. The decoder
/// sees neither until the last step. Keep a large message across turns
/// instead of making another copy of the whole thing for each 128 KiB.
struct Prepared {
    // Identity of the waiting allocation, length and time. Never read
    // through the address. A seek or new movie discards the whole job.
    source: (usize, usize),
    ticks: u64,
    bytes: Vec<u8>,
    new: usize,
    kept: Kept,
    said: Option<u32>,
    repeats: u32,
    shown: usize,
}

pub(super) struct Stream {
    pending: Option<Prepared>,
    store: Store,
    /// What the last word of the queue has so far, fewer than four bytes.
    rest: Vec<u8>,
    /// What the decoder has kept of the pictures so far.
    kept: Kept,
    /// The last rate that a head said. Before the first picture there is none.
    said: Option<u32>,
    /// What it has to say for the next picture.
    rate: u32,
    /// Pictures that were written and will be shown, and the times of the last of them. Those that
    /// the decoder has not finished yet are always among these.
    written: u32,
    preroll: u32,
    last_ms: u64,
    final_gap_ms: u64,
    times: VecDeque<u64>,
    repeats: u32,
}

/// How many turns of the screen per second a head asks for, if a movie has so many pictures.
fn turns(rate: u32) -> u32 {
    match rate {
        25 | 30 => 2 * rate,
        // The decoder does not know this one. It would find out something by itself, for which it
        // throws the first picture away and takes a seek for a slide show.
        48 => 50,
        _ => rate,
    }
}

/// The head of an IVF file. `vp8` needs one, too.
pub(super) fn head(code: &[u8; 4], [width, height]: [u16; 2], rate: u32) -> [u32; HEAD] {
    let size = u32::from(height) << 16 | u32::from(width);
    let name = |name: &[u8; 4]| u32::from_le_bytes(*name);
    let length = 4 * HEAD as u32;
    [name(b"DKIF"), length << 16, name(code), size, rate, 1, 0, 0]
}

impl Stream {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            pending: None,
            rest: Vec::new(),
            kept: Kept::default(),
            said: None,
            rate: USUAL,
            written: 0,
            preroll: 0,
            last_ms: 0,
            final_gap_ms: 0,
            times: VecDeque::new(),
            repeats: 0,
        }
    }

    /// Retry with the same packet until it fits. Backlog holds that packet
    /// at the front from the first partial write until the last. Before then
    /// a full queue can still skip to another key frame.
    pub fn put(&mut self, message: &[u8], ticks: u64, finished: u32) -> Result<bool> {
        if let Some(part) = &self.pending
            && (part.source != (message.as_ptr().addr(), message.len()) || part.ticks != ticks)
        {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let part = match self.pending.take() {
            Some(part) => part,
            None => self.prepare(message, ticks)?,
        };
        if !self.write(&part)? {
            if self.store.is_writing() {
                self.pending = Some(part);
            }
            return Ok(false);
        }
        self.commit(part, finished);
        Ok(true)
    }

    fn prepare(&self, message: &[u8], ticks: u64) -> Result<Prepared> {
        let pictures = vp9::pictures(message)?;
        let mut kept = self.kept.clone();
        let mut pieces = Vec::with_capacity(pictures.len());
        for picture in &pictures {
            pieces.extend(kept.fit(*picture)?);
        }
        let repeats = pictures.len() - pieces.len();
        let is_unchanged = |piece: &Cow<[u8]>| matches!(piece, Cow::Borrowed(_));
        if repeats == 0
            && pieces.len() <= TOGETHER
            && pieces.iter().all(is_unchanged)
            && !vp9::has_gaps(message)
        {
            // With its index, as it came. Otherwise its pictures go in one by one.
            pieces = vec![Cow::Borrowed(message)];
        }
        let mut said = self.said;
        let is_new = said != Some(self.rate) && !pieces.is_empty();
        let header = if is_new { 4 * HEAD } else { 0 };
        let length = pieces.iter().map(|piece| 12 + piece.len()).sum::<usize>();
        let capacity = (self.rest.len() + header + length).next_multiple_of(4);
        let mut bytes = Vec::with_capacity(capacity);
        bytes.extend(&self.rest);
        if let Some(size) = kept.size().filter(|_| is_new) {
            let head = head(b"VP90", size, self.rate);
            bytes.extend(head.iter().flat_map(|word| word.to_le_bytes()));
            said = Some(self.rate);
        }
        for piece in &pieces {
            bytes.extend((piece.len() as u32).to_le_bytes());
            bytes.extend(ticks.to_le_bytes());
            bytes.extend(&piece[..]);
        }
        let new = bytes.len() - self.rest.len();
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        let shown = pictures.iter().filter(|picture| picture.is_shown()).count();
        Ok(Prepared {
            source: (message.as_ptr().addr(), message.len()),
            ticks,
            bytes,
            new,
            kept,
            said,
            repeats: repeats as u32,
            shown: shown - repeats,
        })
    }

    fn commit(&mut self, part: Prepared, finished: u32) {
        let end = self.rest.len() + part.new;
        self.rest.clear();
        self.rest.extend(&part.bytes[end & !3..end]);
        (self.kept, self.said) = (part.kept, part.said);
        self.repeats += part.repeats;
        let ticks = part.ticks;
        if part.shown != 0 {
            if ticks == 0 && self.preroll == self.written {
                self.preroll += part.shown as u32;
            }
            if self.preroll != 0 {
                // Status::last gives milliseconds. Another visible picture
                // in the same millisecond makes that handoff ambiguous.
                let ms = ticks / 90;
                // A co-timed input or another visible picture in this
                // packet leaves no room to identify the final handoff.
                self.final_gap_ms = if part.shown == 1 {
                    ms.saturating_sub(self.last_ms)
                } else {
                    0
                };
                self.last_ms = self.last_ms.max(ms);
            }
        }
        for _ in 0..part.shown {
            self.written = self.written.wrapping_add(1);
            self.times.push_back(ticks);
        }
        let waiting = self.written.wrapping_sub(finished) as usize;
        let known = self.times.len().saturating_sub(waiting);
        self.times.drain(..known);
    }

    /// Write behind everything so far. These begin with the bytes of the word that is not full.
    fn write(&mut self, part: &Prepared) -> Result<bool> {
        let [start, end, write, read] = self.store.head.read();
        // The decoder can be anywhere in a word, too, but never beyond us.
        let whole = [start, end, write & !3, read & !3];
        if part.new != 0 {
            if self.store.write(whole, &part.bytes)?.is_none() {
                return Ok(false);
            }
            let size = self.store.queue.size;
            self.store
                .publish(start + (write - start + part.new as u32) % size);
        }
        Ok(true)
    }

    /// How many pictures come per second from the next one on, or from the first one on if the
    /// decoder has not started yet. The answer is whether that is new for the decoder.
    pub fn set_rate(&mut self, rate: u32, has_started: bool) -> bool {
        let rate = turns(rate);
        let is_new = self.rate != rate;
        self.rate = rate;
        if is_new && !has_started && self.said.is_some() {
            // An empty queue starts at its first word, so the only head is there.
            self.store.bytes.set(RATE, rate);
            self.said = Some(rate);
        }
        is_new
    }

    pub fn is_writing(&self) -> bool {
        self.store.is_writing()
    }

    pub fn is_at_start(&self) -> bool {
        self.store.is_at_start()
    }

    /// Another movie begins, and nothing of the last one is left. The decoder has kept what the
    /// head said.
    pub fn restart(&mut self) {
        self.store.restart();
        self.pending = None;
        self.rest.clear();
        self.times.clear();
        self.kept = Kept::default();
        (self.written, self.repeats) = (0, 0);
        (self.preroll, self.last_ms, self.final_gap_ms) = (0, 0, 0);
    }

    /// Only visible inputs before a seek get a zero timestamp.
    /// The decoder needs them, but the display need not see them.
    pub fn seek_end(&self) -> Option<(u32, u64)> {
        (self.last_ms != 0).then_some((self.preroll, self.last_ms))
    }

    /// Keep the actual handoff and loss counts for reports. For the
    /// end check only, accept a short display count after a seek if
    /// every input decoded, the timed pictures fit the count and the
    /// display confirms the last timestamp. The M60 can still report
    /// one waiting a second after the last handoff. Allow that only
    /// when this time identifies the final visible picture alone.
    /// A one millisecond shortfall also needs an isolated final time.
    pub fn end_count(
        &self,
        decoded: u32,
        reported: u32,
        display: impl FnOnce() -> (u32, Option<u64>),
    ) -> u32 {
        if decoded == self.written
            && reported < decoded
            && let Some((old, end)) = self.seek_end()
            && decoded - reported <= old
            && let (waiting, Some(last)) = display()
            && waiting <= 1
            && match end.checked_sub(last) {
                Some(0) => waiting == 0 || self.final_gap_ms > 0,
                // One handoff on this set read 6472 ms for 6473 ms
                // submitted. Require separation even if the previous
                // timestamp were also off by a millisecond.
                Some(1) => self.final_gap_ms > 2,
                _ => false,
            }
        {
            return decoded;
        }
        decoded.min(reported)
    }

    /// Pictures for the screen that were written.
    pub fn written(&self) -> u32 {
        self.written
    }

    /// Pictures that were left out, see above.
    pub fn repeats(&self) -> u32 {
        self.repeats
    }

    /// Whether so many pictures that the decoder has not finished had their time already.
    pub fn are_late(&self, finished: u32, count: usize, ticks: u64) -> bool {
        let waiting = self.written.wrapping_sub(finished) as usize;
        let first = self.times.len().checked_sub(waiting);
        let time = first.and_then(|first| self.times.get(first + count));
        time.is_some_and(|time| *time <= ticks)
    }
}

#[cfg(test)]
mod tests {
    use super::super::pictures::STEP;
    use super::super::pictures::tests::{FIRST, bytes, store};
    use super::super::ring::Table;
    use super::*;
    use lumo_line::cast::video::vp9::samples::{Later, filter, key, key_with, later, message};
    use std::io::ErrorKind;

    const SIZE: [u16; 2] = [2560, 1440];

    fn stream(size: u32) -> (Stream, Table) {
        let (store, seen) = store(size, 16);
        (Stream::new(store), seen)
    }

    fn piece(picture: &[u8], ticks: u64) -> Vec<u8> {
        let length = (picture.len() as u32).to_le_bytes();
        [&length[..], &ticks.to_le_bytes(), picture].concat()
    }

    #[test]
    fn vp9_seek_needs_the_last_handoff_but_not_a_handoff_for_each_old_picture() {
        let (mut film, _seen) = stream(1 << 14);
        // 1080p24, key at 12 s, paused jump to 12.516 s. Thirteen
        // pictures are decoded with zero timestamps before the target.
        let last_ms = 6_474;
        for i in 0..144u64 {
            let ms = (i * 1000 + 12) / 24;
            let ticks = if ms < 516 { 0 } else { (ms - 516 + 1032) * 90 };
            let data = if i == 0 { key(SIZE) } else { later(true, 13) };
            assert!(film.put(&data, ticks, i as u32).unwrap());
        }
        assert_eq!(film.written(), 144);
        let count = |decoded, seen, last| film.end_count(decoded, seen, || (0, last));
        // The set reported 133 handoffs. The last stamp must match
        // even if two pre-target pictures were included.
        assert_eq!(count(144, 133, Some(last_ms)), 144);
        assert_eq!(count(144, 131, Some(last_ms)), 144);
        assert_eq!(count(144, 130, Some(last_ms)), 130);
        assert_eq!(count(143, 133, Some(last_ms)), 133);
        assert_eq!(count(144, 133, Some(last_ms - 42)), 133);
        assert_eq!(count(144, 133, None), 133);
        assert_eq!(count(144, 144, None), 144);
    }

    #[test]
    fn vp9_seek_needs_a_unique_final_time_to_allow_one_waiting() {
        let (mut film, _seen) = stream(1 << 14);
        let visible = later(true, 13);
        // 12.536 s target, key at 12 s. The actual set still said
        // one waiting at timeout, at the correct final 6,454 ms.
        for i in 0..144u64 {
            let ms = (i * 1000 + 12) / 24;
            let ticks = if ms < 536 { 0 } else { (ms - 536 + 1032) * 90 };
            let data = if i == 0 { key(SIZE) } else { visible.clone() };
            assert!(film.put(&data, ticks, i as u32).unwrap());
        }
        assert_eq!(film.seek_end(), Some((13, 6454)));
        let last = || (1, Some(6454));
        assert_eq!(film.end_count(144, 133, last), 144);
        assert_eq!(film.end_count(144, 130, last), 130);
        assert_eq!(film.end_count(143, 133, last), 133);
        assert_eq!(film.end_count(144, 133, || (1, Some(6412))), 133);
        assert_eq!(film.end_count(144, 133, || (2, Some(6454))), 133);

        // A later input could still be outstanding in these cases.
        assert!(film.put(&visible, 6454 * 90 + 1, 144).unwrap());
        assert_eq!(film.end_count(145, 134, last), 134);
        assert!(film.put(&visible, 6453 * 90, 145).unwrap());
        assert_eq!(film.end_count(146, 135, last), 135);
        let pair = message(&[&visible, &visible]);
        assert!(film.put(&pair, 6600 * 90, 146).unwrap());
        assert_eq!(film.end_count(148, 137, || (1, Some(6600))), 137);
        assert_eq!(film.end_count(148, 137, || (0, Some(6600))), 148);
    }

    #[test]
    fn vp9_seek_accepts_the_isolated_one_ms_short_handoff_on_the_tv() {
        let (mut film, _seen) = stream(1 << 14);
        let visible = later(true, 13);
        // 12.517 s seek, 144 pictures from 12 s. At timeout the TV
        // showed 133 handoffs and still said one waiting.
        for i in 0..144u64 {
            let ms = (i * 1000 + 12) / 24;
            let ticks = if ms < 517 { 0 } else { (ms - 517 + 1032) * 90 };
            let data = if i == 0 { key(SIZE) } else { visible.clone() };
            assert!(film.put(&data, ticks, i as u32).unwrap());
        }
        assert_eq!(film.seek_end(), Some((13, 6473)));
        let count = |seen, waiting, at| film.end_count(144, seen, || (waiting, Some(at)));
        assert_eq!(count(133, 1, 6472), 144);
        assert_eq!(count(131, 0, 6472), 144);
        assert_eq!(count(133, 2, 6472), 133);
        assert_eq!(count(130, 1, 6472), 130);
        assert_eq!(count(133, 1, 6471), 133);
        assert_eq!(count(133, 1, 6474), 133);
        assert_eq!(film.end_count(143, 133, || (1, Some(6472))), 133);
        // A nearby input could have caused the reading. It does
        // not identify the final picture. Equality still works.
        for (i, ms) in [6474, 6476, 6476].into_iter().enumerate() {
            let n = 145 + i as u32;
            assert!(film.put(&visible, ms * 90, n - 1).unwrap());
            for waiting in 0..=1 {
                assert_eq!(
                    film.end_count(n, n - 11, || (waiting, Some(ms - 1))),
                    n - 11
                );
            }
            assert_eq!(
                film.end_count(n, n - 11, || (1, Some(ms))),
                if i == 2 { n - 11 } else { n }
            );
        }
    }

    #[test]
    fn vp9_seek_counts_only_committed_visible_inputs_in_the_zero_time_prefix() {
        let (mut film, _seen) = stream(1 << 12);
        let visible = later(true, 13);
        let hidden = later(false, 20);
        assert!(film.put(&key(SIZE), 0, 0).unwrap());
        assert!(
            film.put(&message(&[&visible, &hidden, &visible]), 0, 0)
                .unwrap()
        );
        assert!(film.put(&[0x88], 0, 0).unwrap());
        assert_eq!(film.written(), 3);
        assert_eq!(film.end_count(3, 0, || (0, Some(0))), 0);
        assert!(film.put(&visible, 90_000, 3).unwrap());
        assert!(film.put(&visible, 0, 4).unwrap());
        assert!(film.put(&visible, 93_600, 5).unwrap());
        // A zero after the first timed picture is not part of the prefix.
        assert_eq!(film.end_count(6, 2, || (0, Some(1040))), 2);
        assert_eq!(film.end_count(6, 3, || (0, Some(1040))), 6);
        film.restart();
        assert!(film.put(&key(SIZE), 90_000, 0).unwrap());
        assert!(film.put(&visible, 93_600, 0).unwrap());
        assert_eq!(film.seek_end(), None);
        assert_eq!(film.end_count(2, 1, || (0, Some(1040))), 1);
        assert_eq!(film.end_count(2, 2, || panic!()), 2);
    }

    #[test]
    fn a_movie_is_a_file_without_gaps_and_its_rate_comes_later() {
        let (mut stream, seen) = stream(1 << 12);
        let first = key(SIZE);
        let second = later(true, 22);
        let together = message(&[&later(false, 30), &later(true, 13)]);
        let mut file = b"DKIF\0\0\x20\0VP90".to_vec();
        file.extend([0, 10, 0xa0, 5, 24, 0, 0, 0, 1, 0, 0, 0]);
        file.extend([0; 8]);
        for (i, picture) in [&first, &second, &together].into_iter().enumerate() {
            let ticks = (1 << 32) + 3000 * i as u64;
            assert!(stream.put(picture, ticks, 0).unwrap());
            file.extend(piece(picture, ticks));
        }
        assert!(stream.set_rate(24, false) && !stream.set_rate(24, false));
        assert_eq!(bytes(&seen, 0, file.len()), file);
        assert_eq!(stream.store.head.get(2), FIRST + file.len() as u32);
        // Behind the end there are zeros up to the next word. Three pictures are for the screen.
        assert_eq!(seen.get(file.len() / 4) >> (file.len() % 4 * 8), 0);
        assert_eq!((stream.written(), stream.repeats()), (3, 0));
    }

    /// A head in the middle, as bytes.
    fn head_with(size: [u16; 2], rate: u32) -> Vec<u8> {
        let words = head(b"VP90", size, rate).into_iter();
        words.flat_map(|word| word.to_le_bytes()).collect()
    }

    #[test]
    fn another_rate_goes_in_front_of_the_next_picture_and_counts_for_later_movies() {
        let (mut stream, seen) = stream(1 << 12);
        assert!(stream.put(&key([854, 480]), 0, 0).unwrap());
        assert!(stream.set_rate(24, false));
        let mut file = [head_with([854, 480], 24), piece(&key([854, 480]), 0)].concat();
        let next = later(true, 13);
        for ticks in [3750, 7500] {
            assert!(!stream.set_rate(24, true) && stream.put(&next, ticks, 0).unwrap());
            file.extend(piece(&next, ticks));
        }
        // The quality changes. Two pictures later it is clear that the rate does, too.
        for (picture, ticks) in [(&key(SIZE)[..], 9000), (&next, 10500), (&next, 12000)] {
            assert!(stream.put(picture, ticks, 0).unwrap());
            file.extend(piece(picture, ticks));
        }
        assert!(stream.set_rate(60, true));
        assert_eq!(stream.store.head.get(2), FIRST + file.len() as u32);
        file.extend(head_with(SIZE, 60));
        for ticks in [13500, 15000] {
            assert!(stream.put(&next, ticks, 0).unwrap() && !stream.set_rate(60, true));
            file.extend(piece(&next, ticks));
        }
        assert_eq!(bytes(&seen, 0, file.len()), file);
        assert_eq!((bytes(&seen, 16, 1), stream.written()), (vec![24], 8));
        // The next movie begins at the start of the queue, and needs a head only for another rate.
        stream.store.head.set(2, FIRST);
        stream.store.head.set(3, FIRST);
        stream.restart();
        assert!(stream.put(&key(SIZE), 0, 0).unwrap());
        assert!(stream.set_rate(24, true) && stream.put(&next, 3750, 0).unwrap());
        let first = piece(&key(SIZE), 0);
        let file = [first, head_with(SIZE, 24), piece(&next, 3750)].concat();
        assert_eq!(bytes(&seen, 0, file.len()), file);
    }

    #[test]
    fn a_large_picture_comes_in_steps_and_follows_the_last_one_without_a_gap() {
        let (mut stream, seen) = stream(4 * STEP as u32);
        let (first, small) = (key(SIZE), later(true, 13));
        assert!(stream.put(&first, 0, 0).unwrap() && stream.put(&small, 1500, 0).unwrap());
        let mut file = [head_with(SIZE, 60), piece(&first, 0), piece(&small, 1500)].concat();
        let start = FIRST + file.len() as u32;
        assert_ne!(start % 4, 0);
        let mut large = later(true, STEP + 1001);
        for (i, byte) in large.iter_mut().enumerate().skip(11) {
            *byte = (i % 113) as u8;
        }
        assert!(!stream.put(&large, 3000, 0).unwrap() && stream.is_writing());
        assert_eq!((stream.store.head.get(2), stream.written()), (start, 2));
        assert!(stream.put(&large, 3000, 0).unwrap() && !stream.is_writing());
        file.extend(piece(&large, 3000));
        assert_eq!(stream.store.head.get(2), FIRST + file.len() as u32);
        assert!(bytes(&seen, 0, file.len()) == file && stream.written() == 3);
    }

    #[test]
    fn a_large_vp9_picture_wraps_without_publishing_a_partial_message() {
        let size = 12_u32 << 20;
        let mut picture = later(true, (2 << 20) + 1);
        for (i, byte) in picture.iter_mut().enumerate().skip(14) {
            *byte = (i % 119) as u8;
        }
        for extra in 0..4 {
            let (store, seen) = store(size, 1024);
            let mut movie = Stream::new(store);
            // The empty queue starts late enough that a step spans its end.
            let lead = 8 * STEP + 404;
            let at = FIRST + size - lead as u32;
            movie.store.head.set(2, at);
            movie.store.head.set(3, at);
            let mut first = key(SIZE);
            first.resize(96 + extra, 0);
            assert!(movie.put(&first, 0, 0).unwrap());
            let start = movie.store.head.get(2);
            assert_eq!(start % 4, extra as u32);
            let mut address = None;
            for _ in 0..16 {
                assert!(!movie.put(&picture, 1500, 1).unwrap());
                let part = movie.pending.as_ref().unwrap();
                let bytes = part.bytes.as_ptr();
                assert_eq!(*address.get_or_insert(bytes), bytes);
                assert_eq!(movie.store.head.get(2), start);
                assert_eq!((movie.written(), movie.times.len()), (1, 1));
            }
            assert!(movie.put(&picture, 1500, 1).unwrap());
            assert!(movie.pending.is_none() && !movie.is_writing());
            assert_eq!((movie.written(), movie.times.len()), (2, 1));
            let next = later(true, 27);
            assert!(movie.put(&next, 3000, 2).unwrap());
            let file = [
                head_with(SIZE, 60),
                piece(&first, 0),
                piece(&picture, 1500),
                piece(&next, 3000),
            ]
            .concat();
            let tail = file.len() - lead;
            assert_eq!(movie.store.head.get(2), FIRST + tail as u32);
            assert!(bytes(&seen, (at - FIRST) as usize, lead) == file[..lead]);
            assert!(bytes(&seen, 0, tail) == file[lead..]);
            assert_eq!(bytes(&seen, tail, 16), [0; 16]);
            assert_eq!(bytes(&seen, (at - FIRST) as usize - 16, 16), [0; 16]);
        }
    }

    #[test]
    fn a_partial_vp9_write_keeps_its_packet_until_a_seek() {
        let (mut movie, seen) = stream(4 * STEP as u32);
        let mut first = key(SIZE);
        first.resize(2 * STEP, 7);
        assert!(!movie.put(&first, 0, 0).unwrap());
        assert!(movie.kept.size().is_none() && movie.is_writing());
        let other = later(true, first.len());
        assert_eq!(
            movie.put(&other, 0, 0).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            movie.put(&first, 1, 0).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert!(!movie.put(&first, 0, 0).unwrap());
        assert_eq!(movie.store.head.get(2), FIRST);
        movie.restart();
        assert!(movie.pending.is_none() && !movie.is_writing());
        assert!(movie.put(&[0x88], 0, 0).is_err());
        let key = key([1280, 720]);
        assert!(movie.put(&key, 0, 0).unwrap());
        let file = [head_with([1280, 720], 60), piece(&key, 0)].concat();
        assert_eq!(movie.store.head.get(2), FIRST + file.len() as u32);
        assert_eq!(bytes(&seen, 0, file.len()), file);
        assert_eq!(movie.written(), 1);
    }

    #[test]
    fn half_the_rate_of_the_screen_needs_no_other_head_when_the_whole_follows() {
        assert_eq!([12, 24, 48, 50, 60].map(turns), [12, 24, 50, 50, 60]);
        for (half, whole) in [(30, 60), (25, 50)] {
            let (mut stream, seen) = stream(1 << 12);
            assert!(stream.put(&key(SIZE), 0, 0).unwrap());
            stream.set_rate(half, false);
            assert_eq!(bytes(&seen, 0, 32), head_with(SIZE, whole));
            for rate in [half, whole, half] {
                assert!(!stream.set_rate(rate, true));
            }
        }
    }

    #[test]
    fn a_head_waits_with_its_picture_and_goes_around_the_end_of_the_queue() {
        let (mut stream, seen) = stream(128);
        assert!(stream.put(&key(SIZE), 0, 0).unwrap());
        let end = 32 + 12 + key(SIZE).len();
        assert!(stream.set_rate(24, true));
        // A picture alone would fit.
        let next = later(true, 40);
        assert!(!stream.put(&next, 1, 0).unwrap() && !stream.put(&next, 1, 0).unwrap());
        assert_eq!(stream.store.head.get(2), FIRST + end as u32);
        stream.store.head.set(3, FIRST + end as u32);
        assert!(stream.put(&next, 1, 0).unwrap());
        let file = [head_with(SIZE, 24), piece(&next, 1)].concat();
        for (i, byte) in file.into_iter().enumerate() {
            assert_eq!(bytes(&seen, (end + i) % 128, 1), [byte], "{i}");
        }
        assert_eq!(stream.said, Some(24));
    }

    #[test]
    fn pieces_of_any_length_go_around_the_end_of_the_queue() {
        let (mut stream, seen) = stream(256);
        assert!(stream.put(&key(SIZE), 0, 0).unwrap());
        let mut end = 32 + 12 + key(SIZE).len();
        for length in 13..70 {
            let picture = later(true, length);
            let ticks = length as u64;
            // The decoder has read all but the last byte: this can be the one before a new word.
            stream.store.head.set(3, FIRST + (end as u32 - 1) % 256);
            assert!(stream.put(&picture, ticks, 0).unwrap());
            for (i, byte) in piece(&picture, ticks).into_iter().enumerate() {
                assert_eq!(bytes(&seen, (end + i) % 256, 1), [byte], "{length}, {i}");
            }
            end += 12 + length;
            assert_eq!(stream.store.head.get(2), FIRST + end as u32 % 256);
        }
    }

    #[test]
    fn a_piece_waits_until_all_of_it_fits_and_a_reader_that_has_everything_is_no_full_queue() {
        let (mut stream, seen) = stream(128);
        assert!(stream.put(&key(SIZE)[..12], 0, 0).unwrap());
        let end = 32 + 12 + 12;
        let long = later(true, 46);
        assert!(!stream.put(&long, 1, 0).unwrap());
        assert_eq!(bytes(&seen, end, 72), [0; 72]);
        assert_eq!(
            (stream.written(), stream.store.head.get(2)),
            (1, FIRST + 56)
        );
        // With one word more it fits. After that, the last word has two bytes.
        stream.store.head.set(3, FIRST + 4);
        assert!(stream.put(&long, 1, 0).unwrap());
        stream.store.head.set(3, FIRST + 114);
        assert!(stream.put(&long, 2, 0).unwrap());
        assert!(!stream.put(&long, 2, 0).unwrap());
        // More than the queue could ever have.
        assert!(stream.put(&later(true, 128), 3, 0).is_err());
    }

    #[test]
    fn a_picture_that_shows_an_earlier_one_never_gets_to_the_decoder() {
        let (mut stream, seen) = stream(1 << 12);
        assert!(stream.put(&key(SIZE), 0, 0).unwrap());
        let end = 32 + 12 + key(SIZE).len();
        // Alone, also with bytes behind it.
        for repeat in [&[0x88][..], &[0x8f, 0, 0, 0]] {
            assert!(stream.put(repeat, 1, 0).unwrap());
        }
        assert_eq!(stream.store.head.get(2), FIRST + end as u32);
        assert_eq!((stream.written(), stream.repeats()), (1, 2));
        // With others in one message, these go one by one and without the index.
        let (hidden, shown) = (later(false, 15), later(true, 13));
        let all = message(&[&shown, &[0x89], &hidden, &shown]);
        assert!(stream.put(&all, 5, 0).unwrap());
        let pieces = [&shown[..], &hidden, &shown].map(|picture| piece(picture, 5));
        let pieces = pieces.concat();
        assert_eq!(bytes(&seen, end, pieces.len()), pieces);
        assert_eq!((stream.written(), stream.repeats()), (3, 3));
        // One after a hidden picture would be missing in the pictures after it.
        assert!(stream.put(&message(&[&hidden, &[0x8a]]), 6, 0).is_err());
        assert!(stream.put(&hidden, 6, 0).unwrap());
        assert_eq!(stream.written(), 3);
        let error = stream.put(&[0x88], 7, 0).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
    }

    #[test]
    fn a_message_stays_whole_only_if_the_decoder_has_room_for_all_of_it() {
        let (mut stream, seen) = stream(1 << 12);
        assert!(stream.put(&key(SIZE), 0, 0).unwrap());
        let mut end = 32 + 12 + key(SIZE).len();
        let (hidden, shown) = (later(false, 15), later(true, 13));
        // A place that the decoder left empty goes in with another number.
        let mut other = Later {
            needs: [0, 1, 6],
            ..Default::default()
        };
        let empty = other.bytes();
        other.needs[2] = 1;
        let filled = other.bytes();
        for (pictures, expected) in [
            (vec![&hidden[..], &hidden, &shown], None),
            (vec![&hidden[..]; 4], Some(vec![&hidden[..]; 4])),
            (vec![&hidden[..], &[], &shown], Some(vec![&hidden, &shown])),
            (vec![&hidden[..], &empty], Some(vec![&hidden, &filled])),
            (vec![&[][..], &[]], Some(vec![])),
        ] {
            let whole = message(&pictures);
            let expected = expected.unwrap_or_else(|| vec![&whole]);
            let pieces = expected.into_iter().map(|bytes| piece(bytes, 5));
            let pieces = pieces.collect::<Vec<_>>().concat();
            assert!(stream.put(&whole, 5, 0).unwrap());
            assert_eq!(bytes(&seen, end, pieces.len()), pieces);
            end += pieces.len();
            assert_eq!(stream.store.head.get(2), FIRST + end as u32);
        }
        assert_eq!((stream.written(), stream.repeats()), (4, 0));
    }

    #[test]
    fn a_picture_that_gets_longer_leaves_its_message_and_the_index_stays_out() {
        let (mut stream, seen) = stream(1 << 12);
        let begins = |named| {
            let mut bytes = key_with(SIZE, &filter(named));
            // It is hidden.
            bytes[0] = 0x80;
            bytes
        };
        let shown = later(true, 13);
        assert!(
            stream
                .put(&message(&[&begins(None), &shown]), 5, 0)
                .unwrap()
        );
        let named = begins(Some([1, 0, -1, -1, 0, 0].map(Some)));
        assert_eq!(named.len(), begins(None).len() + 6);
        let file = [head_with(SIZE, 60), piece(&named, 5), piece(&shown, 5)].concat();
        assert_eq!(bytes(&seen, 0, file.len()), file);
        assert_eq!(stream.store.head.get(2), FIRST + file.len() as u32);
        assert_eq!((stream.written(), stream.repeats()), (1, 0));
    }

    #[test]
    fn what_the_decoder_has_only_changes_when_a_message_has_gone_in() {
        let (mut stream, _) = stream(256);
        let next = |set, length| {
            let mut bytes = Later {
                set,
                ..Default::default()
            }
            .bytes();
            bytes.resize(length, 7);
            bytes
        };
        assert!(stream.put(&key(SIZE), 0, 0).unwrap() && stream.put(&next(1, 60), 1, 0).unwrap());
        // It waits for room, and somebody jumps to another place meanwhile.
        assert!(!stream.put(&next(2, 150), 2, 0).unwrap());
        assert!(stream.put(&next(3, 13), 2, 0).unwrap());
        assert!(stream.put(&next(2, 13), 2, 0).is_err());
        for at in 2..4 {
            stream.store.head.set(at, FIRST);
        }
        stream.restart();
        assert!(stream.put(&next(0, 13), 3, 0).is_err());
        assert!(stream.put(&key(SIZE), 3, 0).unwrap() && stream.put(&next(2, 13), 4, 0).unwrap());
    }

    #[test]
    fn a_movie_begins_with_a_picture_that_stands_for_itself() {
        let (mut stream, _) = stream(1 << 12);
        assert!(stream.put(&later(true, 20), 0, 0).is_err());
        assert!(stream.put(&[0x88], 0, 0).is_err());
        assert!(stream.put(&key(SIZE), 0, 0).unwrap());
    }

    #[test]
    fn a_picture_is_late_only_if_the_decoder_has_it() {
        let (mut stream, _) = stream(1 << 12);
        for i in 0..10 {
            assert!(stream.put(&key(SIZE), 100 * i, 0).unwrap());
        }
        // Four are finished. The fifth has the time 400, and the one after it 500.
        assert!(!stream.are_late(4, 0, 399) && stream.are_late(4, 0, 400));
        assert!(!stream.are_late(4, 1, 499) && stream.are_late(4, 1, 500));
        assert!(!stream.are_late(9, 1, 5000) && !stream.are_late(10, 0, 5000));
        // The times of finished ones are forgotten with the next message.
        assert!(stream.put(&key(SIZE), 1000, 4).unwrap());
        assert_eq!(stream.times.len(), 7);
        assert!(!stream.are_late(4, 0, 399) && stream.are_late(4, 0, 400));
    }
}
