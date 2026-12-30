// SPDX-License-Identifier: GPL-2.0-or-later
//! Asks the kernel which networks the TV is in, for the rules of `firewall` and `going`.
//!
//! `networks` are those of the TV's own addresses, and `reached` those that it has a direct way to.
//! Most are in both lists. Nothing is left out because it looks like a fault. Whoever lets somebody
//! in because of a network has to look at its size, and whoever keeps somebody out does not.
use crate::netlink::{DUMP, Message, Netlink, Request, find, long};
use std::io::Result;
use std::net::IpAddr;

/// An address in a network, with the length of the prefix.
pub type Network = (IpAddr, u8);

/// A mark on a route that the kernel has only for itself, for a single receiver.
const COPIED: u32 = 0x200;

/// The networks of all addresses that the TV has.
pub fn networks(kernel: &mut Netlink) -> Result<Vec<Network>> {
    // Both families, and then 7 bytes that ask for nothing special.
    let request = Request::new(libc::RTM_GETADDR, DUMP, &[0; 8]);
    let answers = kernel.ask(request)?;
    Ok(answers.iter().filter_map(|m| network(&m.content)).collect())
}

fn network(content: &[u8]) -> Option<Network> {
    let (family, prefix) = (*content.first()?, *content.get(1)?);
    let address = address(family, find(content.get(8..)?, libc::IFA_ADDRESS)?)?;
    (!address.is_loopback()).then_some((address, prefix))
}

fn address(family: u8, bytes: &[u8]) -> Option<IpAddr> {
    match i32::from(family) {
        libc::AF_INET => Some(<[u8; 4]>::try_from(bytes).ok()?.into()),
        libc::AF_INET6 => Some(<[u8; 16]>::try_from(bytes).ok()?.into()),
        _ => None,
    }
}

/// The networks that the TV reaches without a router. A router can announce one for IPv6 in which
/// the TV has no address.
pub fn reached(kernel: &mut Netlink) -> Result<Vec<Network>> {
    let request = Request::new(libc::RTM_GETROUTE, DUMP, &[0; 12]);
    let answers = kernel.ask(request)?;
    Ok(answers.iter().filter_map(route).collect())
}

fn route(message: &Message) -> Option<Network> {
    let content = &message.content;
    let (family, prefix, kind) = (*content.first()?, *content.get(1)?, *content.get(7)?);
    let list = content.get(12..)?;
    let is_near = message.kind == libc::RTM_NEWROUTE
        && kind == libc::RTN_UNICAST
        && long(content, 8)? & COPIED == 0
        && find(list, libc::RTA_GATEWAY).is_none();
    // Without a receiver it is the way to everybody else.
    is_near.then_some((address(family, find(list, libc::RTA_DST)?)?, prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link;
    use crate::netlink::{attribute, tests::is_alone};

    #[test]
    fn an_address_is_read_with_its_network() {
        let message = |family: i32, prefix: u8, address: &[u8]| {
            let mut content = vec![family as u8, prefix, 0, 0, 2, 0, 0, 0];
            attribute(&mut content, libc::IFA_ADDRESS, address);
            network(&content)
        };
        let (v4, v6) = ([203, 0, 113, 9], [0x20; 16]);
        assert_eq!(message(libc::AF_INET, 24, &v4), Some((v4.into(), 24)));
        assert_eq!(message(libc::AF_INET, 1, &v4), Some((v4.into(), 1)));
        assert_eq!(message(libc::AF_INET6, 64, &v6), Some((v6.into(), 64)));
        assert_eq!(message(libc::AF_INET, 8, &[127, 0, 0, 1]), None);
        assert_eq!(message(libc::AF_INET, 24, &[1, 2]), None);
        assert_eq!(message(libc::AF_PACKET, 24, &v4), None);
        assert_eq!(network(&[]), None);
    }

    #[test]
    fn a_network_without_a_router_is_near() {
        let message = |family: i32, prefix: u8, flags: u32, parts: &[(u16, &[u8])]| {
            let mut content = vec![family as u8, prefix, 0, 0, 254, 2, 0, libc::RTN_UNICAST];
            content.extend(flags.to_ne_bytes());
            for (kind, value) in parts {
                attribute(&mut content, *kind, value);
            }
            let kind = libc::RTM_NEWROUTE;
            Message { kind, content }
        };
        let (to, by) = (libc::RTA_DST, libc::RTA_GATEWAY);
        let own = [0x20, 1, 4, 0x70, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0];
        let six = libc::AF_INET6;
        let near = message(six, 64, 0, &[(to, &own)]);
        assert_eq!(route(&near), Some((own.into(), 64)));
        // The way to everybody else, one through a router, and a copy for a single receiver.
        assert_eq!(route(&message(six, 0, 0, &[(by, &own)])), None);
        assert_eq!(route(&message(libc::AF_INET, 0, 0, &[])), None);
        assert_eq!(route(&message(six, 48, 0, &[(to, &own), (by, &own)])), None);
        assert_eq!(route(&message(six, 128, COPIED, &[(to, &own)])), None);
        // The TV's own addresses are in a list of the kernel as well.
        let mut local = message(six, 128, 0, &[(to, &own)]);
        local.content[7] = libc::RTN_LOCAL;
        assert_eq!(route(&local), None);
        for length in 0..near.content.len() {
            let content = near.content[..length].to_vec();
            assert_eq!(route(&Message { content, ..near }), None);
        }
    }

    #[test]
    fn the_kernel_tells_both_kinds_of_networks() {
        if !is_alone("nearby::tests::the_kernel_tells_both_kinds_of_networks") {
            return;
        }
        let mut kernel = Netlink::open(libc::NETLINK_ROUTE).unwrap();
        link::switch(&mut kernel, link::INSIDE, true).unwrap();
        let address = link::Address {
            address: [192, 0, 2, 5].into(),
            prefix: 24,
        };
        link::set_address(&mut kernel, link::INSIDE, address, 100).unwrap();
        let own = ([192, 0, 2, 5].into(), 24);
        assert!(networks(&mut kernel).unwrap().contains(&own));
        assert!(
            reached(&mut kernel)
                .unwrap()
                .contains(&([192, 0, 2, 0].into(), 24))
        );
        // Through a router there is only the rest of the world.
        link::set_router(
            &mut kernel,
            link::INSIDE,
            address,
            [192, 0, 2, 1].into(),
            100,
        )
        .unwrap();
        assert!(
            reached(&mut kernel)
                .unwrap()
                .iter()
                .all(|(_, prefix)| *prefix > 0)
        );
    }
}
