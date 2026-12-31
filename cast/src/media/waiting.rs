// SPDX-License-Identifier: GPL-2.0-or-later
//! The packets that have come through `decryptor` and not yet to the decoder, in their order.
//!
//! An entry says where a packet is, how long it is, its time and its seal. It holds none of the
//! bytes and nobody reads them from here: the browser holds the buffer, and the decoder's push brings
//! it. So an address is only a name, and with the length and the time one packet has it. Only the
//! front one can be taken. A packet that is not the front one opens with nobody's seal.
//!
//! The receiver brings each packet to the decoder before the next one. The older browser of
//! `streaming/media` decrypts ahead, and `held` keeps it at about `ENOUGH`.
use lumo_line::cast::seal::Seal;
use std::collections::VecDeque;

/// From so many on, the older browser is held back, see `held`: 96 packets of AAC at 48 kHz are 2 s,
/// enough to play through a hesitation of the browser and little enough to drop at a seek.
pub(super) const ENOUGH: usize = 96;
/// No more than so many can wait. The receiver has one at a time, and another one means that a packet
/// has gone somewhere else. The older browser brings no further packet while it is held back, so it
/// only gets here if it does not keep to that.
pub(super) const MOST: usize = if cfg!(chrome_72) { 256 } else { 1 };

/// Where a packet is, how long it is and its time.
pub(super) type Packet = (usize, usize, i64);

/// What is known about a packet that comes to the decoder without a seal.
#[derive(Debug, PartialEq)]
pub(super) enum Passed {
    /// Nothing waits: it did not come through an AudioDecryptor.
    Clear,
    /// The packet came through one. Only it can confirm a clear
    /// packet once this stream has carried protected sound.
    Checked(Option<Seal>),
    /// Another one is in front, and nobody knows what has become of it.
    Lost,
}

struct Entry {
    owner: u32,
    packet: Packet,
    seal: Option<Seal>,
}

pub(super) struct Waiting {
    entries: VecDeque<Entry>,
}

impl Waiting {
    pub const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Put a packet of the decryptor `owner` behind the others, unless `most` wait already.
    pub fn add(
        &mut self,
        most: usize,
        owner: u32,
        packet: Packet,
        seal: Option<Seal>,
    ) -> Result<(), String> {
        if self.entries.len() >= most {
            return Err(full(most));
        }
        self.entries.push_back(Entry {
            owner,
            packet,
            seal,
        });
        Ok(())
    }

    /// What the decoder has to know about this packet.
    pub fn take(&mut self, packet: Packet) -> Passed {
        match self.entries.front() {
            None => Passed::Clear,
            Some(front) if front.packet != packet => Passed::Lost,
            Some(_) => match self.entries.pop_front() {
                Some(front) => Passed::Checked(front.seal),
                None => Passed::Lost,
            },
        }
    }

    /// The decryptor `owner` is gone, as after a seek, and nobody wants what was on its way.
    pub fn forget(&mut self, owner: u32) {
        self.entries.retain(|entry| entry.owner != owner);
    }
}

/// Why no further packet can wait.
pub(super) fn full(most: usize) -> String {
    match most {
        1 => "the packet before has not reached the decoder".into(),
        most => format!("{most} packets wait for the decoder"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(length: usize) -> Option<Seal> {
        Seal::new(b"key", &[1; 16], vec![], length)
    }

    fn add(waiting: &mut Waiting, owner: u32, at: usize) -> Result<(), String> {
        waiting.add(4, owner, (at, 100, at as i64), seal(100))
    }

    fn take(waiting: &mut Waiting, at: usize) -> Passed {
        waiting.take((at, 100, at as i64))
    }

    #[test]
    fn packets_leave_in_their_order_with_their_own_seals() {
        let mut waiting = Waiting::new();
        waiting.add(4, 1, (10, 7, 0), seal(7)).unwrap();
        waiting.add(4, 1, (20, 8, 1), None).unwrap();
        waiting.add(4, 1, (30, 9, 2), seal(9)).unwrap();
        assert_eq!(waiting.take((10, 7, 0)), Passed::Checked(seal(7)));
        assert_eq!(waiting.take((20, 8, 1)), Passed::Checked(None));
        assert_eq!(waiting.take((30, 9, 2)), Passed::Checked(seal(9)));
        assert!(waiting.is_empty());
        assert_eq!(waiting.take((30, 9, 2)), Passed::Clear);
    }

    #[test]
    fn only_the_front_one_is_taken() {
        let mut waiting = Waiting::new();
        add(&mut waiting, 1, 10).unwrap();
        add(&mut waiting, 1, 20).unwrap();
        // Not the second, and not the first at another time or length.
        assert_eq!(take(&mut waiting, 20), Passed::Lost);
        assert_eq!(waiting.take((10, 100, 11)), Passed::Lost);
        assert_eq!(waiting.take((10, 99, 10)), Passed::Lost);
        assert_eq!(take(&mut waiting, 10), Passed::Checked(seal(100)));
    }

    #[test]
    fn a_freed_decryptor_takes_its_own_packets_along() {
        let mut waiting = Waiting::new();
        add(&mut waiting, 1, 10).unwrap();
        add(&mut waiting, 2, 20).unwrap();
        add(&mut waiting, 1, 30).unwrap();
        waiting.forget(1);
        assert_eq!(take(&mut waiting, 20), Passed::Checked(seal(100)));
        assert!(waiting.is_empty());
    }

    #[test]
    fn no_more_than_so_many_wait() {
        let mut waiting = Waiting::new();
        for at in 0..4 {
            add(&mut waiting, 1, at).unwrap();
        }
        assert_eq!(
            add(&mut waiting, 1, 4),
            Err("4 packets wait for the decoder".into())
        );
        assert_eq!(take(&mut waiting, 0), Passed::Checked(seal(100)));
        add(&mut waiting, 1, 4).unwrap();
        let mut one = Waiting::new();
        one.add(1, 1, (1, 1, 1), None).unwrap();
        assert_eq!(one.add(1, 1, (2, 1, 2), None), Err(full(1)));
    }
}
