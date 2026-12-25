// SPDX-License-Identifier: GPL-2.0-or-later
//! Tries out whether the TV can have a fixed address in the network behind an interface.
//!
//! Two things have to be true: the router that belongs to the address answers, and no other
//! device has the address (RFC 5227). A device answers within milliseconds, but only two
//! seconds of silence mean that nobody is there. So a trial has a thread of its own.
use crate::fixed::Fixed;
use crate::link::{Hardware, Link};
use crate::neighbor;
use lumo_line::mailbox::{Mailbox, mailbox};
use std::io::Result;
use std::net::Ipv4Addr;
use std::os::fd::{AsFd, BorrowedFd};

/// What a trial has found out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The router answers, and for half a second nobody has said that the address is theirs.
    /// The trial still goes on.
    Good,
    /// The router answers, and nobody has the address.
    Free,
    /// Nobody has the address, but the router does not answer.
    NoRouter,
    /// Another device has the address.
    Taken,
}

pub struct Trial(Mailbox<Found>);

impl Trial {
    pub fn start(link: &Link, fixed: &Fixed) -> Result<Self> {
        let (mut slot, news) = mailbox()?;
        let (index, hardware) = (link.index, link.hardware);
        let wanted = [fixed.router(), fixed.address().address];
        std::thread::Builder::new()
            .name("trial".into())
            .spawn(move || {
                // The address is not the TV's yet, so the question must not name it.
                let nobody = Ipv4Addr::UNSPECIFIED;
                judge(
                    |hear| neighbor::ask(index, hardware, nobody, wanted, hear),
                    |found| slot.put(found),
                );
            })?;
        Ok(Self(news))
    }

    /// The next thing that the trial has found out. After anything but `Good` it is over.
    pub fn news(&mut self) -> Option<Found> {
        self.0.take()
    }
}

impl AsFd for Trial {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// The devices that have the address of the router and that for the TV.
type Owners = [Option<Hardware>; 2];

/// Let `ask` find the two devices, and say what it means.
fn judge(
    ask: impl FnOnce(&mut dyn FnMut(u32, Owners) -> bool) -> Result<()>,
    mut say: impl FnMut(Found),
) {
    let (mut is_there, mut is_taken, mut is_told) = (false, false, false);
    let asked = ask(&mut |pauses, owners| {
        [is_there, is_taken] = owners.map(|owner| owner.is_some());
        if is_there && !is_taken && !is_told && pauses > 0 {
            is_told = true;
            say(Found::Good);
        }
        !is_taken
    });
    if let Err(e) = asked {
        // The interface can go away in the middle of it. Then silence means nothing.
        eprintln!("fixed address: {e}");
        is_there = false;
    }
    say(match (is_taken, is_there) {
        (true, _) => Found::Taken,
        (false, true) => Found::Free,
        (false, false) => Found::NoRouter,
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use lumo_line::mailbox::Slot;
    use std::io::ErrorKind;

    const SOMEBODY: Option<Hardware> = Some([2; 6]);

    /// A trial whose results come from the test.
    pub fn trial() -> (Slot<Found>, Trial) {
        let (slot, news) = mailbox().unwrap();
        (slot, Trial(news))
    }

    /// What a trial says if it hears this after so many pauses.
    fn said(heard: &[(u32, Owners)], end: Result<()>) -> Vec<Found> {
        let mut said = Vec::new();
        let ask = |hear: &mut dyn FnMut(u32, Owners) -> bool| {
            let mut heard = heard.iter();
            // Nobody asks any more after the end.
            let is_over = heard.any(|(pauses, owners)| !hear(*pauses, *owners));
            assert_eq!(heard.len(), 0, "it has ended too soon");
            if is_over { Ok(()) } else { end }
        };
        judge(ask, |found| said.push(found));
        said
    }

    #[test]
    fn a_free_address_is_good_after_the_first_pause() {
        let there = (0, [SOMEBODY, None]);
        let silence = [1, 2, 3, 4].map(|pauses| (pauses, [SOMEBODY, None]));
        let all = [&[there][..], &silence].concat();
        assert_eq!(said(&all, Ok(())), [Found::Good, Found::Free]);
        // A router that is slow to answer.
        let late = [(1, [None; 2]), (2, [None; 2]), (2, [SOMEBODY, None])];
        let all = [&late[..], &silence[2..]].concat();
        assert_eq!(said(&all, Ok(())), [Found::Good, Found::Free]);
    }

    #[test]
    fn an_address_that_somebody_has_is_taken() {
        assert_eq!(said(&[(0, [None, SOMEBODY])], Ok(())), [Found::Taken]);
        let late = [
            (0, [SOMEBODY, None]),
            (1, [SOMEBODY, None]),
            (1, [SOMEBODY; 2]),
        ];
        assert_eq!(said(&late, Ok(())), [Found::Good, Found::Taken]);
    }

    #[test]
    fn without_a_router_silence_says_nothing() {
        let silence = [1, 2, 3, 4].map(|pauses| (pauses, [None; 2]));
        assert_eq!(said(&silence, Ok(())), [Found::NoRouter]);
        let gone = Err(ErrorKind::NetworkDown.into());
        let there = [(0, [SOMEBODY, None]), (1, [SOMEBODY, None])];
        assert_eq!(said(&there, gone), [Found::Good, Found::NoRouter]);
    }
}
