// SPDX-License-Identifier: GPL-2.0-or-later
//! What a Dolby Vision movie says about the light of each picture, on its way to the decoder.
//!
//! Such a movie is HEVC with one more unit in each picture. That unit describes how bright the
//! picture is meant to be and what its colors are. The core for HEVC does not know it. The decoder
//! takes it from a second queue, works it out and hands it to the picture processor together with
//! the picture of the same time.
//!
//! There are two sorts. In one, the values of the pictures mean nothing without the description. The
//! other has an ordinary HDR picture, and the description only refines that. `is_needed` tells the
//! first one from the others by the first picture. `Descriptions` takes the units out of all
//! pictures and puts them into that queue. The decoder only looks there in a way of working that
//! `video` has to choose before the start. It leaves out each picture then whose description is not
//! there or not to its liking. So only a movie that needs them gets it, and the others play as what
//! they are without them. The picture processor is not fast enough for every one, see `check_rate`.
//!
//! The queue has the same form as the one in `pictures`, and the same guard: our processor may write
//! its bytes and never read them. Only the chips thread uses it. The decoder empties it together with
//! the one of the pictures, but goes on reading a little later, see `Descriptions::restart`.
use super::pictures::Store;
use super::ring::{Bytes, Map, Queue, Table, Window};
use super::{Turn, call};
use crate::chip::Chip;
use lumo_line::cast::video::DOLBY_VISION;
use std::io::{Error, ErrorKind, Result};
use std::ops::Range;

/// The type of an HEVC unit is in the middle of the first of its two bytes. These two have no
/// meaning for the standard. Dolby Vision uses the first for the description and the other one for
/// a second layer of the picture.
const DESCRIPTION: u8 = 62;
const SECOND_LAYER: u8 = 63;
const HEAD: usize = 2;
/// Every description begins with this byte.
const FIRST_BYTE: u8 = 0x19;

/// Where the decoder has the header of this queue, and the queue itself with the inclusive address
/// of its last byte, as the decoder counts. Our processor finds the first byte at `BYTES`.
const HEADER: u32 = 0x0e8b_1b5c;
const QUEUE: [u32; 2] = [0x4218_0000, 0x4227_ffff];
const BYTES: u32 = 0x1218_0000;
const HEADER_WINDOW: Window = Window::exchanged(HEADER, 4);
const BYTES_WINDOW: Window = Window::written(QUEUE, BYTES);
/// A full queue would look like an empty one.
const SPARE: u32 = 4;
/// The decoder has room for so many bytes of one packet. Descriptions have some hundred.
const LONGEST: usize = 4096;

/// Where the units of a picture in Annex B begin, each with its start code and the zeros before
/// that.
fn begins(data: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = 2;
    while let Some(&byte) = data.get(at) {
        // Any other byte is in no start code, so none can end at the next two places either.
        at += match byte {
            0 => 1,
            1 if data[at - 2..at] == [0, 0] => {
                let zeros = data[..at].iter().rev().take_while(|&&byte| byte == 0);
                found.push(at - zeros.count());
                3
            }
            _ => 3,
        };
    }
    found
}

/// The unit in this part of a picture, without its start code.
fn unit(part: &[u8]) -> &[u8] {
    let code = part.iter().position(|&byte| byte == 1);
    code.map_or(&[], |code| &part[code + 1..])
}

fn kind(unit: &[u8]) -> Option<u8> {
    unit.first().map(|byte| byte >> 1 & 63)
}

/// The parts of a picture that the core for HEVC does not know, each with the kind of its unit.
fn unknown(data: &[u8]) -> Vec<(u8, Range<usize>)> {
    let begins = begins(data);
    let ends = begins.iter().skip(1).copied().chain([data.len()]);
    let parts = begins.iter().copied().zip(ends).map(|(from, to)| from..to);
    parts
        .filter_map(|part| Some((kind(unit(&data[part.clone()]))?, part)))
        .filter(|(kind, _)| matches!(*kind, DESCRIPTION | SECOND_LAYER))
        .collect()
}

/// The description among these parts, without the head of its unit.
fn description<'a>(data: &'a [u8], parts: &[(u8, Range<usize>)]) -> Option<&'a [u8]> {
    let (_, part) = parts.iter().find(|(kind, _)| *kind == DESCRIPTION)?;
    unit(&data[part.clone()]).get(HEAD..)
}

/// Whether this picture has a description and means nothing without it. Four bits say which sort of
/// movie it is, and 0 stands for this one. Apps call it profile 5.
pub(super) fn is_needed(data: &[u8]) -> bool {
    let description = description(data, &unknown(data));
    matches!(description, Some([FIRST_BYTE, _, _, sort, ..]) if sort >> 3 & 15 == 0)
}

/// Whether the picture processor can work out the light of so many pictures per second, if anybody
/// knows how many they are. The decoder takes more, and the screen would show half of each.
pub(super) fn check_rate(rate: Option<u32>) -> Result<()> {
    match rate {
        Some(rate) if rate > DOLBY_VISION.into() => {
            let what = format!("{rate} per second in Dolby Vision");
            Err(Error::new(ErrorKind::Unsupported, what))
        }
        _ => Ok(()),
    }
}

/// The decoder may choose its output rate from the compressed
/// sequence even when the sender supplies slower presentation times.
pub(super) fn check_headers(data: &[u8]) -> Result<()> {
    for header in lumo_line::cast::video::hevc::headers(data).flatten() {
        check_rate(header.rate)?;
    }
    Ok(())
}

/// Judge six intervals in presentation order. A reference picture
/// can arrive before the pictures made from it. Remember a full
/// extra HEVC picture store so it cannot widen every measured span.
const VISION_SAMPLES: usize = 7;
const HISTORY: usize = VISION_SAMPLES + 16;

#[derive(Default)]
pub(super) struct Rate {
    times: [i64; HISTORY],
    count: usize,
    next: usize,
}

impl Rate {
    pub fn note(&mut self, pts: i64) -> Result<()> {
        // A full decoder can make the sender offer a packet again.
        if self.times[..self.count].contains(&pts) {
            return Ok(());
        }
        self.times[self.next] = pts;
        self.next = (self.next + 1) % HISTORY;
        self.count = (self.count + 1).min(HISTORY);
        if self.count < VISION_SAMPLES {
            return Ok(());
        }

        // A movie can jump backwards. Retire by arrival, sorting only a
        // local copy. Missing pictures or gaps can only lengthen a span.
        let mut ordered = self.times;
        let recent = &mut ordered[..self.count];
        recent.sort_unstable();
        let intervals = (VISION_SAMPLES - 1) as u64 * 1_000_000;
        // Either endpoint may have been rounded to whole milliseconds.
        let minimum = intervals / u64::from(DOLBY_VISION) - 1_000;
        for group in recent.windows(VISION_SAMPLES) {
            let span = group[VISION_SAMPLES - 1].abs_diff(group[0]);
            if span < minimum {
                return check_rate(Some(intervals.div_ceil(span) as u32));
            }
        }
        Ok(())
    }
}

/// The description in the form in which films carry everything that has a time: a packet of an
/// elementary stream (ISO/IEC 13818-1) with the time of the picture in ticks of 90 kHz. The unit
/// follows in Annex B, but without the two bytes of its head. There is none for one that is longer
/// than the decoder takes.
fn packet(description: &[u8], ticks: u64) -> Option<Vec<u8>> {
    const BEGIN: [u8; 4] = [0, 0, 1, 0xe0];
    // There is a time, and it takes five bytes.
    const HAS_TIME: [u8; 3] = [0x80, 0x80, 5];
    // The 33 bits come in three pieces, each with a mark behind it.
    let piece = |shift: u32| ((ticks >> shift) as u16 & 0x7fff) << 1 | 1;
    let [[a, b], [c, d]] = [piece(15), piece(0)].map(u16::to_be_bytes);
    let time = [0x20 | piece(30) as u8 & 0xf, a, b, c, d];
    let mut packet = [
        &BEGIN[..],
        &[0; 2],
        &HAS_TIME,
        &time,
        &[0, 0, 1],
        description,
    ]
    .concat();
    // Zeros may follow a unit, and the memory takes only whole words.
    packet.resize(packet.len().next_multiple_of(4), 0);
    let rest = packet.len() - BEGIN.len() - 2;
    packet[4..6].copy_from_slice(&(rest as u16).to_be_bytes());
    Some(packet).filter(|packet| packet.len() <= LONGEST)
}

/// The queue for the descriptions of the movies in one opened decoder.
pub(super) struct Descriptions {
    store: Store,
    /// The decoder has emptied the queue and not read anything new yet.
    is_new: bool,
}

impl Descriptions {
    /// This comes before the start of the decoder. The movie before can have left something in the
    /// queue. The decoder will start at the first address, so we do that, too.
    pub fn open(chip: &Chip, turn: Turn) -> Result<Self> {
        let place = turn.step("AVCore_ConfigMetaDatInput", || {
            call(chip, "AVCore_ConfigMetaDatInput", &[0])
        })?;
        if !matches!(place.values(), [1, HEADER, ..]) {
            return Err(Error::other("the descriptions are in another place"));
        }
        let store = turn.step("map the queue of descriptions", || {
            let head = Table(Map::open(HEADER_WINDOW)?);
            let [start, end] = head.read();
            if [start, end] != QUEUE {
                return Err(Error::other("unexpected queue of descriptions"));
            }
            [2, 3].iter().for_each(|&place| head.set(place, start));
            let queue = Queue::empty(head.read(), &[QUEUE], SPARE)?;
            let bytes = Bytes(Map::open(BYTES_WINDOW)?);
            Ok(Store::new(head, queue, bytes))
        })?;
        Ok(Self {
            store,
            is_new: false,
        })
    }

    /// Whether the decoder has nothing of this queue: neither read nor still to read.
    pub fn is_at_start(&self) -> bool {
        self.store.is_at_start()
    }

    /// The decoder has thrown everything away, and the next description goes to the start. Another
    /// one of its threads reads them. That one may still have old ones and looks for new ones only
    /// some 10 ms later. The decoder leaves out each picture that it compares with an old one.
    pub fn restart(&mut self) {
        self.is_new = true;
    }

    /// Whether the decoder reads what is in the queue now. Until it begins again, its place is the
    /// start or an old one behind the new descriptions.
    fn is_read(&mut self) -> bool {
        let [start, _, write, read] = self.store.head.read();
        self.is_new &= read <= start || read > write;
        !self.is_new || write == start
    }

    /// Move the description of a picture with this time into the queue. What stays in `data` is for
    /// the core. The answer is false if the picture has to wait: there is no room for its description
    /// now, or the decoder does not read the first one yet. It can come again in both cases.
    pub fn take(&mut self, data: &mut Vec<u8>, ticks: u64) -> Result<bool> {
        let parts = unknown(data);
        // The time has to be the one of the picture, and `Pictures` never says zero.
        let packet = description(data, &parts).and_then(|it| packet(it, ticks.max(1)));
        if let Some(packet) = packet {
            let Some(end) = self.store.write(self.store.head.read(), &packet)? else {
                return Ok(false);
            };
            self.store.publish(end);
        }
        for (_, part) in parts.into_iter().rev() {
            data.drain(part);
        }
        Ok(self.is_read())
    }
}

#[cfg(test)]
mod tests {
    use super::super::pictures::tests::{FIRST, store};
    use super::super::ring::tests::guarded;
    use super::*;

    /// The first bytes of units: parameters, the slice of a whole picture and of another one, a
    /// description that the picture needs, one that only refines it, and a slice of a second layer.
    const SET: [u8; 4] = [0x40, 1, 0x0c, 1];
    const WHOLE: [u8; 6] = [0x26, 1, 0xaf, 0, 0, 2];
    const LATER: [u8; 5] = [2, 1, 0xd0, 0, 9];
    const LIGHT: [u8; 7] = [0x7c, 1, 0x19, 8, 9, 0, 0x80];
    const FINER: [u8; 7] = [0x7c, 1, 0x19, 8, 9, 8, 0x80];
    const SECOND: [u8; 5] = [0x7e, 1, 0x26, 1, 7];

    fn picture(units: &[&[u8]]) -> Vec<u8> {
        let units = units.iter().map(|unit| [&[0, 0, 0, 1], *unit].concat());
        units.collect::<Vec<_>>().concat()
    }

    /// A queue of this size, and what the decoder would find in it.
    fn descriptions(size: u32) -> (Descriptions, impl Fn() -> Vec<u8>) {
        let (store, seen) = store(size, SPARE);
        let all = move || {
            let words = (0..size as usize / 4).map(|i| seen.get(i).to_le_bytes());
            words.collect::<Vec<_>>().concat()
        };
        let is_new = false;
        (Descriptions { store, is_new }, all)
    }

    #[test]
    fn the_queue_can_only_be_written_and_its_header_also_read() {
        guarded(HEADER_WINDOW);
        guarded(BYTES_WINDOW);
        assert_eq!(BYTES_WINDOW, Window::written([0, (1 << 20) - 1], BYTES));
    }

    #[test]
    fn only_pictures_that_mean_nothing_without_a_description_need_it() {
        assert!(is_needed(&picture(&[&SET, &WHOLE, &LIGHT])));
        assert!(!is_needed(&picture(&[&SET, &WHOLE])));
        assert!(!is_needed(&picture(&[&SET, &WHOLE, &FINER])));
        // A second layer alone says nothing about the light.
        assert!(!is_needed(&picture(&[&WHOLE, &SECOND])));
        // The same bytes in the middle of a unit, behind less than a start code, and cut off.
        assert!(!is_needed(&picture(&[
            &[&[0x26, 1, 0, 1][..], &LIGHT].concat()
        ])));
        for length in 0..6 {
            assert!(!is_needed(&picture(&[&WHOLE, &LIGHT[..length]])));
        }
        assert!(!is_needed(&[0, 0, 1]));
        assert!(!is_needed(&[]));
    }

    #[test]
    fn a_movie_with_more_pictures_than_the_processor_can_light_is_refused() {
        for rate in [None, Some(24), Some(25), Some(30)] {
            assert!(check_rate(rate).is_ok(), "{rate:?}");
        }
        for rate in [48, 50, 60] {
            let error = check_rate(Some(rate)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Unsupported);
            let what = format!("{rate} per second in Dolby Vision");
            assert_eq!(error.to_string(), what);
        }
    }

    #[test]
    fn vision_rate_tracks_changes_after_the_opening_and_ignores_reordering() {
        for fps in [24, 25, 30] {
            let mut rate = Rate::default();
            for start in (0..96).step_by(4) {
                for i in [0, 3, 2, 1, 1] {
                    let pts = (start + i) * 1000 / fps * 1000;
                    rate.note(pts).unwrap();
                }
            }
            let origin = 96 * 1_000_000 / fps;
            let faster = (0..12).try_for_each(|i| rate.note(origin + i * 1_000_000 / 60));
            assert_eq!(faster.unwrap_err().kind(), ErrorKind::Unsupported);
        }
        for fps in [31, 40, 48, 50, 60, 90, 120] {
            let mut rate = Rate::default();
            let result = (0..7).try_for_each(|i| rate.note(i * 1_000_000 / fps));
            assert_eq!(result.unwrap_err().kind(), ErrorKind::Unsupported, "{fps}");
        }
        let mut rate = Rate::default();
        for pts in [i64::MIN, -10, -4, -1, 0, 1, i64::MAX] {
            rate.note(pts).unwrap();
        }
    }

    #[test]
    fn vision_rate_allows_rounding_and_expires_old_segments() {
        let mut rate = Rate::default();
        for i in 0..120 {
            let pts = ((i * 1000 + (i % 2) * 29) / 30) * 1000;
            if i % 7 != 0 {
                rate.note(pts).unwrap();
            }
        }
        let mut rate = Rate::default();
        for i in (0..80).rev() {
            rate.note(i * 1_000_000).unwrap();
        }
        for i in 0..6 {
            rate.note(79_000_000 + 10_000 + i * 20_000).unwrap();
        }
        assert_eq!(
            rate.note(79_150_000).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
    }

    #[test]
    fn vision_rate_checks_presentation_order_after_a_slow_start() {
        // Each reference precedes its two B pictures. No group of
        // seven successive packets holds seven consecutive times.
        for fps in [24_i64, 30, 31, 32, 35] {
            let mut rate = Rate::default();
            for i in 0..96 {
                rate.note(i * 1_000_000 / 24).unwrap();
            }
            let result = (0..24).try_for_each(|g| {
                [2, 0, 1].into_iter().try_for_each(|x| {
                    let pts = 4_000_000 + (g * 3 + x) * 1_000_000 / fps;
                    rate.note(pts)?;
                    // A blocked decoder can receive the same packet again.
                    rate.note(pts)
                })
            });
            if fps <= 30 {
                result.unwrap();
            } else {
                assert_eq!(result.unwrap_err().kind(), ErrorKind::Unsupported, "{fps}");
            }
        }
    }

    #[test]
    fn units_are_found_wherever_they_begin() {
        // Each distance from the last start code, with short codes and with more zeros than needed.
        for before in 0..7 {
            for zeros in 2..6 {
                let mut data = [&[0, 0, 1, 0x26][..], &vec![0x55; before]].concat();
                let at = data.len();
                data.extend([&vec![0; zeros][..], &[1], &LIGHT].concat());
                assert_eq!(unknown(&data), [(DESCRIPTION, at..data.len())]);
            }
        }
    }

    /// The time of a packet, as the standard says how to read it.
    fn time(packet: &[u8]) -> u64 {
        let [a, b, c, d, e] = packet[9..14]
            .try_into()
            .map(|t: [u8; 5]| t.map(u64::from))
            .unwrap();
        assert_eq!([a & 0xf1, c & 1, e & 1], [0x21, 1, 1]);
        (a >> 1 & 7) << 30 | b << 22 | c >> 1 << 15 | d << 7 | e >> 1
    }

    #[test]
    fn a_packet_has_the_time_of_its_picture_and_its_length() {
        for ticks in [
            1,
            0x7fff,
            0x8000,
            0x3fff_ffff,
            0x4000_0000,
            0x1_2345_6789,
            0x1_ffff_ffff,
        ] {
            let packet = packet(&LIGHT[HEAD..], ticks).unwrap();
            assert_eq!(time(&packet), ticks);
            // Two zeros make it whole words. The length counts what follows it.
            assert_eq!(packet[..9], [0, 0, 1, 0xe0, 0, 18, 0x80, 0x80, 5]);
            assert_eq!(packet[14..], [0, 0, 1, 0x19, 8, 9, 0, 0x80, 0, 0]);
        }
        // 17 bytes come before the description.
        assert_eq!(packet(&[9; LONGEST - 17], 1).unwrap().len(), LONGEST);
        assert_eq!(packet(&[9; LONGEST - 16], 1), None);
    }

    #[test]
    fn a_description_goes_its_own_way_and_the_picture_stays() {
        let (mut queue, seen) = descriptions(64);
        let mut data = picture(&[&SET, &WHOLE, &SECOND, &LIGHT]);
        assert!(queue.take(&mut data, 900).unwrap());
        assert_eq!(data, picture(&[&SET, &WHOLE]));
        let packet = packet(&LIGHT[HEAD..], 900).unwrap();
        assert_eq!(seen()[..packet.len()], packet);
        let end = FIRST + packet.len() as u32;
        assert_eq!(queue.store.head.get(2), end);
        // The same picture comes again if there was no room for the rest of it.
        assert!(queue.take(&mut data, 900).unwrap());
        assert_eq!((queue.store.head.get(2), data.len()), (end, 18));
        // The first picture of a movie has the time that `Pictures` gives it.
        assert!(queue.take(&mut picture(&[&LATER, &LIGHT]), 0).unwrap());
        assert_eq!(seen()[24..48], super::packet(&LIGHT[HEAD..], 1).unwrap());
    }

    #[test]
    fn a_description_without_room_changes_nothing() {
        let (mut queue, seen) = descriptions(48);
        let whole = picture(&[&LATER, &LIGHT]);
        assert!(queue.take(&mut whole.clone(), 900).unwrap());
        let before = (seen(), queue.store.head.read::<4>());
        let mut data = whole.clone();
        assert!(!queue.take(&mut data, 990).unwrap());
        assert_eq!(data, whole);
        assert_eq!((seen(), queue.store.head.read::<4>()), before);
        // The decoder has read the first one.
        queue.store.head.set(3, before.1[2]);
        assert!(queue.take(&mut data, 990).unwrap());
        assert_eq!(data, picture(&[&LATER]));
        assert_eq!(queue.store.head.get(2), FIRST);
    }

    #[test]
    fn a_picture_waits_until_the_decoder_has_forgotten_the_old_descriptions() {
        let (mut queue, _) = descriptions(256);
        let whole = picture(&[&LATER, &LIGHT]);
        // Nobody reads before the first start, and the pictures have to be there for that.
        assert!(queue.take(&mut whole.clone(), 900).unwrap());
        assert!(queue.take(&mut whole.clone(), 990).unwrap());
        let old = queue.store.head.get(2) + 40;
        queue.restart();
        for place in [2, 3] {
            queue.store.head.set(place, FIRST);
        }
        assert!(queue.is_at_start());
        let mut data = whole.clone();
        assert!(!queue.take(&mut data, 990).unwrap());
        // The next jump can come now. Then the decoder has to forget this one, too.
        assert!(!queue.is_at_start());
        let end = queue.store.head.get(2);
        // It can still be busy with an old one, and that is where it says that it is.
        for place in [FIRST, old] {
            queue.store.head.set(3, place);
            assert!(!queue.take(&mut data, 990).unwrap(), "{place:x}");
        }
        assert_eq!((queue.store.head.get(2), data.len()), (end, 9));
        queue.store.head.set(3, end - 3);
        assert!(queue.take(&mut data, 990).unwrap());
        // From now on it can be as far behind as it wants.
        queue.store.head.set(3, FIRST);
        assert!(queue.take(&mut whole.clone(), 1080).unwrap());
    }

    #[test]
    fn a_picture_without_a_description_has_nothing_to_wait_for() {
        let (mut queue, _) = descriptions(64);
        queue.restart();
        assert!(queue.take(&mut picture(&[&LATER]), 900).unwrap());
        assert!(!queue.take(&mut picture(&[&LATER, &LIGHT]), 990).unwrap());
    }
}
