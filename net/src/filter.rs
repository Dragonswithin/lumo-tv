// SPDX-License-Identifier: GPL-2.0-or-later
//! The kernel's filter for packets that come to the TV, without the tool that usually sets it up.
//!
//! The kernel takes a whole table at once, in the form of its public headers `ip_tables.h`,
//! `ip6_tables.h` and `x_tables.h`. It checks the table, then exchanges it in one step. After an
//! error the table before is still in force. The table stays when the program ends, and goes when
//! the TV turns off.
//!
//! `replace` writes the table for one family of addresses from two lists of `Rule`. The first
//! list sees every packet for the TV, and what no rule takes is dropped. The second one is a
//! chain: a rule with `Then::Home` sends its packets there, and what no rule of the chain takes
//! comes back. What the TV sends is never held up, and it passes on nothing for others.
//!
//! Which packets are welcome is a matter of `firewall`. The call itself is in `system`.
use crate::system::{replace_table, table_entries, table_size};
use std::io::Result;
use std::net::IpAddr;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

/// A packet has to fit all parts of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The interface that it came through.
    pub through: Option<&'static str>,
    /// The network of its sender, with the length of the prefix.
    pub from: Option<(IpAddr, u8)>,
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
    /// Say at once that nobody listens, as the kernel does for a closed port. Only for `Tcp`.
    Refuse,
    /// Go on with the second list.
    Home,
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

fn octets(address: IpAddr) -> Vec<u8> {
    match address {
        IpAddr::V4(address) => address.octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    }
}

impl Rule {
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

    fn bytes(&self, family: Family, home: usize) -> Vec<u8> {
        let (protocol, matches) = self.matches(family);
        let target = match self.then {
            Then::Accept => verdict(ACCEPT),
            Then::Refuse => part(b"REJECT", &family.reset().to_ne_bytes()),
            Then::Home => verdict(home as i32),
        };
        let mut bytes = entry(family, protocol, &matches, &target);
        if let Some((network, prefix)) = self.from {
            let size = family.address();
            let mask = mask(prefix, size);
            let own = octets(network);
            for (at, bits) in mask.iter().enumerate() {
                bytes[at] = own[at] & bits;
            }
            bytes[2 * size..3 * size].copy_from_slice(&mask);
        }
        if let Some(name) = self.through {
            // The name ends with a 0 that has to fit as well, or `lo` would mean `lo1` too.
            let (names, length) = (family.names(), name.len());
            bytes[names..names + length].copy_from_slice(name.as_bytes());
            let masks = names + 2 * libc::IFNAMSIZ;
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
fn table(family: Family, coming: &[Rule], home: &[Rule]) -> Vec<u8> {
    let plain = |target: &[u8]| entry(family, 0, &[], target);
    // The name of a chain is in a target that is an error to reach. One more of them is the end.
    let mark = |name: &[u8]| {
        let mut text = [0; 30];
        text[..name.len()].copy_from_slice(name);
        plain(&part(b"ERROR", &text))
    };
    let size = |rules: &[Rule]| -> usize { rules.iter().map(|r| r.bytes(family, 0).len()).sum() };
    let last = plain(&verdict(DROP)).len();
    let (coming_ends, chain) = (size(coming), mark(b"home"));
    let home_begins = coming_ends + 3 * last + chain.len();

    let mut rules: Vec<Vec<u8>> = Vec::new();
    rules.extend(coming.iter().map(|rule| rule.bytes(family, home_begins)));
    rules.push(plain(&verdict(DROP)));
    rules.push(plain(&verdict(DROP)));
    rules.push(plain(&verdict(ACCEPT)));
    rules.push(chain);
    rules.extend(home.iter().map(|rule| rule.bytes(family, home_begins)));
    rules.push(plain(&verdict(BACK)));
    rules.push(mark(b"ERROR"));

    let passing = coming_ends + last;
    let mut begins = [0; PLACES];
    (begins[PASSING], begins[GOING]) = (passing, passing + last);
    // Where the kernel goes on if no rule has taken the packet.
    let mut ends = begins;
    ends[COMING] = coming_ends;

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

/// Only INPUT's final DROP counts. A return from the home chain can reach the very same
/// rule. FORWARD also ends in DROP and has its own counter.
fn incoming_drops(family: Family, info: &[u8; 84], rules: &[u8]) -> Option<u64> {
    let number = |at| u32::from_ne_bytes(info[at..at + 4].try_into().unwrap());
    if number(32) != HOOKS || number(80) as usize != rules.len() {
        return None;
    }
    // GET_INFO puts the hook offsets after valid_hooks, then the underflow offsets.
    let at = number(36 + (PLACES + COMING) * 4) as usize;
    let entry = rules.get(at..)?;
    let end = family.size();
    let pos = family.sizes();
    let target = u16::from_ne_bytes(entry.get(pos..pos + 2)?.try_into().ok()?) as usize;
    let next = u16::from_ne_bytes(entry.get(pos + 2..pos + 4)?.try_into().ok()?) as usize;
    // The kernel writes the target's name over its internal pointer. Padding is unspecified.
    let policy = entry.get(end..next)?;
    if target != end
        || policy.len() != HEAD + STEP
        || usize::from(u16::from_ne_bytes(policy[..2].try_into().ok()?)) != policy.len()
        || policy[2] != 0
        || policy[HEAD..HEAD + 4] != DROP.to_ne_bytes()
    {
        return None;
    }
    Some(u64::from_ne_bytes(
        entry.get(end - 16..end - 8)?.try_into().ok()?,
    ))
}

/// Read only on request. If either table is unavailable, avoid displaying a partial total.
pub fn dropped() -> Option<u64> {
    [Family::V4, Family::V6]
        .into_iter()
        .try_fold(0u64, |total, family| {
            let (info, entries) = table_entries(family == Family::V6, &filter_name()).ok()?;
            Some(total.saturating_add(incoming_drops(family, &info, entries.get(40..)?)?))
        })
}

/// Let these rules decide from now on. An error means that nothing has changed.
pub fn replace(family: Family, coming: &[Rule], home: &[Rule]) -> Result<()> {
    let name = filter_name();
    let old = table_size(family == Family::V6, &name)?;
    replace_table(family == Family::V6, table(family, coming, home), old)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(bytes: &[u8], at: usize) -> usize {
        u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
    }

    fn half(bytes: &[u8], at: usize) -> usize {
        u16::from_ne_bytes(bytes[at..at + 2].try_into().unwrap()).into()
    }

    fn rule(what: What, then: Then) -> Rule {
        Rule {
            through: None,
            from: None,
            what,
            then,
        }
    }

    /// `target_offset` in `ipt_entry` and in `ip6t_entry`, as a C compiler for this kernel lays
    /// them out. Not taken from `Family`, or a mistake there would find itself right.
    fn sizes(family: Family) -> usize {
        match family {
            Family::V4 => 88,
            Family::V6 => 140,
        }
    }

    /// Where each entry begins, found the way the kernel does it.
    fn begins(family: Family, table: &[u8]) -> Vec<usize> {
        let (mut at, mut all) = (0, Vec::new());
        let rules = &table[TOP..];
        let sizes = sizes(family);
        while at < rules.len() {
            all.push(at);
            let (target, next) = (half(rules, at + sizes), half(rules, at + sizes + 2));
            assert_eq!((at % STEP, next % STEP), (0, 0));
            // The target has the size that is left for it.
            assert_eq!(half(rules, at + target), next - target);
            at += next;
        }
        assert_eq!(at, rules.len());
        all
    }

    #[test]
    fn read_only_the_incoming_policy_packet_count() {
        for family in [Family::V4, Family::V6] {
            let t = table(family, &[rule(What::Known, Then::Accept)], &[]);
            let mut info = [0; 84];
            info[..36].copy_from_slice(&t[..36]);
            info[36..76].copy_from_slice(&t[44..84]);
            info[76..].copy_from_slice(&t[36..44]);
            let mut entries = t[TOP..].to_vec();
            let policy = number(&info, 60);
            let packets = policy + family.size() - 16;
            entries[packets..packets + 8].copy_from_slice(&4_400_000_000u64.to_ne_bytes());
            entries[packets + 8..packets + 16].fill(42);
            let forwarded = number(&info, 64) + family.size() - 16;
            entries[forwarded..forwarded + 8].fill(1);
            entries[policy + family.size() + 4] = 1;
            assert_eq!(incoming_drops(family, &info, &entries), Some(4_400_000_000));
            assert_eq!(incoming_drops(family, &info, &entries[..packets]), None);
            entries[policy + family.size() + HEAD] ^= 1;
            assert_eq!(incoming_drops(family, &info, &entries), None);
            info[60..64].fill(255);
            assert_eq!(incoming_drops(family, &info, &entries), None);
        }
    }

    #[test]
    fn the_kernel_finds_every_entry_and_every_end() {
        for family in [Family::V4, Family::V6] {
            let coming = [
                rule(What::Known, Then::Accept),
                rule(What::Udp(67..=67, 68..=68), Then::Accept),
                rule(What::Anything, Then::Home),
            ];
            let home = [
                rule(What::Tcp(22..=22), Then::Accept),
                rule(What::Control(8), Then::Accept),
                rule(What::Tcp(ALL), Then::Refuse),
            ];
            let table = table(family, &coming, &home);
            let begins = begins(family, &table);
            // Three rules, three ends, the name of the chain, its rules, its end and the last mark.
            assert_eq!(begins.len(), 3 + 3 + 1 + 3 + 1 + 1);
            assert_eq!(number(&table, 32), 0b1110);
            assert_eq!(number(&table, 36), begins.len());
            assert_eq!(number(&table, 40), table.len() - TOP);
            let hooks: Vec<_> = (0..PLACES).map(|at| number(&table, 44 + 4 * at)).collect();
            let ends: Vec<_> = (0..PLACES).map(|at| number(&table, 64 + 4 * at)).collect();
            assert_eq!(hooks, [0, 0, begins[4], begins[5], 0]);
            assert_eq!(ends, [0, begins[3], begins[4], begins[5], 0]);
            let says = |entry: usize| {
                let at = TOP + begins[entry];
                number(&table, at + half(&table, at + sizes(family)) + HEAD) as i32
            };
            assert_eq!(
                [says(3), says(4), says(5), says(10)],
                [DROP, DROP, ACCEPT, BACK]
            );
            // The third rule leads to the first one of the chain, behind its name.
            assert_eq!(says(2) as usize, begins[7]);
        }
    }

    #[test]
    fn a_network_and_an_interface_are_at_their_places() {
        let mut one = rule(What::Tcp(8008..=8009), Then::Accept);
        one.from = Some((IpAddr::from([172, 16, 9, 9]), 12));
        one.through = Some("lo");
        let bytes = one.bytes(Family::V4, 0);
        assert_eq!(
            bytes[..16],
            [172, 16, 0, 0, 0, 0, 0, 0, 255, 240, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(bytes[16..20], *b"lo\0\0");
        assert_eq!(bytes[48..52], [255, 255, 255, 0]);
        assert_eq!((half(&bytes, 80), bytes[82]), (6, 0));
        assert_eq!(bytes[112..118], [48, 0, b't', b'c', b'p', 0]);
        assert_eq!((half(&bytes, 148), half(&bytes, 150)), (8008, 8009));

        one.from = Some(("fe80::1".parse().unwrap(), 10));
        let bytes = one.bytes(Family::V6, 0);
        assert_eq!(bytes[..3], [0xfe, 0x80, 0]);
        assert_eq!(bytes[32..35], [255, 192, 0]);
        assert_eq!(bytes[64..67], *b"lo\0");
        // The protocol, and the bit that says that it counts.
        assert_eq!((half(&bytes, 128), bytes[131]), (6, 1));
    }

    #[test]
    fn a_mask_has_as_many_bits_as_the_prefix() {
        assert_eq!(mask(0, 4), [0; 4]);
        assert_eq!(mask(13, 4), [255, 248, 0, 0]);
        assert_eq!(mask(32, 4), [255; 4]);
        assert_eq!(mask(64, 16)[7..9], [255, 0]);
    }
}
