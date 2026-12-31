// SPDX-License-Identifier: GPL-2.0-or-later
//! What one new pairing came to. `device::visit` reports where it is and
//! why the link or the pairing ended or the device is unsupported. `Service`
//! in `lib.rs` keeps that here,
//! sends the failure to Base for its log and decides about the one further
//! try. No name, address or key is in it.
use super::device::{End, Update};
use lumo_line::radio::{Step, Unpaired};

#[derive(Default)]
pub struct Trial {
    step: Step,
    hci: u8,
    smp: u8,
    /// A person saw digits, or the pairing itself was turned down.
    answered: bool,
    /// What made the device unsupported.
    why: String,
}

impl Trial {
    pub fn hear(&mut self, update: &Update) {
        match *update {
            Update::Step(step) => self.step = step,
            Update::Hci(code) => self.hci = code,
            Update::Refused(code) => {
                self.smp = code;
                self.answered = true;
            }
            Update::Display(_) => self.answered = true,
            Update::Why(ref why) => self.why.clone_from(why),
            _ => {}
        }
    }

    /// The failure as Base logs it. `again` asks for one more try: only for a
    /// link that was lost before the device was secured, with no answer from
    /// a person or a refusal in between, and only once.
    pub fn failed(&self, end: End, retried: bool) -> Unpaired {
        Unpaired {
            step: self.step,
            end: match end {
                End::Unsupported if !self.why.is_empty() => &self.why,
                End::Gone => "no link",
                End::LostKey => "lost key",
                End::Legacy => "old pairing only",
                End::Unsupported => "unsupported",
            }
            .into(),
            hci: self.hci,
            smp: self.smp,
            again: end == End::Gone
                && !retried
                && !self.answered
                && matches!(self.step, Step::Connecting | Step::Securing),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_more_try_only_for_a_link_lost_before_it_was_secured() {
        let mut trial = Trial::default();
        trial.hear(&Update::Hci(0x3e));
        assert!(trial.failed(End::Gone, false).again);
        assert!(!trial.failed(End::Gone, true).again);
        for end in [End::LostKey, End::Legacy, End::Unsupported] {
            assert!(!trial.failed(end, false).again);
        }
        trial.hear(&Update::Step(Step::Securing));
        assert!(trial.failed(End::Gone, false).again);
        trial.hear(&Update::Step(Step::Reading));
        assert!(!trial.failed(End::Gone, false).again);
        for answer in [Update::Refused(4), Update::Display(1)] {
            let mut trial = Trial::default();
            trial.hear(&Update::Step(Step::Securing));
            trial.hear(&answer);
            assert!(!trial.failed(End::Gone, false).again);
        }
    }
}
