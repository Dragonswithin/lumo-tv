// SPDX-License-Identifier: GPL-2.0-or-later
//! Decides what the users of Lumo Desktop, the browser of the streaming apps and the websites of web
//! apps may send. Everybody else on the TV may send anything.
//!
//! The desktop runs programs and shows websites that nobody has checked. None of its users has a way
//! out of its own. Two relays have one, which ask the person first (`desktop/src/network`):
//!
//! | User | What it may send |
//! | --- | --- |
//! | 7349, the desktop | Nothing |
//! | 26189 to 26191, a browser tab | Nothing |
//! | 26200, the relay for the internet | TCP to public addresses outside the home |
//! | 26201, the relay with the home | The same, and TCP to other devices at home |
//! | 26202, the search for names | Port 53 of the name servers that the TV uses |
//!
//! The TV's own browser for the streaming apps is old and gets no fixes (`streaming/`). It has no
//! relay, so its user has rules of its own:
//!
//! | User | What it may send |
//! | --- | --- |
//! | 26203, the streaming browser | As the relay for the internet and the search for names, and TCP to the four ports on the TV where the pages ask about it |
//!
//! The TV's old programs for YouTube and Netflix run in the same cage and get still less. Cobalt's pages
//! need nothing but TLS. Netflix's program sends its first message without it, encrypted in its own way:
//!
//! | User | What it may send |
//! | --- | --- |
//! | 26208, Cobalt | As the search for names, and TCP to port 443 of public addresses outside the home |
//! | 26210, Netflix's program | The same, and TCP to port 80 there |
//! | 26214, the way out of Amazon's server for Prime Video | The same as Netflix's program |
//!
//! Amazon's server itself has no network, see `streaming/src/amazon.rs`.
//!
//! A web app can open the website of somebody else (`opens` in `web/README.md`). The network process of
//! such a visit has a user of its own, which `web/runtime/launch.c` gives it. That of every other web app
//! stays 26185, which may send anything:
//!
//! | User | What it may send |
//! | --- | --- |
//! | 26204, the website of a web app | The same as the streaming browser |
//!
//! The pages of streaming services open there too, and ask about the TV at the same four ports. Only
//! during such a visit does anybody answer there (`web/src/service.rs`).
//!
//! For all of them the rest of the TV is out of reach, and so is every address with a special meaning.
//!
//! These are plain lists of rules for `filter`. `firewall` puts them into the same table as its own
//! and gives the kernel both in one step. They are there on every TV, whether it has the desktop or
//! not, so nobody has to notice that it has been installed. They hold with the firewall turned off,
//! too. The relays check each address themselves before that. These rules are for the day when one
//! of them is wrong or in the hands of somebody else.
//!
//! The kernel goes by who has opened a socket. A program has to change its user before that. Two kinds
//! of packets have no socket any more, or never had one, so no rule here can see them:
//!
//! - When a program listens to a group, the kernel says so to the home. So the desktop and its tabs
//!   need a network of their own as well, without a way out.
//! - After a program has closed a connection, the kernel still sends what was written before. Such a
//!   connection was allowed when it began, but its other end can have become a part of the home since.
//!   So a relay has to close hard, with `SO_LINGER` and no time, when the network changes.
use crate::filter::{ALL, Family, Rule, Then, What};
use crate::names::MOST;
use crate::nearby::Network;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::RangeInclusive;

const DESKTOP: u32 = 7349;
/// All the others. Whoever has no rule of its own among them may send nothing.
const OTHERS: RangeInclusive<u32> = 26189..=WEBSITE;
const INTERNET: u32 = 26200;
const NAMES: u32 = 26202;
/// Comes right after `NAMES`, so that both can share the rules for the name servers.
const STREAMING: u32 = 26203;
/// `WEBSITE_UID` in `web/runtime/ipc.h`. Comes right after `STREAMING`, for the same reason.
const WEBSITE: u32 = 26204;
/// Cobalt. 26205 to 26207, 26209 and 26211 to 26213 are helpers of the streaming apps that no rule here is about.
const COBALT: u32 = 26208;
const NETFLIX: u32 = 26210;
/// `streaming/src/amazon/way.rs`.
const AMAZON: u32 = 26214;
/// The programs that reach only these ports on the internet.
const FEW_PORTS: [(u32, &[u16]); 3] = [
    (COBALT, &[443]),
    (NETFLIX, &[80, 443]),
    (AMAZON, &[80, 443]),
];
/// Where the pages of a service ask for their helper script and about the TV, on the TV itself. The
/// numbers are those of their scripts. 4567 is where the original had a helper of Amazon's, and
/// Lumo only notes that a page asks there.
const ANSWERS: [u16; 4] = [4567, 7346, 9001, 12345];

/// The ports of a name server, for UDP and for TCP.
const NAME_SERVER: RangeInclusive<u16> = 53..=53;
const TCP: u8 = 6;

/// Private networks, which only the relay with the home may reach.
const HOME: [Network; 4] = [
    v4([10, 0, 0, 0], 8),
    v4([172, 16, 0, 0], 12),
    v4([192, 168, 0, 0], 16),
    v6([0xfc00, 0, 0], 7),
];

/// Addresses that are neither a place on the internet nor a device at home, from the lists of
/// special addresses of the IANA. Some of them are for services that a network has around the
/// corner, so a relay stays away from those as well.
const SPECIAL: [Network; 27] = [
    v4([0, 0, 0, 0], 8),
    v4([100, 64, 0, 0], 10),
    v4([127, 0, 0, 0], 8),
    v4([169, 254, 0, 0], 16),
    v4([192, 0, 0, 0], 24),
    v4([192, 0, 2, 0], 24),
    v4([192, 31, 196, 0], 24),
    v4([192, 52, 193, 0], 24),
    v4([192, 88, 99, 0], 24),
    v4([192, 175, 48, 0], 24),
    v4([198, 18, 0, 0], 15),
    v4([198, 51, 100, 0], 24),
    v4([203, 0, 113, 0], 24),
    // Groups, what is reserved, and everybody in the own network.
    v4([224, 0, 0, 0], 3),
    // For IPv6 all but the internet, which is 2000::/3, and the private networks. That is the TV
    // itself, IPv4 in other clothes, the own cable, groups and what is reserved.
    v6([0, 0, 0], 3),
    v6([0x4000, 0, 0], 2),
    v6([0x8000, 0, 0], 2),
    v6([0xc000, 0, 0], 3),
    v6([0xe000, 0, 0], 4),
    v6([0xf000, 0, 0], 5),
    v6([0xf800, 0, 0], 6),
    v6([0xfe00, 0, 0], 7),
    // Within the internet: tunnels to IPv4 addresses, and examples.
    v6([0x2001, 0, 0], 23),
    v6([0x2001, 0xdb8, 0], 32),
    v6([0x2002, 0, 0], 16),
    v6([0x2620, 0x4f, 0x8000], 48),
    v6([0x3fff, 0, 0], 20),
];

/// The second half of an address can also stand for an IPv4 address, in any network (ISATAP). These
/// are the two forms, and the bits of them that say so.
const TUNNELS: [Ipv6Addr; 2] = [
    Ipv6Addr::new(0, 0, 0, 0, 0, 0x5efe, 0, 0),
    Ipv6Addr::new(0, 0, 0, 0, 0x200, 0x5efe, 0, 0),
];
const TUNNEL: Ipv6Addr = Ipv6Addr::new(0, 0, 0, 0, 0xffff, 0xffff, 0, 0);

/// A home has a few networks. With more of them somebody is playing tricks, and a table that grows
/// without an end would slow the TV down.
const MOST_NETWORKS: usize = 32;

const fn v4(address: [u8; 4], prefix: u8) -> Network {
    let [a, b, c, d] = address;
    (IpAddr::V4(Ipv4Addr::new(a, b, c, d)), prefix)
}

const fn v6(address: [u16; 3], prefix: u8) -> Network {
    let [a, b, c] = address;
    (IpAddr::V6(Ipv6Addr::new(a, b, c, 0, 0, 0, 0, 0)), prefix)
}

/// The rules for every packet that the TV sends.
pub fn going() -> Vec<Rule> {
    let mut rules = vec![by(DESKTOP..=DESKTOP, Then::Drop), by(OTHERS, Then::Users)];
    rules.extend(FEW_PORTS.map(|(user, _)| by(user..=user, Then::Users)));
    rules
}

/// The rules for a packet of `OTHERS` and of `FEW_PORTS`. `near` are the networks that the TV reaches without a router,
/// and `names` the name servers that it uses. What no rule takes is dropped.
pub fn users(family: Family, near: &[Network], names: &[Ipv4Addr]) -> Vec<Rule> {
    let near = near_ones(family, near);
    let fits = |network: &&Network| is(family, &network.0);
    let drop = || Rule::new(What::Anything, Then::Drop);
    let mut rules = vec![by(*OTHERS.start()..=INTERNET - 1, Then::Drop)];
    // Before the rule that keeps everybody else here off the TV.
    rules.extend(ANSWERS.map(|port| Rule {
        what: What::Tcp(port..=port),
        into: Some("lo"),
        ..by(STREAMING..=WEBSITE, Then::Accept)
    }));
    rules.push(
        // The kernel sends all that is for one of the TV's own addresses this way, so this is right
        // at any moment, also while an address changes.
        Rule {
            into: Some("lo"),
            ..drop()
        },
    );
    rules.extend(
        SPECIAL
            .iter()
            .filter(fits)
            .map(|special| to(*special, drop())),
    );
    if family == Family::V6 {
        rules.extend(TUNNELS.map(|tunnel| Rule {
            to: Some((tunnel.into(), TUNNEL.into())),
            ..drop()
        }));
    }
    let ends = near.iter().flat_map(ends);
    rules.extend(ends.map(|end| to(end, drop())));
    if family == Family::V4 {
        for name in names.iter().take(MOST) {
            for users in few_ports().chain(std::iter::once(NAMES..=WEBSITE)) {
                for what in [What::Udp(ALL, NAME_SERVER), What::Tcp(NAME_SERVER)] {
                    let rule = Rule {
                        what,
                        ..by(users.clone(), Then::Accept)
                    };
                    rules.push(to((IpAddr::V4(*name), 32), rule));
                }
            }
        }
    }
    rules.push(by(NAMES..=NAMES, Then::Drop));
    let homes = HOME.iter().filter(fits).chain(&near);
    for home in homes {
        for users in few_ports().chain([INTERNET..=INTERNET, STREAMING..=WEBSITE]) {
            rules.push(to(*home, by(users, Then::Drop)));
        }
    }
    for (user, ports) in FEW_PORTS {
        rules.extend(ports.iter().map(|port| Rule {
            what: What::Tcp(*port..=*port),
            ..by(user..=user, Then::Accept)
        }));
        rules.push(by(user..=user, Then::Drop));
    }
    rules.push(Rule::new(What::Protocol(TCP), Then::Accept));
    rules
}

fn few_ports() -> impl Iterator<Item = RangeInclusive<u32>> {
    FEW_PORTS.iter().map(|(user, _)| *user..=*user)
}

fn by(users: RangeInclusive<u32>, then: Then) -> Rule {
    Rule {
        user: Some(users),
        ..Rule::new(What::Anything, then)
    }
}

fn to((address, prefix): Network, rule: Rule) -> Rule {
    Rule {
        to: Some((address, mask(&address, prefix))),
        ..rule
    }
}

fn is(family: Family, address: &IpAddr) -> bool {
    address.is_ipv6() == (family == Family::V6)
}

/// The networks of this family, each one once. If there are too many, everything is near.
fn near_ones(family: Family, near: &[Network]) -> Vec<Network> {
    let near = near.iter().filter(|(address, _)| is(family, address));
    let mut near: Vec<_> = near.map(|network| (begin(network), network.1)).collect();
    near.sort_unstable();
    near.dedup();
    match near.first() {
        Some((address, _)) if near.len() > MOST_NETWORKS => vec![(begin(&(*address, 0)), 0)],
        _ => near,
    }
}

/// The bits of an address that name the network.
fn mask(address: &IpAddr, prefix: u8) -> IpAddr {
    let prefix = u32::from(prefix);
    match address {
        IpAddr::V4(_) => Ipv4Addr::from(!u32::MAX.checked_shr(prefix).unwrap_or(0)).into(),
        IpAddr::V6(_) => Ipv6Addr::from(!u128::MAX.checked_shr(prefix).unwrap_or(0)).into(),
    }
}

/// The first address of a network.
fn begin((address, prefix): &Network) -> IpAddr {
    match (address, mask(address, *prefix)) {
        (IpAddr::V4(address), IpAddr::V4(mask)) => (*address & mask).into(),
        (IpAddr::V6(address), IpAddr::V6(mask)) => (*address & mask).into(),
        _ => *address,
    }
}

/// The addresses of a network that belong to no single device: the first one, and for IPv4 the last
/// one as well. A network of one or two addresses has none.
fn ends(network: &Network) -> Vec<Network> {
    let first = begin(network);
    match (first, mask(&first, network.1)) {
        (IpAddr::V4(own), IpAddr::V4(mask)) if network.1 < 31 => {
            vec![(first, 32), ((own | !mask).into(), 32)]
        }
        (IpAddr::V6(_), _) if network.1 < 127 => vec![(first, 128)],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home with a private network, a public one for each family, and a strange router.
    fn near() -> Vec<Network> {
        let own = |address: &str, prefix| (address.parse().unwrap(), prefix);
        vec![
            own("192.168.1.20", 24),
            own("198.51.7.20", 26),
            own("2a00:1:2:3::20", 64),
            own("2a00:1:2:3:4::21", 64),
            own("fe80::20", 64),
        ]
    }

    const SERVERS: [Ipv4Addr; 2] = [Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(9, 9, 9, 9)];

    struct Packet {
        user: u32,
        to: IpAddr,
        into: &'static str,
        protocol: u8,
        port: u16,
    }

    /// Whether a packet leaves, by the meaning that `filter` gives to the rules.
    fn leaves(near: &[Network], packet: &Packet) -> bool {
        let family = match packet.to {
            IpAddr::V4(_) => Family::V4,
            IpAddr::V6(_) => Family::V6,
        };
        let same = |to: IpAddr, (address, mask): (IpAddr, IpAddr)| match (to, address, mask) {
            (IpAddr::V4(to), IpAddr::V4(own), IpAddr::V4(mask)) => to & mask == own & mask,
            (IpAddr::V6(to), IpAddr::V6(own), IpAddr::V6(mask)) => to & mask == own & mask,
            _ => panic!("a rule for the other family"),
        };
        let fits = |rule: &&Rule| {
            assert!(rule.from.is_none() && rule.through.is_none());
            rule.user
                .as_ref()
                .is_none_or(|users| users.contains(&packet.user))
                && rule.into.is_none_or(|name| name == packet.into)
                && rule.to.is_none_or(|to| same(packet.to, to))
                && match &rule.what {
                    What::Anything => true,
                    What::Protocol(number) => packet.protocol == *number,
                    What::Tcp(ports) => packet.protocol == 6 && ports.contains(&packet.port),
                    What::Udp(_, ports) => packet.protocol == 17 && ports.contains(&packet.port),
                    _ => panic!("{rule:?}"),
                }
        };
        let first = going();
        match first.iter().find(fits).map(|rule| rule.then) {
            None => true,
            Some(Then::Drop) => false,
            Some(Then::Users) => {
                let rules = users(family, near, &SERVERS);
                rules
                    .iter()
                    .find(fits)
                    .is_some_and(|rule| rule.then == Then::Accept)
            }
            then => panic!("{then:?}"),
        }
    }

    fn tcp(user: u32, to: &str) -> bool {
        let (to, into) = (to.parse().unwrap(), "eth0");
        let (protocol, port) = (6, 443);
        leaves(
            &near(),
            &Packet {
                user,
                to,
                into,
                protocol,
                port,
            },
        )
    }

    const PUBLIC: [&str; 5] = [
        "1.1.1.1",
        "198.51.7.64",
        "172.32.0.1",
        "2606:4700::1",
        "2a00:1:2:4::1",
    ];
    const AT_HOME: [&str; 7] = [
        "192.168.1.1",
        "10.9.8.7",
        "172.31.255.1",
        // Other devices in the TV's own public networks.
        "198.51.7.21",
        "2a00:1:2:3::21",
        "2a00:1:2:3:ffff::1",
        "fd12::9",
    ];
    const NOWHERE: [&str; 33] = [
        "0.0.0.0",
        "0.1.2.3",
        "100.64.0.1",
        "127.0.0.1",
        "127.9.9.9",
        "169.254.1.1",
        "192.0.0.8",
        "192.0.2.1",
        "192.31.196.1",
        "192.52.193.1",
        "192.88.99.1",
        "192.175.48.1",
        "198.18.0.1",
        "198.19.255.1",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.251",
        "239.255.255.250",
        "240.0.0.1",
        "255.255.255.255",
        "192.168.1.255",
        "198.51.7.63",
        "::",
        "::1",
        "::ffff:1.1.1.1",
        "64:ff9b::101:101",
        "fe80::1",
        "ff02::fb",
        "2001::1",
        "2002:101:101::1",
        "2001:db8::1",
        "2a00:1:2:3::",
        "2606:4700::5efe:192.168.1.1",
    ];

    #[test]
    fn only_the_relays_get_out_and_only_as_far_as_they_may() {
        for to in PUBLIC {
            assert!(tcp(INTERNET, to) && tcp(26201, to), "{to}");
        }
        for to in AT_HOME {
            assert!(!tcp(INTERNET, to) && tcp(26201, to), "{to}");
        }
        for to in NOWHERE {
            assert!(!tcp(INTERNET, to) && !tcp(26201, to), "{to}");
        }
        // The desktop, its tabs and the numbers between them and the relays reach nobody, and the
        // rest of the TV everybody.
        for to in [&PUBLIC[..], &AT_HOME, &NOWHERE].concat() {
            assert!(
                !(26189..26200)
                    .chain([DESKTOP, NAMES])
                    .any(|user| tcp(user, to)),
                "{to}"
            );
            assert!(
                [0, 7345, 7347, 7348, 7350, 26185, 26188, 26205].map(|user| tcp(user, to))
                    == [true; 8]
            );
        }
    }

    #[test]
    fn the_streaming_browser_reaches_the_internet_names_and_its_answers_only() {
        let may = |to: &str, into, protocol, port| {
            let to = to.parse().unwrap();
            let packet = Packet {
                user: STREAMING,
                to,
                into,
                protocol,
                port,
            };
            leaves(&near(), &packet)
        };
        for to in PUBLIC {
            assert!(tcp(STREAMING, to), "{to}");
        }
        for to in AT_HOME.iter().chain(&NOWHERE) {
            assert!(!tcp(STREAMING, to), "{to}");
        }
        for port in ANSWERS {
            assert!(may("127.0.0.1", "lo", 6, port), "{port}");
        }
        // The phone's interface and SSH of the TV stay closed to it.
        for port in [22, 53, 2222, 7345, 9000] {
            assert!(!may("127.0.0.1", "lo", 6, port), "{port}");
        }
        assert!(may("192.168.1.1", "eth0", 17, 53) && may("9.9.9.9", "eth0", 6, 53));
        assert!(!may("1.1.1.1", "eth0", 17, 443) && !may("192.168.1.1", "eth0", 6, 443));
    }

    #[test]
    fn the_old_programs_reach_the_names_and_few_ports_on_the_internet_only() {
        for (user, ports) in FEW_PORTS {
            reaches_only(user, ports);
        }
    }

    fn reaches_only(user: u32, ports: &[u16]) {
        let may = |to: &str, into, protocol, port| {
            let to = to.parse().unwrap();
            let packet = Packet {
                user,
                to,
                into,
                protocol,
                port,
            };
            leaves(&near(), &packet)
        };
        for to in PUBLIC {
            assert!(tcp(user, to), "{to}");
            for port in [1, 80, 442, 443, 444, 8080] {
                assert_eq!(
                    may(to, "eth0", 6, port),
                    ports.contains(&port),
                    "{to} {port}"
                );
            }
        }
        for to in AT_HOME.iter().chain(&NOWHERE) {
            assert!(!tcp(user, to), "{to}");
        }
        for port in ANSWERS.into_iter().chain([53, 80, 443, 7345, 9000]) {
            assert!(!may("127.0.0.1", "lo", 6, port), "{port}");
        }
        assert!(may("192.168.1.1", "eth0", 17, 53) && may("9.9.9.9", "eth0", 6, 53));
        assert!(!may("1.1.1.1", "eth0", 17, 443));
    }

    #[test]
    fn a_website_reaches_the_internet_the_name_servers_and_the_answers_only() {
        let may = |to: &str, into, protocol, port| {
            let to = to.parse().unwrap();
            let packet = Packet {
                user: WEBSITE,
                to,
                into,
                protocol,
                port,
            };
            leaves(&near(), &packet)
        };
        for to in PUBLIC {
            assert!(tcp(WEBSITE, to), "{to}");
        }
        for to in AT_HOME.iter().chain(&NOWHERE) {
            assert!(!tcp(WEBSITE, to), "{to}");
        }
        for port in ANSWERS {
            assert!(may("127.0.0.1", "lo", 6, port), "{port}");
        }
        for port in [22, 53, 2222, 7345, 9000] {
            assert!(!may("127.0.0.1", "lo", 6, port), "{port}");
        }
        assert!(may("192.168.1.1", "eth0", 17, 53) && may("9.9.9.9", "eth0", 6, 53));
        assert!(!may("1.1.1.1", "eth0", 17, 443) && !may("192.168.1.1", "eth0", 6, 443));
        let header = include_str!("../../web/runtime/ipc.h");
        assert!(header.contains(&format!("#define WEBSITE_UID {WEBSITE}\n")));
    }

    #[test]
    fn a_relay_speaks_only_tcp_and_never_with_the_tv() {
        for (to, user) in [
            ("1.1.1.1", INTERNET),
            ("192.168.1.9", 26201),
            ("2606:4700::1", 26201),
        ] {
            let packet = |protocol, into| Packet {
                user,
                to: to.parse().unwrap(),
                into,
                protocol,
                port: 443,
            };
            assert!(leaves(&near(), &packet(6, "wlan0")));
            // The same address can be one of the TV itself.
            assert!(!leaves(&near(), &packet(6, "lo")));
            for protocol in [0, 1, 2, 17, 41, 47, 58, 132, 136, 255] {
                assert!(!leaves(&near(), &packet(protocol, "wlan0")), "{protocol}");
            }
        }
    }

    #[test]
    fn a_search_for_names_goes_to_the_name_servers_only() {
        let asks = |to: &str, into, protocol, port| {
            leaves(
                &near(),
                &Packet {
                    user: NAMES,
                    to: to.parse().unwrap(),
                    into,
                    protocol,
                    port,
                },
            )
        };
        for server in ["192.168.1.1", "9.9.9.9"] {
            assert!(asks(server, "eth0", 17, 53) && asks(server, "eth0", 6, 53));
            assert!(!asks(server, "eth0", 17, 5353) && !asks(server, "eth0", 6, 443));
            assert!(!asks(server, "eth0", 1, 53) && !asks(server, "lo", 17, 53));
        }
        for other in ["192.168.1.2", "1.1.1.1", "2606:4700::1", "224.0.0.251"] {
            assert!(
                !asks(other, "eth0", 17, 53) && !asks(other, "eth0", 6, 53),
                "{other}"
            );
        }
        // A router can name anybody as a server. A special address stays closed.
        let rules = users(Family::V4, &[], &[Ipv4Addr::LOCALHOST; 9]);
        let place = |then, to: IpAddr| {
            let fits = |rule: &Rule| rule.then == then && rule.to.is_some_and(|(own, _)| own == to);
            rules.iter().position(fits).unwrap()
        };
        assert!(
            place(Then::Drop, [127, 0, 0, 0].into()) < place(Then::Accept, [127, 0, 0, 1].into())
        );
        // No more of them than the TV itself asks.
        assert_eq!(
            rules
                .iter()
                .filter(|rule| rule.user.as_ref().is_some_and(|of| *of.start() == NAMES))
                .count(),
            2 * MOST + 1
        );
    }

    #[test]
    fn a_network_without_an_end_leaves_no_internet() {
        let packet = |to: &str| Packet {
            user: INTERNET,
            to: to.parse().unwrap(),
            into: "eth0",
            protocol: 6,
            port: 443,
        };
        // What a router says can be a fault. For the way out it counts all the same.
        let half = [([128, 0, 0, 0].into(), 1)];
        assert!(leaves(&half, &packet("1.1.1.1")) && !leaves(&half, &packet("193.0.0.1")));
        let many = |n: u16| -> Vec<Network> {
            (0..n)
                .map(|n| (Ipv6Addr::new(0x2a00, n, 0, 0, 0, 0, 0, 1).into(), 64))
                .collect()
        };
        let (some, many) = (many(MOST_NETWORKS as u16), many(500));
        assert!(leaves(&some, &packet("2606:4700::1")) && !leaves(&some, &packet("2a00:1::9")));
        assert!(!leaves(&many, &packet("2606:4700::1")));
        assert!(users(Family::V6, &many, &[]).len() < users(Family::V6, &some, &[]).len());
        // The other family is not affected.
        assert!(leaves(&many, &packet("1.1.1.1")));
    }
}
