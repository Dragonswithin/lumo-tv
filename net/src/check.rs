// SPDX-License-Identifier: GPL-2.0-or-later
//! Tests the connection when somebody asks for it, and remembers how far the TV got.
//!
//! One test runs at a time. It has a thread of its own, because a part of the way that does
//! not answer takes seconds. Whoever asks in the meantime waits for the same test.
//!
//! A result is about one way (`crate::way`). It is forgotten when the TV takes another one,
//! and when it is too old to say anything about now.
use crate::order::{Failure, Outcome};
use crate::way::{Part, Reach, Way};
use lumo_line::mailbox::{Mailbox, mailbox};
use std::io::Result;
use std::mem::take;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};

/// How long a result counts.
const LASTS: Duration = Duration::from_secs(600);

struct Test {
    way: Way,
    start: Instant,
    reach: Reach,
    news: Mailbox<Reach>,
}

impl Test {
    fn start(way: Way, now: Instant) -> Result<Self> {
        let (mut slot, news) = mailbox()?;
        let walk = way.clone();
        std::thread::Builder::new()
            .name("check".into())
            .spawn(move || {
                let reach = walk.walk(|part| slot.put(Reach::Testing(part)));
                slot.put(reach);
            })?;
        Ok(Self {
            way,
            start: now,
            reach: Reach::Testing(Part::Router),
            news,
        })
    }
}

/// The last test, and the clients who wait for its end.
#[derive(Default)]
pub struct Checks {
    last: Option<Test>,
    waiting: Vec<u64>,
}

impl Checks {
    /// Test the way that the TV takes now. The client hears when it is over.
    pub fn start(&mut self, way: Option<Way>, client: u64, now: Instant) -> Outcome {
        let way = way.ok_or(Failure::NoNetwork)?;
        if !self
            .last
            .as_ref()
            .is_some_and(|test| test.reach.is_running())
        {
            let test = Test::start(way, now);
            self.last = Some(test.map_err(|e| Failure::Other(e.to_string()))?);
        }
        self.waiting.push(client);
        Ok(())
    }

    /// Take what the test has found out. At its end, the answer has everybody who waits.
    pub fn hear(&mut self) -> Vec<u64> {
        let Some(test) = &mut self.last else {
            return Vec::new();
        };
        while let Some(reach) = test.news.take() {
            test.reach = reach;
        }
        match test.reach.is_running() {
            true => Vec::new(),
            false => take(&mut self.waiting),
        }
    }

    /// The TV takes this way now. If the test was about another one, the answer has
    /// everybody who waits for it in vain.
    pub fn follow(&mut self, way: Option<&Way>, now: Instant) -> Vec<u64> {
        let counts = |test: &Test| Some(&test.way) == way && now - test.start < LASTS;
        self.last.take_if(|test| !counts(test));
        match self.last {
            Some(_) => Vec::new(),
            None => take(&mut self.waiting),
        }
    }

    /// The way of the last test, and how far the TV got.
    pub fn last(&self) -> Option<(&Way, Reach)> {
        self.last.as_ref().map(|test| (&test.way, test.reach))
    }

    /// A file with something to read when the test has found something out. A finished test
    /// has none, because the thread is gone, and that would look like news for ever.
    pub fn file(&self) -> Option<BorrowedFd<'_>> {
        let test = self.last.as_ref().filter(|test| test.reach.is_running());
        test.map(|test| test.news.as_fd())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::way::Fault;
    use lumo_line::mailbox::Slot;

    fn way(router: Option<u8>) -> Way {
        Way {
            index: 0,
            hardware: [2; 6],
            own: [192, 0, 2, 7].into(),
            router: router.map(|last| [192, 0, 2, last].into()),
            names: Vec::new(),
            far: "time.lumo.test".into(),
        }
    }

    /// A test that runs, with the slot of its thread, and two clients who wait.
    fn running(now: Instant) -> (Checks, Slot<Reach>) {
        let (slot, news) = mailbox().unwrap();
        let test = Test {
            way: way(Some(1)),
            start: now,
            reach: Reach::Testing(Part::Router),
            news,
        };
        let mut checks = Checks {
            last: Some(test),
            waiting: vec![1],
        };
        assert_eq!(checks.start(Some(way(Some(1))), 2, now), Ok(()));
        (checks, slot)
    }

    fn reach(checks: &Checks) -> Option<Reach> {
        checks.last().map(|(_, reach)| reach)
    }

    #[test]
    fn everybody_who_waits_hears_the_end_of_the_same_test() {
        let now = Instant::now();
        let (mut checks, mut slot) = running(now);
        assert!(checks.file().is_some());
        slot.put(Reach::Testing(Part::Names));
        assert!(checks.hear().is_empty());
        assert_eq!(reach(&checks), Some(Reach::Testing(Part::Names)));
        slot.put(Reach::Testing(Part::Internet));
        slot.put(Reach::Everything);
        assert_eq!(checks.hear(), [1, 2]);
        assert_eq!(reach(&checks), Some(Reach::Everything));
        assert!(checks.file().is_none());
        assert!(checks.hear().is_empty());
    }

    #[test]
    fn a_result_counts_for_one_way_and_some_minutes() {
        let now = Instant::now();
        let (mut checks, mut slot) = running(now);
        slot.put(Reach::Everything);
        checks.hear();
        assert!(checks.follow(Some(&way(Some(1))), now).is_empty());
        assert_eq!(reach(&checks), Some(Reach::Everything));
        checks.follow(Some(&way(Some(1))), now + LASTS);
        assert_eq!(reach(&checks), None);

        let (mut checks, _slot) = running(now);
        assert_eq!(checks.follow(Some(&way(Some(9))), now), [1, 2]);
        assert_eq!(reach(&checks), None);
        let (mut checks, _slot) = running(now);
        assert_eq!(checks.follow(None, now), [1, 2]);
        assert_eq!(checks.start(None, 3, now), Err(Failure::NoNetwork));
    }

    #[test]
    fn a_thread_brings_the_result() {
        let now = Instant::now();
        let mut checks = Checks::default();
        assert_eq!(checks.start(Some(way(None)), 5, now), Ok(()));
        let end = now + Duration::from_secs(5);
        let done = loop {
            let done = checks.hear();
            if !done.is_empty() || Instant::now() > end {
                break done;
            }
            let files: Vec<_> = checks.file().into_iter().collect();
            lumo_line::wait(&files, Duration::from_secs(1)).unwrap();
        };
        assert_eq!(done, [5]);
        let broken = Reach::Broken(Part::Router, Fault::Missing);
        assert_eq!(reach(&checks), Some(broken));
    }
}
