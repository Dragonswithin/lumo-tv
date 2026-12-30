// SPDX-License-Identifier: GPL-2.0-or-later
//! Decides which packets may reach the TV, so that strangers do not get at its old kernel.
//!
//! The TV answers its own home and nobody else. What it has asked for itself may come from
//! anywhere. Everything else is dropped before a program or most of the kernel sees it.
//!
//! `Firewall::follow` reads the networks of the TV and gives the kernel new rules (`filter`) if
//! they have to be others than before. `program` calls it whenever a network changes. After an
//! error the rules before stay, the TV goes on without new ones, and the next call tries again.
//! The rules also stay if this program ends, so a fault in it opens nothing.
//!
//! It works only if Lumo is the only system of the TV. Beside the original, the owner's login can
//! have any port, and no rule may shut that. A person can also turn it off in the menu, and the owner
//! with a file of the name `firewall-off` in the folder of the settings, which is the same. Its
//! content does not count, because the program cannot read a file that only root can.
//!
//! The same table holds the rules for what the users of Lumo Desktop may send (`going`). Those are
//! in it in any case. The kernel exchanges a whole table in one step, so there is no moment
//! without them from the first `follow` until the TV turns off. `Firewall::holds` answers whether
//! that is so, before somebody starts a relay of the desktop.
use crate::file::replace;
use crate::filter::{self, ALL, Family, Rule, Table, Then, What};
use crate::going::{going, users};
use crate::nearby::{Network, networks, reached};
use crate::netlink::Netlink;
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

/// Events about addresses come from these groups, and those about networks that a router announces.
pub const EVENTS: [u32; 3] = [
    libc::RTNLGRP_IPV4_IFADDR,
    libc::RTNLGRP_IPV6_IFADDR,
    libc::RTNLGRP_IPV6_PREFIX,
];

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

/// Cast can choose its own UDP port for mirroring outside the kernel's automatic range.
/// The phone sends first. Allow unprivileged UDP ports from home, including discovery and
/// its replies. A service meant for the TV alone must listen on loopback.
const HOME_UDP: RangeInclusive<u16> = 1024..=u16::MAX;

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

/// If this file says yes, the kernel lets no rule for a user fit. Only root can change it, and a TV
/// starts with a no. The kernel of another computer does not have it.
const IGNORES_USERS: &str = "/sys/module/xt_qtaguid/parameters/passive";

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
    /// The name servers that the TV uses.
    names: Vec<Ipv4Addr>,
    /// What the kernel has now for each family. `None` before the first time.
    set: [Option<Table>; 2],
    /// The fault that the log has already.
    said: String,
}

impl Firewall {
    pub fn new(alone: PathBuf, settings: &Path) -> Self {
        Self {
            alone,
            switch: settings.join(OFF),
            names: Vec::new(),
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

    /// The TV uses these name servers from now on.
    pub fn use_names(&mut self, names: &[Ipv4Addr]) {
        self.names = names.to_vec();
        self.follow();
    }

    /// Whether the rules for the users of the desktop are in force. The kernel gets all rules once
    /// more for that, because somebody else can have changed them in the meantime.
    pub fn holds(&mut self) -> Result<()> {
        self.set = [None, None];
        self.follow();
        if !self.said.is_empty() {
            return Err(Error::other(self.said.clone()));
        }
        match fs::read(IGNORES_USERS) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Ok(says) if says.first() == Some(&b'N') => Ok(()),
            Ok(_) => Err(Error::other("the kernel does not look at users")),
            Err(error) => Err(error),
        }
    }

    fn try_follow(&mut self) -> Result<()> {
        // The kernel can still have rules from before this program started, or before the file.
        let is_open = !self.alone.exists() || self.switch.exists();
        let mut kernel = Netlink::open(libc::NETLINK_ROUTE)?;
        let own = networks(&mut kernel)?;
        let near = [own.clone(), reached(&mut kernel)?].concat();
        let mut done = Ok(());
        for (family, set) in [Family::V4, Family::V6].into_iter().zip(&mut self.set) {
            let (coming, home) = match is_open {
                true => (vec![everything()], Vec::new()),
                false => (coming(family, &homes(family, &own)), home(family)),
            };
            let table = Table {
                coming,
                home,
                going: going(),
                users: users(family, &near, &self.names),
            };
            if set.as_ref() == Some(&table) {
                continue;
            }
            // One family can be missing in a kernel. The other one still counts.
            match filter::replace(family, &table) {
                Ok(()) => *set = Some(table),
                Err(error) => done = Err(error),
            }
        }
        done
    }
}

/// Whether a network can be one of a home.
fn is_plausible((address, prefix): &Network) -> bool {
    *prefix
        >= match address {
            IpAddr::V4(_) => SHORTEST_V4,
            IpAddr::V6(_) => SHORTEST_V6,
        }
}

/// Where the TV is at home: in the private networks, and in its own ones if they are others.
fn homes(family: Family, networks: &[Network]) -> Vec<Network> {
    let fits = |(address, _): &&Network| address.is_ipv6() == (family == Family::V6);
    let mut homes: Vec<Network> = PRIVATE.iter().filter(fits).copied().collect();
    for network in networks
        .iter()
        .filter(fits)
        .filter(|network| is_plausible(network))
    {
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

fn everything() -> Rule {
    Rule::new(What::Anything, Then::Accept)
}

/// The rules for every packet. What they do not take is dropped.
fn coming(family: Family, homes: &[Network]) -> Vec<Rule> {
    let mut rules = vec![
        // The programs of the TV among themselves.
        Rule {
            through: Some("lo"),
            ..everything()
        },
        Rule::new(What::Known, Then::Accept),
    ];
    match family {
        Family::V4 => {
            rules.push(Rule::new(What::Protocol(GROUPS), Then::Accept));
            // The router gives the TV an address. It can have one from anywhere itself.
            rules.push(Rule::new(What::Udp(67..=67, 68..=68), Then::Accept));
        }
        Family::V6 => {
            let needed = NEEDED_V6.map(|kind| Rule::new(What::Control(kind), Then::Accept));
            rules.extend(needed);
        }
    }
    rules.extend(homes.iter().map(|home| Rule {
        from: Some(*home),
        ..Rule::new(What::Anything, Then::Home)
    }));
    rules
}

/// The rules for a packet from home.
fn home(family: Family) -> Vec<Rule> {
    let echo = match family {
        Family::V4 => ECHO,
        Family::V6 => ECHO_V6,
    };
    let mut rules = vec![Rule::new(What::Control(echo), Then::Accept)];
    rules.extend(TCP.map(|ports| Rule::new(What::Tcp(ports), Then::Accept)));
    rules.push(Rule::new(What::Udp(ALL, HOME_UDP), Then::Accept));
    // A phone that tries one port after the other gets its answer at once, as without a firewall.
    rules.push(Rule::new(What::Tcp(ALL), Then::Refuse));
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for (family, address, home) in [
            (Family::V4, "203.0.113.9", 24),
            (Family::V6, "2a00:1::9", 64),
        ] {
            let is_home = |network| homes(family, &[network]).contains(&network);
            assert!(is_home(own(address, home)));
            assert!(!is_home(own(address, 1)) && !is_home(own(address, 0)));
        }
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
            let rules = home(family);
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
    fn only_home_can_begin_mirroring_outside_the_automatic_udp_range() {
        for family in [Family::V4, Family::V6] {
            let home = home(family);
            let outside = coming(family, &[]);
            for port in [1024, 1900, 32767, 32768, 61000, 61001, 65535] {
                assert_eq!(end(&home, false, port), Some(Then::Accept));
                assert_eq!(end(&outside, false, port), None);
                assert_eq!(end(&home, true, port), Some(Then::Refuse));
            }
            for port in [0, 53, 1023] {
                assert_eq!(end(&home, false, port), None);
            }
        }
    }
}
