// SPDX-License-Identifier: GPL-2.0-or-later
//! What a packet of a movie from Cast tells about its way, to find out why one comes late.
//!
//! The Cast library notes how long it waited for the receiver and the receiver for us, and the
//! player when it passed the packet on. `late` of the base puts that together when somebody asks for
//! it. Nothing else looks at it, and no movie depends on it. A web app sends nothing like it.

/// All times are in microseconds, see `now`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Way {
    /// When the receiver handed the packet over, and when the player passed it on.
    pub pushed: u32,
    pub passed: u32,
    /// How long the receiver had nothing for this track before, although we were ready.
    pub idle: u32,
    /// How long the packet before this one kept the receiver waiting, because there was no room.
    pub blocked: u32,
}

impl Way {
    pub const BYTES: usize = 16;

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut bytes = [0; Self::BYTES];
        let times = [self.pushed, self.passed, self.idle, self.blocked];
        for (to, time) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(times) {
            *to = time.to_le_bytes();
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::BYTES]) -> Self {
        let mut times = bytes.as_chunks::<4>().0.iter().copied();
        let mut next = || times.next().map_or(0, u32::from_le_bytes);
        Self {
            pushed: next(),
            passed: next(),
            idle: next(),
            blocked: next(),
        }
    }
}

/// A clock that all programs of the TV share. It begins again after 71 minutes, so only differences
/// count, with `wrapping_sub`.
pub fn now() -> u32 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the kernel writes one timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut time) };
    (time.tv_sec as u64 * 1_000_000 + time.tv_nsec as u64 / 1000) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_stays_the_same_on_its_way() {
        let way = Way {
            pushed: 1,
            passed: u32::MAX,
            idle: 256,
            blocked: 7 << 24,
        };
        assert_eq!(Way::from_bytes(&way.to_bytes()), way);
        assert_eq!(Way::from_bytes(&[0; 16]), Way::default());
    }
}
