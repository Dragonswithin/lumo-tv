// SPDX-License-Identifier: GPL-2.0-or-later
//! Decides which packets may reach the TV, so that strangers do not get at its old kernel.
//!
//! The TV answers its own home and nobody else. What it has asked for itself may come from
//! anywhere. Everything else is dropped before a program or most of the kernel sees it.
//!
//! `Firewall::follow` reads the addresses of the TV and gives the kernel new rules (`filter`) if
//! they have to be others than before. `program` calls it whenever an address changes. After an
//! error the rules before stay, the TV goes on without new ones, and the next call tries again.
//! The rules also stay if this program ends, so a fault in it opens nothing.
//!
//! It works only if Lumo is the only system of the TV. Beside the original, the owner's login can
//! have any port, and no rule may shut that. A person can also turn it off in the menu, and the owner
//! with a file of the name `firewall-off` in the folder of the settings, which is the same. Its
//! content does not count, because the program cannot read a file that only root can.
use crate::file::replace;
use crate::filter::{self, ALL, Family, Rule, Then, What};
use crate::netlink::{DUMP, Netlink, Request, find};
use std::fs;
use std::io::{ErrorKind, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

/// Events about addresses come from these groups.
pub const EVENTS: [u32; 2] = [libc::RTNLGRP_IPV4_IFADDR, libc::RTNLGRP_IPV6_IFADDR];

/// While this file is among the settings, there is no firewall.
const OFF: &str = "firewall-off";

/// What a home may open a connection to.
const TCP: [RangeInclusive<u16>; 7] = [
    // The owner's login, `lumo-start`.
    22..=22,
    // Lumo Remote and Home Assistant, `lumo-phone`. Both ports speak the same language.
    7345..=7345,
    9000..=9000,
    // Google's Cast receiver: what a phone reads about it, and the conversation itself.
    8008..=8009,
    8443..=8443,
    // It announces the first of these to the home as `_googlerpc`, and connects to the second at
    // other devices there. Nothing more is known about them, so a home finds both as before.
    8012..=8012,
    10101..=10101,
];
/// What a home may send without being asked: the search for devices, by the names of Bonjour and
/// by the older way of Cast. The last three are the receiver's, and also not known. They are not
/// among the ports that the kernel gives.
const UDP: [RangeInclusive<u16>; 5] = [
    5353..=5353,
    1900..=1900,
    10006..=10006,
    10101..=10101,
    32344..=32344,
];

/// The ports that the kernel gives to programs that do not care. A phone that shows its screen by
/// Cast sends to one of them first, and answers to a search for devices come there too. The
/// answer to a search comes from another address than the question went to, so the kernel does not
/// take it for one.
const CHOSEN: &str = "/proc/sys/net/ipv4/ip_local_port_range";
/// What this kernel begins with, in case the file cannot be read.
const USUAL: RangeInclusive<u16> = 32768..=61000;

/// The networks that are never on the internet. A home can have more than one, for example one
/// for its devices and one for its phones, or a way in for the owner.
const PRIVATE: [(IpAddr, u8); 6] = [
    (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8),
    (IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)), 12),
    (IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)), 16),
    (IpAddr::V4(Ipv4Addr::new(169, 254, 0, 0)), 16),
    (IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0)), 10),
    (IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)), 7),
];
/// A network with a shorter prefix is no home but a fault in what the router says, and would let
/// half the internet in.
const SHORTEST_V4: u8 = 8;
const SHORTEST_V6: u8 = 32;

/// ICMP: somebody asks whether the TV is there.
const ECHO: u8 = 8;
const ECHO_V6: u8 = 128;
/// ICMPv6: a router asks who listens to a group, a router says that it is there, and two devices
/// find each other. Without them IPv6 does not work at all.
const NEEDED_V6: [u8; 4] = [130, 134, 135, 136];
/// The protocol in which a router asks who listens to a group. Without an answer many switches
/// stop passing on the search for devices.
const GROUPS: u8 = 2;

/// The network of one of the TV's addresses, with the length of its prefix.
type Network = (IpAddr, u8);

/// What a person has to know about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    Off,
    On,
    /// It should be on, but the kernel did not take the rules.
    Broken,
}

pub struct Firewall {
    /// This is there only if Lumo is the only system.
    alone: PathBuf,
    /// The file with which the owner turns it off.
    switch: PathBuf,
    /// What the kernel has now for each family. `None` before the first time.
    set: [Option<Vec<Network>>; 2],
    /// The fault that the log has already.
    said: String,
}

impl Firewall {
    pub fn new(alone: PathBuf, settings: &Path) -> Self {
        Self {
            alone,
            switch: settings.join(OFF),
            set: [None, None],
            said: String::new(),
        }
    }

    /// Give the kernel the rules for the addresses of this moment, if they are not in force.
    pub fn follow(&mut self) {
        let error = match self.try_follow() {
            Ok(()) => String::new(),
            Err(error) => format!("firewall: {error}"),
        };
        if error != self.said && !error.is_empty() {
            eprintln!("{error}");
        }
        self.said = error;
    }

    /// How it is now. `None` if this TV cannot have one.
    pub fn guard(&self) -> Option<Guard> {
        self.alone.exists().then(|| match self.switch.exists() {
            true => Guard::Off,
            false if self.said.is_empty() => Guard::On,
            false => Guard::Broken,
        })
    }

    /// Turn it on or off, also for the next start of the TV.
    pub fn turn(&mut self, on: bool) -> Result<()> {
        self.remember(on)?;
        self.follow();
        Ok(())
    }

    fn remember(&self, on: bool) -> Result<()> {
        match on {
            false => replace(&self.switch, ""),
            true => match fs::remove_file(&self.switch) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }

    fn try_follow(&mut self) -> Result<()> {
        if !self.alone.exists() || self.switch.exists() {
            // The kernel can still have rules from before this program started, or before the file.
            return self.open();
        }
        let networks = networks(&mut Netlink::open(libc::NETLINK_ROUTE)?)?;
        let mut done = Ok(());
        for (family, set) in [Family::V4, Family::V6].into_iter().zip(&mut self.set) {
            let homes = homes(family, &networks);
            if set.as_ref() == Some(&homes) {
                continue;
            }
            let (coming, home) = (coming(family, &homes), home(family, &chosen()));
            // One family can be missing in a kernel. The other one still counts.
            match filter::replace(family, &coming, &home) {
                Ok(()) => *set = Some(homes),
                Err(error) => done = Err(error),
            }
        }
        done
    }

    /// Let everything in, as without a firewall.
    fn open(&mut self) -> Result<()> {
        let nobody = Some(Vec::new());
        for (family, set) in [Family::V4, Family::V6].into_iter().zip(&mut self.set) {
            if *set != nobody {
                filter::replace(family, &[everything()], &[])?;
                *set = nobody.clone();
            }
        }
        Ok(())
    }
}

fn chosen() -> RangeInclusive<u16> {
    let text = fs::read_to_string(CHOSEN).unwrap_or_default();
    range(&text).unwrap_or(USUAL)
}

fn range(text: &str) -> Option<RangeInclusive<u16>> {
    let mut numbers = text.split_whitespace().map(str::parse);
    let (first, last) = (numbers.next()?.ok()?, numbers.next()?.ok()?);
    (1024 <= first && first <= last).then_some(first..=last)
}

/// The networks of all addresses that the TV has.
fn networks(kernel: &mut Netlink) -> Result<Vec<Network>> {
    // Both families, and then 7 bytes that ask for nothing special.
    let request = Request::new(libc::RTM_GETADDR, DUMP, &[0; 8]);
    let answers = kernel.ask(request)?;
    Ok(answers.iter().filter_map(|m| network(&m.content)).collect())
}

fn network(content: &[u8]) -> Option<Network> {
    let (family, prefix) = (i32::from(*content.first()?), *content.get(1)?);
    let address = find(content.get(8..)?, libc::IFA_ADDRESS)?;
    let address: IpAddr = match family {
        libc::AF_INET => <[u8; 4]>::try_from(address).ok()?.into(),
        libc::AF_INET6 => <[u8; 16]>::try_from(address).ok()?.into(),
        _ => return None,
    };
    let shortest = match address {
        IpAddr::V4(_) => SHORTEST_V4,
        IpAddr::V6(_) => SHORTEST_V6,
    };
    (!address.is_loopback() && prefix >= shortest).then_some((address, prefix))
}

/// Where the TV is at home: in the private networks, and in its own ones if they are others.
fn homes(family: Family, networks: &[Network]) -> Vec<Network> {
    let fits = |(address, _): &&Network| address.is_ipv6() == (family == Family::V6);
    let mut homes: Vec<Network> = PRIVATE.iter().filter(fits).copied().collect();
    for network in networks.iter().filter(fits) {
        if !homes.iter().any(|home| holds(home, network)) {
            homes.push(*network);
        }
    }
    homes
}

/// Whether the first network has all of the second one in it.
fn holds((outer, long): &Network, (inner, longer): &Network) -> bool {
    let begin = |address: &IpAddr| match address {
        IpAddr::V4(address) => u32::from(*address).checked_shr(32 - u32::from(*long)),
        IpAddr::V6(address) => {
            // More than 32 bits are never in `PRIVATE`, and a network of the TV that is there
            // twice costs only one more rule.
            let first = (u128::from(*address) >> 96) as u32;
            first.checked_shr(32u32.saturating_sub((*long).into()))
        }
    };
    long <= longer && (*long <= 32 || outer == inner) && begin(outer) == begin(inner)
}

fn rule(what: What, then: Then) -> Rule {
    Rule {
        through: None,
        from: None,
        what,
        then,
    }
}

fn everything() -> Rule {
    rule(What::Anything, Then::Accept)
}

/// The rules for every packet. What they do not take is dropped.
fn coming(family: Family, homes: &[Network]) -> Vec<Rule> {
    let mut rules = vec![
        // The programs of the TV among themselves.
        Rule {
            through: Some("lo"),
            ..everything()
        },
        rule(What::Known, Then::Accept),
    ];
    match family {
        Family::V4 => {
            rules.push(rule(What::Protocol(GROUPS), Then::Accept));
            // The router gives the TV an address. It can have one from anywhere itself.
            rules.push(rule(What::Udp(67..=67, 68..=68), Then::Accept));
        }
        Family::V6 => {
            let needed = NEEDED_V6.map(|kind| rule(What::Control(kind), Then::Accept));
            rules.extend(needed);
        }
    }
    rules.extend(homes.iter().map(|home| Rule {
        from: Some(*home),
        ..rule(What::Anything, Then::Home)
    }));
    rules
}

/// The rules for a packet from home.
fn home(family: Family, chosen: &RangeInclusive<u16>) -> Vec<Rule> {
    let echo = match family {
        Family::V4 => ECHO,
        Family::V6 => ECHO_V6,
    };
    let mut rules = vec![rule(What::Control(echo), Then::Accept)];
    rules.extend(TCP.map(|ports| rule(What::Tcp(ports), Then::Accept)));
    for ports in UDP.iter().chain([chosen]) {
        rules.push(rule(What::Udp(ALL, ports.clone()), Then::Accept));
    }
    // A phone that tries one port after the other gets its answer at once, as without a firewall.
    rules.push(rule(What::Tcp(ALL), Then::Refuse));
    rules
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netlink::attribute;

    fn own(address: &str, prefix: u8) -> Network {
        (address.parse().unwrap(), prefix)
    }

    #[test]
    fn the_own_network_is_home_even_if_it_is_not_private() {
        let networks = [
            own("192.168.1.20", 24),
            own("203.0.113.9", 24),
            own("fe80::5", 64),
            own("2001:db8:1:2::7", 64),
        ];
        let v4 = homes(Family::V4, &networks);
        assert_eq!(v4.len(), 5);
        assert_eq!(v4[4], networks[1]);
        let v6 = homes(Family::V6, &networks);
        assert_eq!(v6[2..], [networks[3]]);
        // The rules of the two are never mixed.
        assert!(v4.iter().all(|(address, _)| address.is_ipv4()));
        assert!(v6.iter().all(|(address, _)| address.is_ipv6()));
    }

    #[test]
    fn a_network_that_only_overlaps_is_one_more() {
        let private = own("172.16.0.0", 12);
        assert!(holds(&private, &own("172.31.255.1", 24)));
        assert!(!holds(&private, &own("172.32.0.1", 24)));
        assert!(!holds(&private, &own("172.16.0.1", 11)));
        assert!(holds(&own("fc00::", 7), &own("fd12:3456::1", 64)));
        assert!(!holds(&own("fc00::", 7), &own("2001:db8::1", 64)));
        assert!(!holds(&own("2001:db8::1", 64), &own("2001:db8:0:1::1", 64)));
    }

    #[test]
    fn half_the_internet_is_no_home() {
        let message = |family: i32, prefix: u8, address: &[u8]| {
            let mut content = vec![family as u8, prefix, 0, 0, 2, 0, 0, 0];
            attribute(&mut content, libc::IFA_ADDRESS, address);
            network(&content)
        };
        let public = [203, 0, 113, 9];
        assert_eq!(
            message(libc::AF_INET, 24, &public),
            Some((public.into(), 24))
        );
        assert_eq!(message(libc::AF_INET, 1, &public), None);
        assert_eq!(message(libc::AF_INET, 8, &[127, 0, 0, 1]), None);
        assert_eq!(message(libc::AF_INET6, 0, &[0x20; 16]), None);
        assert!(message(libc::AF_INET6, 64, &[0x20; 16]).is_some());
        assert_eq!(message(libc::AF_INET, 24, &[1, 2]), None);
        assert_eq!(network(&[]), None);
    }

    #[test]
    fn a_stranger_gets_no_further_than_the_first_rules() {
        for family in [Family::V4, Family::V6] {
            let rules = coming(family, &homes(family, &[]));
            assert_eq!(rules[0].through, Some("lo"));
            // Without an address of a home there is only what the TV needs from everybody.
            for rule in rules[1..].iter().filter(|rule| rule.from.is_none()) {
                assert!(
                    !matches!(rule.what, What::Anything | What::Tcp(_)),
                    "{rule:?}"
                );
                assert_eq!(rule.then, Then::Accept);
            }
            let homes = rules.iter().filter(|rule| rule.then == Then::Home);
            assert!(homes.clone().count() >= 2 && homes.clone().all(|rule| rule.from.is_some()));
        }
    }

    /// What happens to a packet from home. Without a rule it is dropped.
    fn end(rules: &[Rule], is_tcp: bool, port: u16) -> Option<Then> {
        let fits = |rule: &&Rule| match &rule.what {
            What::Tcp(ports) => is_tcp && ports.contains(&port),
            What::Udp(_, ports) => !is_tcp && ports.contains(&port),
            _ => false,
        };
        rules.iter().find(fits).map(|rule| rule.then)
    }

    #[test]
    fn a_home_finds_every_port_that_a_program_of_the_tv_opens() {
        // All that listened on the M60-D1 on December 28, 2026, while the receiver was set up and
        // waited: the login, `lumo-phone` and the receiver.
        let tcp = [22, 7345, 9000, 8008, 8009, 8012, 8443, 10101];
        let udp = [5353, 10006, 10101, 32344];
        for family in [Family::V4, Family::V6] {
            let rules = home(family, &USUAL);
            for (is_tcp, ports) in [(true, &tcp[..]), (false, &udp[..])] {
                for port in ports {
                    assert_eq!(end(&rules, is_tcp, *port), Some(Then::Accept), "{port}");
                }
            }
            assert_eq!(end(&rules, true, 5555), Some(Then::Refuse));
            assert_eq!(end(&rules, false, 700), None);
        }
    }

    #[test]
    fn a_person_turns_it_off_and_on_for_good() {
        let folder = crate::file::tests::Folder::new("firewall");
        let alone = folder.0.join("alone");
        let new = || Firewall::new(alone.clone(), &folder.0);
        assert_eq!(
            new().guard(),
            None,
            "it is not for a TV with another system"
        );
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(&alone, "").unwrap();
        assert_eq!(new().guard(), Some(Guard::On));
        // Only `follow` speaks with the kernel, and a test must not change the rules of this computer.
        for (on, guard) in [(false, Guard::Off), (true, Guard::On)] {
            for _ in 0..2 {
                new().remember(on).unwrap();
                assert_eq!(new().guard(), Some(guard));
            }
        }
    }

    #[test]
    fn a_damaged_range_is_the_usual_one() {
        assert_eq!(range("32768\t60999\n"), Some(32768..=60999));
        for text in ["", "1", "9 2", "a b", "1 70000", "0 65535"] {
            assert_eq!(range(text), None, "{text}");
        }
    }
}
