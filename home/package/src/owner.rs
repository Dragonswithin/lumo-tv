// SPDX-License-Identifier: GPL-2.0-or-later
//! One owner action for an existing trial. The supervisor supplies the role
//! and the unique nonzero trial number. The enclosing channel must already
//! authenticate the owner. The number only distinguishes different trials.
use crate::Role;
use std::num::NonZeroU64;

pub const SIZE: usize = 24;

/// A request cannot approve a change, provide a path or select a command.
pub struct Undo {
    expected: String,
    received: bool,
}

impl Undo {
    pub fn new(role: Role, serial: NonZeroU64) -> Self {
        let app = match role {
            Role::Home => 'H',
            Role::Control => 'C',
        };
        Self {
            expected: format!("UNDO {app} {serial:016x}\n"),
            received: false,
        }
    }

    /// Accept one complete record. The caller owns the deadline, the
    /// authenticated transport and the durable record of any accepted undo.
    pub fn accept(&mut self, message: &[u8]) -> bool {
        if self.received || self.expected.as_bytes() != message {
            return false;
        }
        self.received = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_or_misaddressed_requests_cannot_end_another_trial() {
        let mut pending = Undo::new(Role::Home, NonZeroU64::new(0x1af).unwrap());
        for invalid in [
            b"UNDO H 00000000000001ae\n".as_slice(),
            b"UNDO C 00000000000001af\n",
            b"UNDO H 00000000000001AF\n",
            b"UNDO H 00000000000001af\r\n",
            b"UNDO H 00000000000001af\nextra",
            b"KEEP H 00000000000001af\n",
        ] {
            assert!(!pending.accept(invalid));
        }
        let current = b"UNDO H 00000000000001af\n";
        assert!(pending.accept(current));
        assert!(!pending.accept(current));
    }

    #[test]
    fn require_every_byte_for_both_roles() {
        for (role, frame) in [
            (Role::Control, b"UNDO C ffffffffffffffff\n"),
            (Role::Home, b"UNDO H ffffffffffffffff\n"),
        ] {
            let mut check = Undo::new(role, NonZeroU64::MAX);
            for i in 0..SIZE {
                let mut changed = *frame;
                changed[i] ^= 1;
                assert!(!check.accept(&changed));
                assert!(!check.accept(&frame[..i]));
            }
            assert!(check.accept(frame));
        }
    }
}
