// SPDX-License-Identifier: GPL-2.0-or-later
//! The part of the TV's menu that belongs to this program: what connects the TV, whether
//! that works, and the radio networks around it.
//!
//! The base asks for a page or says what a person has chosen there, in the way that
//! `lumo_line::page` describes. `Menu` answers at once, because the person waits. What
//! takes longer becomes an order with a number of its own, by which `hear` knows the answer
//! again. `pages`, `address` and `check` show how it goes.
//!
//! The TV searches for networks when somebody looks at them, and again from time to time
//! as long as they do. It tests the connection when somebody opens the page for that.
//!
//! The name of a network is somebody else's text and can be any bytes. In the name of a
//! page or a row it stands behind a word of this program, so it cannot pass for one.
mod address;
mod check;
mod pages;

use crate::network::{Network, Security};
use crate::order::{Failure, Order, Outcome, State};
use crate::store::is_passphrase;
use lumo_line::json::{read_name, show_name};
use lumo_line::page::{Choice, Order as PageOrder, go};
pub use pages::{View, sentence};
use std::cmp::Reverse;
use std::time::{Duration, Instant};

/// The orders of the menu have numbers from here on. Those of the clients stay far below.
const FIRST: u64 = 1 << 63;
/// The pause between two searches while somebody looks. It is shorter than the time for
/// which `station` can use what it has found, so a chosen network is joined at once.
const AGAIN: Duration = Duration::from_secs(15);
/// The base asks for a page every second. After this time nobody looks any more.
const AWAY: Duration = Duration::from_secs(5);
/// More networks are left out, the weakest first. The menu takes 100 rows, and all 32
/// known networks have to fit.
const MOST: usize = 60;
/// In bytes, as the standard has it.
const LONGEST_NAME: usize = 32;

/// The page with the networks, and the one that tests the connection.
const WIFI: &str = "wifi";
const TEST: &str = "test";
/// The page of a network, and the one that asks before the network is forgotten. The name
/// comes behind the word.
const NETWORK: &str = "net ";
const FORGET: &str = "forget ";

/// The row of the firewall on the first page.
const FIREWALL: &str = "firewall";

const GONE: &str = "This is not there any more.";

#[derive(Default)]
pub struct Menu {
    /// Each name once, in the order of the page.
    found: Vec<Network>,
    /// When the last search was over.
    searched: Option<Instant>,
    /// Since when somebody looks at the networks, and when they have looked last.
    looks: Option<(Instant, Instant)>,
    /// The page that somebody has asked for last.
    open: String,
    /// The numbers of the orders that are not done, and the network that is to be joined.
    searching: Option<u64>,
    joining: Option<(u64, Vec<u8>)>,
    /// How the last attempt has ended, if it was no success. A person who comes back after
    /// seeing it wants to know how it is now.
    failed: Option<(Vec<u8>, Failure)>,
    seen: bool,
    /// Names that somebody has typed because no network shows them.
    hidden: Vec<Vec<u8>>,
    orders: Vec<(u64, Order)>,
    count: u64,
    /// Whether somebody wants the firewall to be on, until the program has asked.
    firewall: Option<bool>,
    /// Visit and incoming drop count at the first successful read of this visit.
    baseline: Option<(u64, u64)>,
}

fn page_of(word: &str, name: &[u8]) -> String {
    word.to_owned() + &show_name(name)
}

/// The network that a page is about, if it begins with this word.
fn name_of(page: &str, word: &str) -> Option<Vec<u8>> {
    let name = read_name(page.strip_prefix(word)?)?;
    (1..=LONGEST_NAME).contains(&name.len()).then_some(name)
}

impl Menu {
    /// Answer an order of the base. `orders` has what the program must do for it.
    pub fn answer(&mut self, order: &PageOrder, view: &View, now: Instant) -> Vec<String> {
        let outcome = match order {
            PageOrder::Page(id) => {
                if let Some(visit) = id.strip_prefix(lumo_line::page::NETWORK_DROPS)
                    && let Ok(visit) = visit.parse::<u64>()
                {
                    self.look("", view, now);
                    let counts = self.drops(visit, view);
                    return order.answer(Ok(self.first(view, counts).lines(id)));
                }
                self.look(id, view, now);
                self.page(id, view).map(|page| page.lines(id)).ok_or(GONE)
            }
            PageOrder::Choose { page, row, choice } => self.choose(page, row, choice),
        };
        order.answer(outcome)
    }

    fn drops(&mut self, visit: u64, view: &View) -> Option<(u64, u64)> {
        if view.firewall != Some(crate::firewall::Guard::On) {
            self.baseline = None;
            return None;
        }
        let total = view.dropped?;
        let (id, start) = self.baseline.get_or_insert((visit, total));
        if *id != visit || total < *start {
            (*id, *start) = (visit, total);
        }
        Some((total, total - *start))
    }

    /// The orders for the program since the last call, each with its number.
    pub fn orders(&mut self) -> Vec<(u64, Order)> {
        std::mem::take(&mut self.orders)
    }

    /// Whether somebody has turned the firewall on or off since the last call. It is no `Order`,
    /// because no other program has to do with it.
    pub fn firewall(&mut self) -> Option<bool> {
        self.firewall.take()
    }

    /// An order has ended. The answer is whether it was one of the menu.
    pub fn hear(&mut self, number: u64, outcome: &Outcome, now: Instant) -> bool {
        if self.searching == Some(number) {
            self.searching = None;
            // After a failure, the next search has to wait as well.
            self.searched = Some(now);
        }
        let is_known = |joining: &mut (u64, Vec<u8>)| joining.0 == number;
        if let Some((_, name)) = self.joining.take_if(is_known) {
            self.failed = match outcome {
                // Somebody wants something else now.
                Ok(()) | Err(Failure::Replaced | Failure::NoRadio) => None,
                Err(why) => Some((name, why.clone())),
            };
            self.seen = false;
        }
        let is_own = number >= FIRST;
        if let (true, Err(Failure::Other(text))) = (is_own, outcome) {
            // The pages only say that it did not work.
            eprintln!("radio: {text}");
        }
        is_own
    }

    /// A search is over, whoever wanted it. The strongest network comes first. As long as
    /// somebody goes through the list, what is there keeps its place.
    pub fn take(&mut self, mut found: Vec<Network>, now: Instant) {
        found.retain(|network| !network.name.is_empty());
        found.sort_by_key(|network| (rank(network), Reverse(network.signal)));
        let mut each: Vec<Network> = Vec::new();
        for network in found {
            if each.iter().all(|known| known.name != network.name) {
                each.push(network);
            }
        }
        each.sort_by_key(|network| Reverse(network.signal));
        let watched = self.looks.filter(|(_, last)| now - *last < AWAY);
        if watched.is_some_and(|(first, _)| self.searched.is_some_and(|time| time > first)) {
            let place = |name: &[u8]| self.found.iter().position(|known| known.name == name);
            each.sort_by_key(|network| place(&network.name).unwrap_or(usize::MAX));
        }
        each.truncate(MOST);
        self.found = each;
        self.searched = Some(now);
    }

    fn order(&mut self, order: Order) -> u64 {
        let number = FIRST + self.count;
        self.count += 1;
        self.orders.push((number, order));
        number
    }

    /// Somebody looks at this page.
    fn look(&mut self, id: &str, view: &View, now: Instant) {
        let before = self.looks.filter(|(_, last)| now - *last < AWAY);
        let is_new = std::mem::replace(&mut self.open, id.into()) != id || before.is_none();
        if id.is_empty() {
            return;
        }
        if id == TEST && view.address().is_some() && (is_new || view.test.is_none()) {
            self.order(Order::Test);
        }
        self.looks = Some((before.map_or(now, |(first, _)| first), now));
        self.failed.take_if(|_| before.is_none() && self.seen);
        self.seen = true;
        let is_old = self.searched.is_none_or(|time| now - time >= AGAIN);
        let is_free = matches!(view.air, State::Alone(_) | State::Joined { .. })
            && self.searching.is_none()
            && self.joining.is_none();
        if id == WIFI && is_old && is_free {
            self.searching = Some(self.order(Order::Scan));
        }
        if name_of(id, NETWORK).is_some_and(|name| view.joined() == Some(&name)) {
            // For a new value of the signal.
            self.order(Order::State);
        }
    }

    fn choose(
        &mut self,
        page: &str,
        row: &str,
        choice: &Choice,
    ) -> Result<Vec<String>, &'static str> {
        let network = name_of(page, NETWORK);
        match (network, row, choice) {
            (None, "again", Choice::Action) if page == TEST => {
                self.order(Order::Test);
                return Ok(Vec::new());
            }
            (None, address::AUTOMATIC, Choice::Action) => {
                let medium = address::medium_of(page).ok_or(GONE)?;
                self.order(Order::Automatic(medium));
                return Ok(Vec::new());
            }
            (None, FIREWALL, Choice::Switch(on)) if page.is_empty() => {
                self.firewall = Some(*on);
                return Ok(Vec::new());
            }
            (None, "on", Choice::Switch(on)) => {
                self.failed = None;
                self.order(Order::Switch(*on));
                return Ok(Vec::new());
            }
            (None, "hidden", Choice::Text(name)) => {
                let name = name.as_bytes().to_vec();
                if !(1..=LONGEST_NAME).contains(&name.len()) {
                    return Err("The name of a network has 1 to 32 letters.");
                }
                let next = go(&page_of(NETWORK, &name));
                if self.near(&name).is_none() && !self.hidden.contains(&name) {
                    self.hidden.push(name);
                }
                return Ok(vec![next]);
            }
            (Some(name), "connect", Choice::Action) => self.join(name, None),
            (Some(name), "password", Choice::Text(password)) => {
                if !is_passphrase(password) {
                    return Err("A password has 8 to 63 plain letters, digits or signs.");
                }
                self.join(name, Some(password.clone()));
            }
            (None, "forget", Choice::Action) => {
                let name = name_of(page, FORGET).ok_or(GONE)?;
                self.failed.take_if(|(failed, _)| *failed == name);
                self.order(Order::Forget(name));
            }
            _ => return Err(GONE),
        }
        // There the person sees how it goes.
        Ok(vec![go(WIFI)])
    }

    fn join(&mut self, name: Vec<u8>, passphrase: Option<String>) {
        // A network that hides its name can still be in the list, because an earlier
        // attempt has asked for it.
        let hidden = self.near(&name).is_none() || self.hidden.contains(&name);
        self.failed = None;
        let number = self.order(Order::Join {
            name: name.clone(),
            passphrase,
            hidden,
        });
        self.joining = Some((number, name));
    }

    /// What the last search has found under this name.
    fn near(&self, name: &[u8]) -> Option<&Network> {
        self.found.iter().find(|network| network.name == name)
    }
}

/// Which of two networks with the same name counts: the lower one. An open one next to
/// one with a password can be a trap.
fn rank(network: &Network) -> u8 {
    match network.security {
        Security::Passphrase { .. } | Security::Guarded(_) => 0,
        Security::Open => 1,
        Security::Other => 2,
    }
}

#[cfg(test)]
mod tests;
