// SPDX-License-Identifier: GPL-2.0-or-later
//! The messages between a computer and a server that lends addresses (RFC 2131, 2132).
//!
//! A message has a fixed part of 236 bytes, four known bytes and a list of options.
//! `Question` puts one together. `Answer` reads one and is suspicious: it comes from the
//! network, and everybody in it can send one. `Lease` holds only what makes sense.
use crate::link::{Address, Hardware};
use std::net::Ipv4Addr;
use std::time::Duration;

pub const DISCOVER: u8 = 1;
pub const OFFER: u8 = 2;
pub const REQUEST: u8 = 3;
pub const GRANTED: u8 = 5;
pub const REFUSED: u8 = 6;
pub const RELEASE: u8 = 7;

/// The numbers of the options.
const MASK: u8 = 1;
const ROUTER: u8 = 3;
const NAMES: u8 = 6;
const HOST: u8 = 12;
const DOMAIN: u8 = 15;
const CLOCKS: u8 = 42;
const WISH: u8 = 50;
const TIME: u8 = 51;
const MORE_OPTIONS: u8 = 52;
const KIND: u8 = 53;
const SERVER: u8 = 54;
const LIST: u8 = 55;
const ROOM: u8 = 57;
const RENEW: u8 = 58;
const REBIND: u8 = 59;
const END: u8 = 255;

const FIXED: usize = 236;
const COOKIE: [u8; 4] = [99, 130, 83, 99];
/// Some servers ignore shorter messages.
const SHORTEST: usize = 300;
/// The largest answer that fits into one packet of Ethernet.
const LARGEST: u16 = 1500;

/// The seconds of a lease that names none, and the fewest that make sense.
const USUAL: u32 = 3600;
const FEWEST: u32 = 10;
const FOREVER: u32 = u32::MAX;

/// What a computer says to a server.
pub struct Question<'a> {
    pub kind: u8,
    /// The number of the conversation. A server repeats it.
    pub id: u32,
    pub hardware: Hardware,
    pub host: Option<&'a str>,
    /// The address that the computer uses already, or 0.0.0.0.
    pub own: Ipv4Addr,
    /// The address that it wants to have.
    pub wish: Option<Ipv4Addr>,
    /// The only server that this is meant for.
    pub server: Option<Ipv4Addr>,
    /// For how long the computer has been trying.
    pub since: Duration,
}

impl Question<'_> {
    pub fn write(&self) -> Vec<u8> {
        let mut message = vec![0; FIXED];
        // A question from Ethernet, whose addresses have six bytes.
        message[..4].copy_from_slice(&[1, 1, 6, 0]);
        message[4..8].copy_from_slice(&self.id.to_be_bytes());
        let seconds = self.since.as_secs().min(0xffff) as u16;
        message[8..10].copy_from_slice(&seconds.to_be_bytes());
        message[12..16].copy_from_slice(&self.own.octets());
        message[28..34].copy_from_slice(&self.hardware);
        message.extend(COOKIE);
        let mut option = |number: u8, value: &[u8]| {
            message.extend([number, value.len() as u8]);
            message.extend(value);
        };
        option(KIND, &[self.kind]);
        // No option 61, a name of the client for itself. So a router knows the TV by its
        // hardware address alone. The TV's original system asks in this way too, and Lumo gets
        // the address that phones and other devices already have.
        if let Some(wish) = self.wish {
            option(WISH, &wish.octets());
        }
        if let Some(server) = self.server {
            option(SERVER, &server.octets());
        }
        if self.kind != RELEASE {
            option(ROOM, &LARGEST.to_be_bytes());
            if let Some(host) = self.host {
                option(HOST, &host.as_bytes()[..host.len().min(63)]);
            }
            let list = [MASK, ROUTER, NAMES, DOMAIN, CLOCKS, TIME, RENEW, REBIND];
            option(LIST, &list);
        }
        message.push(END);
        message.resize(message.len().max(SHORTEST), 0);
        message
    }
}

/// What a server lends to this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub address: Address,
    pub router: Option<Ipv4Addr>,
    /// The servers that know names, the best one first.
    pub names: Vec<Ipv4Addr>,
    /// What to add to a short name, for example `lan`.
    pub domain: Option<String>,
    /// The servers that know the time.
    pub clocks: Vec<Ipv4Addr>,
    /// When to ask the same server again, and when to ask everybody.
    pub renew: Duration,
    pub rebind: Duration,
    /// `None` stands for an address without an end.
    pub end: Option<Duration>,
}

/// A message of a server to this computer in this conversation.
pub struct Answer<'a> {
    pub kind: u8,
    address: Ipv4Addr,
    /// The places in the message that hold options.
    options: Vec<&'a [u8]>,
}

impl<'a> Answer<'a> {
    pub fn read(message: &'a [u8], id: u32, hardware: Hardware) -> Option<Self> {
        let options = message.get(FIXED + 4..)?;
        let right = message[..3] == [2, 1, 6]
            && message[4..8] == id.to_be_bytes()
            && message[28..34] == hardware
            && message[FIXED..FIXED + 4] == COOKIE;
        let mut answer = Self {
            kind: 0,
            address: <[u8; 4]>::try_from(&message[16..20]).ok()?.into(),
            options: vec![options],
        };
        // The fields for a file name and a server name can hold more options.
        let more = answer.option(MORE_OPTIONS).map_or(0, |value| value[0]);
        if more & 1 != 0 {
            answer.options.push(&message[108..236]);
        }
        if more & 2 != 0 {
            answer.options.push(&message[44..108]);
        }
        answer.kind = answer.option(KIND)?[0];
        right.then_some(answer)
    }

    /// The value of an option. It is never empty.
    fn option(&self, number: u8) -> Option<&'a [u8]> {
        self.options.iter().find_map(|place| {
            let mut rest: &'a [u8] = place;
            loop {
                match *rest.first()? {
                    0 => rest = &rest[1..],
                    END => return None,
                    found => {
                        let length = usize::from(*rest.get(1)?);
                        let value = rest.get(2..2 + length)?;
                        if found == number && length > 0 {
                            return Some(value);
                        }
                        rest = &rest[2 + length..];
                    }
                }
            }
        })
    }

    fn addresses(&self, number: u8) -> Vec<Ipv4Addr> {
        let (list, _) = self.option(number).unwrap_or(&[]).as_chunks::<4>();
        let list = list.iter().map(|a| Ipv4Addr::from(*a));
        list.filter(|a| usable(*a)).collect()
    }

    /// The server that sent this.
    pub fn server(&self) -> Option<Ipv4Addr> {
        self.addresses(SERVER).first().copied()
    }

    fn time(&self, number: u8) -> Option<u32> {
        Some(u32::from_be_bytes(self.option(number)?.try_into().ok()?))
    }

    /// The size of the network. Without a mask it is that from before masks existed.
    fn prefix(&self) -> Option<u8> {
        let Some(mask) = self.option(MASK) else {
            return Some(match self.address.octets()[0] {
                0..128 => 8,
                128..192 => 16,
                _ => 24,
            });
        };
        let mask = u32::from_be_bytes(mask.try_into().ok()?);
        let ones = mask.leading_ones();
        (mask.count_ones() == ones).then_some(ones as u8)
    }

    /// What the server lends. `None` if the address or its network makes no sense.
    pub fn lease(&self) -> Option<Lease> {
        let time = self.time(TIME).unwrap_or(USUAL).max(FEWEST);
        let part = |number, eighths: u64| match self.time(number) {
            // Without any time in it each answer would be the moment for the next question.
            Some(part) if part > 0 && part < time => Duration::from_secs(part.into()),
            _ => Duration::from_secs(u64::from(time) * eighths / 8),
        };
        let (renew, rebind) = (part(RENEW, 4), part(REBIND, 7));
        let domain = self.option(DOMAIN).map(String::from_utf8_lossy);
        let domain = domain.map(|d| d.trim_end_matches('\0').to_owned());
        usable(self.address).then_some(Lease {
            address: Address {
                address: self.address,
                prefix: self.prefix()?,
            },
            router: self.addresses(ROUTER).first().copied(),
            names: self.addresses(NAMES),
            domain: domain.filter(|d| is_name(d)),
            clocks: self.addresses(CLOCKS),
            renew: renew.min(rebind),
            rebind,
            end: (time != FOREVER).then_some(Duration::from_secs(time.into())),
        })
    }
}

/// Can one computer have this address?
pub fn usable(address: Ipv4Addr) -> bool {
    let special = address.is_unspecified() || address.is_loopback() || address.is_multicast();
    !special && address.octets()[0] < 240
}

/// Is this a name of the domain system? Everything else could change the meaning of the
/// file that it is written to.
fn is_name(text: &str) -> bool {
    let good = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_');
    (1..=253).contains(&text.len()) && text.bytes().all(good)
}

/// A server for tests: put an answer to `question` together.
#[cfg(test)]
pub fn answer(question: &[u8], kind: u8, address: Ipv4Addr, options: &[(u8, &[u8])]) -> Vec<u8> {
    let mut message = question[..FIXED + 4].to_vec();
    message[0] = 2;
    message[12..16].fill(0);
    message[16..20].copy_from_slice(&address.octets());
    message.extend([KIND, 1, kind]);
    for (number, value) in options {
        message.extend([*number, value.len() as u8]);
        message.extend(*value);
    }
    message.push(END);
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);

    fn question() -> Question<'static> {
        Question {
            kind: REQUEST,
            id: 0x01020304,
            hardware: [2, 3, 4, 5, 6, 7],
            host: Some("tv"),
            own: Ipv4Addr::UNSPECIFIED,
            wish: Some(HOME),
            server: Some([192, 168, 1, 1].into()),
            since: Duration::from_secs(258),
        }
    }

    fn lease(options: &[(u8, &[u8])]) -> Option<Lease> {
        let message = answer(&question().write(), GRANTED, HOME, options);
        let answer = Answer::read(&message, 0x01020304, [2, 3, 4, 5, 6, 7])?;
        assert_eq!(answer.kind, GRANTED);
        answer.lease()
    }

    #[test]
    fn a_question_has_the_form_of_the_standard() {
        let bytes = question().write();
        assert_eq!(bytes.len(), SHORTEST);
        assert_eq!(bytes[..12], [1, 1, 6, 0, 1, 2, 3, 4, 1, 2, 0, 0]);
        assert_eq!(bytes[28..36], [2, 3, 4, 5, 6, 7, 0, 0]);
        let options = b"\x35\x01\x03\x32\x04\xc0\xa8\x01\x14\x36\x04\xc0\xa8\x01\x01\x39\x02\x05\xdc\x0c\x02tv\x37\x08";
        assert_eq!(&bytes[240..240 + options.len()], options);
        assert_eq!(bytes[240 + options.len() + 8], END);
    }

    #[test]
    fn an_answer_gives_a_lease() {
        let lease = lease(&[
            (MASK, &[255, 255, 255, 0]),
            (ROUTER, &[192, 168, 1, 1]),
            (NAMES, &[192, 168, 1, 1, 9, 9, 9, 9, 0, 0, 0, 0]),
            (DOMAIN, b"fritz.box\0"),
            (CLOCKS, &[192, 168, 1, 1]),
            (TIME, &[0, 0, 0, 80]),
        ])
        .unwrap();
        assert_eq!((lease.address.address, lease.address.prefix), (HOME, 24));
        assert_eq!(lease.router, Some([192, 168, 1, 1].into()));
        assert_eq!(lease.names.len(), 2);
        assert_eq!(lease.domain.as_deref(), Some("fritz.box"));
        let seconds = [Some(lease.renew), Some(lease.rebind), lease.end];
        assert_eq!(seconds.map(|s| s.unwrap().as_secs()), [40, 70, 80]);
    }

    #[test]
    fn missing_and_strange_times_become_useful_ones() {
        let seconds = |options: &[(u8, &[u8])]| {
            let lease = lease(options).unwrap();
            let end = lease.end.map(|end| end.as_secs());
            (lease.renew.as_secs(), lease.rebind.as_secs(), end)
        };
        assert_eq!(seconds(&[]), (1800, 3150, Some(3600)));
        assert_eq!(seconds(&[(TIME, &[0; 4])]), (5, 8, Some(10)));
        assert_eq!(seconds(&[(TIME, &[255; 4])]).2, None);
        // A renewal after the end, and one after the question to everybody.
        let late = [(TIME, &[0, 0, 0, 80][..]), (RENEW, &[0, 0, 1, 0])];
        assert_eq!(seconds(&late), (40, 70, Some(80)));
        let late = [(TIME, &[0, 0, 0, 80][..]), (RENEW, &[0, 0, 0, 75])];
        assert_eq!(seconds(&late), (70, 70, Some(80)));
        // At once, and then again with each answer.
        for number in [RENEW, REBIND] {
            let now = [(TIME, &[0, 0, 0, 80][..]), (number, &[0; 4])];
            assert_eq!(seconds(&now), (40, 70, Some(80)));
        }
    }

    #[test]
    fn nonsense_gives_no_lease() {
        assert_eq!(lease(&[(MASK, &[255, 0, 255, 0])]), None);
        assert_eq!(lease(&[(MASK, &[255, 255])]), None);
        assert_eq!(lease(&[(MASK, &[0; 4])]).unwrap().address.prefix, 0);
        assert_eq!(lease(&[]).unwrap().address.prefix, 24);
        for text in ["a b", "x\nnameserver 6.6.6.6", ""] {
            assert_eq!(lease(&[(DOMAIN, text.as_bytes())]).unwrap().domain, None);
        }
        for address in [[0; 4], [255; 4], [224, 0, 0, 1], [127, 0, 0, 1]] {
            assert!(!usable(address.into()));
        }
    }

    #[test]
    fn options_can_be_in_the_other_fields() {
        let mut message = answer(&question().write(), GRANTED, HOME, &[(MORE_OPTIONS, &[3])]);
        message[108..115].copy_from_slice(&[ROUTER, 4, 192, 168, 1, 9, END]);
        message[44..51].copy_from_slice(&[TIME, 4, 0, 0, 0, 80, END]);
        let answer = Answer::read(&message, 0x01020304, [2, 3, 4, 5, 6, 7]).unwrap();
        let lease = answer.lease().unwrap();
        assert_eq!(lease.router, Some([192, 168, 1, 9].into()));
        assert_eq!(lease.end, Some(Duration::from_secs(80)));
    }

    #[test]
    fn messages_for_others_and_damaged_ones_are_ignored() {
        let good = answer(
            &question().write(),
            GRANTED,
            HOME,
            &[(TIME, &[0, 0, 0, 80])],
        );
        let read = |bytes: &[u8]| Answer::read(bytes, 0x01020304, [2, 3, 4, 5, 6, 7]).is_some();
        assert!(read(&good));
        for place in [0, 4, 30, 238] {
            let mut bad = good.clone();
            bad[place] ^= 1;
            assert!(!read(&bad), "byte {place}");
        }
        for length in 0..good.len() {
            // It must not panic. Without the last byte the options are still whole.
            let short = Answer::read(&good[..length], 0x01020304, [2, 3, 4, 5, 6, 7]);
            assert!(short.is_none() || length >= 243);
            short.map(|answer| answer.lease());
        }
    }
}
