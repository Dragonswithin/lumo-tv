// SPDX-License-Identifier: GPL-2.0-or-later
//! The kernel's filter for the packets of the TV, without the tool that usually sets it up.
//!
//! The kernel takes a whole table at once, in the form of its public headers `ip_tables.h`,
//! `ip6_tables.h` and `x_tables.h`. It checks the table, then exchanges it in one step. After an
//! error the table before is still in force. The table stays when the program ends, and goes when
//! the TV turns off.
//!
//! `replace` writes a `Table` for one family of addresses. `drops` reads how many packets for the
//! TV one has dropped. The TV passes on nothing for others.
//!
//! Which packets are welcome is a matter of `firewall`, and which ones may leave is one of `going`.
//! The call itself is in `system`.
mod drops;

use crate::system::{replace_table, table_size};
pub use drops::dropped;
use std::io::Result;
use std::net::IpAddr;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

/// All rules for one family. A packet meets the rules of a list in their order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Every packet for the TV. What no rule takes is dropped.
    pub coming: Vec<Rule>,
    /// Where `Then::Home` leads. What no rule takes comes back to the first list.
    pub home: Vec<Rule>,
    /// Every packet that the TV sends. What no rule takes may leave.
    pub going: Vec<Rule>,
    /// Where `Then::Users` leads. What no rule takes is dropped.
    pub users: Vec<Rule>,
}

/// A packet has to fit all parts of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The interface that it came through.
    pub through: Option<&'static str>,
    /// The interface that it leaves through.
    pub into: Option<&'static str>,
    /// The network of its sender, with the length of the prefix.
    pub from: Option<(IpAddr, u8)>,
    /// The address of its receiver, and a mask with the bits of it that count.
    pub to: Option<(IpAddr, IpAddr)>,
    /// The user who has opened the socket. Only for packets that the TV sends, and never true for
    /// one without a socket.
    pub user: Option<RangeInclusive<u32>>,
    pub what: What,
    pub then: Then,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Anything,
    /// The TV has begun this conversation, or it is an error about one.
    Known,
    /// The ports of the TV.
    Tcp(RangeInclusive<u16>),
    /// The ports of the sender, then those of the TV.
    Udp(RangeInclusive<u16>, RangeInclusive<u16>),
    /// A kind of message of ICMP, or of ICMPv6 in a table for that family.
    Control(u8),
    Protocol(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Accept,
    Drop,
    /// Say at once that nobody listens, as the kernel does for a closed port. Only for `Tcp`.
    Refuse,
    /// Go on with that list of the table.
    Home,
    Users,
}

pub const ALL: RangeInclusive<u16> = 0..=u16::MAX;

/// The table that decides about packets for the TV itself.
const NAME: &[u8] = b"filter";
/// In this order the kernel counts the places where a packet can meet a table.
const PLACES: usize = 5;
const COMING: usize = 1;
const PASSING: usize = 2;
const GOING: usize = 3;
/// The three places of the table `filter`, as bits.
const HOOKS: u32 = 1 << COMING | 1 << PASSING | 1 << GOING;

/// What a rule without a target of its own says. A number from 0 on is a place in the table.
const DROP: i32 = -1;
const ACCEPT: i32 = -2;
const BACK: i32 = -5;

/// Every part of a table begins at a multiple of this.
const STEP: usize = 8;
/// The head of a match or a target: its size, its name and its version.
const HEAD: usize = 32;
/// The head of the whole table, before its rules. The address of the counters is in its end, so
/// it has this size for 32 and for 64 bits.
const TOP: usize = 96;

/// The bits of the match `state`: part of a conversation, and an error about one.
const KNOWN: u32 = 1 << 1 | 1 << 2;

/// The match for users is there only in this version, which the last byte of its head names.
const OWNER_VERSION: u8 = 1;
/// The bit in it that says that the user counts, and not the group.
const USER_COUNTS: u8 = 1;

/// Where the two chains begin, counted from the first rule.
#[derive(Clone, Copy, Default)]
struct Chains {
    home: usize,
    users: usize,
}

impl Family {
    /// The size of a rule before its matches.
    const fn size(self) -> usize {
        match self {
            Family::V4 => 112,
            Family::V6 => 168,
        }
    }

    /// Where a rule has the end of its matches, and after that its own end. Behind these two are a
    /// number for the kernel and the two counters. For IPv6 that needs four bytes to fill up.
    const fn sizes(self) -> usize {
        match self {
            Family::V4 => 88,
            Family::V6 => 140,
        }
    }

    /// Where the addresses end and the names of the interfaces begin.
    const fn names(self) -> usize {
        4 * self.address()
    }

    const fn address(self) -> usize {
        match self {
            Family::V4 => 4,
            Family::V6 => 16,
        }
    }

    /// The protocol ICMP and the name of its match.
    const fn control(self) -> (u8, &'static [u8]) {
        match self {
            Family::V4 => (1, b"icmp"),
            Family::V6 => (58, b"icmp6"),
        }
    }

    /// The number of a TCP reset among the answers of the target `REJECT`.
    const fn reset(self) -> u32 {
        match self {
            Family::V4 => 7,
            Family::V6 => 6,
        }
    }
}

/// A match or a target: its head and its content.
fn part(name: &[u8], content: &[u8]) -> Vec<u8> {
    let size = HEAD + content.len().next_multiple_of(STEP);
    let mut bytes = vec![0; size];
    bytes[..2].copy_from_slice(&(size as u16).to_ne_bytes());
    bytes[2..2 + name.len()].copy_from_slice(name);
    bytes[HEAD..HEAD + content.len()].copy_from_slice(content);
    bytes
}

fn verdict(number: i32) -> Vec<u8> {
    part(b"", &number.to_ne_bytes())
}

fn ports(range: &RangeInclusive<u16>) -> [u8; 4] {
    let ([a, b], [c, d]) = (range.start().to_ne_bytes(), range.end().to_ne_bytes());
    [a, b, c, d]
}

/// The first bits of an address, as many as the prefix is long.
fn mask(prefix: u8, size: usize) -> Vec<u8> {
    let bits = |at| usize::from(prefix).saturating_sub(8 * at).min(8);
    (0..size).map(|at| !(0xffu16 >> bits(at)) as u8).collect()
}

fn owner(users: &RangeInclusive<u32>) -> Vec<u8> {
    // The first and the last user, and the same for groups.
    let mut content = [*users.start(), *users.end(), 0, 0]
        .map(u32::to_ne_bytes)
        .concat();
    // What counts, and what is to be the other way round.
    content.extend([USER_COUNTS, 0, 0, 0]);
    let mut bytes = part(b"owner", &content);
    bytes[HEAD - 1] = OWNER_VERSION;
    bytes
}

fn octets(address: IpAddr) -> Vec<u8> {
    match address {
        IpAddr::V4(address) => address.octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    }
}

impl Rule {
    /// A rule for all packets of this kind.
    pub fn new(what: What, then: Then) -> Self {
        Self {
            through: None,
            into: None,
            from: None,
            to: None,
            user: None,
            what,
            then,
        }
    }

    /// The number of the protocol and the match for the rest.
    fn matches(&self, family: Family) -> (u8, Vec<u8>) {
        match &self.what {
            What::Anything => (0, Vec::new()),
            What::Known => (0, part(b"state", &KNOWN.to_ne_bytes())),
            What::Protocol(number) => (*number, Vec::new()),
            What::Tcp(to) => {
                // Four bytes about flags and options of TCP stay 0, so none of them counts.
                let content = [ports(&ALL), ports(to), [0; 4]].concat();
                (libc::IPPROTO_TCP as u8, part(b"tcp", &content))
            }
            What::Udp(from, to) => {
                let content = [&ports(from)[..], &ports(to), &[0; 2]].concat();
                (libc::IPPROTO_UDP as u8, part(b"udp", &content))
            }
            What::Control(kind) => {
                let (number, name) = family.control();
                (number, part(name, &[*kind, 0, 0xff, 0]))
            }
        }
    }

    fn bytes(&self, family: Family, chains: Chains) -> Vec<u8> {
        let (protocol, mut matches) = self.matches(family);
        if let Some(users) = &self.user {
            matches.splice(0..0, owner(users));
        }
        let target = match self.then {
            Then::Accept => verdict(ACCEPT),
            Then::Drop => verdict(DROP),
            Then::Refuse => part(b"REJECT", &family.reset().to_ne_bytes()),
            Then::Home => verdict(chains.home as i32),
            Then::Users => verdict(chains.users as i32),
        };
        let mut bytes = entry(family, protocol, &matches, &target);
        let size = family.address();
        let from = self
            .from
            .map(|(network, prefix)| (octets(network), mask(prefix, size)));
        let to = self
            .to
            .map(|(address, mask)| (octets(address), octets(mask)));
        // The two addresses, and then their masks.
        for (place, address) in [(0, from), (size, to)] {
            for (at, (own, bits)) in address
                .iter()
                .flat_map(|(a, m)| a.iter().zip(m))
                .enumerate()
            {
                bytes[place + at] = own & bits;
                bytes[place + 2 * size + at] = *bits;
            }
        }
        // The same for the two interfaces.
        for (place, name) in [(0, self.through), (libc::IFNAMSIZ, self.into)] {
            let Some(name) = name else { continue };
            // The name ends with a 0 that has to fit as well, or `lo` would mean `lo1` too.
            let (at, length) = (family.names() + place, name.len());
            bytes[at..at + length].copy_from_slice(name.as_bytes());
            let masks = at + 2 * libc::IFNAMSIZ;
            bytes[masks..=masks + length].fill(0xff);
        }
        bytes
    }
}

/// One entry of the table. All that it does not name fits every packet.
fn entry(family: Family, protocol: u8, matches: &[u8], target: &[u8]) -> Vec<u8> {
    let size = family.size();
    let mut bytes = vec![0; size];
    let at = family.names() + 4 * libc::IFNAMSIZ;
    bytes[at..at + 2].copy_from_slice(&u16::from(protocol).to_ne_bytes());
    if family == Family::V6 && protocol != 0 {
        // After the protocol and a byte for the kind of service: the protocol counts.
        bytes[at + 3] = 1;
    }
    let sizes = family.sizes();
    let end = size + matches.len();
    bytes[sizes..sizes + 2].copy_from_slice(&(end as u16).to_ne_bytes());
    bytes[sizes + 2..sizes + 4].copy_from_slice(&((end + target.len()) as u16).to_ne_bytes());
    bytes.extend(matches);
    bytes.extend(target);
    bytes
}

/// A whole table, without the number and the address of the old counters.
fn bytes(family: Family, table: &Table) -> Vec<u8> {
    let plain = |target: &[u8]| entry(family, 0, &[], target);
    let end = |number: i32| plain(&verdict(number));
    // The name of a chain is in a target that is an error to reach. One more of them is the end.
    let mark = |name: &[u8]| {
        let mut text = [0; 30];
        text[..name.len()].copy_from_slice(name);
        plain(&part(b"ERROR", &text))
    };
    let list = |rules: &[Rule], chains| -> Vec<Vec<u8>> {
        rules
            .iter()
            .map(|rule| rule.bytes(family, chains))
            .collect()
    };
    // It does not depend on where a chain begins.
    let size = |rules: &[Rule]| list(rules, Chains::default()).concat().len();
    let (last, name) = (end(DROP).len(), mark(b"home").len());
    let passing = size(&table.coming) + last;
    let going = passing + last;
    let going_ends = going + size(&table.going);
    let home = going_ends + last + name;
    let users = home + size(&table.home) + last + name;
    let chains = Chains { home, users };

    let mut rules = list(&table.coming, chains);
    rules.extend([end(DROP), end(DROP)]);
    rules.extend(list(&table.going, chains));
    rules.extend([end(ACCEPT), mark(b"home")]);
    rules.extend(list(&table.home, chains));
    rules.extend([end(BACK), mark(b"users")]);
    rules.extend(list(&table.users, chains));
    rules.extend([end(DROP), mark(b"ERROR")]);

    let mut begins = [0; PLACES];
    (begins[PASSING], begins[GOING]) = (passing, going);
    // Where the kernel goes on if no rule has taken the packet.
    let mut ends = begins;
    (ends[COMING], ends[GOING]) = (passing - last, going_ends);

    let mut bytes = NAME.to_vec();
    bytes.resize(32, 0);
    let all: usize = rules.iter().map(Vec::len).sum();
    let numbers = [HOOKS as usize, rules.len(), all];
    for number in numbers.iter().chain(&begins).chain(&ends) {
        bytes.extend((*number as u32).to_ne_bytes());
    }
    bytes.resize(TOP, 0);
    bytes.extend(rules.concat());
    bytes
}

fn filter_name() -> [u8; 32] {
    let mut name = [0; 32];
    name[..NAME.len()].copy_from_slice(NAME);
    name
}

/// Let these rules decide from now on. An error means that nothing has changed.
pub fn replace(family: Family, table: &Table) -> Result<()> {
    let name = filter_name();
    let old = table_size(family == Family::V6, &name)?;
    replace_table(family == Family::V6, bytes(family, table), old)
}

#[cfg(test)]
mod tests;
