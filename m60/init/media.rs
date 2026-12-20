// SPDX-License-Identifier: GPL-2.0-or-later
//! A page is one second of picture data and signed stereo, shared
//! between the player, the network worker and the PCM clock.
use crate::{Result, avc, avi};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

pub const FRAMES: usize = 192;
pub const FPS: usize = 24;
pub const RATE: usize = 48_000;
pub const SAMPLES: usize = RATE / FPS;
pub const SECONDS: usize = FRAMES / FPS;
pub const MAX_SECONDS: usize = 3 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeline(usize);

impl Timeline {
    pub const CLIP: Self = Self(SECONDS);

    // The current MP4 path decodes complete 24-picture, 48 kHz seconds.
    // Reject fractional tails until the final partial page is supported.
    pub fn from_ticks(ticks: u64) -> Option<Self> {
        let seconds = ticks / 10_000_000;
        (ticks.is_multiple_of(10_000_000) && (1..=MAX_SECONDS as u64).contains(&seconds))
            .then_some(Self(seconds as usize))
    }

    pub fn seconds(self) -> usize {
        self.0
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(self.0 as u64)
    }

    pub fn frames(self) -> usize {
        self.0 * FPS
    }
}

pub struct Second {
    pub frames: Vec<Vec<u8>>,
    // One second of interleaved stereo pairs per decoded track.
    pub sound: Vec<u32>,
}

impl Second {
    pub fn stereo(&self, alternate: bool) -> &[u32] {
        let start = if alternate && self.sound.len() == RATE * 2 {
            RATE
        } else {
            0
        };
        &self.sound[start..start + RATE]
    }
}

struct Slot {
    index: usize,
    data: Arc<Second>,
}

// The local AVI can be kept in full. Network MP4 playback uses a fixed
// ring regardless of the length of the movie. UHD pages hold compressed
// packets instead of raw YUV, so they can absorb longer network delays.
pub const UHD_PAGES: usize = 9;
#[derive(Clone)]
pub struct Pages(Arc<Mutex<Vec<Option<Slot>>>>);

impl Pages {
    pub fn local() -> Self {
        Self::with_slots(SECONDS)
    }

    pub fn streaming() -> Self {
        Self::with_slots(3)
    }

    pub fn compressed() -> Self {
        Self::with_slots(UHD_PAGES)
    }

    fn with_slots(count: usize) -> Self {
        Self(Arc::new(Mutex::new((0..count).map(|_| None).collect())))
    }

    // Hold the lock only to take an immutable reference. A seek can
    // leave an unrelated second in this slot, so check its index.
    pub fn get(&self, second: usize) -> Option<Arc<Second>> {
        let slots = self.0.lock().ok()?;
        let slot = slots[second % slots.len()].as_ref()?;
        (slot.index == second).then(|| Arc::clone(&slot.data))
    }

    pub fn put(&self, index: usize, part: Second) -> Result<()> {
        if index >= MAX_SECONDS
            || part.frames.len() != FPS
            || (part.sound.len() != RATE && part.sound.len() != RATE * 2)
        {
            return Err("invalid media page");
        }
        let mut slots = self.0.lock().map_err(|_| "media unavailable")?;
        let at = index % slots.len();
        slots[at] = Some(Slot {
            index,
            data: Arc::new(part),
        });
        Ok(())
    }

    // A forward prefetch cannot evict either of the two earlier seconds.
    // Reuse the frame allocations on the worker only after all readers
    // have finished with them.
    pub fn recycle(&self, target: usize) -> Option<Vec<Vec<u8>>> {
        let old = {
            let mut slots = self.0.lock().ok()?;
            let at = target % slots.len();
            slots[at].take()?
        };
        Arc::try_unwrap(old.data).ok().map(|v| v.frames)
    }

    pub fn retain_near(&self, current: usize) {
        if let Ok(mut slots) = self.0.lock() {
            for entry in slots.iter_mut() {
                if entry
                    .as_ref()
                    .is_some_and(|slot| slot.index.abs_diff(current) > 1)
                {
                    *entry = None;
                }
            }
        }
    }
}

#[derive(Clone)]
pub enum Encoding {
    Rle(Arc<avi::Layout>),
    Mp4(avc::Resolution),
}

#[derive(Clone)]
pub struct Video {
    pub bytes: u64,
    pub timeline: Timeline,
    pub encoding: Encoding,
    pub pages: Pages,
}

impl Video {
    pub fn draw(&self, index: usize, pixels: &mut [u32]) -> Result<()> {
        let part = self.pages.get(index / FPS).ok_or("picture missing")?;
        let frame = &part.frames[index % FPS];
        match &self.encoding {
            Encoding::Rle(layout) => layout.draw_frame(frame, pixels),
            Encoding::Mp4(size) => size.draw(frame, pixels),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn second(tag: u8) -> Second {
        Second {
            frames: vec![vec![tag]; FPS],
            sound: vec![u32::from(tag); RATE],
        }
    }

    #[test]
    fn long_timeline_keeps_a_constant_number_of_pages() {
        let max = MAX_SECONDS as u64 * 10_000_000;
        for ticks in [0, 1, 79_999_999, max + 1, max + 10_000_000, u64::MAX] {
            assert!(Timeline::from_ticks(ticks).is_none());
        }
        let timeline = Timeline::from_ticks(max).unwrap();
        assert_eq!(timeline.frames(), 259_200);
        let pages = Pages::streaming();
        for n in [0, 1, 2, 9299, 9300, 9301, 10797, 10798, 10799] {
            pages.put(n, second(1)).unwrap();
            assert!(pages.get(n).is_some());
            assert_eq!(pages.0.lock().unwrap().len(), 3);
        }
        for n in [0, 2, 9300, 9301, 10800] {
            assert!(pages.get(n).is_none());
        }
        assert!(pages.put(MAX_SECONDS, second(2)).is_err());
    }

    #[test]
    fn uhd_prefetch_keeps_current_and_previous_until_the_clock_crosses() {
        let pages = Pages::compressed();
        for n in 0..3 * UHD_PAGES {
            pages.recycle(n);
            pages.put(n, second(n as u8)).unwrap();
            let oldest = (n + 1).saturating_sub(UHD_PAGES);
            for p in oldest..=n {
                assert_eq!(pages.get(p).unwrap().frames[0], [p as u8]);
            }
            if oldest > 0 {
                assert!(pages.get(oldest - 1).is_none());
            }
        }
    }

    #[test]
    fn forward_fetch_after_a_seek_keeps_both_earlier_seconds() {
        let pages = Pages::streaming();
        for index in [0, 1, 2, 6, 4, 5, 3, 4, 5] {
            let old = pages.recycle(index);
            if index == 3 {
                assert_eq!(old.unwrap()[0], [6]);
            }
            pages.put(index, second(index as u8)).unwrap();
            assert!((0..SECONDS).filter(|&n| pages.get(n).is_some()).count() <= 3);
        }
        for index in 3..=5 {
            assert_eq!(pages.get(index).unwrap().frames[0], [index as u8]);
        }
    }

    #[test]
    fn held_frames_are_never_reused_under_a_reader() {
        let pages = Pages::streaming();
        pages.put(2, second(2)).unwrap();
        let playing = pages.get(2).unwrap();
        assert!(pages.recycle(5).is_none());
        pages.put(5, second(5)).unwrap();
        assert!(pages.get(2).is_none());
        assert_eq!(playing.frames[0], [2]);
        assert_eq!(playing.sound[RATE - 1], 2);
        assert_eq!(pages.get(5).unwrap().frames[0], [5]);
    }
}
