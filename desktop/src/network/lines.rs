// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules for when a relay starts and ends. Nothing here opens a socket or waits, `keeper`
//! does that. A line is one tab that would like a relay.
//!
//! - A relay starts only after a yes of `lumo-net` (`permit`) that was asked for after its line
//!   was there and after the last change of the network. One question can serve several lines.
//! - Each change of the network ends every relay and makes the open question worthless.
//! - A change often comes in several steps, so the next question waits for `SETTLE`. After a
//!   no it waits for `RETRY`. A change of the network ends that wait.
use std::time::{Duration, Instant};

pub(super) const SETTLE: Duration = Duration::from_millis(250);
pub(super) const RETRY: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Offline,
    /// The open question is for this line too.
    Asked,
    Running,
}

struct Line {
    number: u64,
    stage: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    None,
    Open,
    /// Nobody needs the answer any more, but `lumo-net` still works on it.
    Stale,
}

pub(super) struct Lines {
    lines: Vec<Line>,
    /// Whether the person has allowed the Internet.
    allowed: bool,
    /// Whether the network is one that a relay could use.
    usable: bool,
    question: Question,
    /// No question before that.
    from: Instant,
}

impl Lines {
    pub fn new(now: Instant) -> Self {
        Self {
            lines: Vec::new(),
            allowed: false,
            usable: false,
            question: Question::None,
            from: now,
        }
    }

    pub fn open(&mut self, number: u64) {
        self.lines.push(Line {
            number,
            stage: Stage::Offline,
        });
    }

    pub fn close(&mut self, number: u64) {
        self.lines.retain(|line| line.number != number);
    }

    /// The person has changed the permission. The relays that lost theirs say so in `ended`.
    pub fn allow(&mut self, allowed: bool, now: Instant) {
        if allowed && !self.allowed {
            self.from = now;
        }
        self.allowed = allowed;
    }

    /// Whether somebody could use a relay, so that the network matters.
    pub fn wanted(&self) -> bool {
        self.allowed && !self.lines.is_empty()
    }

    /// The network is another one now, or can't be read. No relay may go on.
    pub fn network(&mut self, usable: bool, now: Instant) {
        self.usable = usable;
        self.from = now + SETTLE;
        if self.question == Question::Open {
            self.question = Question::Stale;
        }
        for line in &mut self.lines {
            line.stage = Stage::Offline;
        }
    }

    /// Whether to ask `lumo-net` now. A yes counts as asked.
    pub fn ask(&mut self, now: Instant) -> bool {
        let may = self.allowed && self.usable && self.question == Question::None;
        if !may || now < self.from || !self.lines.iter().any(|l| l.stage == Stage::Offline) {
            return false;
        }
        for line in &mut self.lines {
            if line.stage == Stage::Offline {
                line.stage = Stage::Asked;
            }
        }
        self.question = Question::Open;
        true
    }

    /// The answer is there. These lines get a relay, which counts as running from now on.
    pub fn answered(&mut self, yes: bool, now: Instant) -> Vec<u64> {
        let is_open = std::mem::replace(&mut self.question, Question::None) == Question::Open;
        if !is_open {
            return Vec::new();
        }
        if !yes {
            self.from = now + RETRY;
        }
        let starts = yes && self.allowed;
        let mut numbers = Vec::new();
        for line in &mut self.lines {
            if line.stage == Stage::Asked {
                line.stage = if starts {
                    Stage::Running
                } else {
                    Stage::Offline
                };
                if starts {
                    numbers.push(line.number);
                }
            }
        }
        numbers
    }

    /// The relay of this line is gone. After a fault the next one has to wait.
    pub fn ended(&mut self, number: u64, fault: bool, now: Instant) {
        if let Some(line) = self.lines.iter_mut().find(|line| line.number == number) {
            line.stage = Stage::Offline;
        }
        self.from = if fault {
            now + RETRY
        } else {
            self.from.min(now)
        };
    }

    /// Whether whoever calls on this line now has to hear that it is offline. While a question
    /// is open or about to be asked, it is better to let them wait.
    pub fn refuses(&self, number: u64, now: Instant) -> bool {
        let line = self.lines.iter().find(|line| line.number == number);
        line.is_some_and(|line| match line.stage {
            Stage::Running | Stage::Asked => false,
            Stage::Offline => !self.allowed || !self.usable || self.from > now + SETTLE,
        })
    }

    /// When `ask` can say yes without anything else happening before.
    pub fn due(&self) -> Option<Instant> {
        let waits = self.lines.iter().any(|line| line.stage == Stage::Offline);
        let may = self.allowed && self.usable && self.question == Question::None;
        (waits && may).then_some(self.from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [u64; 0] = [];

    /// One tab, with the Internet allowed and a network that works.
    fn ready() -> (Lines, Instant) {
        let now = Instant::now();
        let mut lines = Lines::new(now);
        lines.open(1);
        lines.allow(true, now);
        lines.network(true, now);
        (lines, now + SETTLE)
    }

    #[test]
    fn a_relay_needs_permission_a_network_and_a_yes() {
        let now = Instant::now();
        let mut lines = Lines::new(now);
        assert!(!lines.wanted() && !lines.ask(now));
        lines.open(1);
        assert!(!lines.wanted() && !lines.ask(now) && lines.refuses(1, now));
        lines.allow(true, now);
        assert!(lines.wanted() && !lines.ask(now) && lines.refuses(1, now));
        lines.network(true, now);
        // Whoever calls in the meantime waits for the relay.
        assert!(!lines.ask(now) && !lines.refuses(1, now));
        let now = lines.due().unwrap();
        assert!(lines.ask(now) && !lines.ask(now) && lines.due().is_none());
        assert_eq!(lines.answered(true, now), [1]);
        assert!(!lines.refuses(1, now) && !lines.ask(now));
    }

    #[test]
    fn a_change_makes_the_open_question_worthless() {
        let (mut lines, now) = ready();
        assert!(lines.ask(now));
        lines.network(true, now);
        // `lumo-net` gets one question at a time.
        assert!(!lines.ask(now + RETRY));
        assert_eq!(lines.answered(true, now), NONE);
        assert!(!lines.ask(now));
        assert!(lines.ask(now + SETTLE));
        assert_eq!(lines.answered(true, now + SETTLE), [1]);
        // And the running relay is over as well.
        lines.network(true, now + SETTLE);
        assert!(lines.ask(now + SETTLE + SETTLE));
    }

    #[test]
    fn a_line_needs_a_question_of_its_own_time() {
        let (mut lines, now) = ready();
        assert!(lines.ask(now));
        lines.open(2);
        assert_eq!(lines.answered(true, now), [1]);
        assert!(lines.ask(now));
        lines.close(2);
        assert_eq!(lines.answered(true, now), NONE);
        assert!(!lines.ask(now));
    }

    #[test]
    fn after_a_no_everybody_is_offline_until_the_next_try() {
        let (mut lines, now) = ready();
        assert!(lines.ask(now));
        assert_eq!(lines.answered(false, now), NONE);
        assert!(lines.refuses(1, now) && !lines.ask(now));
        assert_eq!(lines.due(), Some(now + RETRY));
        assert!(!lines.refuses(1, now + RETRY) && lines.ask(now + RETRY));
        assert_eq!(lines.answered(false, now), NONE);
        // A new network can have another answer at once.
        lines.network(true, now);
        assert!(lines.ask(now + SETTLE));
        lines.network(false, now);
        assert!(lines.refuses(1, now + RETRY) && lines.due().is_none());
    }

    #[test]
    fn a_relay_that_fails_waits_and_one_with_new_rights_does_not() {
        let (mut lines, now) = ready();
        assert!(lines.ask(now));
        assert_eq!(lines.answered(true, now), [1]);
        lines.ended(1, false, now);
        assert!(lines.ask(now));
        assert_eq!(lines.answered(true, now), [1]);
        lines.ended(1, true, now);
        assert!(!lines.ask(now) && lines.refuses(1, now));
        assert!(lines.ask(now + RETRY));
        // Permission taken away while `lumo-net` was still thinking.
        lines.allow(false, now);
        assert_eq!(lines.answered(true, now + RETRY), NONE);
        assert!(!lines.wanted() && lines.refuses(1, now + RETRY));
        lines.allow(true, now);
        assert!(lines.ask(now));
    }
}
