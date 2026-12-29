// SPDX-License-Identifier: GPL-2.0-or-later
//! One interface with a network behind it, and the address on that interface.
//!
//! `Port` joins the conversation about an address (`dhcp`) to the real interface. It
//! sends and receives the messages and puts the result into the kernel. If a person has
//! chosen a fixed address for the network, it does what `wish` advises. The caller says
//! when the network is there and when it is gone, waits for `files` and calls `tick` when
//! `next` is reached.
//!
//! The TV gives an address up only when it has the next one, when somebody else has the
//! same, or when the network is gone.
//!
//! The kernel keeps an address when a fault ends this program. A new `Port` finds it and
//! asks the network for the same one, so nothing notices the restart.
use crate::dhcp::{Change, Client, Send, Step};
use crate::fixed::Fixed;
use crate::lease::Lease;
use crate::link::{self, Address, Hardware, Link};
use crate::netlink::Netlink;
use crate::packet::{self, CLIENT, EVERYBODY, IP, Packets, SERVER};
use crate::system::random;
use crate::trial::Trial;
use crate::wish::{Advice, Obstacle, Wish};
use std::io::Result;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};

/// The time between the choice of another address and the change. Whoever has chosen it over
/// the network still gets the answer, and can look whether the TV has understood.
const HEAD_START: Duration = Duration::from_secs(1);

/// What there is to know about an interface and its address.
#[derive(Clone, Copy, Default)]
pub struct About<'a> {
    pub hardware: Option<Hardware>,
    /// The address in use, and what belongs to it.
    pub lease: Option<&'a Lease>,
    /// Whether the network has lent it.
    pub is_lent: bool,
    /// The address that a person has chosen, and why the TV does not use it.
    pub fixed: Option<&'a Fixed>,
    pub obstacle: Option<Obstacle>,
}

impl About<'_> {
    /// The address that the TV uses there.
    pub fn address(&self) -> Option<Ipv4Addr> {
        Some(self.lease?.address.address)
    }

    /// Whether a person has chosen an address that the TV does not use now.
    pub fn is_missing_fixed(&self) -> bool {
        let own = self.lease.map(|lease| lease.address);
        self.fixed.is_some_and(|fixed| own != Some(fixed.address()))
    }
}

pub struct Port {
    link: Link,
    /// The port with the lower number is used when both lead to the same place.
    metric: u32,
    host: Option<String>,
    /// The address that a person has chosen for this network.
    wish: Option<Wish>,
    client: Option<Client>,
    /// Both are open only while the client waits for an answer.
    packets: Option<Packets>,
    renewal: Option<UdpSocket>,
    /// The address that the interface has in the kernel.
    address: Option<Address>,
    lease: Option<Lease>,
    /// Whether `lease` is the fixed address, which nobody has lent.
    is_fixed: bool,
    /// The address that the network has lent last.
    earlier: Option<Ipv4Addr>,
}

impl Port {
    pub fn new(
        kernel: &mut Netlink,
        link: Link,
        metric: u32,
        host: Option<String>,
    ) -> Result<Self> {
        let mut found = link::addresses(kernel, link.index)?.into_iter();
        let address = found.next();
        for more in found {
            link::remove_address(kernel, link.index, more)?;
        }
        Ok(Self {
            link,
            metric,
            host,
            wish: None,
            client: None,
            packets: None,
            renewal: None,
            address,
            lease: None,
            is_fixed: false,
            earlier: address.map(|a| a.address),
        })
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    /// Does this port belong to this interface?
    pub fn is_at(&self, link: &Link) -> bool {
        self.link.index == link.index && self.link.hardware == link.hardware
    }

    /// Take over what else is different about the interface.
    pub fn set_link(&mut self, link: Link) {
        self.link = link;
    }

    /// The address in use, with everything that belongs to it.
    pub fn lease(&self) -> Option<&Lease> {
        self.lease.as_ref()
    }

    pub fn about(&self) -> About<'_> {
        About {
            hardware: Some(self.link.hardware),
            lease: self.lease(),
            is_lent: self.lease.is_some() && !self.is_fixed,
            fixed: self.wish.as_ref().map(Wish::fixed),
            obstacle: self.wish.as_ref().and_then(Wish::obstacle),
        }
    }

    /// Does the interface still have the address from before a restart, while the network
    /// has not yet said that it is right?
    pub fn is_unsure(&self) -> bool {
        self.address.is_some() && self.lease.is_none()
    }

    /// The network is there: get an address. If a person has chosen one for this network, it
    /// is `fixed`.
    pub fn connect(&mut self, fixed: Option<Fixed>, now: Instant) -> Result<()> {
        self.client = None;
        self.wish = fixed.map(|fixed| Wish::new(fixed, now));
        match self.wish {
            Some(_) => Ok(()),
            None => self.ask(now),
        }
    }

    /// A person has chosen another address for this network, or wants the one that the
    /// network lends.
    pub fn choose(&mut self, fixed: Option<Fixed>, now: Instant) -> Result<()> {
        let start = now + HEAD_START;
        self.wish = fixed.map(|fixed| Wish::new(fixed, start));
        match self.wish {
            None if !self.about().is_lent => self.ask(start),
            _ => Ok(()),
        }
    }

    /// Ask the network for an address from `start` on.
    fn ask(&mut self, start: Instant) -> Result<()> {
        let id = u32::from_ne_bytes(random()?);
        let hardware = self.link.hardware;
        // If the network refuses an earlier address, the TV must give it up. So it does not
        // ask for one while it uses the fixed one.
        let earlier = self.earlier.filter(|_| !self.is_fixed);
        let client = Client::new(hardware, self.host.clone(), earlier, id, start);
        self.client = Some(client);
        Ok(())
    }

    /// Is somebody taking care of the address?
    pub fn is_connected(&self) -> bool {
        self.client.is_some() || self.wish.is_some()
    }

    /// Is there nothing to clean up when the network is gone?
    pub fn is_empty(&self) -> bool {
        !self.is_connected() && self.address.is_none()
    }

    /// The network is gone.
    pub fn disconnect(&mut self, kernel: &mut Netlink) {
        self.wish = None;
        self.stop_asking();
        self.drop_address(kernel);
    }

    fn stop_asking(&mut self) {
        self.client = None;
        self.packets = None;
        self.renewal = None;
    }

    /// Give the address back and forget it. The network must still be there.
    pub fn leave(&mut self, kernel: &mut Netlink, now: Instant) {
        self.give_back(now);
        self.disconnect(kernel);
        self.earlier = None;
    }

    /// Tell the network that it can lend the address to somebody else. The TV must still
    /// have it.
    fn give_back(&mut self, now: Instant) {
        let client = self.client.as_ref().filter(|_| self.about().is_lent);
        if let Some(send) = client.and_then(|client| client.release(now)) {
            self.send(&send).unwrap_or_else(|e| self.complain(&e));
        }
    }

    /// When `tick` has something to do.
    pub fn next(&self) -> Option<Instant> {
        let client = self.client.as_ref().map(Client::next);
        let wish = self.wish.as_ref().and_then(Wish::next);
        client.into_iter().chain(wish).min()
    }

    /// Files with something to read when an answer has arrived.
    pub fn files(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        let packets = self.packets.as_ref().map(AsFd::as_fd);
        let wish = self.wish.as_ref().and_then(Wish::file);
        packets.into_iter().chain(wish)
    }

    /// Do what is due.
    pub fn tick(&mut self, kernel: &mut Netlink, now: Instant) {
        self.try_wish(kernel, now);
        let step = self.client.as_mut().map(|client| client.tick(now));
        self.follow(kernel, step.unwrap_or_default(), now);
    }

    /// Find out whether the TV can use the fixed address.
    fn try_wish(&mut self, kernel: &mut Netlink, now: Instant) {
        let Some(wish) = &mut self.wish else {
            return;
        };
        let advice = wish.tick(now, |fixed| Trial::start(&self.link, fixed));
        let fixed = wish.fixed().address();
        match advice {
            None => return,
            Some(Advice::Use) => return self.use_fixed(kernel, now),
            Some(Advice::Ask) => {}
            Some(Advice::Avoid) => {
                // The TV can also have it from before a restart, or from the network.
                if self.has(fixed) {
                    self.stop_asking();
                    self.drop_address(kernel);
                }
                self.earlier = None;
            }
        }
        if self.client.is_none() {
            self.ask(now).unwrap_or_else(|e| self.complain(&e));
        }
    }

    /// Whether the TV has this address, whatever it takes for the size of the network.
    fn has(&self, wanted: Address) -> bool {
        let mut own = self.address.into_iter();
        own.any(|own| own.address == wanted.address)
    }

    /// Use the fixed address and nothing that the network lends.
    fn use_fixed(&mut self, kernel: &mut Netlink, now: Instant) {
        let Some(lease) = self.wish.as_ref().map(|wish| wish.fixed().lease()) else {
            return;
        };
        if !self.has(lease.address) {
            self.give_back(now);
        }
        self.stop_asking();
        self.use_lease(kernel, lease);
        self.is_fixed = true;
    }

    /// Read all answers that have arrived.
    pub fn receive(&mut self, kernel: &mut Netlink, now: Instant) {
        while let Some(packets) = &self.packets {
            let packet = match packets.receive() {
                Ok(Some((packet, _))) => packet,
                Ok(None) => break,
                Err(e) => {
                    self.complain(&e);
                    break;
                }
            };
            let answer = packet::unwrap(&packet);
            if let (Some(answer), Some(client)) = (answer, &mut self.client) {
                let step = client.take(answer, now);
                self.follow(kernel, step, now);
            }
        }
    }

    fn follow(&mut self, kernel: &mut Netlink, step: Step, now: Instant) {
        match step.change {
            Some(Change::Got(lease)) => {
                let wish = self.wish.as_mut();
                if wish.is_some_and(|wish| wish.fits(&lease, now)) {
                    self.use_fixed(kernel, now);
                } else {
                    self.earlier = Some(lease.address.address);
                    self.use_lease(kernel, lease);
                    self.is_fixed = false;
                }
            }
            Some(Change::Lost) => self.drop_address(kernel),
            None => {}
        }
        if let Some(send) = step.send {
            // A lost message is repeated later, whatever the reason.
            self.send(&send).unwrap_or_else(|e| self.complain(&e));
        } else if !self.client.as_ref().is_some_and(Client::is_asking) {
            self.packets = None;
            self.renewal = None;
        }
    }

    /// Use this address from now on, instead of any other.
    fn use_lease(&mut self, kernel: &mut Netlink, lease: Lease) {
        self.tell_kernel(kernel, &lease)
            .unwrap_or_else(|e| self.complain(&e));
        self.lease = Some(lease);
    }

    fn tell_kernel(&mut self, kernel: &mut Netlink, lease: &Lease) -> Result<()> {
        let index = self.link.index;
        if let Some(old) = self.address.filter(|old| *old != lease.address) {
            link::remove_address(kernel, index, old)?;
        }
        self.address = Some(lease.address);
        link::set_address(kernel, index, lease.address, self.metric)?;
        match lease.router {
            Some(router) => link::set_router(kernel, index, lease.address, router, self.metric),
            None => Ok(()),
        }
    }

    fn drop_address(&mut self, kernel: &mut Netlink) {
        self.lease = None;
        self.is_fixed = false;
        if let Some(address) = self.address.take()
            && let Err(e) = link::remove_address(kernel, self.link.index, address)
        {
            self.complain(&e);
        }
    }

    fn send(&mut self, send: &Send) -> Result<()> {
        if self.packets.is_none() {
            self.packets = Some(Packets::open(self.link.index, IP)?);
        }
        if let Some(server) = send.to {
            if self.renewal.is_none() {
                self.renewal = Some(packet::renewal(&self.link.name, send.from)?);
            }
            let socket = self.renewal.as_ref().expect("it is open");
            return socket.send_to(&send.message, (server, SERVER)).map(drop);
        }
        let from = SocketAddrV4::new(send.from, CLIENT);
        let to = SocketAddrV4::new(Ipv4Addr::BROADCAST, SERVER);
        let packet = packet::wrap(from, to, &send.message);
        let packets = self.packets.as_ref().expect("it is open");
        packets.send(EVERYBODY, &packet)
    }

    fn complain(&self, error: &std::io::Error) {
        eprintln!("{}: {error}", self.link.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::example;
    use crate::netlink::tests::is_alone;

    #[test]
    fn a_lost_address_makes_room_for_the_next_one() {
        if !is_alone("port::tests::a_lost_address_makes_room_for_the_next_one") {
            return;
        }
        let mut kernel = Netlink::open(libc::NETLINK_ROUTE).unwrap();
        let index = link::INSIDE;
        link::switch(&mut kernel, index, true).unwrap();
        let link = Link {
            index,
            name: "lo".into(),
            hardware: [2; 6],
            up: true,
            carrier: true,
        };
        let mut port = Port::new(&mut kernel, link, 100, None).unwrap();
        let [first, next] = [5, 6].map(|last| Address {
            address: [192, 0, 2, last].into(),
            prefix: 24,
        });
        let lease = |address| Lease {
            address,
            router: None,
            ..example().lease()
        };
        port.use_lease(&mut kernel, lease(first));
        assert_eq!(link::addresses(&mut kernel, index).unwrap(), [first]);
        // Somebody else takes it away.
        link::remove_address(&mut kernel, index, first).unwrap();
        port.use_lease(&mut kernel, lease(next));
        assert_eq!(link::addresses(&mut kernel, index).unwrap(), [next]);
    }
}
