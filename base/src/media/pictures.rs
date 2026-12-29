// SPDX-License-Identifier: GPL-2.0-or-later
//! The queue of compressed pictures for the main video decoder, and the list of their times.
//!
//! `ring` has the parts that it shares with the sound. The decoder reads both by itself, a few
//! pictures ahead of the clock. Our processor may write the pictures and never read them, but
//! both sides read and write the header and the list. All addresses belong to the M60-D1.
//!
//! `Pictures` is for H.264 and HEVC, picture by picture, and `vp8` puts its own heads in front of
//! them. `stream` uses the same memory, `Store`, for VP9 and needs no list.
//!
//! A picture goes in with two steps: `write` puts its bytes where the decoder does not look yet, and
//! `publish` gives them to it, together with their time. For an ordinary movie `put` does both at once.
//! The pictures of a protected one are encrypted. Several of them can be written and wait there until
//! the sealed side has decrypted them in their place, see `sealed`.
use super::ring::{Bytes, Map, Queue, Table, Window, handoff};
use std::io::{Error, ErrorKind, Result};
use std::sync::atomic::Ordering;

/// The main video decoder's queue: where its header is, and where the times of the pictures.
pub(super) const HEADER: u32 = 0x0e88_0000;
pub(super) const TIMES: u32 = 0x0e88_6c64;
/// The compressed pictures, with the inclusive address of the last byte, as the decoder
/// counts them. Our processor finds the first one at `PICTURES`.
const VIDEO: [u32; 2] = [0x40c0_0000, 0x417f_ffff];
const PICTURES: u32 = 0x10c0_0000;
/// The list of times: two words for each picture, in ticks of 90 kHz. As many pairs of
/// addresses follow, then the size of the list and how many pictures have ever gone in and out.
const SLOTS: usize = 6300;
const RANGES: usize = 2 * SLOTS;
const SIZE: usize = 4 * SLOTS;
const WRITTEN: usize = SIZE + 1;
const TAKEN: usize = SIZE + 2;
/// The decoder reads in such blocks and is this much ahead of the picture that it works on.
const BLOCK: u32 = 512;
const AHEAD: u32 = 64;

/// The decoder reads ahead and must not come upon a new picture from behind. It also puts the end
/// of a movie there by itself.
const SPARE: u32 = 1024;
const HEADER_WINDOW: Window = Window::exchanged(HEADER, 5);
const TIMES_WINDOW: Window = Window::exchanged(TIMES, TAKEN + 1);
const PICTURES_WINDOW: Window = Window::written(VIDEO, PICTURES);

/// As much of a picture goes into the queue at once. On the TV that takes 6 ms, and 20 while a movie
/// in 4K plays. After that the sound and everything else on the chips thread get their turn.
pub(super) const STEP: usize = 128 * 1024;

/// The memory for the compressed pictures of one movie, with its header.
pub(super) struct Store {
    /// The first address, the last one, where we write next and where the decoder reads next.
    pub head: Table,
    pub queue: Queue,
    pub bytes: Bytes,
    /// How much of the next picture is there already, and how long that one is. The decoder does not
    /// know about it yet.
    begun: (usize, usize),
    /// Where the next one goes if whole pictures are there that the decoder does not know about.
    next: Option<u32>,
}

impl Store {
    /// The decoder has to be configured. Before that, its header has no meaning.
    pub fn open() -> Result<Self> {
        let head = Table(Map::open(HEADER_WINDOW)?);
        let queue = Queue::empty(head.read(), &[VIDEO], SPARE)?;
        let bytes = Bytes(Map::open(PICTURES_WINDOW)?);
        Ok(Self::new(head, queue, bytes))
    }

    /// Nothing is on its way into this queue yet.
    pub fn new(head: Table, queue: Queue, bytes: Bytes) -> Self {
        Self {
            head,
            queue,
            bytes,
            begun: (0, 0),
            next: None,
        }
    }

    /// The header as it will be when the decoder knows about everything that is there.
    fn header(&self) -> [u32; 4] {
        let [start, end, write, read] = self.head.read();
        [start, end, self.next.unwrap_or(write), read]
    }

    /// Write whole words where the decoder does not look yet, for a header like this, but no more
    /// than one `STEP`. Returns the address after them, or nothing if there is no room yet or
    /// something is left. Then the same words have to come again, see `is_writing`.
    pub fn write(&mut self, head: [u32; 4], words: &[u8]) -> Result<Option<u32>> {
        let length = words.len();
        let from = match self.begun {
            (from, of) if of == length => from,
            _ => 0,
        };
        let step = from..length.min(from + STEP);
        let mut place = 0;
        let end = self.queue.write(head, words, |i, part| {
            let [from, to] = [step.start, step.end].map(|at| at.clamp(place, place + part.len()));
            self.bytes
                .copy(i + (from - place) / 4, &part[from - place..to - place]);
            place += part.len();
        })?;
        let is_over = end.is_none() || step.end == length;
        self.begun = if is_over { (0, 0) } else { (step.end, length) };
        Ok(end.filter(|_| is_over))
    }

    /// Whether only a part of the last picture is there. The rest of it has its room.
    pub fn is_writing(&self) -> bool {
        self.begun != (0, 0)
    }

    /// The last picture does not go on, and the queue is empty.
    pub fn restart(&mut self) {
        self.begun = (0, 0);
        self.next = None;
    }

    /// Whether the queue is empty, and the next word goes to its start.
    pub fn is_at_start(&self) -> bool {
        let [start, _, write, read]: [u32; 4] = self.head.read();
        [write, read] == [start; 2]
    }

    /// Everything up to this address is for the decoder now. It can begin with it at once.
    pub fn publish(&mut self, end: u32) {
        handoff(Ordering::Release);
        self.head.set(2, end);
        self.next.take_if(|next| *next == end);
    }
}

/// In which order the decoder wants the times of the pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Order {
    /// H.264 and VP8: it gives a picture its time only when it hands it to the display. It takes the
    /// pictures in the order in which they are shown, and for each one the next unused entry of
    /// the list that covers the place up to which it had read. So the addresses in the list stay
    /// in the order of the stream, while the times beside them have to be in the order of the
    /// display.
    Display,
    /// HEVC: each picture gets the time beside its own place, which has to be exact.
    Stream,
}

/// Compressed pictures for the video decoder, and their times.
///
/// The two counts only ever go up. Their rest by `SLOTS` is the place in the list.
pub(super) struct Pictures {
    store: Store,
    times: Table,
    order: Order,
    /// How many entries of the list belong to earlier movies.
    before: u32,
    /// How many pictures are written that the decoder does not know about.
    waiting: usize,
}

/// Where a picture is in the queue: its first address and the one behind it, as the decoder counts
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place([u32; 2]);

impl Place {
    /// The first address as our processor counts it. The sealed side does the same.
    pub fn start(self) -> u32 {
        self.0[0] - VIDEO[0] + PICTURES
    }
}

/// The display can count more than one handoff per picture after
/// a flush. Only remove an excess demonstrated by an actual timestamp.
/// Count ambiguous ties and all preroll in favour of the hardware.
fn surplus(shown: u32, last_ms: u64, times: impl IntoIterator<Item = u64>) -> u32 {
    let mut matched = false;
    let mut due = 0;
    for ticks in times {
        if ticks == 0 || ticks >= 1 << 33 {
            return 0;
        }
        let ms = ticks / 90;
        matched |= ms == last_ms;
        due += u32::from(ms <= last_ms);
    }
    if matched && last_ms != 0 {
        shown.saturating_sub(due)
    } else {
        0
    }
}

impl Pictures {
    /// The decoder has to be configured.
    pub fn open(order: Order) -> Result<Self> {
        let store = Store::open()?;
        let times = Table(Map::open(TIMES_WINDOW)?);
        if times.get(SIZE) != SLOTS as u32 || times.get(WRITTEN) != times.get(TAKEN) {
            return Err(Error::other("unexpected list of picture times"));
        }
        let mut pictures = Self {
            store,
            times,
            order,
            before: 0,
            waiting: 0,
        };
        pictures.restart();
        Ok(pictures)
    }

    /// Another movie begins, and nothing of the last one is left. The list goes on.
    pub fn restart(&mut self) {
        [self.before, _] = self.entries();
        self.store.restart();
        self.waiting = 0;
    }

    /// Hand over one whole access unit. The decoder can begin with it at once. The answer is false
    /// if there is no room for it yet, or if only a part of it is there. Then it has to come again.
    pub fn put(&mut self, data: &mut Vec<u8>, ticks: u64) -> Result<bool> {
        if self.waiting != 0 {
            // The decoder would read those as well.
            return Err(Error::other("a picture cannot pass those that wait"));
        }
        let Some(place) = self.write(data)? else {
            return Ok(false);
        };
        self.publish(place, ticks);
        Ok(true)
    }

    /// Write one whole access unit where the decoder does not look. It waits there for `publish`, and
    /// so does every later one. Nothing if there is no room for it yet, or if only a part of it is
    /// there. Then it has to come again.
    pub fn write(&mut self, data: &mut Vec<u8>) -> Result<Option<Place>> {
        let [written, taken] = self.entries();
        match written.wrapping_sub(taken) as usize {
            count @ ..=SLOTS if count + self.waiting >= SLOTS => return Ok(None),
            ..SLOTS => {}
            _ => return Err(ErrorKind::InvalidData.into()),
        }
        let place = self.store(data)?;
        if let Some([_, end]) = place {
            self.store.next = Some(end);
            self.waiting += 1;
        }
        Ok(place.map(Place))
    }

    /// Give the oldest of the pictures that wait to the decoder. It can begin with it at once.
    pub fn publish(&mut self, Place([start, end]): Place, ticks: u64) {
        self.waiting -= 1;
        let [written, taken] = self.entries();
        let at = RANGES + 2 * slot(written);
        self.times.set(at, start);
        let mut place = written;
        // A zero would mean that there is no time.
        let ticks = ticks.max(1);
        match self.order {
            Order::Stream => self.times.set(at + 1, end),
            Order::Display => {
                self.times.set(at + 1, self.covered(end));
                // No picture that the decoder already shows can come after this one, so it does
                // not look at the entries that move.
                while place != taken && self.time(place.wrapping_sub(1)) > ticks {
                    self.set_time(place, self.time(place.wrapping_sub(1)));
                    place = place.wrapping_sub(1);
                }
            }
        }
        self.set_time(place, ticks);
        // A decoder that sees the bytes must find their time.
        handoff(Ordering::Release);
        self.times.set(WRITTEN, written.wrapping_add(1));
        self.store.publish(end);
    }

    /// The first and the last address of the queue as our processor counts them.
    pub fn queue(&self) -> [u32; 2] {
        [PICTURES, PICTURES + (self.store.queue.size - 1)]
    }

    /// Hand over something that is no picture, or nothing at all if there is no room yet. The
    /// decoder does not look for a time of it.
    pub fn add(&mut self, data: &mut Vec<u8>) -> Result<bool> {
        let Some([_, end]) = self.store(data)? else {
            return Ok(false);
        };
        self.store.publish(end);
        Ok(true)
    }

    /// Write the bytes. Returns the first address and the one after the last when all are there.
    fn store(&mut self, data: &mut Vec<u8>) -> Result<Option<[u32; 2]>> {
        // A NAL unit may have zeros after it, and the memory takes only whole words.
        data.resize(data.len().next_multiple_of(4), 0);
        let head = self.store.header();
        let end = self.store.write(head, data)?;
        Ok(end.map(|end| [head[2], end]))
    }

    /// The last address up to which the decoder can have read when it is done with a picture
    /// that ends here. This can lie before the start of the picture, at the begin of the queue.
    fn covered(&self, end: u32) -> u32 {
        let queue = &self.store.queue;
        let read = (end - queue.start).next_multiple_of(BLOCK) + AHEAD;
        queue.start + read % queue.size
    }

    fn time(&self, count: u32) -> u64 {
        let [low, high] = [0, 1].map(|half| self.times.get(2 * slot(count) + half));
        u64::from(high) << 32 | u64::from(low)
    }

    fn set_time(&self, count: u32, ticks: u64) {
        self.times.set(2 * slot(count), ticks as u32);
        self.times.set(2 * slot(count) + 1, (ticks >> 32) as u32);
    }

    pub fn is_writing(&self) -> bool {
        self.store.is_writing()
    }

    /// Whether nothing is in the queue and the next picture goes to its start. The decoder leaves
    /// it like that when it has thrown everything away.
    pub fn is_at_start(&self) -> bool {
        let [written, taken] = self.entries();
        self.store.is_at_start() && written == taken
    }

    /// The entries of the list: how many were written, and how many the decoder has taken.
    fn entries(&self) -> [u32; 2] {
        [WRITTEN, TAKEN].map(|i| self.times.get(i))
    }

    /// How many pictures of this movie have gone in, and how many of them have come out of the
    /// decoder. It takes the entry of an H.264 picture when it hands that on. One that comes in two
    /// halves still has only one entry, whatever the decoder counts. The entries of HEVC go as soon
    /// as it has read the bytes, dozens of pictures ahead, so there its own count is the right one:
    /// it has finished `decoded` pictures.
    pub fn counts(&self, decoded: u32) -> [u32; 2] {
        let [written, taken] = self.entries().map(|count| count.wrapping_sub(self.before));
        match self.order {
            Order::Display => [written, taken],
            Order::Stream => [written, decoded],
        }
    }

    /// The first times are still in the ring. Check both display order and stream order.
    pub fn opening_surplus(&self, shown: u32, last_ms: u64, limit: u32) -> u32 {
        let written = self.entries()[0].wrapping_sub(self.before);
        if written > limit || written as usize > SLOTS {
            return 0;
        }
        surplus(
            shown,
            last_ms,
            (0..written).map(|n| self.time(self.before.wrapping_add(n))),
        )
    }

    /// Whether so many pictures that have not come out yet had their time already. After a seek the
    /// decoder leaves some out that it cannot make, so its count can be a little behind.
    pub fn are_late(&self, decoded: u32, count: u32, ticks: u64) -> bool {
        let [written, done] = self.counts(decoded);
        let waiting = written.wrapping_sub(done) as i32;
        let next = self.before.wrapping_add(done).wrapping_add(count);
        waiting > count as i32 && self.time(next) <= ticks
    }
}

fn slot(count: u32) -> usize {
    count as usize % SLOTS
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::ring::tests::{blank, guarded};
    use super::*;

    /// The first address of every queue here.
    pub(in crate::media) const FIRST: u32 = VIDEO[0];

    /// Nothing, at the start of the queue.
    impl Default for Place {
        fn default() -> Self {
            Self([FIRST; 2])
        }
    }

    /// A small memory whose bytes can be read back, for the tests alone.
    pub(in crate::media) fn store(size: u32, spare: u32) -> (Store, Table) {
        let bytes = blank(Window::exchanged(PICTURES, size as usize / 4));
        let seen = Table(bytes.again());
        let store = Store {
            head: Table(blank(HEADER_WINDOW)),
            queue: Queue {
                start: FIRST,
                size,
                spare,
            },
            bytes: Bytes(bytes),
            begun: (0, 0),
            next: None,
        };
        let head = [FIRST, FIRST + size - 1, FIRST, FIRST];
        for (i, word) in head.into_iter().enumerate() {
            store.head.set(i, word);
        }
        (store, seen)
    }

    /// So many bytes of that memory, from this one on.
    pub(in crate::media) fn bytes(seen: &Table, from: usize, count: usize) -> Vec<u8> {
        let words = (from / 4..(from + count).div_ceil(4)).map(|i| seen.get(i));
        let all: Vec<_> = words.flat_map(|word| word.to_le_bytes()).collect();
        all[from % 4..][..count].to_vec()
    }

    #[test]
    fn the_pictures_can_only_be_written_and_their_times_also_read() {
        for window in [HEADER_WINDOW, TIMES_WINDOW, PICTURES_WINDOW] {
            guarded(window);
        }
        assert_eq!(
            PICTURES_WINDOW,
            Window::written([0, (12 << 20) - 1], PICTURES)
        );
        assert_eq!(HEADER_WINDOW, Window::exchanged(HEADER, 5));
        let [start, end] = VIDEO;
        assert!(Queue::empty([start, end, start, start], &[VIDEO], SPARE).is_ok());
        // Before the decoder is configured, the header of a TV holds this.
        assert!(Queue::empty([u32::MAX; 4], &[VIDEO], SPARE).is_err());
    }

    /// The same with an empty list of times.
    pub(in crate::media) fn pictures(size: u32, spare: u32, order: Order) -> (Pictures, Table) {
        let (store, seen) = store(size, spare);
        let times = Table(blank(TIMES_WINDOW));
        times.set(SIZE, SLOTS as u32);
        let queue = Pictures {
            store,
            times,
            order,
            before: 0,
            waiting: 0,
        };
        (queue, seen)
    }

    /// The time of a picture in the list, and the place that belongs to it.
    pub(in crate::media) fn entry(pictures: &Pictures, count: u32) -> (u64, [u32; 2]) {
        let at = RANGES + 2 * slot(count);
        let place = [at, at + 1].map(|i| pictures.times.get(i) - FIRST);
        (pictures.time(count), place)
    }

    /// The decoder has read everything and given so many pictures to the display.
    pub(in crate::media) fn finish(pictures: &Pictures, count: u32) {
        pictures.times.set(TAKEN, count);
        pictures.store.head.set(3, pictures.store.head.get(2));
    }

    #[test]
    fn excess_handoffs_need_a_matching_time_in_the_current_movie() {
        // The chip's first report after a jump. A later decode can
        // precede an earlier one in the HEVC input list.
        let t = [1032, 1073, 1115, 1156, 1198].map(|ms| ms * 90_u64);
        assert_eq!(surplus(4, 1073, t), 2);
        assert_eq!(surplus(5, 1115, [t[0], t[3], t[2], t[1], t[4]]), 2);
        assert_eq!(surplus(3, 1073, t), 1);
        // An actual loss, repeated times and an unknown stamp.
        assert_eq!(surplus(1, 1073, t), 0);
        assert_eq!(surplus(3, 1073, [t[0], t[1], t[1] + 30]), 0);
        assert_eq!(surplus(6, 1055, t), 0);
        assert_eq!(surplus(4, 1073, [0, t[1]]), 0);
        assert_eq!(surplus(4, 1073, [1_u64 << 33, t[1]]), 0);
        assert_eq!(surplus(2, 0, [1]), 0);
        assert_eq!(surplus(3, 1073, [1, t[0], t[1]]), 0);
    }

    #[test]
    fn the_opening_count_covers_a_full_second_at_sixty() {
        let limit = super::super::video::OPENING_TIMES;
        for order in [Order::Display, Order::Stream] {
            let (mut queue, _) = pictures(512, 1, order);
            for i in 0..=limit {
                let ticks = 1032 * 90 + u64::from(i) * 1500;
                assert!(queue.put(&mut vec![1, 2, 3], ticks).unwrap());
                if i == 59 || i + 1 == limit {
                    assert_eq!(queue.opening_surplus(4, 1048, limit), 2);
                    assert_eq!(queue.opening_surplus(2, 1048, limit), 0);
                    assert_eq!(queue.opening_surplus(4, 1047, limit), 0);
                }
            }
            assert_eq!(queue.opening_surplus(4, 1048, limit), 0);
        }
    }

    #[test]
    fn the_first_handoffs_can_span_the_end_of_the_time_list() {
        for order in [Order::Display, Order::Stream] {
            let (mut queue, _) = pictures(20, 1, order);
            let start = SLOTS as u32 - 1;
            queue.times.set(WRITTEN, start);
            queue.times.set(TAKEN, start);
            queue.restart();
            assert_eq!(queue.opening_surplus(4, 1073, 2), 0);
            for ms in [1032, 1073_u64] {
                assert!(queue.put(&mut vec![1, 2, 3], ms * 90).unwrap());
            }
            assert_eq!(queue.opening_surplus(4, 1073, 2), 2);
            assert_eq!(queue.opening_surplus(4, 1073, 1), 0);
            finish(&queue, start + 2);
            queue.restart();
            assert_eq!(queue.opening_surplus(4, 1073, 2), 0);
        }
    }

    #[test]
    fn a_picture_and_its_time_wrap_together_or_both_wait() {
        let (mut queue, seen) = pictures(16, 1, Order::Display);
        let head = Table(queue.store.head.0.again());
        let times = Table(queue.times.0.again());
        head.set(2, VIDEO[0] + 12);
        head.set(3, VIDEO[0] + 4);
        // The last place of the list, after so many times around.
        let last = 5 * SLOTS as u32 - 1;
        times.set(WRITTEN, last);
        times.set(TAKEN, last - 2);
        for count in [last - 2, last - 1] {
            queue.set_time(count, 5);
        }
        let ticks = (1 << 32) + 7;
        let mut data = vec![1, 2, 3, 4, 5];
        // As much as there is room for. A full queue would look like an empty one.
        assert!(!queue.put(&mut data, ticks).unwrap());
        head.set(3, VIDEO[0] + 5);
        times.set(TAKEN, last - SLOTS as u32);
        // Room for the bytes, but not for the time.
        assert!(!queue.put(&mut data, ticks).unwrap());
        assert_eq!((head.get(2), seen.get(3)), (VIDEO[0] + 12, 0));
        assert_eq!(queue.entries(), [last, last - SLOTS as u32]);
        assert_eq!(queue.time(last), 0);
        times.set(TAKEN, last - SLOTS as u32 - 1);
        assert!(queue.put(&mut data, ticks).is_err());
        times.set(TAKEN, last - 2);
        assert!(queue.put(&mut data, ticks).unwrap());
        assert_eq!(head.get(2), VIDEO[0] + 4);
        assert_eq!([seen.get(3), seen.get(0)], [0x0403_0201, 5]);
        // The counts go on beyond the end of the list. Its places start again.
        assert_eq!(queue.entries(), [last + 1, last - 2]);
        assert_eq!([times.get(2 * SLOTS - 2), times.get(2 * SLOTS - 1)], [7, 1]);
        assert_eq!(times.get(SIZE - 2), VIDEO[0] + 12);
        head.set(3, VIDEO[0] + 4);
        assert!(queue.put(&mut vec![0, 0, 1, 9], ticks + 1).unwrap());
        assert_eq!([times.get(0), times.get(1)], [8, 1]);
        assert_eq!(queue.entries(), [last + 2, last - 2]);
    }

    #[test]
    fn a_queue_is_at_its_start_again_when_the_decoder_has_emptied_it() {
        let (mut queue, seen) = pictures(1 << 14, 1024, Order::Display);
        assert!(queue.is_at_start());
        for time in 1..=3 {
            assert!(queue.put(&mut vec![time as u8; 8], time).unwrap());
        }
        assert!(!queue.is_at_start());
        // First the list, then the bytes.
        queue.times.set(TAKEN, 3);
        assert!(!queue.is_at_start());
        queue.store.head.set(3, VIDEO[0]);
        assert!(!queue.is_at_start());
        queue.store.head.set(2, VIDEO[0]);
        assert!(queue.is_at_start());
        // The counts go on, and so do the places in the list.
        assert!(queue.put(&mut vec![9; 4], 7).unwrap());
        assert_eq!((queue.entries(), queue.time(3)), ([4, 3], 7));
        assert_eq!(seen.get(0), 0x0909_0909);
        // Only the count of the next movie begins again.
        queue.times.set(TAKEN, 4);
        queue.restart();
        assert!(queue.put(&mut vec![9; 4], 5).unwrap());
        assert_eq!((queue.entries(), queue.counts(0)), ([5, 4], [1, 0]));
        assert!(!queue.are_late(0, 0, 4) && queue.are_late(0, 0, 5));
    }

    /// A picture in which every word is the number of its place, from this one on.
    fn counted(first: u32, bytes: usize) -> Vec<u8> {
        let words = first..first + bytes as u32 / 4;
        words.flat_map(u32::to_le_bytes).collect()
    }

    #[test]
    fn a_large_picture_comes_in_steps_and_counts_when_all_of_it_is_there() {
        const WORDS: usize = STEP;
        let (mut queue, seen) = pictures(4 * WORDS as u32, 1024, Order::Stream);
        // The second step goes around the end of the queue.
        let first = WORDS - STEP / 4 * 3 / 2;
        let start = FIRST + 4 * first as u32;
        queue.store.head.set(2, start);
        queue.store.head.set(3, start);
        let mut data = counted(1, 2 * STEP + 100);
        let words = data.len() / 4;
        let written = |i: usize| seen.get((first + i) % WORDS) == 1 + i as u32;
        for steps in 1..=2 {
            assert!(!queue.put(&mut data, 90).unwrap() && queue.is_writing());
            let end = steps * STEP / 4;
            assert!((0..end).all(written) && !written(end));
            assert_eq!((queue.store.head.get(2), queue.entries()), (start, [0, 0]));
        }
        assert!(queue.put(&mut data, 90).unwrap() && !queue.is_writing());
        assert!((0..words).all(written));
        let end = FIRST + 4 * ((first + words) % WORDS) as u32;
        assert_eq!((queue.store.head.get(2), queue.entries()), (end, [1, 0]));
        assert_eq!((queue.time(0), queue.times.get(RANGES)), (90, start));
        // Without room not even the first step goes in.
        assert!(!queue.put(&mut counted(1, 2 * STEP), 180).unwrap() && !queue.is_writing());
    }

    #[test]
    fn half_a_picture_is_forgotten_when_another_movie_begins() {
        let (mut queue, seen) = pictures(4 * STEP as u32, 1024, Order::Display);
        assert!(!queue.put(&mut counted(1, 2 * STEP), 90).unwrap() && queue.is_writing());
        queue.restart();
        assert!(!queue.is_writing() && queue.is_at_start());
        let mut other = counted(1_000_000, 2 * STEP);
        assert!(!queue.put(&mut other, 7).unwrap() && queue.put(&mut other, 7).unwrap());
        assert_eq!((seen.get(0), queue.time(0)), (1_000_000, 7));
        assert_eq!(queue.store.head.get(2), FIRST + 2 * STEP as u32);
    }

    #[test]
    fn times_follow_the_display_and_places_the_stream() {
        let (mut queue, _) = pictures(1 << 14, 1024, Order::Display);
        // The order of a stream with pictures that need a later one.
        let stream = [0u64, 9, 3, 6, 18, 12, 15, 27, 21, 24];
        for (i, time) in stream.into_iter().enumerate() {
            let mut data = vec![7; 4 * (i + 1)];
            assert!(queue.put(&mut data, time).unwrap());
            // The first ones are on their way to the display.
            if i == 6 {
                queue.times.set(TAKEN, 4);
            }
        }
        let list: Vec<_> = (0..10).map(|i| queue.time(i)).collect();
        assert_eq!(list, [1, 3, 6, 9, 12, 15, 18, 21, 24, 27]);
        let mut start = VIDEO[0];
        for i in 0..10 {
            assert_eq!(queue.times.get(RANGES + 2 * i), start);
            // All of it is in the first block.
            assert_eq!(queue.times.get(RANGES + 2 * i + 1), VIDEO[0] + 512 + 64);
            start += 4 * (i as u32 + 1);
        }
        // An older time than the display has reached moves only what nobody uses yet.
        assert!(queue.put(&mut vec![7; 4], 2).unwrap());
        let list: Vec<_> = (0..11).map(|i| queue.time(i)).collect();
        assert_eq!(list, [1, 3, 6, 9, 2, 12, 15, 18, 21, 24, 27]);
        // The decoder has these seven, and keeps up to six back. The last one is due at 27.
        assert!(!queue.are_late(0, 6, 26) && queue.are_late(0, 6, 27));
        assert!(!queue.are_late(0, 7, 1000));
    }

    #[test]
    fn the_decoder_hears_of_a_picture_that_waits_only_when_it_is_published() {
        for order in [Order::Display, Order::Stream] {
            let (mut queue, seen) = pictures(1 << 12, 1024, order);
            assert!(queue.put(&mut vec![1; 8], 50).unwrap());
            let known = |queue: &Pictures| (queue.store.head.read::<4>(), queue.entries());
            let before = known(&queue);
            let places = [2, 3, 4].map(|byte| queue.write(&mut vec![byte; 6]).unwrap().unwrap());
            // They are there, one behind the other, and in whole words.
            assert_eq!(places.map(|place| place.start() - PICTURES), [8, 16, 24]);
            assert_eq!(bytes(&seen, 12, 8), [2, 2, 0, 0, 3, 3, 3, 3]);
            assert_eq!(known(&queue), before);
            // Nothing passes them, or the decoder would get them, too.
            assert!(queue.put(&mut vec![5; 4], 90).is_err());
            for (i, (place, ticks)) in places.into_iter().zip([60, 80, 70]).enumerate() {
                queue.publish(place, ticks);
                let end = FIRST + 16 + 8 * i as u32;
                assert_eq!(
                    (queue.store.head.get(2), queue.entries()),
                    (end, [i as u32 + 2, 0])
                );
            }
            let list = [0, 1, 2, 3].map(|i| queue.time(i));
            let in_order = [50, 60, 70, 80];
            assert_eq!(
                list,
                if order == Order::Display {
                    in_order
                } else {
                    [50, 60, 80, 70]
                }
            );
            assert!(queue.put(&mut vec![5; 4], 90).unwrap());
        }
    }

    #[test]
    fn pictures_that_wait_take_room_and_are_forgotten_with_the_movie() {
        let (mut queue, _) = pictures(64, 8, Order::Display);
        // The list has room for one more, and the queue for a few.
        let times = Table(queue.times.0.again());
        times.set(WRITTEN, SLOTS as u32 - 2);
        assert!(queue.write(&mut vec![1; 16]).unwrap().is_some());
        assert!(queue.write(&mut vec![1; 16]).unwrap().is_some());
        assert_eq!(queue.write(&mut vec![1; 16]).unwrap(), None);
        times.set(TAKEN, 5);
        assert!(queue.write(&mut vec![1; 16]).unwrap().is_some());
        assert_eq!(queue.write(&mut vec![1; 16]).unwrap(), None);
        // The decoder never knew about them, so its queue is still empty.
        times.set(TAKEN, SLOTS as u32 - 2);
        assert!(queue.is_at_start());
        queue.restart();
        let place = queue.write(&mut vec![1; 16]).unwrap().unwrap();
        assert_eq!(place.start(), PICTURES);
    }

    #[test]
    fn hevc_has_each_time_beside_the_exact_place_of_its_picture() {
        let (mut queue, _) = pictures(1 << 12, 1024, Order::Stream);
        queue.store.head.set(2, FIRST + 4080);
        queue.store.head.set(3, FIRST + 4080);
        let mut start = FIRST + 4080;
        for (i, time) in [0u64, 9, 3, 6].into_iter().enumerate() {
            assert!(queue.put(&mut vec![7; 7], time).unwrap());
            // The bytes that fill the last word belong to the picture. The queue begins again.
            let end = FIRST + (start - FIRST + 8) % 4096;
            let [from, to] = [0, 1].map(|end| queue.times.get(RANGES + 2 * i + end));
            assert_eq!([from, to], [start, end]);
            assert_eq!(queue.time(i as u32), time.max(1));
            start = end;
        }
    }

    #[test]
    fn the_place_up_to_which_a_picture_is_read_wraps_with_the_queue() {
        let (queue, _) = pictures(4096, 1024, Order::Display);
        let at = |end| queue.covered(VIDEO[0] + end) - VIDEO[0];
        assert_eq!([at(4), at(512), at(516)], [576, 576, 1088]);
        // The next block is at the begin again, and so is the end of the last picture there.
        assert_eq!([at(3588), at(4092), at(0)], [64, 64, 64]);
        // Two pictures of the greatest size fit, with room to spare.
        let size = VIDEO[1] + 1 - VIDEO[0];
        assert!(2 * lumo_line::cast::media::PICTURE < (size - SPARE) as usize);
        assert!(size.is_multiple_of(BLOCK));
    }
}
