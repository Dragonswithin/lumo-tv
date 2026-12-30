// SPDX-License-Identifier: GPL-2.0-or-later
//! Keys of a first pairing over Bluetooth that no phone has used yet.
//!
//! `setup` saves a new key before the phone knows whether the TV has it, because one of the
//! two has to be first. The phone can vanish at that moment. So the line of such a key has
//! two more fields: `setup`, the ticket of the code that it belongs to, and `left`, how many
//! minutes of running time it still has. The first normal request with the key takes both
//! away. Without one, the key goes after `LIFE`.
//!
//! An earlier key of the same phone stays beside the new one until then. So a phone that
//! never heard the end of its new pairing still has the old one, and `Phones::list` can have
//! more than one line for a phone. Removing the phone takes all of them.
//!
//! What only takes a key away counts at once, even if the file cannot be written. The file
//! follows as soon as it can, see `Marks::owed`. Adding a key is the other way round.
use super::{MOST, Phone, Phones, Rights, Storage, Sum, sum};
use lumo_line::json::{Value, read, read_hex};
use std::io::{Error, Result};
use std::time::{Duration, Instant};

/// A phone uses its key within a second. A day is for one that lost its power.
const LIFE: Duration = Duration::from_secs(24 * 3600);
/// How often the file learns how much is left. This runs only while there is such a key.
const STEP: Duration = Duration::from_secs(3600);
/// The pause before the file is written again after a failure.
const AGAIN: Duration = Duration::from_secs(60);
const MINUTE: u64 = 60;

#[derive(Clone)]
struct Mark {
    sum: Sum,
    ticket: String,
    left: Duration,
}

pub(super) struct Marks {
    list: Vec<Mark>,
    /// Until when the time of all of them is counted.
    since: Instant,
    /// The file has a key that is gone, or a mark that is. When to write it again.
    owed: Option<Instant>,
}

impl Marks {
    /// Find the marks in the file with the phones.
    pub(super) fn read(text: &str) -> Self {
        let mark = |line| {
            let fields = read(line)?;
            let field = |name| Some(&fields.iter().find(|(known, _)| known == name)?.1);
            let Value::Text(ticket) = field("setup")? else {
                return None;
            };
            let Value::Text(key) = field("key")? else {
                return None;
            };
            // Without a number that makes sense, the key has no time left.
            let minutes = match field("left") {
                Some(Value::Number(minutes)) => u64::try_from(*minutes).unwrap_or(0),
                _ => 0,
            };
            Some(Mark {
                sum: read_hex(key)?.try_into().ok()?,
                ticket: ticket.clone(),
                left: Duration::from_secs(minutes.saturating_mul(MINUTE)).min(LIFE),
            })
        };
        Self {
            list: text.lines().filter_map(mark).collect(),
            since: Instant::now(),
            owed: None,
        }
    }

    /// The two more fields in the line of this phone.
    pub(super) fn fields(&self, phone: &Phone) -> Vec<(&'static str, Value)> {
        let mark = self.list.iter().find(|mark| mark.sum == phone.sum);
        mark.map_or_else(Vec::new, |mark| {
            let minutes = mark.left.as_secs().div_ceil(MINUTE) as i64;
            vec![
                ("setup", mark.ticket.as_str().into()),
                ("left", minutes.into()),
            ]
        })
    }

    fn has(&self, sum: &Sum) -> bool {
        self.list.iter().any(|mark| mark.sum == *sum)
    }

    /// Count the time until now.
    fn count(&mut self, now: Instant) {
        let passed = now.saturating_duration_since(self.since);
        self.since = now;
        for mark in &mut self.list {
            mark.left = mark.left.saturating_sub(passed);
        }
    }

    pub(super) fn forget_absent(&mut self, list: &[Phone]) {
        self.list
            .retain(|mark| list.iter().any(|p| p.sum == mark.sum));
    }
}

impl Phones {
    /// Let a phone in with a key that it may not have yet. An earlier key stays. If the list
    /// cannot be saved, nothing changes.
    pub(crate) fn add_unclaimed(
        &mut self,
        (id, name): (&str, &str),
        key: &str,
        ticket: &str,
        now: Instant,
    ) -> Result<()> {
        // A key that only lives until a restart would be half a pairing.
        if !matches!(self.storage, Storage::Ready) || self.list.len() >= 2 * MOST {
            return Err(Error::other("the list takes no phone now"));
        }
        let phone = Phone {
            id: id.into(),
            name: name.into(),
            rights: Rights::Control,
            sum: sum(key),
        };
        self.marks.count(now);
        self.marks.list.push(Mark {
            sum: phone.sum,
            ticket: ticket.into(),
            left: LIFE,
        });
        let list = self.list.iter().cloned().chain([phone]).collect();
        let done = self.save(list);
        if done.is_err() {
            self.marks.list.pop();
        }
        done
    }

    /// Whether only `setup` may take this key, and the ticket of its code.
    pub(crate) fn unclaimed_ticket(&self, key: &str) -> Option<&str> {
        let sum = sum(key);
        let mark = self.marks.list.iter().find(|mark| mark.sum == sum)?;
        Some(&mark.ticket)
    }

    /// Whether a phone has a key that nobody has used yet.
    pub(crate) fn is_unfinished(&self, id: &str) -> bool {
        let mut own = self.list.iter().filter(|phone| phone.id == id);
        own.any(|phone| self.marks.has(&phone.sum))
    }

    /// Take a new key back that no phone may use after all. This is for the key of one
    /// pairing alone: one without a mark stays, whoever asks.
    pub(crate) fn withdraw(&mut self, key: &str, now: Instant) {
        let sum = sum(key);
        if self.marks.has(&sum) {
            self.list.retain(|phone| phone.sum != sum);
            self.settle(now);
        }
    }

    /// A phone has used this key for something else than its setup, so it has it. Its
    /// earlier keys go.
    pub(crate) fn claim(&mut self, key: &str, now: Instant) {
        if self.marks.list.is_empty() {
            return;
        }
        let sum = sum(key);
        if !self.marks.has(&sum) {
            return;
        }
        let Some(id) = self.find(key).map(|phone| phone.id.clone()) else {
            return;
        };
        self.list.retain(|p| p.id != id || p.sum == sum);
        self.marks.list.retain(|mark| mark.sum != sum);
        self.settle(now);
    }

    /// Write the list as it is now, or later if that is not possible.
    fn settle(&mut self, now: Instant) {
        let done = self.save(self.list.clone());
        self.marks.forget_absent(&self.list);
        self.marks.owed = done.is_err().then(|| now + AGAIN);
    }

    /// When `pass_unclaimed` has something to do.
    pub(crate) fn unclaimed_deadline(&self) -> Option<Instant> {
        let marks = &self.marks;
        let left = marks.list.iter().map(|mark| mark.left).min();
        let step = left.map(|left| marks.since + left.min(STEP));
        step.into_iter().chain(marks.owed).min()
    }

    /// Count the running time, and drop what has none left.
    pub(crate) fn pass_unclaimed(&mut self, now: Instant) {
        if self.unclaimed_deadline().is_none_or(|next| next > now) {
            return;
        }
        self.marks.count(now);
        let is_over = |sum: &Sum| {
            let mut marks = self.marks.list.iter();
            marks.any(|mark| mark.sum == *sum && mark.left.is_zero())
        };
        self.list.retain(|phone| !is_over(&phone.sum));
        self.settle(now);
    }

    /// The program ends in the usual way. Keep what has passed since the last step.
    pub(crate) fn end_unclaimed(&mut self, now: Instant) {
        if !self.marks.list.is_empty() {
            self.marks.count(now);
            self.settle(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phones::tests::phones;
    use crate::store::tests::Scratch;
    use std::path::Path;

    const TICKET: &str = "0123456789abcdef";
    const KEY: &str = "new";
    const PHONE: (&str, &str) = ("app-1", "Phone");

    fn text(scratch: &Scratch) -> String {
        scratch.folder().read(super::super::FILE).unwrap().unwrap()
    }

    /// Nothing can be written while a folder has the name of the draft.
    fn block(scratch: &Scratch) -> impl Fn() + use<> {
        let draft = scratch.path().join("phones.new");
        std::fs::create_dir(&draft).unwrap();
        move || std::fs::remove_dir(Path::new(&draft)).unwrap()
    }

    #[test]
    fn a_new_key_waits_for_its_phone_and_the_old_one_stays_until_then() {
        let scratch = Scratch::new("unclaimed");
        let now = Instant::now();
        let mut all = phones(&scratch);
        let old = all.add("app-1", "Old name").unwrap();
        let other = all.add("app-2", "Other").unwrap();
        all.add_unclaimed(PHONE, KEY, TICKET, now).unwrap();
        assert!(!text(&scratch).contains(KEY), "only its sum is in the file");
        // The same after a restart.
        for mut all in [all, phones(&scratch)] {
            for key in [&old, &other, KEY] {
                assert!(all.find(key).is_some());
            }
            assert_eq!(all.unclaimed_ticket(KEY), Some(TICKET));
            assert_eq!(all.unclaimed_ticket(&old), None);
            assert!(all.is_unfinished("app-1") && !all.is_unfinished("app-2"));
            all.claim(&other, now);
            all.claim("unknown", now);
            assert!(all.is_unfinished("app-1"), "that was another phone");
        }
        let mut all = phones(&scratch);
        all.claim(KEY, now);
        for all in [all, phones(&scratch)] {
            assert_eq!(all.find(&old), None);
            assert_eq!(all.find(KEY).unwrap().name, "Phone");
            assert!(all.find(&other).is_some() && !all.is_unfinished("app-1"));
            assert_eq!(all.unclaimed_deadline(), None, "nothing wakes the program");
        }
        assert!(!text(&scratch).contains("setup"));
    }

    #[test]
    fn removing_a_phone_takes_both_of_its_keys() {
        let scratch = Scratch::new("unclaimed-remove");
        let now = Instant::now();
        let mut all = phones(&scratch);
        let old = all.add("app-1", "Phone").unwrap();
        all.add_unclaimed(PHONE, KEY, TICKET, now).unwrap();
        assert!(all.remove("app-1").unwrap());
        assert!(all.list().is_empty() && all.unclaimed_deadline().is_none());
        assert!(all.find(&old).is_none() && all.find(KEY).is_none());
        assert_eq!(text(&scratch), "");
    }

    #[test]
    fn an_unused_key_goes_after_a_day_of_running_time() {
        let scratch = Scratch::new("unclaimed-day");
        let start = Instant::now();
        let mut all = phones(&scratch);
        let old = all.add("app-1", "Phone").unwrap();
        all.add_unclaimed(PHONE, KEY, TICKET, start).unwrap();
        for hour in 1..=20 {
            assert_eq!(all.unclaimed_deadline(), Some(start + hour * STEP));
            all.pass_unclaimed(start + hour * STEP);
        }
        // The TV ends 30 minutes later. How long it is off does not count.
        all.end_unclaimed(start + 20 * STEP + STEP / 2);
        assert!(
            text(&scratch).contains("\"left\":210"),
            "{}",
            text(&scratch)
        );
        let mut all = phones(&scratch);
        for _ in 0..3 {
            all.pass_unclaimed(all.unclaimed_deadline().unwrap());
            assert!(all.find(KEY).is_some());
        }
        let last = all.unclaimed_deadline().unwrap();
        assert!(last <= Instant::now() + 3 * STEP + STEP / 2);
        all.pass_unclaimed(last - Duration::from_secs(1));
        assert!(all.find(KEY).is_some());
        all.pass_unclaimed(last);
        for all in [all, phones(&scratch)] {
            assert!(all.find(KEY).is_none() && all.find(&old).is_some());
            assert_eq!(all.unclaimed_deadline(), None);
        }
    }

    #[test]
    fn a_pairing_from_anywhere_else_never_expires() {
        let scratch = Scratch::new("unclaimed-others");
        let start = Instant::now();
        let years = start + 1000 * LIFE;
        let mut all = phones(&scratch);
        let own = [
            all.add("app-1", "Phone").unwrap(),
            all.add("app-2", "Other").unwrap(),
            all.add_assistant("helper", "Assistant").unwrap(),
        ];
        let before = text(&scratch);
        assert_eq!(all.unclaimed_deadline(), None);
        all.pass_unclaimed(years);
        all.end_unclaimed(years);
        assert_eq!(text(&scratch), before);
        // Two keys beside them run out, one of them for a phone that is paired already.
        all.add_unclaimed(PHONE, KEY, TICKET, start).unwrap();
        all.add_unclaimed(("app-3", "New"), "third", "2222", start)
            .unwrap();
        all.pass_unclaimed(years);
        for all in [all, phones(&scratch)] {
            assert!(own.iter().all(|key| all.find(key).is_some()));
            assert!(all.find(KEY).is_none() && all.find("third").is_none());
            assert_eq!(all.unclaimed_deadline(), None);
        }
        assert_eq!(text(&scratch), before, "byte for byte");
        // Only a ticket makes a key one that can run out.
        let odd = before.replace("\"app-1\"", "\"app-1\",\"left\":0");
        assert_ne!(odd, before);
        scratch.folder().write("phones.json", &odd).unwrap();
        let mut all = phones(&scratch);
        all.pass_unclaimed(years);
        assert!(own.iter().all(|key| all.find(key).is_some()));
        // Nor does one that its phone has used.
        all.add_unclaimed(PHONE, KEY, TICKET, start).unwrap();
        all.claim(KEY, start);
        all.pass_unclaimed(years);
        assert!(all.find(KEY).is_some());
    }

    #[test]
    fn a_damaged_mark_gives_no_more_time() {
        let scratch = Scratch::new("unclaimed-damaged");
        let now = Instant::now();
        phones(&scratch)
            .add_unclaimed(PHONE, KEY, TICKET, now)
            .unwrap();
        let whole = text(&scratch);
        for (left, stays) in [("-5", false), ("\"a\"", false), ("99999999", true)] {
            let damaged = whole.replace("1440", left);
            scratch.folder().write("phones.json", &damaged).unwrap();
            let mut all = phones(&scratch);
            all.pass_unclaimed(Instant::now());
            assert_eq!(all.find(KEY).is_some(), stays, "{left}");
            all.pass_unclaimed(Instant::now() + LIFE);
            assert!(all.find(KEY).is_none(), "never longer than a day");
        }
    }

    #[test]
    fn a_key_that_cannot_be_saved_does_not_exist() {
        let scratch = Scratch::new("unclaimed-unsaved");
        let now = Instant::now();
        let mut all = phones(&scratch);
        let old = all.add("app-1", "Phone").unwrap();
        let (before, unblock) = (text(&scratch), block(&scratch));
        assert!(all.add_unclaimed(PHONE, KEY, TICKET, now).is_err());
        assert!(all.find(KEY).is_none() && all.unclaimed_ticket(KEY).is_none());
        assert!(all.find(&old).is_some());
        assert_eq!(all.unclaimed_deadline(), None);
        unblock();
        assert_eq!(text(&scratch), before);
        all.add_unclaimed(PHONE, KEY, TICKET, now).unwrap();
    }

    #[test]
    fn taking_a_key_back_never_touches_another_one_even_if_the_file_fails() {
        for fails in [false, true] {
            let scratch = Scratch::new("unclaimed-back");
            let now = Instant::now();
            let mut all = phones(&scratch);
            let old = all.add("app-1", "Phone").unwrap();
            let other = all.add("app-2", "Other").unwrap();
            all.add_unclaimed(PHONE, "earlier", "1111", now).unwrap();
            all.add_unclaimed(PHONE, KEY, TICKET, now).unwrap();
            let before = text(&scratch);
            let unblock = fails.then(|| block(&scratch));
            all.withdraw(&old, now);
            all.withdraw(&other, now);
            all.withdraw("unknown", now);
            assert_eq!(all.list().len(), 4, "only a new key can be taken back");
            all.withdraw(KEY, now);
            let holds = |all: &Phones| {
                assert!(all.find(KEY).is_none());
                for key in [&old, &other, "earlier"] {
                    assert!(all.find(key).is_some(), "{key}");
                }
            };
            holds(&all);
            if let Some(unblock) = unblock {
                // The file still has it, so it is written again until it does not.
                assert_eq!(text(&scratch), before);
                let next = all.unclaimed_deadline().unwrap();
                assert_eq!(next, now + AGAIN);
                all.pass_unclaimed(next);
                assert_eq!(all.unclaimed_deadline(), Some(next + AGAIN));
                holds(&all);
                unblock();
                all.pass_unclaimed(next + AGAIN);
            }
            assert!(all.unclaimed_deadline().is_some());
            holds(&all);
            holds(&phones(&scratch));
        }
    }

    #[test]
    fn a_list_that_nobody_can_read_takes_no_new_key() {
        let scratch = Scratch::new("unclaimed-unread");
        let _ = scratch.folder();
        std::fs::create_dir(scratch.path().join("phones.json")).unwrap();
        let mut all = Phones::open(scratch.folder(), |_| ());
        assert!(all.allow_temporary(true));
        assert!(
            all.add_unclaimed(PHONE, KEY, TICKET, Instant::now())
                .is_err()
        );
        assert!(all.find(KEY).is_none());
    }
}
