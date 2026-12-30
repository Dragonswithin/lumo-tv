// SPDX-License-Identifier: GPL-2.0-or-later
//! A person in front of the TV for the tests of the menu. `Person` asks for pages like the
//! base does, plays the radio's part, and moves the time forward by itself. Each page that
//! it sees has to fit on the screen.
use super::super::*;
use crate::firewall::Guard;
use crate::fixed::Fixed;
use crate::lease::Lease;
use crate::link::Address;
use crate::port::About;
use crate::ports::Medium;
use crate::way::{Reach, Way};
use crate::wish::Obstacle;
use lumo_line::language::faults;
use lumo_line::page::{Answer, Page, Row, Value};
use std::net::Ipv4Addr;

pub const WPA2: Security = Security::Passphrase { group: 4 };
pub const RADIO: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 8);

/// The letters that fit into the four lines below a page of the menu.
const ROOM: usize = 133;
/// The letters that fit into a row together with its value. A longer value is cut.
const LINE: usize = 28;

pub struct Person {
    pub menu: Menu,
    pub now: Instant,
    pub cable: bool,
    pub cable_address: Option<Ipv4Addr>,
    pub air: State,
    pub radio_address: Option<Ipv4Addr>,
    /// The fixed address at the cable or at the radio, and why the TV does not use it.
    pub fixed: Option<(Medium, Fixed, Option<Obstacle>)>,
    /// Whether the network has lent what the TV uses.
    pub is_lent: bool,
    pub known: Vec<Vec<u8>>,
    pub test: Option<(Way, Reach)>,
    pub firewall: Option<Guard>,
    pub dropped: Option<u64>,
    /// Everything that the menu has said.
    pub heard: String,
}

pub fn network(name: &str, signal: i32, security: Security) -> Network {
    Network {
        name: name.into(),
        point: [2; 6],
        frequency: 2412,
        signal,
        security,
        protection: None,
    }
}

/// What a router lends together with this address.
fn lease(address: Ipv4Addr) -> Lease {
    let [a, b, c, _] = address.octets();
    let router = Ipv4Addr::new(a, b, c, 1);
    let address = Address {
        address,
        prefix: 24,
    };
    let names = vec![router, [198, 51, 100, 200].into()];
    Fixed::new(address, router, names).unwrap().lease()
}

impl Person {
    pub fn new() -> Self {
        Self {
            menu: Menu::default(),
            now: Instant::now(),
            cable: false,
            cable_address: None,
            air: State::Alone(None),
            radio_address: None,
            fixed: None,
            is_lent: true,
            known: Vec::new(),
            test: None,
            firewall: None,
            dropped: None,
            heard: String::new(),
        }
    }

    /// Somebody who looks at the list after a search.
    pub fn among(networks: &[Network]) -> Self {
        let mut person = Self::new();
        person.page(WIFI);
        person.found(networks);
        person
    }

    pub fn found(&mut self, networks: &[Network]) {
        self.now += Duration::from_secs(3);
        self.menu.take(networks.to_vec(), self.now);
        for (number, order) in self.menu.orders() {
            assert!(order == Order::Scan, "{}", order.word());
            assert!(self.menu.hear(number, &Ok(()), self.now));
        }
    }

    pub fn tell(&mut self, order: PageOrder) -> Vec<String> {
        let [cable, radio] = [self.cable_address, self.radio_address].map(|a| a.map(lease));
        let about = |medium: Medium| {
            let lease = match medium {
                Medium::Cable => cable.as_ref(),
                Medium::Radio => radio.as_ref(),
            };
            let fixed = self.fixed.as_ref().filter(|(at, ..)| *at == medium);
            About {
                hardware: Some([2, 0, 0, 0, 0, 1 + medium as u8]),
                lease,
                is_lent: lease.is_some() && self.is_lent,
                fixed: fixed.map(|(_, fixed, _)| fixed),
                obstacle: fixed.and_then(|(.., obstacle)| *obstacle),
            }
        };
        let view = View {
            has_cable: self.cable,
            cable: about(Medium::Cable),
            air: &self.air,
            radio: about(Medium::Radio),
            known: &self.known,
            test: self.test.as_ref().map(|(way, reach)| (way, *reach)),
            firewall: self.firewall,
            dropped: self.dropped,
        };
        let lines = self.menu.answer(&order, &view, self.now);
        self.heard += &lines.concat();
        lines
    }

    pub fn look(&mut self, id: &str) -> Option<Page> {
        self.now += Duration::from_secs(1);
        let page = Page::read(&self.tell(PageOrder::Page(id.into())), id)?;
        for row in &page.rows {
            if let Value::Fact(text) = &row.value {
                let letters = row.title.chars().chain(text.chars()).count();
                assert!(letters <= LINE, "too long: {} {text}", row.title);
            }
            for text in [&row.help, &row.obstacle] {
                assert!(text.chars().count() <= ROOM, "too long: {text}");
            }
        }
        let faults = faults(&page, &self.names());
        assert!(faults.is_empty(), "{}", faults.join("\n"));
        Some(page)
    }

    /// The names of all networks that the menu knows, which stay the same in every language.
    fn names(&self) -> Vec<String> {
        let (menu, air) = (&self.menu, &self.air);
        let found = menu.found.iter().map(|network| &network.name);
        let tried = menu.failed.iter().map(|(name, _)| name);
        let chosen = menu.joining.iter().map(|(_, name)| name);
        let own = match air {
            State::Joined { name, .. } | State::Joining(name) => Some(name),
            State::Alone(Some((name, _))) => Some(name),
            _ => None,
        };
        let names = found.chain(tried).chain(chosen).chain(own);
        let open = name_of(&menu.open, NETWORK).or(name_of(&menu.open, FORGET));
        let names = names.chain(&menu.hidden).chain(&self.known).chain(&open);
        names.map(|name| pages::title(name)).collect()
    }

    pub fn page(&mut self, id: &str) -> Page {
        self.look(id).unwrap_or_else(|| panic!("no page {id}"))
    }

    /// The rows of a page as `title: value`.
    pub fn rows(&mut self, id: &str) -> Vec<String> {
        let rows = self.page(id).rows.into_iter();
        let text = |value| match value {
            Value::Fact(text) => text,
            Value::Page { summary, .. } => format!("{summary} >"),
            Value::Switch(on) => format!("{on}"),
            Value::Pick { chosen, note } => format!("{chosen} {note}"),
            Value::Text(question) => format!("[{}]", question.title),
            Value::Action => "!".into(),
            Value::Leave => "<".into(),
            Value::Photo(_) => unreachable!("the pages of the network have no photos"),
        };
        rows.map(|row| format!("{}: {}", row.title, text(row.value)))
            .collect()
    }

    pub fn row(&mut self, page: &str, id: &str) -> Row {
        let rows = self.page(page).rows.into_iter();
        let mut rows = rows.filter(|row| row.id == id);
        rows.next().unwrap_or_else(|| panic!("no row {id}"))
    }

    pub fn choose(&mut self, page: &str, row: &str, choice: Choice) -> Answer {
        Answer::read(&self.tell(PageOrder::Choose {
            page: page.into(),
            row: row.into(),
            choice,
        }))
    }

    pub fn type_in(&mut self, page: &str, row: &str, text: &str) -> Answer {
        self.choose(page, row, Choice::Text(text.into()))
    }

    /// The only order for the radio since the last time, with its number.
    pub fn order(&mut self) -> (u64, Order) {
        let mut orders = self.menu.orders();
        assert_eq!(orders.len(), 1);
        orders.remove(0)
    }

    pub fn hear(&mut self, number: u64, outcome: Outcome) {
        assert!(self.menu.hear(number, &outcome, self.now));
    }

    pub fn joins(&mut self, name: &str) {
        self.air = State::Joined {
            name: name.into(),
            point: [2; 6],
            frequency: 2412,
            signal: -50,
            security: WPA2,
        };
        self.radio_address = Some(RADIO);
    }
}

pub fn went_to(page: &str) -> Answer {
    Answer {
        go: Some(page.into()),
        why: None,
    }
}

pub fn join(name: &str, passphrase: Option<&str>, hidden: bool) -> Order {
    Order::Join {
        name: name.into(),
        passphrase: passphrase.map(Into::into),
        hidden,
    }
}
