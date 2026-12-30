// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages of other programs, as far as somebody looks at them.
//!
//! The menu names a page by its number here, which stays the same while the menu is open.
//! What a program has said last stays on the screen until it says something new. A page
//! that is on the screen is asked for again and again, and nobody asks for any other.
//! `crate::guest` carries the questions to the programs and brings the replies.
use crate::guest::{Ask, Reply};
use crate::settings::Setting;
use crate::settings::general::NETWORK;
use lumo_line::page::{Answer, Choice, NETWORK_DROPS, Order, Page, Row};
use std::time::{Duration, Instant};

/// The pause between a reply and the next question.
const AGAIN: Duration = Duration::from_secs(1);
/// The same for a program that did not answer. It can be about to start.
const SOON: Duration = Duration::from_millis(200);

/// What is known about a page.
#[derive(Clone, Debug, PartialEq)]
enum Content {
    /// Nobody has answered yet.
    Unknown,
    /// The program does not run, or it hangs.
    Silent,
    /// The program does not have the page any more.
    Gone,
    Page(Page),
}

#[derive(Clone, Debug)]
struct Guest {
    part: &'static Setting,
    id: String,
    content: Content,
    /// When to ask again, or `None` while a question is on its way.
    next: Option<Instant>,
}

#[derive(Clone, Debug, Default)]
pub struct Guests {
    pages: Vec<Guest>,
    asks: Vec<Ask>,
    network_open: bool,
    network_visit: u64,
    /// The program for the network is an older one that has no page with live counters.
    network_plain: bool,
}

impl Guests {
    /// The number of a page. If it is new, somebody has to ask for it, see `want`.
    pub fn number(&mut self, part: &'static Setting, id: &str, now: Instant) -> usize {
        self.find(part, id).unwrap_or_else(|| {
            self.pages.push(Guest {
                part,
                id: id.into(),
                content: Content::Unknown,
                next: Some(now),
            });
            self.pages.len() - 1
        })
    }

    /// The number of a page that somebody has asked for before.
    pub fn find(&self, part: &'static Setting, id: &str) -> Option<usize> {
        let is_it = |guest: &Guest| guest.part == part && guest.id == id;
        self.pages.iter().position(is_it)
    }

    /// The switch of the program with this page.
    pub fn part(&self, number: usize) -> &'static Setting {
        self.pages[number].part
    }

    /// What the program has said last, if it has said anything.
    pub fn page(&self, number: usize) -> Option<&Page> {
        match &self.pages[number].content {
            Content::Page(page) => Some(page),
            _ => None,
        }
    }

    pub fn row(&self, number: usize, row: usize) -> Option<&Row> {
        self.page(number)?.rows.get(row)
    }

    /// Whether somebody still waits for the first answer about it.
    pub fn is_unknown(&self, number: usize) -> bool {
        self.pages[number].content == Content::Unknown
    }

    pub fn is_gone(&self, number: usize) -> bool {
        self.pages[number].content == Content::Gone
    }

    /// A summary in System needs no live counters. Refresh immediately on entering Network,
    /// even if System asked for the summary a moment ago.
    pub fn network(&mut self, open: bool, now: Instant) {
        if open != self.network_open {
            self.network_open = open;
            if open {
                self.network_visit = self.network_visit.wrapping_add(1);
            }
            if let Some(n) = self.find(&NETWORK, "") {
                self.pages[n].next = Some(now);
            }
        }
    }

    /// Ask for the pages with these numbers if it is time.
    pub fn want(&mut self, numbers: &[usize], now: Instant) {
        for number in numbers {
            let guest = &mut self.pages[*number];
            if guest.next.is_some_and(|next| next <= now) {
                guest.next = None;
                let is_live = self.network_open && !self.network_plain;
                let id = if is_live && guest.part == &NETWORK && guest.id.is_empty() {
                    format!("{NETWORK_DROPS}{}", self.network_visit)
                } else {
                    guest.id.clone()
                };
                self.asks.push(Ask {
                    part: guest.part,
                    order: Order::Page(id),
                });
            }
        }
    }

    /// When `want` has something to do for them.
    pub fn next(&self, numbers: &[usize]) -> Option<Instant> {
        numbers.iter().filter_map(|&n| self.pages[n].next).min()
    }

    /// Tell the program what somebody has done with the row of this name.
    pub fn choose(&mut self, number: usize, row: String, choice: Choice) {
        let guest = &self.pages[number];
        let page = guest.id.clone();
        self.asks.push(Ask {
            part: guest.part,
            order: Order::Choose { page, row, choice },
        });
    }

    /// What the programs have to hear.
    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Take in a reply. After a choice, the answer says what comes of it.
    pub fn hear(&mut self, reply: &Reply, now: Instant) -> Option<Answer> {
        let part = reply.ask.part;
        match &reply.ask.order {
            Order::Page(id) => {
                let is_live = part == &NETWORK && id.starts_with(NETWORK_DROPS);
                let root = is_live || (part == &NETWORK && id.is_empty());
                let wants_live = self.network_open && !self.network_plain;
                if root
                    && (wants_live != is_live
                        || (is_live && *id != format!("{NETWORK_DROPS}{}", self.network_visit)))
                {
                    return None;
                }
                let number = self.find(part, if root { "" } else { id })?;
                let page = |lines: &Vec<String>| Page::read(lines, id);
                if is_live
                    && reply
                        .lines
                        .as_ref()
                        .is_some_and(|lines| page(lines).is_none())
                {
                    // The page itself is still there, only without the counters.
                    self.network_plain = true;
                    self.pages[number].next = Some(now);
                    return None;
                }
                let (content, pause) = match &reply.lines {
                    Some(lines) => (page(lines).map_or(Content::Gone, Content::Page), AGAIN),
                    None => (Content::Silent, SOON),
                };
                let guest = &mut self.pages[number];
                (guest.content, guest.next) = (content, Some(now + pause));
                None
            }
            Order::Choose { .. } => {
                // Its pages may be different now. A question that is on its way already can
                // have been too early, but the next one is not far.
                for guest in self.pages.iter_mut().filter(|guest| guest.part == part) {
                    guest.next = guest.next.map(|next| next.min(now));
                }
                let silent = || Answer {
                    go: None,
                    why: Some(String::new()),
                };
                Some(reply.lines.as_deref().map_or_else(silent, Answer::read))
            }
        }
    }

    /// Nobody looks at them any more. What somebody has chosen still goes out.
    pub fn close(&mut self) {
        self.pages.clear();
        self.network_open = false;
        // The next menu can meet a newer program.
        self.network_plain = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::general::PHONE_CONTROL;
    use lumo_line::page::Value;

    fn reply(ask: &Ask, page: Option<&Page>) -> Reply {
        let Order::Page(id) = &ask.order else {
            panic!("{ask:?}")
        };
        let lines = page.map_or(vec!["{\"failed\":\"page\"}".into()], |page| page.lines(id));
        Reply {
            ask: ask.clone(),
            lines: Some(lines),
        }
    }

    #[test]
    fn only_the_open_network_page_asks_for_live_counts() {
        let now = Instant::now();
        let mut guests = Guests::default();
        let root = guests.number(&NETWORK, "", now);
        let ask = |guests: &mut Guests, open| {
            guests.network(open, now);
            guests.want(&[root], now);
            guests.take_asks().pop().unwrap()
        };
        let summary = ask(&mut guests, false);
        assert_eq!(summary.order, Order::Page(String::new()));
        let first = ask(&mut guests, true);
        assert_eq!(first.order, Order::Page("drops 1".into()));
        assert_eq!(ask(&mut guests, false), summary);
        let again = ask(&mut guests, true);
        assert_ne!(first, again);
        let page = Page {
            title: "Network".into(),
            ..Page::default()
        };
        guests.hear(&reply(&first, Some(&page)), now);
        guests.hear(&reply(&summary, Some(&page)), now);
        assert!(guests.is_unknown(root));
        guests.hear(&reply(&again, Some(&page)), now);
        assert_eq!(guests.page(root), Some(&page));
    }

    #[test]
    fn a_program_without_live_counts_is_asked_for_its_plain_page() {
        let now = Instant::now();
        let mut guests = Guests::default();
        let root = guests.number(&NETWORK, "", now);
        guests.network(true, now);
        let ask = |guests: &mut Guests| {
            guests.want(&[root], now + AGAIN);
            guests.take_asks().pop().unwrap()
        };
        let live = ask(&mut guests);
        guests.hear(&reply(&live, None), now);
        assert!(guests.is_unknown(root), "the page is not gone");
        let plain = ask(&mut guests);
        assert_eq!(plain.order, Order::Page(String::new()));
        let page = Page::default();
        guests.hear(&reply(&plain, Some(&page)), now);
        assert_eq!(guests.page(root), Some(&page));
        assert_eq!(ask(&mut guests), plain, "it is not tried again and again");
        // Only a program without the plain page has none at all.
        guests.hear(&reply(&plain, None), now);
        assert!(guests.is_gone(root));
        guests.close();
        guests.number(&NETWORK, "", now);
        guests.network(true, now);
        assert_eq!(ask(&mut guests).order, Order::Page("drops 2".into()));
    }

    #[test]
    fn a_page_is_asked_for_while_somebody_looks_at_it() {
        let now = Instant::now();
        let mut guests = Guests::default();
        let [first, other] = [&NETWORK, &PHONE_CONTROL].map(|part| guests.number(part, "", now));
        assert_eq!(guests.number(&NETWORK, "", now), first);
        assert!(guests.is_unknown(first));
        guests.want(&[first], now);
        guests.want(&[first], now + AGAIN);
        let asks = guests.take_asks();
        assert_eq!(asks.len(), 1, "the first question has no answer yet");
        assert_eq!(guests.next(&[first]), None);
        assert_eq!(guests.next(&[first, other]), Some(now));

        let page = Page {
            rows: vec![Row::new("1", "One", Value::Action)],
            ..Page::default()
        };
        assert_eq!(guests.hear(&reply(&asks[0], Some(&page)), now), None);
        assert_eq!(guests.page(first), Some(&page));
        assert_eq!(guests.next(&[first]), Some(now + AGAIN));
        guests.want(&[first], now);
        assert!(guests.take_asks().is_empty());
        let silent = Reply {
            ask: asks[0].clone(),
            lines: None,
        };
        guests.hear(&silent, now);
        assert!(guests.page(first).is_none() && !guests.is_gone(first));
        assert_eq!(guests.next(&[first]), Some(now + SOON));
        guests.hear(&reply(&asks[0], None), now);
        assert!(guests.is_gone(first));
        // The answer can come after somebody has closed the menu.
        guests.close();
        assert_eq!(guests.hear(&reply(&asks[0], Some(&page)), now), None);
    }

    #[test]
    fn a_choice_brings_the_page_again_at_once() {
        let now = Instant::now();
        let mut guests = Guests::default();
        let number = guests.number(&NETWORK, "wifi", now);
        guests.want(&[number], now);
        let page = Page {
            rows: vec![Row::new("on", "Wi-Fi", Value::Switch(false))],
            ..Page::default()
        };
        let asks = guests.take_asks();
        guests.hear(&reply(&asks[0], Some(&page)), now);
        guests.choose(number, "on".into(), Choice::Switch(true));
        let ask = guests.take_asks().remove(0);
        let choice = Order::Choose {
            page: "wifi".into(),
            row: "on".into(),
            choice: Choice::Switch(true),
        };
        assert_eq!((ask.part, &ask.order), (&NETWORK, &choice));
        let reply = Reply {
            ask,
            lines: Some(vec!["{\"done\":\"choose\"}".into()]),
        };
        let answer = guests.hear(&reply, now).unwrap();
        assert_eq!((answer.go, answer.why), (None, None));
        assert_eq!(guests.next(&[number]), Some(now));
        let lines = None;
        let answer = guests.hear(&Reply { lines, ..reply }, now).unwrap();
        assert!(answer.why.is_some(), "nobody knows whether it worked");
    }
}
