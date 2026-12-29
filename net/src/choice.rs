// SPDX-License-Identifier: GPL-2.0-or-later
//! Chooses which of the networks around the TV it tries to join.
//!
//! The known networks have an order, and within one network the best access point comes
//! first. A network with a key counts only if it asks for that key, because an open
//! network with the same name could belong to anybody.
use crate::network::{Network, Security};
use crate::store::Known;
use std::cmp::Reverse;
use std::collections::VecDeque;

/// The access points of one network that are tried one after the other.
const POINTS: usize = 3;

/// A known network at one access point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub network: Network,
    pub known: Known,
}

/// Can this network be joined with what is known about it?
fn fits(network: &Network, known: &Known) -> bool {
    match network.security {
        Security::Open => known.key.is_none(),
        Security::Passphrase { .. } | Security::Guarded(_) => known.key.is_some(),
        Security::Other => false,
    }
}

/// How good an access point is. More than -60 dBm brings nothing, and 5 GHz is faster.
fn worth(network: &Network) -> i32 {
    network.signal.min(-60) + if network.frequency > 4000 { 5 } else { 0 }
}

/// What to try, the best one first.
pub fn choose(found: &[Network], known: &[Known]) -> VecDeque<Attempt> {
    let mut attempts = VecDeque::new();
    for known in known {
        let points = found.iter().filter(|n| n.name == known.name);
        let mut points: Vec<_> = points.filter(|n| fits(n, known)).collect();
        points.sort_by_key(|network| Reverse(worth(network)));
        attempts.extend(points.into_iter().take(POINTS).map(|network| Attempt {
            network: network.clone(),
            known: known.clone(),
        }));
    }
    attempts
}

#[cfg(test)]
mod tests {
    use super::*;

    const WPA2: Security = Security::Passphrase { group: 4 };

    fn network(name: &str, point: u8, frequency: u32, signal: i32, security: Security) -> Network {
        Network {
            name: name.into(),
            point: [2, 0, 0, 0, 0, point],
            frequency,
            signal,
            security,
            protection: None,
        }
    }

    fn known(name: &str, key: Option<u8>) -> Known {
        Known {
            name: name.into(),
            key: key.map(|byte| [byte; 32]),
            hidden: false,
        }
    }

    fn order(found: &[Network], known: &[Known]) -> Vec<u8> {
        let attempts = choose(found, known);
        attempts.iter().map(|a| a.network.point[5]).collect()
    }

    #[test]
    fn the_first_network_and_its_best_access_point_come_first() {
        let found = [
            network("Second", 1, 2412, -30, WPA2),
            network("First", 2, 2412, -75, WPA2),
            network("Stranger", 3, 2412, -20, WPA2),
            network("First", 4, 2437, -64, WPA2),
        ];
        let known = [known("First", Some(1)), known("Second", Some(2))];
        assert_eq!(order(&found, &known), [4, 2, 1]);
    }

    #[test]
    fn five_gigahertz_is_better_unless_it_is_much_weaker() {
        let known = [known("Home", Some(1))];
        let two = |signal| network("Home", 2, 2412, signal, WPA2);
        let five = |signal| network("Home", 5, 5180, signal, WPA2);
        assert_eq!(order(&[two(-30), five(-58)], &known), [5, 2]);
        assert_eq!(order(&[two(-64), five(-68)], &known), [5, 2]);
        assert_eq!(order(&[two(-64), five(-72)], &known), [2, 5]);
    }

    #[test]
    fn the_protection_must_be_the_expected_one() {
        let found = [
            network("Home", 1, 2412, -30, Security::Open),
            network("Home", 2, 2412, -40, Security::Other),
            network("Home", 3, 2412, -50, WPA2),
        ];
        assert_eq!(order(&found, &[known("Home", Some(1))]), [3]);
        assert_eq!(order(&found, &[known("Home", None)]), [1]);
        assert_eq!(order(&found[..2], &[known("Home", Some(1))]), [0u8; 0]);
    }

    #[test]
    fn a_large_network_does_not_take_all_the_time() {
        let points = |n| network("Large", n, 2412, -70 - i32::from(n), WPA2);
        let found: Vec<_> = (1..20).rev().map(points).collect();
        assert_eq!(order(&found, &[known("Large", Some(1))]), [1, 2, 3]);
    }
}
