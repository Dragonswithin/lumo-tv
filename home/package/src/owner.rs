// SPDX-License-Identifier: GPL-2.0-or-later
//! One owner decision about an existing trial: undo it, or keep it. The
//! supervisor supplies the role and the unique nonzero trial number. The
//! enclosing channel must already authenticate the owner. The number only
//! distinguishes different trials. Keeping a change also needs a login that
//! began after it, which src/login.rs checks.
use crate::Role;
use std::num::NonZeroU64;

pub const SIZE: usize = 24;
pub const TRIAL_SIZE: usize = 9;

/// Fixed by the receiving program, never by the request.
#[derive(Clone, Copy)]
pub enum Action {
    Undo,
    Keep,
}

/// A request cannot provide a path or select a command. It cannot turn an
/// undo into an approval, because each receiver expects a single action.
pub struct Request {
    expected: String,
    received: bool,
}

impl Request {
    pub fn new(action: Action, role: Role, serial: NonZeroU64) -> Self {
        let verb = match action {
            Action::Undo => "UNDO",
            Action::Keep => "KEEP",
        };
        let app = match role {
            Role::Home => 'H',
            Role::Control => 'C',
        };
        Self {
            expected: format!("{verb} {app} {serial:016x}\n"),
            received: false,
        }
    }

    /// The supervisor supplies this record separately from the owner
    /// request. The phone and the SSH client cannot assign their own role.
    pub fn from_trial(action: Action, tag: &[u8; TRIAL_SIZE]) -> Option<Self> {
        let role = match tag[0] {
            b'H' => Role::Home,
            b'C' => Role::Control,
            _ => return None,
        };
        let id = NonZeroU64::new(u64::from_be_bytes(tag[1..].try_into().ok()?))?;
        Some(Self::new(action, role, id))
    }

    /// Accept one complete record. The caller owns the deadline, the
    /// authenticated transport and the durable record of the decision.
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
    fn the_supervisor_selects_the_role() {
        let mut tag = [0u8; TRIAL_SIZE];
        tag[0] = b'C';
        assert!(Request::from_trial(Action::Undo, &tag).is_none());
        tag[1..].copy_from_slice(&2u64.to_be_bytes());
        let mut current = Request::from_trial(Action::Undo, &tag).unwrap();
        assert!(!current.accept(b"UNDO H 0000000000000002\n"));
        assert!(current.accept(b"UNDO C 0000000000000002\n"));
        tag[0] = b'H';
        let mut home = Request::from_trial(Action::Undo, &tag).unwrap();
        assert!(!home.accept(b"UNDO C 0000000000000002\n"));
        assert!(home.accept(b"UNDO H 0000000000000002\n"));
        tag[0] = b'X';
        assert!(Request::from_trial(Action::Undo, &tag).is_none());
    }

    #[test]
    fn the_receiver_selects_the_action() {
        let id = NonZeroU64::new(2).unwrap();
        for (action, own, other) in [
            (Action::Undo, b"UNDO C 0000000000000002\n", b"KEEP C 0000000000000002\n"),
            (Action::Keep, b"KEEP C 0000000000000002\n", b"UNDO C 0000000000000002\n"),
        ] {
            let mut pending = Request::new(action, Role::Control, id);
            assert!(!pending.accept(other));
            assert!(pending.accept(own));
        }
    }

    #[test]
    fn old_or_misaddressed_requests_cannot_end_another_trial() {
        let mut pending = Request::new(Action::Undo, Role::Home, NonZeroU64::new(0x1af).unwrap());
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
        for (action, role, frame) in [
            (Action::Undo, Role::Control, b"UNDO C ffffffffffffffff\n"),
            (Action::Undo, Role::Home, b"UNDO H ffffffffffffffff\n"),
            (Action::Keep, Role::Control, b"KEEP C ffffffffffffffff\n"),
        ] {
            let mut check = Request::new(action, role, NonZeroU64::MAX);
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
