// SPDX-License-Identifier: GPL-2.0-or-later
//! Decides what becomes of a fixed address in the network where the TV is now.
//!
//! The TV uses the address as soon as its router answers and nobody else claims it, see
//! `trial`. Otherwise it asks the network for another one, like any device, and looks again
//! from time to time. After a power failure, a router can need minutes longer than the TV.
//!
//! What the network lends shows where the TV is:
//!
//! - In the network of the fixed address, with the same router: the TV uses the fixed one,
//!   even if that router keeps silent.
//! - In the same network, but behind another router: the fixed address would lead nowhere.
//!   The TV uses what it gets, and goes on looking for its own router.
//! - In another network: the TV has moved, and the fixed address does not work there.
//!
//! `Wish` decides, and `port` does it.
use crate::fixed::Fixed;
use crate::lease::Lease;
use crate::trial::{Found, Trial};
use std::io::Result;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};

/// How long the TV waits before it looks again.
const RETRY: Duration = Duration::from_secs(10);

/// Why the TV does not use the address, although the network is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Another device has it.
    Taken,
    /// The network lends addresses of another kind.
    Elsewhere,
}

impl Obstacle {
    pub fn word(self) -> &'static str {
        match self {
            Self::Taken => "in use",
            Self::Elsewhere => "other network",
        }
    }
}

/// What has to happen now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    /// Use the fixed address.
    Use,
    /// Ask the network for an address. If the TV has one, it can keep that until then.
    Ask,
    /// Give the fixed address up at once, and ask the network for another one.
    Avoid,
}

pub struct Wish {
    fixed: Fixed,
    /// When the next trial begins.
    next: Option<Instant>,
    trial: Option<Trial>,
    obstacle: Option<Obstacle>,
    /// Whether the network has been asked for an address and has not lent one yet.
    has_asked: bool,
    /// Whether the network has shown that the fixed address belongs to it.
    is_here: bool,
}

impl Wish {
    /// Try the address out from `start` on.
    pub fn new(fixed: Fixed, start: Instant) -> Self {
        Self {
            fixed,
            next: Some(start),
            trial: None,
            obstacle: None,
            has_asked: false,
            is_here: false,
        }
    }

    pub fn fixed(&self) -> &Fixed {
        &self.fixed
    }

    pub fn obstacle(&self) -> Option<Obstacle> {
        self.obstacle
    }

    /// When `tick` has something to do.
    pub fn next(&self) -> Option<Instant> {
        self.next
    }

    /// A file with something to read when `tick` has something to do.
    pub fn file(&self) -> Option<BorrowedFd<'_>> {
        self.trial.as_ref().map(AsFd::as_fd)
    }

    /// Hear what a trial has found out, and let `begin` start one when it is time.
    pub fn tick(
        &mut self,
        now: Instant,
        begin: impl FnOnce(&Fixed) -> Result<Trial>,
    ) -> Option<Advice> {
        let mut advice = None;
        if self.next.take_if(|next| *next <= now).is_some() {
            match begin(&self.fixed) {
                Ok(trial) => self.trial = Some(trial),
                Err(e) => {
                    eprintln!("fixed address: {e}");
                    advice = self.hear(Found::NoRouter, now);
                }
            }
        }
        while let Some(found) = self.trial.as_mut().and_then(Trial::news) {
            advice = self.hear(found, now).or(advice);
        }
        advice
    }

    fn hear(&mut self, found: Found, now: Instant) -> Option<Advice> {
        if found != Found::Good {
            self.trial = None;
        }
        match found {
            // The device that had the address can be slow to answer this time.
            Found::Good => self.obstacle.is_none().then_some(Advice::Use),
            Found::Free => {
                self.obstacle = None;
                Some(Advice::Use)
            }
            Found::NoRouter if self.is_here => None,
            Found::NoRouter => {
                (self.next, self.has_asked) = (Some(now + RETRY), true);
                Some(Advice::Ask)
            }
            Found::Taken => {
                (self.next, self.has_asked) = (Some(now + RETRY), true);
                self.obstacle = Some(Obstacle::Taken);
                Some(Advice::Avoid)
            }
        }
    }

    /// The network lends this. The answer is whether the TV uses the fixed address instead.
    /// If not, it stays with what it gets as long as the network is there.
    pub fn fits(&mut self, lease: &Lease, now: Instant) -> bool {
        if !std::mem::take(&mut self.has_asked) {
            // The network only goes on lending what the TV has already.
            return false;
        }
        if self.fixed.address().network() != lease.address.network() {
            self.obstacle = Some(Obstacle::Elsewhere);
        }
        if self.obstacle.is_some() {
            (self.next, self.trial) = (None, None);
            return false;
        }
        let router = self.fixed.router();
        self.is_here = lease.router.is_none_or(|other| other == router);
        if self.is_here {
            // When nobody claimed the address, the network may have been silent as a whole.
            self.next = Some(now);
        }
        self.is_here
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::example;
    use crate::link::Address;
    use crate::trial::tests::trial;
    use std::io::ErrorKind;

    /// A fixed address, and the time.
    struct Lab(Wish, Instant);

    impl Lab {
        fn new() -> Self {
            let now = Instant::now();
            Self(Wish::new(example(), now), now)
        }

        /// Let the next trial find this out, and return what has to happen.
        fn finds(&mut self, found: &[Found]) -> Option<Advice> {
            self.1 = self.0.next().expect("a trial begins");
            let (mut slot, trial) = trial();
            found.iter().for_each(|found| slot.put(*found));
            self.0.tick(self.1, |fixed| {
                assert_eq!(*fixed, example());
                Ok(trial)
            })
        }

        /// The network lends the address `last` of a network that begins like this.
        fn lends(&mut self, network: [u8; 3], last: u8) -> bool {
            let mut lease = example().lease();
            let [a, b, c] = network;
            lease.address = Address {
                address: [a, b, c, last].into(),
                prefix: 24,
            };
            self.0.fits(&lease, self.1)
        }
    }

    const HERE: [u8; 3] = [192, 0, 2];

    #[test]
    fn a_good_address_is_used_before_the_trial_is_over() {
        let mut lab = Lab::new();
        assert_eq!(lab.finds(&[Found::Good]), Some(Advice::Use));
        assert!(lab.0.file().is_some() && lab.0.next().is_none());
        let Lab(mut wish, now) = Lab::new();
        assert_eq!(wish.tick(now - RETRY, |_| panic!("too soon")), None);
        let mut lab = Lab(wish, now);
        assert_eq!(lab.finds(&[Found::Good, Found::Free]), Some(Advice::Use));
        assert!(lab.0.file().is_none() && lab.0.next().is_none());
        // Somebody claims it after half a second.
        let mut lab = Lab::new();
        assert_eq!(lab.finds(&[Found::Good, Found::Taken]), Some(Advice::Avoid));
        assert_eq!(lab.0.obstacle(), Some(Obstacle::Taken));
    }

    #[test]
    fn a_router_can_be_slower_than_the_tv() {
        let mut lab = Lab::new();
        for _ in 0..3 {
            let before = lab.1;
            assert_eq!(lab.finds(&[Found::NoRouter]), Some(Advice::Ask));
            assert_eq!(lab.0.next(), Some(lab.1 + RETRY));
            assert!(lab.1 == before || lab.1 == before + RETRY);
        }
        assert_eq!(lab.0.obstacle(), None);
        assert_eq!(lab.finds(&[Found::Good]), Some(Advice::Use));
    }

    #[test]
    fn a_taken_address_has_to_be_free_first() {
        let mut lab = Lab::new();
        assert_eq!(lab.finds(&[Found::Taken]), Some(Advice::Avoid));
        assert_eq!(lab.finds(&[Found::Good]), None);
        let (mut slot, trial) = trial();
        lab.0.trial = Some(trial);
        slot.put(Found::Free);
        assert_eq!(
            lab.0.tick(lab.1, |_| panic!("one is enough")),
            Some(Advice::Use)
        );
        assert_eq!(lab.0.obstacle(), None);
        // With an address from the network, the TV stays where it is.
        let mut lab = Lab::new();
        lab.finds(&[Found::Taken]);
        assert!(!lab.lends(HERE, 77));
        assert_eq!(lab.0.obstacle(), Some(Obstacle::Taken));
        assert_eq!(lab.0.next(), None);
    }

    #[test]
    fn what_the_network_lends_shows_where_the_tv_is() {
        let mut lab = Lab::new();
        assert!(!lab.lends(HERE, 77), "that is what the TV had before");
        lab.finds(&[Found::NoRouter]);
        assert!(!lab.lends([10, 0, 0], 77));
        assert_eq!(lab.0.obstacle(), Some(Obstacle::Elsewhere));
        assert!(lab.0.next().is_none() && lab.0.file().is_none());
        assert!(!lab.lends(HERE, 77), "the network is only confused");
        // The router keeps silent, but the network has said that it is the right one.
        let mut lab = Lab::new();
        lab.finds(&[Found::NoRouter]);
        assert!(lab.lends(HERE, 77));
        assert_eq!(lab.finds(&[Found::NoRouter]), None);
        assert_eq!((lab.0.next(), lab.0.obstacle()), (None, None));
        // Now that the network is awake, somebody claims the address.
        let mut lab = Lab::new();
        lab.finds(&[Found::NoRouter]);
        assert!(lab.lends(HERE, 77));
        assert_eq!(lab.finds(&[Found::Taken]), Some(Advice::Avoid));
        assert!(!lab.lends(HERE, 77));
    }

    #[test]
    fn behind_another_router_the_tv_looks_for_its_own_one() {
        let mut lab = Lab::new();
        let mut lease = example().lease();
        lease.router = Some([192, 0, 2, 254].into());
        for _ in 0..3 {
            assert_eq!(lab.finds(&[Found::NoRouter]), Some(Advice::Ask));
            assert!(!lab.0.fits(&lease, lab.1));
            assert_eq!(lab.0.obstacle(), None);
        }
        assert_eq!(lab.finds(&[Found::Good]), Some(Advice::Use));
        // A network that names no router says nothing about it.
        let mut lab = Lab::new();
        lab.finds(&[Found::NoRouter]);
        lease.router = None;
        assert!(lab.0.fits(&lease, lab.1));
    }

    #[test]
    fn a_trial_that_cannot_begin_is_repeated() {
        let Lab(mut wish, now) = Lab::new();
        let advice = wish.tick(now, |_| Err(ErrorKind::OutOfMemory.into()));
        assert_eq!(advice, Some(Advice::Ask));
        assert_eq!(wish.next(), Some(now + RETRY));
    }
}
