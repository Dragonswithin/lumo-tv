// SPDX-License-Identifier: GPL-2.0-or-later
//! The kernel's network interfaces, their addresses and their routes.
//!
//! Two interfaces can lead into the same home network at the same time. The one with
//! the lower `metric` is used then. For that, `set_address` replaces the route that the
//! kernel makes for each address, because that one has no metric. When an address is
//! removed, the kernel drops all routes that were made for it.
use crate::netlink::{Message, Netlink, REPLACE, Request, attributes, find, long};
use std::fmt;
use std::io::Result;
use std::net::Ipv4Addr;

/// The number that the kernel gives the interface inside the computer. It has 127.0.0.1 as soon as
/// it is on, and before that a program that asks for this address waits for the router.
pub const INSIDE: u32 = 1;

/// Events about interfaces come from this group.
pub const EVENTS: u32 = libc::RTNLGRP_LINK;

const UP: u32 = libc::IFF_UP as u32;
/// The interface is up and has a cable, or a joined radio network.
const CARRIER: u32 = 0x10000;
/// The kernel sends packets through it. Just after the link has come it still drops them.
const RUNNING: u32 = libc::IFF_RUNNING as u32;
const READY: u32 = UP | CARRIER | RUNNING;
const LOOPBACK: u32 = libc::IFF_LOOPBACK as u32;

/// Who made a route.
const BY_KERNEL: u8 = 2;
const BY_DHCP: u8 = 16;
/// Where a route leads.
const ANYWHERE: u8 = 0;
const THIS_NETWORK: u8 = 253;
const MAIN_TABLE: u8 = 254;
const UNICAST: u8 = 1;

/// The hardware address of an interface.
pub type Hardware = [u8; 6];

/// In the form that people know, like 02:00:5E:10:00:01.
pub fn show_hardware(hardware: Hardware) -> String {
    hardware.map(|byte| format!("{byte:02X}")).join(":")
}

/// One interface at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub index: u32,
    pub name: String,
    pub hardware: Hardware,
    pub up: bool,
    pub carrier: bool,
}

/// An address with the size of its network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    pub address: Ipv4Addr,
    pub prefix: u8,
}

impl Address {
    /// The size of the network in the form that people know, like 255.255.255.0.
    pub fn mask(&self) -> Ipv4Addr {
        let bits = u32::MAX.checked_shl(32 - u32::from(self.prefix));
        bits.unwrap_or(0).into()
    }

    /// The first address of the network. It stands for the network itself.
    pub fn network(&self) -> Ipv4Addr {
        self.address & self.mask()
    }

    /// The last address of the network. It stands for everybody in it.
    pub fn broadcast(&self) -> Ipv4Addr {
        self.address | !self.mask()
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

/// Read an interface from a message. Interfaces without a hardware address like that of
/// Ethernet, and the one inside the computer, are left out.
fn read(message: &Message) -> Option<Link> {
    let content = &message.content;
    let (index, flags) = (long(content, 4)?, long(content, 8)?);
    let list = content.get(16..)?;
    let name = find(list, libc::IFLA_IFNAME)?.strip_suffix(&[0])?;
    let known = message.kind == libc::RTM_NEWLINK && flags & LOOPBACK == 0;
    known.then_some(Link {
        index,
        name: String::from_utf8(name.to_vec()).ok()?,
        hardware: find(list, libc::IFLA_ADDRESS)?.try_into().ok()?,
        up: flags & UP != 0,
        carrier: flags & READY == READY,
    })
}

pub fn links(kernel: &mut Netlink) -> Result<Vec<Link>> {
    let request = Request::new(libc::RTM_GETLINK, crate::netlink::DUMP, &[0; 16]);
    Ok(kernel.ask(request)?.iter().filter_map(read).collect())
}

/// Switch an interface on or off. It finds its cable or its radio network only while it
/// is on.
pub fn switch(kernel: &mut Netlink, index: u32, on: bool) -> Result<()> {
    let flags = if on { UP } else { 0 };
    let mut fixed = [0; 16];
    fixed[4..8].copy_from_slice(&index.to_ne_bytes());
    fixed[8..12].copy_from_slice(&flags.to_ne_bytes());
    fixed[12..16].copy_from_slice(&UP.to_ne_bytes());
    let request = Request::new(libc::RTM_NEWLINK, 0, &fixed);
    kernel.ask(request).map(drop)
}

/// Give an interface another hardware address. The driver takes one only while the
/// interface is off, and it stays off.
pub fn set_hardware(kernel: &mut Netlink, index: u32, hardware: Hardware) -> Result<()> {
    switch(kernel, index, false)?;
    let mut fixed = [0; 16];
    fixed[4..8].copy_from_slice(&index.to_ne_bytes());
    let request = Request::new(libc::RTM_NEWLINK, 0, &fixed);
    kernel
        .ask(request.with(libc::IFLA_ADDRESS, &hardware))
        .map(drop)
}

fn about(index: u32, address: Address) -> [u8; 8] {
    let mut fixed = [libc::AF_INET as u8, address.prefix, 0, 0, 0, 0, 0, 0];
    fixed[4..].copy_from_slice(&index.to_ne_bytes());
    fixed
}

/// The addresses of an interface.
pub fn addresses(kernel: &mut Netlink, index: u32) -> Result<Vec<Address>> {
    let mut fixed = [0; 8];
    fixed[0] = libc::AF_INET as u8;
    let request = Request::new(libc::RTM_GETADDR, crate::netlink::DUMP, &fixed);
    let read = |message: &Message| {
        let content = &message.content;
        let local = find(content.get(8..)?, libc::IFA_LOCAL)?;
        let address = <[u8; 4]>::try_from(local).ok()?.into();
        let prefix = content[1];
        (long(content, 4)? == index).then_some(Address { address, prefix })
    };
    Ok(kernel.ask(request)?.iter().filter_map(read).collect())
}

/// Give an interface an address, and a route into its network with this metric. An
/// address that is already there stays, with everything that uses it.
pub fn set_address(kernel: &mut Netlink, index: u32, address: Address, metric: u32) -> Result<()> {
    let (own, all) = (address.address.octets(), address.broadcast().octets());
    let request = Request::new(libc::RTM_NEWADDR, REPLACE, &about(index, address))
        .with(libc::IFA_LOCAL, &own)
        .with(libc::IFA_ADDRESS, &own)
        .with(libc::IFA_BROADCAST, &all);
    kernel.ask(request)?;
    let to = Some(address);
    kernel.ask(route(
        libc::RTM_NEWROUTE,
        index,
        address,
        to,
        BY_DHCP,
        metric,
    ))?;
    let made_by_kernel = route(libc::RTM_DELROUTE, index, address, to, BY_KERNEL, 0);
    match kernel.ask(made_by_kernel) {
        // It is already gone if the address was there before.
        Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok(()),
        done => done.map(drop),
    }
}

/// Take an address away from an interface, and with it the routes that need it.
pub fn remove_address(kernel: &mut Netlink, index: u32, address: Address) -> Result<()> {
    let own = address.address.octets();
    let request = Request::new(libc::RTM_DELADDR, 0, &about(index, address));
    match kernel.ask(request.with(libc::IFA_LOCAL, &own)) {
        // Somebody else has already done it.
        Err(e) if e.raw_os_error() == Some(libc::EADDRNOTAVAIL) => Ok(()),
        done => done.map(drop),
    }
}

/// A message about a route from `address`: into its own network, or to everywhere.
fn route(
    kind: u16,
    index: u32,
    address: Address,
    to: Option<Address>,
    by: u8,
    metric: u32,
) -> Request {
    let (length, scope) = match to {
        Some(network) => (network.prefix, THIS_NETWORK),
        None => (0, ANYWHERE),
    };
    let family = libc::AF_INET as u8;
    let fixed = [
        family, length, 0, 0, MAIN_TABLE, by, scope, UNICAST, 0, 0, 0, 0,
    ];
    let flags = if kind == libc::RTM_NEWROUTE {
        REPLACE
    } else {
        0
    };
    let network = to.map(|to| to.network().octets());
    let metric = (metric != 0).then(|| metric.to_ne_bytes());
    Request::new(kind, flags, &fixed)
        .with_some(libc::RTA_DST, network.as_ref().map(|n| &n[..]))
        .with(libc::RTA_PREFSRC, &address.address.octets())
        .with(libc::RTA_OIF, &index.to_ne_bytes())
        .with_some(libc::RTA_PRIORITY, metric.as_ref().map(|m| &m[..]))
}

/// Send everything that is not for the interface's own network to `router`.
pub fn set_router(
    kernel: &mut Netlink,
    index: u32,
    address: Address,
    router: Ipv4Addr,
    metric: u32,
) -> Result<()> {
    let route = route(libc::RTM_NEWROUTE, index, address, None, BY_DHCP, metric);
    let route = route.with(libc::RTA_GATEWAY, &router.octets());
    kernel.ask(route).map(drop)
}

/// The routers that the kernel uses, with the interface and the metric of each.
pub fn routers(kernel: &mut Netlink) -> Result<Vec<(u32, Ipv4Addr, u32)>> {
    let mut fixed = [0; 12];
    fixed[0] = libc::AF_INET as u8;
    let request = Request::new(libc::RTM_GETROUTE, crate::netlink::DUMP, &fixed);
    let read = |message: &Message| {
        let list = message.content.get(12..)?;
        let number = |kind| attributes(list).find(|(n, _)| *n == kind);
        let router = <[u8; 4]>::try_from(number(libc::RTA_GATEWAY)?.1).ok()?;
        let index = long(number(libc::RTA_OIF)?.1, 0)?;
        let metric = number(libc::RTA_PRIORITY).and_then(|(_, m)| long(m, 0));
        (message.content[1] == 0).then_some((index, router.into(), metric.unwrap_or(0)))
    };
    Ok(kernel.ask(request)?.iter().filter_map(read).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netlink::attribute;

    #[test]
    fn an_address_knows_its_network() {
        let address = |prefix| Address {
            address: [192, 168, 7, 130].into(),
            prefix,
        };
        assert_eq!(address(24).network(), Ipv4Addr::new(192, 168, 7, 0));
        assert_eq!(address(24).broadcast(), Ipv4Addr::new(192, 168, 7, 255));
        assert_eq!(address(25).network(), Ipv4Addr::new(192, 168, 7, 128));
        assert_eq!(address(32).broadcast(), address(32).address);
        assert_eq!(address(0).network(), Ipv4Addr::UNSPECIFIED);
    }

    fn message(kind: u16, flags: u32, hardware: &[u8]) -> Message {
        let mut content = vec![0; 16];
        content[4] = 2;
        content[8..12].copy_from_slice(&flags.to_ne_bytes());
        attribute(&mut content, libc::IFLA_IFNAME, b"eth0\0");
        attribute(&mut content, libc::IFLA_ADDRESS, hardware);
        Message { kind, content }
    }

    #[test]
    fn only_interfaces_like_ethernet_count() {
        let link = read(&message(libc::RTM_NEWLINK, READY, &[2; 6])).unwrap();
        assert_eq!((link.index, link.name.as_str()), (2, "eth0"));
        assert!(link.up && link.carrier);
        // The cable is there, but a packet would get lost.
        let link = read(&message(libc::RTM_NEWLINK, UP | CARRIER, &[2; 6])).unwrap();
        assert!(link.up && !link.carrier);
        // A carrier means nothing while the interface is off.
        let link = read(&message(libc::RTM_NEWLINK, CARRIER, &[2; 6])).unwrap();
        assert!(!link.up && !link.carrier);
        assert_eq!(read(&message(libc::RTM_NEWLINK, LOOPBACK, &[0; 6])), None);
        assert_eq!(read(&message(libc::RTM_NEWLINK, UP, &[0; 4])), None);
        assert_eq!(read(&message(libc::RTM_DELLINK, UP, &[2; 6])), None);
    }
}
