// SPDX-License-Identifier: GPL-2.0-or-later
//! The kernel's interface to a radio (nl80211): look for networks, join one, give keys.
//!
//! `Radio` does single things for a `Station` and translates what the kernel says. It
//! makes no decisions. The messages about keys go past the kernel's own network code, so
//! it has a second way for them. The driver hands each request to the chip, so one can
//! take a while.
use crate::handshake::{GroupKey, ManagementKey, Nonce};
use crate::link::Hardware;
use crate::netlink::{DUMP, Message, Netlink, Request, attribute, attributes, find, long, short};
use crate::network::{AES, Network, Proof, SIGNED, Security, TKIP, protection};
use crate::packet::{ACCESS, Packets};
use crate::station::Air;
use crate::system::random;
use std::io::{ErrorKind, Result};
use std::os::fd::{AsFd, BorrowedFd};

/// The part of the kernel that tells the numbers of all others.
const DIRECTORY: u16 = 16;
const GET_FAMILY: u8 = 3;
const FAMILY_NUMBER: u16 = 1;
const FAMILY_NAME: u16 = 2;
const GROUPS: u16 = 7;
const GROUP_NAME: u16 = 1;
const GROUP_NUMBER: u16 = 2;

/// Requests and events.
const GET_RADIO: u8 = 1;
const NEW_KEY: u8 = 11;
const GET_STATION: u8 = 17;
const SET_STATION: u8 = 18;
const GET_SCAN: u8 = 32;
const TRIGGER_SCAN: u8 = 33;
const NEW_SCAN_RESULTS: u8 = 34;
const SCAN_ABORTED: u8 = 35;
const CONNECT: u8 = 46;
const ROAM: u8 = 47;
const DISCONNECT: u8 = 48;
const SET_POWER_SAVE: u8 = 61;

/// Attributes.
const INTERFACE: u16 = 3;
const HARDWARE: u16 = 6;
const KEY_DATA: u16 = 7;
const KEY_NUMBER: u16 = 8;
const KEY_CIPHER: u16 = 9;
const KEY_PACKET: u16 = 10;
const STATION: u16 = 21;
const FREQUENCY: u16 = 38;
const ELEMENTS: u16 = 42;
const SCAN_NAMES: u16 = 45;
const FOUND: u16 = 47;
const CIPHERS: u16 = 57;
const NAME: u16 = 52;
const AUTHENTICATION: u16 = 53;
const REASON: u16 = 54;
const GUARDED: u16 = 66;
const IN_PARTS: u16 = 174;
const STATION_FLAGS: u16 = 67;
const CONTROL_PORT: u16 = 68;
const PRIVACY: u16 = 70;
const STATUS: u16 = 72;
const PAIR_CIPHERS: u16 = 73;
const GROUP_CIPHER: u16 = 74;
const WPA_VERSIONS: u16 = 75;
const KEY_METHODS: u16 = 76;
const SENT_ELEMENTS: u16 = 77;
const POWER_SAVE: u16 = 93;

/// Attributes of a network that was found, and of a connection.
const FOUND_POINT: u16 = 1;
const FOUND_FREQUENCY: u16 = 2;
const FOUND_ABILITIES: u16 = 5;
const FOUND_ELEMENTS: u16 = 6;
const FOUND_SIGNAL: u16 = 7;
const STATION_SIGNAL: u16 = 7;

/// A method of the standard as the kernel writes it.
fn method(number: u8) -> [u8; 4] {
    (0x000f_ac00 | u32::from(number)).to_ne_bytes()
}
const WPA2: u32 = 2;
/// The word for a connection that needs protected management packets.
const MUST: u32 = 1;
/// Packets may pass in both directions.
const AUTHORIZED: u32 = 1 << 1;

/// Something that the radio has noticed.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A search is over, and its results can be read.
    Found,
    /// A search has ended without results.
    NotFound,
    /// The TV is connected to an access point. `wish` is the element about protection
    /// that the radio has really sent.
    Connected {
        point: Hardware,
        wish: Option<Vec<u8>>,
    },
    /// The access point did not want the TV, for this reason.
    Refused(u16),
    /// The radio has changed to another access point of the same network by itself.
    Moved {
        point: Hardware,
        wish: Option<Vec<u8>>,
    },
    /// The connection is gone, for this reason.
    Gone(u16),
}

pub struct Radio {
    kernel: Netlink,
    events: Netlink,
    keys: Packets,
    family: u16,
    interface: u32,
    /// Whether it can check management packets. Without that, a network that insists on it
    /// counts as one that this program cannot use.
    can_guard: bool,
}

/// A group of events: its name and its number.
type Group = (Vec<u8>, u32);

/// Find the number of a part of the kernel and its groups of events.
fn directory(kernel: &mut Netlink, name: &str) -> Result<(u16, Vec<Group>)> {
    let name = [name.as_bytes(), &[0]].concat();
    let request = Request::new(DIRECTORY, 0, &[GET_FAMILY, 1, 0, 0]).with(FAMILY_NAME, &name);
    let answers = kernel.ask(request)?;
    let list = answers.first().and_then(|a| a.content.get(4..));
    let list = list.ok_or(ErrorKind::InvalidData)?;
    let number = find(list, FAMILY_NUMBER).and_then(|n| short(n, 0));
    let groups = attributes(find(list, GROUPS).unwrap_or(&[]));
    let groups = groups.filter_map(|(_, group)| {
        let name = find(group, GROUP_NAME)?.strip_suffix(&[0])?;
        Some((name.to_vec(), long(find(group, GROUP_NUMBER)?, 0)?))
    });
    Ok((number.ok_or(ErrorKind::InvalidData)?, groups.collect()))
}

impl Radio {
    /// Use the radio behind the interface with this number. `NotFound` means that the
    /// kernel has no radio at all.
    pub fn open(interface: u32) -> Result<Self> {
        let mut kernel = Netlink::open(libc::NETLINK_GENERIC)?;
        let (family, groups) = directory(&mut kernel, "nl80211")?;
        let events = Netlink::open(libc::NETLINK_GENERIC)?;
        for (name, number) in groups {
            if name == b"scan" || name == b"mlme" {
                events.join(number)?;
            }
        }
        let mut radio = Self {
            kernel,
            events,
            keys: Packets::open(interface, ACCESS)?,
            family,
            interface,
            can_guard: false,
        };
        radio.can_guard = radio.ciphers().contains(&method(SIGNED));
        Ok(radio)
    }

    /// The kinds of keys that the driver takes. Nothing depends on an answer, so an error
    /// means none. The kernel tells about the radio in parts, because all of it together can be
    /// too long for one message, and then there is only an error.
    fn ciphers(&mut self) -> Vec<[u8; 4]> {
        let request = self.request(GET_RADIO, DUMP).with(IN_PARTS, &[]);
        let answers = self.kernel.ask(request);
        let list = answers.unwrap_or_default().into_iter().find_map(|answer| {
            let list = find(answer.content.get(4..)?, CIPHERS)?;
            Some(list.as_chunks::<4>().0.to_vec())
        });
        list.unwrap_or_default()
    }

    fn request(&self, command: u8, flags: u16) -> Request {
        let request = Request::new(self.family, flags, &[command, 0, 0, 0]);
        request.with(INTERFACE, &self.interface.to_ne_bytes())
    }

    fn order(&mut self, request: Request) -> Result<()> {
        self.kernel.ask(request).map(drop)
    }

    /// Do not let the radio sleep between packets, which it does unless somebody says so.
    /// While it sleeps, the access point keeps everything for it until its next beacon,
    /// about a tenth of a second. A phone that controls the TV would feel that with each
    /// key, and a TV has no battery to save.
    pub fn stay_awake(&mut self) -> Result<()> {
        let request = self.request(SET_POWER_SAVE, 0);
        self.order(request.with(POWER_SAVE, &0u32.to_ne_bytes()))
    }

    /// Everything that has happened since the last call.
    pub fn events(&self) -> Result<Vec<Event>> {
        let events = self.events.events()?;
        Ok(events.iter().filter_map(|e| self.read(e)).collect())
    }

    /// The next message about keys, and who sent it.
    pub fn message(&self) -> Result<Option<(Vec<u8>, Hardware)>> {
        self.keys.receive()
    }

    /// The files to wait for: one for events and one for messages.
    pub fn files(&self) -> [BorrowedFd<'_>; 2] {
        [self.events.as_fd(), self.keys.as_fd()]
    }

    fn read(&self, event: &Message) -> Option<Event> {
        let (head, list) = event.content.split_at_checked(4)?;
        let interface = long(find(list, INTERFACE)?, 0)?;
        if event.kind != self.family || interface != self.interface {
            return None;
        }
        let point = || find(list, HARDWARE)?.try_into().ok();
        let number = |kind| find(list, kind).and_then(|value| short(value, 0));
        let sent = find(list, SENT_ELEMENTS).and_then(protection);
        let wish = sent.map(<[u8]>::to_vec);
        Some(match head[0] {
            NEW_SCAN_RESULTS => Event::Found,
            SCAN_ABORTED => Event::NotFound,
            CONNECT => match number(STATUS)? {
                0 => Event::Connected {
                    point: point()?,
                    wish,
                },
                status => Event::Refused(status),
            },
            ROAM => Event::Moved {
                point: point()?,
                wish,
            },
            DISCONNECT => Event::Gone(number(REASON).unwrap_or(0)),
            _ => return None,
        })
    }
}

impl Air for Radio {
    fn search(&mut self, hidden: &[&[u8]]) -> Result<()> {
        let mut names = Vec::new();
        // An empty name asks everybody.
        for (number, name) in (1..).zip([&[][..]].iter().chain(hidden)) {
            attribute(&mut names, number, name);
        }
        let request = self.request(TRIGGER_SCAN, 0).with(SCAN_NAMES, &names);
        self.order(request).map_err(|e| match e.raw_os_error() {
            Some(libc::EBUSY) => ErrorKind::ResourceBusy.into(),
            _ => e,
        })
    }

    fn networks(&mut self) -> Result<Vec<Network>> {
        let answers = self.kernel.ask(self.request(GET_SCAN, DUMP))?;
        let read = |answer: &Message| {
            let found = find(answer.content.get(4..)?, FOUND)?;
            let number = |kind| find(found, kind).and_then(|value| long(value, 0));
            let abilities = find(found, FOUND_ABILITIES).and_then(|a| short(a, 0));
            let mut network = Network::read(
                find(found, FOUND_POINT)?.try_into().ok()?,
                number(FOUND_FREQUENCY)?,
                // In hundredths of a dBm.
                number(FOUND_SIGNAL).map_or(-100, |signal| signal as i32 / 100),
                abilities.unwrap_or(0),
                find(found, FOUND_ELEMENTS).unwrap_or(&[]),
            );
            if matches!(network.security, Security::Guarded(_)) && !self.can_guard {
                network.security = Security::Other;
            }
            Some(network)
        };
        Ok(answers.iter().filter_map(read).collect())
    }

    fn connect(&mut self, network: &Network, name: &[u8]) -> Result<()> {
        let request = self.request(CONNECT, 0);
        let request = request
            .with(NAME, name)
            .with(HARDWARE, &network.point)
            .with(FREQUENCY, &network.frequency.to_ne_bytes())
            .with(AUTHENTICATION, &0u32.to_ne_bytes());
        let (group, proof) = match network.security {
            Security::Open => return self.order(request),
            Security::Passphrase { group } => (group, Proof::Sha1),
            Security::Guarded(proof) => (AES, proof),
            Security::Other => return Err(ErrorKind::Unsupported.into()),
        };
        // The TV's driver reads the wish for protected management packets from the element.
        // The kernel's own way to say it is for others.
        let must = matches!(network.security, Security::Guarded(_)).then_some(MUST.to_ne_bytes());
        let request = request
            .with(PRIVACY, &[])
            .with(CONTROL_PORT, &[])
            .with(WPA_VERSIONS, &WPA2.to_ne_bytes())
            .with(PAIR_CIPHERS, &method(AES))
            .with(GROUP_CIPHER, &method(group))
            .with(KEY_METHODS, &method(proof.number()))
            .with_some(GUARDED, must.as_ref().map(|word| &word[..]))
            .with_some(ELEMENTS, network.security.wish().as_deref());
        self.order(request)
    }

    fn disconnect(&mut self) -> Result<()> {
        match self.order(self.request(DISCONNECT, 0)) {
            // There was no network. Older kernels say so with the second number.
            Err(e) if matches!(e.raw_os_error(), Some(libc::ENOTCONN | libc::EINVAL)) => Ok(()),
            done => done,
        }
    }

    fn set_pair_key(&mut self, point: Hardware, key: &[u8; 16]) -> Result<()> {
        let request = self.request(NEW_KEY, 0);
        let request = request
            .with(HARDWARE, &point)
            .with(KEY_NUMBER, &[0])
            .with(KEY_CIPHER, &method(AES))
            .with(KEY_DATA, key);
        self.order(request)
    }

    fn set_group_key(&mut self, group: &GroupKey) -> Result<()> {
        let mut key = group.key.clone();
        let cipher = if key.len() == 32 { TKIP } else { AES };
        if let Some(signatures) = key.get_mut(16..32) {
            // The access point names the key for what it sends first. The kernel wants
            // that for what the TV sends first.
            signatures.rotate_left(8);
        }
        let request = self.request(NEW_KEY, 0);
        let request = request
            .with(KEY_NUMBER, &[group.number])
            .with(KEY_CIPHER, &method(cipher))
            .with(KEY_PACKET, &group.packet)
            .with(KEY_DATA, &key);
        self.order(request)
    }

    fn set_management_key(&mut self, key: &ManagementKey) -> Result<()> {
        let request = self.request(NEW_KEY, 0);
        let request = request
            .with(KEY_NUMBER, &[key.number])
            .with(KEY_CIPHER, &method(SIGNED))
            .with(KEY_PACKET, &key.packet)
            .with(KEY_DATA, &key.key);
        self.order(request)
    }

    /// Some drivers do this by themselves and refuse the request, which means nothing.
    fn authorize(&mut self, point: Hardware) {
        let flags = [AUTHORIZED.to_ne_bytes(), AUTHORIZED.to_ne_bytes()].concat();
        let request = self.request(SET_STATION, 0);
        let request = request.with(HARDWARE, &point).with(STATION_FLAGS, &flags);
        let _ = self.order(request);
    }

    fn signal(&mut self, point: Hardware) -> Option<i32> {
        let request = self.request(GET_STATION, 0).with(HARDWARE, &point);
        let answers = self.kernel.ask(request).ok()?;
        let station = find(answers.first()?.content.get(4..)?, STATION)?;
        find(station, STATION_SIGNAL)?
            .first()
            .map(|s| i32::from(*s as i8))
    }

    fn send(&mut self, to: Hardware, message: &[u8]) -> Result<()> {
        self.keys.send(to, message)
    }

    fn random(&mut self) -> Result<Nonce> {
        random()
    }
}
