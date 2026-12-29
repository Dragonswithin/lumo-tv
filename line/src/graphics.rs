// SPDX-License-Identifier: GPL-2.0-or-later
//! The M60-D1's framebuffer layout, shared by the TV and the EGL window.
//! No browser message can supply an address, pitch or layer number.

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
pub const ROW: u32 = WIDTH * 4;
pub const FRAME: u32 = ROW * HEIGHT;
pub const COUNT: u32 = 3;
pub const MEMORY: u32 = 0x2570_0000;
// The saved kernel parameters put the GPU's separate allocation directly
// after this display pool. Never treat either as general RAM.
const CAPACITY: u32 = 226 << 20;
const DEDICATED: u32 = 0x3390_0000;
/// The menu layer's own frames end before this.
pub const CAST_OFFSET: u32 = 32 << 20;
// The separate receiver trial uses the two frames starting at this
// boundary for software output. Leave them alone in either build.
const RECEIVER_SCRATCH: u32 = 96 << 20;
// Reserve the next 32 MiB boundary beyond the receiver's three frames.
pub const OFFSET: u32 = (CAST_OFFSET + COUNT * FRAME).next_multiple_of(32 << 20);

const _: () = assert!(FRAME.is_multiple_of(4096));
const _: () = assert!(MEMORY + CAPACITY == DEDICATED);
const _: () = assert!(CAST_OFFSET + COUNT * FRAME <= OFFSET);
const _: () = assert!(OFFSET + COUNT * FRAME <= RECEIVER_SCRATCH);
const _: () = assert!(RECEIVER_SCRATCH + 2 * FRAME <= CAPACITY);

/// A mismatched kernel map disables the window. Never derive an address
/// from a caller or silently relocate buffers to fit a different board.
pub fn check_layout(mut parameter: impl FnMut(&str) -> Option<u32>) -> bool {
    [
        ("mali_fb_start", MEMORY),
        ("mali_fb_size", CAPACITY),
        ("mali_dedicated_mem_start", DEDICATED),
        ("mali_dedicated_mem_size", 183 << 20),
        ("mali_shared_mem_size", 0),
    ]
    .into_iter()
    .all(|(name, expected)| parameter(name) == Some(expected))
}

pub fn board_matches() -> bool {
    let path = std::path::Path::new("/sys/module/mali/parameters");
    check_layout(|name| {
        std::fs::read_to_string(path.join(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    })
}

/// A completed scanout buffer, owned until the presenter has replied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot(u8);

impl Slot {
    pub fn new(number: u8) -> Option<Self> {
        (u32::from(number) < COUNT).then_some(Self(number))
    }

    pub fn address(self) -> u32 {
        MEMORY + self.offset()
    }

    pub fn offset(self) -> u32 {
        OFFSET + u32::from(self.0) * FRAME
    }

    /// The surface advances one slot per completed flip. Never accept
    /// reuse of the visible slot, a gap or a repeated completion.
    pub fn follows(self, previous: Self) -> bool {
        u32::from(self.0) == (u32::from(previous.0) + 1) % COUNT
    }
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../cast/src/frames.rs"]
mod receiver;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_display_clients_agree_on_disjoint_complete_frames() {
        assert_eq!((receiver::MEMORY, receiver::OFFSET), (MEMORY, CAST_OFFSET));
        assert_eq!(
            (
                receiver::WIDTH,
                receiver::HEIGHT,
                receiver::ROW,
                receiver::FRAME,
                receiver::COUNT
            ),
            (WIDTH, HEIGHT, ROW, FRAME, COUNT)
        );
        let mut end = receiver::MEMORY + receiver::OFFSET + receiver::COUNT * receiver::FRAME;
        for i in 0..=255 {
            let slot = Slot::new(i);
            assert_eq!(slot.is_some(), u32::from(i) < COUNT);
            if let Some(slot) = slot {
                assert!(slot.address().is_multiple_of(4096) && slot.address() >= end);
                end = slot.address() + FRAME;
                assert!(end <= MEMORY + RECEIVER_SCRATCH);
                for j in 0..COUNT {
                    assert_eq!(
                        Slot::new(j as u8).unwrap().follows(slot),
                        j == (u32::from(i) + 1) % COUNT
                    );
                }
            }
        }
    }

    #[test]
    fn a_missing_or_changed_reservation_disables_the_window() {
        let saved = [
            ("mali_fb_start", 628097024),
            ("mali_fb_size", 236978176),
            ("mali_dedicated_mem_start", 865075200),
            ("mali_dedicated_mem_size", 191889408),
            ("mali_shared_mem_size", 0),
        ];
        let value = |key: &str| saved.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        assert!(check_layout(value));
        for (bad, _) in saved {
            for wrong in [None, Some(1), Some(u32::MAX)] {
                assert!(!check_layout(|key| if key == bad {
                    wrong
                } else {
                    value(key)
                }));
            }
        }
    }
}
