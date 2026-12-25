// SPDX-License-Identifier: GPL-2.0-or-later
//! Chance for the tests that throw damaged messages at a program or use it at random.
//!
//! It is the same in each run, so a fault shows itself again. A longer search sets
//! `LUMO_ROUNDS`, which multiplies the rounds, and `LUMO_CHANCE`, which changes them.
//!
//! Only the tests of the other crates get this module, with the feature `dice`.

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// How often to do something that a usual run does `count` times.
pub fn rounds(count: u64) -> u64 {
    count * number("LUMO_ROUNDS").unwrap_or(1)
}

pub struct Dice(u64);

impl Default for Dice {
    fn default() -> Self {
        Self::new()
    }
}

impl Dice {
    pub fn new() -> Self {
        Self(number("LUMO_CHANCE").unwrap_or(1).max(1))
    }

    /// One more, for a part of a test that needs its own.
    pub fn another(&mut self) -> Self {
        Self(self.below(1 << 30) as u64 + 1)
    }

    /// Any number below `limit`, by the method xorshift64*.
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % limit
    }

    /// Once in `times`.
    pub fn once_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    pub fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len())]
    }

    /// Change, remove or repeat a few bytes. Many of the new ones have a meaning in some
    /// message: a length, a mark, a quote.
    pub fn damage(&mut self, message: &mut Vec<u8>) {
        const MARKS: [u8; 13] = [0, 1, 4, 12, 20, 48, 63, 64, 0xc0, 221, 255, b'"', b'\\'];
        for _ in 0..=self.below(4) {
            let start = self.below(message.len() + 1);
            let end = message.len().min(start + self.below(9));
            let place = self.below(message.len() + 1);
            match self.below(8) {
                0 => message.truncate(place),
                1 => drop(message.drain(start..end)),
                2 => {
                    let part = message[start..end].to_vec();
                    drop(message.splice(place..place, part));
                }
                _ => {
                    let any = self.below(256) as u8;
                    let byte = if self.once_in(8) {
                        any
                    } else {
                        *self.pick(&MARKS)
                    };
                    message.splice(start..end.min(start + 1), [byte]);
                }
            }
        }
    }
}
