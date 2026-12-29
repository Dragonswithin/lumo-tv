// SPDX-License-Identifier: GPL-2.0-or-later
//! The cable and the radio of the TV, and the address behind each.
//!
//! `Ports` follows the interfaces that the kernel has and switches them on. As long as there
//! is a network behind one of them, a `Port` takes care of the address there. Both stay
//! connected, and the cable is used first. How the radio gets into a network is the work of
//! `wireless`.
//!
//! A person can choose a fixed address for a network. The TV tries it out first (`trial`),
//! and only remembers it (`addresses`) if it can have it. So a mistake cuts nobody off.
use crate::addresses::{Addresses, Place};
use crate::cable;
use crate::complain;
use crate::fixed::Fixed;
use crate::hardware::{self, Recorded};
use crate::lease::Lease;
use crate::link::{self, Link, links, show_hardware, switch};
use crate::names;
use crate::netlink::Netlink;
use crate::order::{Failure, Outcome};
use crate::port::{About, Port};
use crate::trial::{Found, Trial};
use crate::way::Way;
use lumo_line::json::Value;
use std::io::Result;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;
use std::time::Instant;

/// The way with the lower number is used first.
const CABLE_METRIC: u32 = 100;
const RADIO_METRIC: u32 = 200;

/// What carries a network to the TV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    Cable,
    Radio,
}

impl Medium {
    pub fn read(word: &str) -> Option<Self> {
        let mut media = [Self::Cable, Self::Radio].into_iter();
        media.find(|medium| medium.word() == word)
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Cable => "cable",
            Self::Radio => "radio",
        }
    }
}

/// A fixed address that somebody wants, while the TV tries it out.
struct Candidate {
    client: u64,
    medium: Medium,
    place: Place,
    fixed: Fixed,
    trial: Trial,
}

pub struct Ports {
    /// The names of the interfaces for the cable and for the radio.
    names: [String; 2],
    /// The name of the TV for its networks.
    host: Option<String>,
    kernel: Netlink,
    cable: Option<Port>,
    /// Whether the driver of the cable's chip is in step with it.
    in_step: bool,
    radio: Option<Port>,
    /// The radio network that the TV is in.
    joined: Option<Vec<u8>>,
    addresses: Addresses,
    candidate: Option<Candidate>,
    /// How the orders for a fixed address have ended, for the clients who gave them.
    answers: Vec<(u64, Outcome)>,
}

impl Ports {
    /// `settings` is the folder for what the program remembers.
    pub fn new(names: [String; 2], host: Option<String>, settings: &Path) -> Result<Self> {
        Ok(Self {
            names,
            host,
            kernel: Netlink::open(libc::NETLINK_ROUTE)?,
            cable: None,
            in_step: false,
            radio: None,
            joined: None,
            addresses: Addresses::open(settings),
            candidate: None,
            answers: Vec::new(),
        })
    }

    /// The interfaces that the kernel has. If it does not answer, they are those from before.
    fn links(&mut self) -> Vec<Link> {
        links(&mut self.kernel).unwrap_or_else(|e| {
            complain(e);
            self.each().map(|port| port.link().clone()).collect()
        })
    }

    /// Give the cable the hardware address that belongs to this TV. It also works with any
    /// other one, so a fault here is only noted.
    pub fn identify_cable(&mut self, recorded: &Recorded) {
        let links = self.links();
        let Some(cable) = links.iter().find(|link| link.name == self.names[0]) else {
            return;
        };
        let chip = Path::new(hardware::CHIP);
        let (address, text) = hardware::choose(recorded, chip, cable.hardware);
        eprintln!("cable: {text}");
        if address != cable.hardware
            && let Err(e) = link::set_hardware(&mut self.kernel, cable.index, address)
        {
            eprintln!("cable: the driver does not take another address: {e}");
        }
    }

    /// Look which interfaces there are and whether a network is behind them. Only the caller
    /// knows which one the radio is in.
    pub fn look(&mut self, joined: Option<&[u8]>) {
        self.joined = joined.map(Into::into);
        let links = self.links();
        let find = |name: &str| links.iter().find(|link| link.name == name).cloned();
        let [cable, radio] = [find(&self.names[0]), find(&self.names[1])];
        let carrier = cable.as_ref().is_some_and(|link| link.carrier);
        if let Some(link) = &cable {
            if !link.up {
                switch(&mut self.kernel, link.index, true).unwrap_or_else(complain);
                self.in_step = false;
            }
            if !self.in_step {
                self.in_step = cable::start_over(&link.name).unwrap_or_else(|e| {
                    complain(e);
                    true
                });
            }
        }
        let place = carrier.then_some(Place::Cable);
        let network = self.joined.clone().map(Place::Radio);
        for (port, link, metric, place) in [
            (&mut self.cable, cable, CABLE_METRIC, place),
            (&mut self.radio, radio, RADIO_METRIC, network),
        ] {
            let host = self.host.clone();
            follow(&mut self.kernel, port, link, metric, host).unwrap_or_else(complain);
            if let Some(port) = port {
                let is_there = place.is_some();
                let fixed = place.and_then(|place| self.addresses.get(&place));
                connect(&mut self.kernel, port, is_there, fixed).unwrap_or_else(complain);
            }
        }
    }

    fn each(&self) -> impl Iterator<Item = &Port> {
        self.cable.iter().chain(&self.radio)
    }

    /// When `work` has something to do.
    pub fn next(&self) -> Option<Instant> {
        self.each().filter_map(Port::next).min()
    }

    /// Files with something to read when an answer has arrived.
    pub fn files(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        let candidate = self.candidate.as_ref().map(|c| c.trial.as_fd());
        self.each().flat_map(Port::files).chain(candidate)
    }

    /// Read all answers that have arrived, and do what is due.
    pub fn work(&mut self, now: Instant) {
        for port in [&mut self.cable, &mut self.radio].into_iter().flatten() {
            port.receive(&mut self.kernel, now);
            port.tick(&mut self.kernel, now);
        }
        self.decide(now);
    }

    /// The radio has gone to another access point. Is the address still right there?
    pub fn roam(&mut self, now: Instant) {
        let fixed = self.place(Medium::Radio);
        let fixed = fixed.and_then(|place| self.addresses.get(&place)).cloned();
        if let Some(port) = &mut self.radio {
            port.connect(fixed, now).unwrap_or_else(complain);
        }
    }

    /// The network behind an interface, if there is one.
    fn place(&self, medium: Medium) -> Option<Place> {
        match medium {
            Medium::Cable => self.has_cable().then_some(Place::Cable),
            Medium::Radio => self.joined.clone().map(Place::Radio),
        }
    }

    /// Let the TV have a fixed address in a network if that works. `answers` says later how it
    /// went. Of two orders at the same time, the second one counts.
    pub fn fix(&mut self, client: u64, medium: Medium, fixed: Fixed) {
        self.replace_candidate();
        match self.try_out(client, medium, fixed) {
            Ok(candidate) => self.candidate = Some(candidate),
            Err(why) => self.answers.push((client, Err(why))),
        }
    }

    fn replace_candidate(&mut self) {
        let last = self.candidate.take();
        let answer = last.map(|last| (last.client, Err(Failure::Replaced)));
        self.answers.extend(answer);
    }

    /// The answers to `fix` since the last call, each for its client.
    pub fn answers(&mut self) -> Vec<(u64, Outcome)> {
        std::mem::take(&mut self.answers)
    }

    fn try_out(
        &self,
        client: u64,
        medium: Medium,
        fixed: Fixed,
    ) -> std::result::Result<Candidate, Failure> {
        let place = self.place(medium).ok_or(Failure::NoNetwork)?;
        let port = self.port(medium).ok_or(Failure::NoNetwork)?;
        let trial = Trial::start(port.link(), &fixed);
        Ok(Candidate {
            client,
            medium,
            place,
            fixed,
            trial: trial.map_err(|e| Failure::Other(e.to_string()))?,
        })
    }

    /// Let the TV have the address that it has tried out, if nothing is in the way.
    fn decide(&mut self, now: Instant) {
        let news = |candidate: &mut Candidate| candidate.trial.news();
        let found = std::iter::from_fn(|| self.candidate.as_mut().and_then(news)).last();
        let is_free = match found {
            None | Some(Found::Good) => return,
            Some(Found::Free) => Ok(()),
            Some(Found::NoRouter) => Err(Failure::NoRouter),
            Some(Found::Taken) => Err(Failure::Taken),
        };
        if let Some(candidate) = self.candidate.take() {
            let Candidate { client, medium, .. } = candidate;
            let is_there = self.place(medium).as_ref() == Some(&candidate.place);
            let outcome = is_free.and_then(|()| match is_there {
                true => self.choose(medium, candidate.place, Some(candidate.fixed), now),
                false => Err(Failure::Replaced),
            });
            self.answers.push((client, outcome));
        }
    }

    /// Leave the address to the network again.
    pub fn automatic(&mut self, medium: Medium, now: Instant) -> Outcome {
        self.replace_candidate();
        let place = self.place(medium).ok_or(Failure::NoNetwork)?;
        match self.addresses.get(&place) {
            Some(_) => self.choose(medium, place, None, now),
            None => Ok(()),
        }
    }

    fn choose(
        &mut self,
        medium: Medium,
        place: Place,
        fixed: Option<Fixed>,
        now: Instant,
    ) -> Outcome {
        let done = self.addresses.set(place, fixed.clone());
        let port = match medium {
            Medium::Cable => &mut self.cable,
            Medium::Radio => &mut self.radio,
        };
        done.and_then(|()| port.as_mut().map_or(Ok(()), |port| port.choose(fixed, now)))
            .map_err(|e| Failure::Other(e.to_string()))
    }

    /// The TV forgets this radio network, and with it the address that it had there.
    pub fn forget(&mut self, name: &[u8]) {
        let place = Place::Radio(name.into());
        self.addresses.set(place, None).unwrap_or_else(complain);
    }

    /// The radio is about to leave its network, and does not come back by itself.
    pub fn leave(&mut self, now: Instant) {
        if let Some(port) = &mut self.radio {
            port.leave(&mut self.kernel, now);
        }
    }

    /// Take the TV off its networks.
    pub fn end(&mut self) {
        for port in [&mut self.cable, &mut self.radio].into_iter().flatten() {
            port.disconnect(&mut self.kernel);
            let index = port.link().index;
            switch(&mut self.kernel, index, false).unwrap_or_else(complain);
        }
    }

    /// Whether a cable is plugged in.
    pub fn has_cable(&self) -> bool {
        self.cable.as_ref().is_some_and(|port| port.link().carrier)
    }

    fn port(&self, medium: Medium) -> Option<&Port> {
        match medium {
            Medium::Cable => self.cable.as_ref(),
            Medium::Radio => self.radio.as_ref(),
        }
    }

    /// What there is to know about the address in a network.
    pub fn about(&self, medium: Medium) -> About<'_> {
        self.port(medium).map(Port::about).unwrap_or_default()
    }

    /// What the TV uses now, and the address there with everything that belongs to it.
    pub fn used(&self) -> Option<(Medium, &Lease)> {
        let mut media = [Medium::Cable, Medium::Radio].into_iter();
        media.find_map(|medium| Some((medium, self.about(medium).lease?)))
    }

    /// Whether the TV still has an address from before a restart that no network has
    /// confirmed yet.
    pub fn is_unsure(&self) -> bool {
        self.each().any(Port::is_unsure)
    }

    /// The way to the internet that the TV takes now. `far` is the name of a server there.
    pub fn way(&self, far: &str) -> Option<Way> {
        let (medium, lease) = self.used()?;
        let link = self.port(medium)?.link();
        let names = lease.names.iter().take(names::MOST);
        Some(Way {
            index: link.index,
            hardware: link.hardware,
            own: lease.address.address,
            router: lease.router,
            names: names.copied().collect(),
            far: far.into(),
        })
    }

    /// The fields for the state about an interface and its address.
    pub fn fields(&self, medium: Medium) -> Vec<(&'static str, Value)> {
        let about = self.about(medium);
        let hardware = about.hardware.map(show_hardware);
        let hardware = hardware.map(|text| ("hardware", text.into()));
        let mut fields: Vec<_> = hardware.into_iter().collect();
        if let Some(lease) = about.lease {
            let router = lease.router.map(|router| router.to_string());
            let address = lease.address.to_string();
            fields.extend([("address", address.into()), ("router", router.into())]);
        }
        if let Some(fixed) = about.fixed {
            let mut fixed = fixed.fields();
            let why = about.obstacle.map(|obstacle| obstacle.word().into());
            fixed.extend(why.map(|why| ("why", why)));
            fields.push(("fixed", Value::Object(fixed)));
        }
        fields
    }
}

/// Keep a port for an interface as long as that exists.
fn follow(
    kernel: &mut Netlink,
    port: &mut Option<Port>,
    link: Option<Link>,
    metric: u32,
    host: Option<String>,
) -> Result<()> {
    match (port, link) {
        (port, None) => *port = None,
        (Some(port), Some(link)) if port.is_at(&link) => port.set_link(link),
        (port, Some(link)) => *port = Some(Port::new(kernel, link, metric, host)?),
    }
    Ok(())
}

/// Take care of the address while the network is there. `fixed` is the one that a person has
/// chosen for it.
fn connect(
    kernel: &mut Netlink,
    port: &mut Port,
    is_there: bool,
    fixed: Option<&Fixed>,
) -> Result<()> {
    if is_there && !port.is_connected() {
        port.connect(fixed.cloned(), Instant::now())?;
    } else if !is_there && !port.is_empty() {
        port.disconnect(kernel);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::Folder;
    use crate::fixed::example;
    use crate::trial::tests::trial;

    /// A TV without any interface. Its radio is in a network all the same.
    fn ports(folder: &Folder) -> Ports {
        let names = ["no cable", "no radio"].map(Into::into);
        let mut ports = Ports::new(names, None, &folder.0).unwrap();
        ports.look(Some(b"Home"));
        ports
    }

    /// Let a client want an address, and let the trial find this out.
    fn wants(ports: &mut Ports, client: u64, found: &[Found]) {
        let (mut slot, trial) = trial();
        found.iter().for_each(|found| slot.put(*found));
        ports.replace_candidate();
        ports.candidate = Some(Candidate {
            client,
            medium: Medium::Radio,
            place: Place::Radio(b"Home".into()),
            fixed: example(),
            trial,
        });
    }

    fn known(folder: &Folder) -> Option<Fixed> {
        let place = Place::Radio(b"Home".into());
        Addresses::open(&folder.0).get(&place).cloned()
    }

    #[test]
    fn only_an_address_that_works_is_remembered() {
        let folder = Folder::new("ports");
        let mut ports = ports(&folder);
        for (found, why) in [
            (Found::NoRouter, Failure::NoRouter),
            (Found::Taken, Failure::Taken),
        ] {
            wants(&mut ports, 1, &[found]);
            ports.work(Instant::now());
            assert_eq!(ports.answers(), [(1, Err(why))]);
        }
        wants(&mut ports, 2, &[Found::Good]);
        ports.work(Instant::now());
        assert!(ports.answers().is_empty() && known(&folder).is_none());
        wants(&mut ports, 3, &[Found::Good, Found::Free]);
        ports.work(Instant::now());
        assert_eq!(ports.answers(), [(2, Err(Failure::Replaced)), (3, Ok(()))]);
        assert_eq!(known(&folder), Some(example()));
        assert_eq!(ports.automatic(Medium::Radio, Instant::now()), Ok(()));
        assert_eq!(known(&folder), None);
    }

    #[test]
    fn an_address_belongs_to_the_network_of_its_trial() {
        let folder = Folder::new("ports-moved");
        let mut ports = ports(&folder);
        wants(&mut ports, 1, &[Found::Free]);
        ports.look(Some(b"Other"));
        ports.work(Instant::now());
        assert_eq!(ports.answers(), [(1, Err(Failure::Replaced))]);
        ports.look(None);
        for medium in [Medium::Cable, Medium::Radio] {
            ports.fix(2, medium, example());
            assert_eq!(ports.answers(), [(2, Err(Failure::NoNetwork))]);
            let outcome = ports.automatic(medium, Instant::now());
            assert_eq!(outcome, Err(Failure::NoNetwork));
        }
        assert_eq!(known(&folder), None);
        // What somebody forgets is forgotten as a whole.
        ports.look(Some(b"Home"));
        wants(&mut ports, 3, &[Found::Free]);
        ports.work(Instant::now());
        ports.forget(b"Home");
        assert_eq!(known(&folder), None);
    }

    #[test]
    fn a_fault_of_the_kernel_takes_no_network_away() {
        let folder = Folder::new("ports-fault");
        let mut ports = ports(&folder);
        let link = Link {
            index: i32::MAX as u32,
            name: "no cable".into(),
            hardware: [2; 6],
            up: true,
            carrier: true,
        };
        let port = Port::new(&mut ports.kernel, link, CABLE_METRIC, None);
        ports.cable = Some(port.unwrap());
        // The kernel refuses all questions here.
        ports.kernel = Netlink::open(libc::NETLINK_USERSOCK).unwrap();
        assert!(links(&mut ports.kernel).is_err());
        ports.look(None);
        assert!(ports.has_cable());
        // It answers again, and there is no such interface.
        ports.kernel = Netlink::open(libc::NETLINK_ROUTE).unwrap();
        ports.look(None);
        assert!(!ports.has_cable());
    }
}
