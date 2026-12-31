// SPDX-License-Identifier: GPL-2.0-or-later
//! The program at work: it waits for phones, for the time and for its end.
//!
//! Everything happens in one thread, one thing after the other. So the keys of a phone
//! stay in their order, and no two phones change something at the same time.
//!
//! The whole home network can reach the program. So it gives up root before it hears
//! anything, and works as a user of its own.
//!
//! The base reaches it over a socket, for its pages in the menu. Those can let phones and
//! assistants in, so that socket is for root alone.
use crate::announce::{self, Announcement};
use crate::api::Interface;
use crate::chance::stir;
use crate::device::{self, Device};
use crate::identity::prepare;
use crate::pairing::Pairing;
use crate::phones::Phones;
use crate::program::{Failure, Neighbor, Program};
use crate::server::Server;
use crate::store::Folder;
use crate::system::{become_user, end_signal, is_root, wait};
use lumo_line::server::{GROUP, Server as Control};
use ring::rand::{SecureRandom, SystemRandom};
use std::io::{Error, Result};
use std::net::{Ipv4Addr, SocketAddr};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const LONGEST_WAIT: Duration = Duration::from_secs(3600);
/// The program's own number as a user, after its port. Nothing else on the TV has it.
const USER: u32 = 7345;

pub struct Options {
    /// For the certificate and the paired phones.
    pub settings: PathBuf,
    /// The folder for the program's own socket.
    pub run: PathBuf,
    /// The folder with the socket of the base.
    pub base: PathBuf,
    /// The folder with the socket of `lumo-net`.
    pub net: PathBuf,
    /// The TV announces the first one. No ports means Bluetooth only.
    pub ports: Vec<u16>,
    /// Where phones find the program: at all addresses of the TV, or only at this one.
    pub address: Ipv4Addr,
    /// The file with the serial number, see `device`.
    pub record: PathBuf,
}

/// Network can still be ending when Base switches the transport.
/// No request from this mode may reach it, even in that interval.
struct Offline;

impl Program for Offline {
    fn ask(
        &mut self,
        _: &serde_json::Value,
    ) -> std::result::Result<Vec<serde_json::Value>, Failure> {
        Err(Failure::Silent)
    }

    fn tell(&mut self, _: &serde_json::Value) -> std::result::Result<(), Failure> {
        Err(Failure::Silent)
    }
}

/// Answer phones until somebody asks the program to end.
pub fn run(options: Options) -> Result<()> {
    let end = end_signal()?;
    stir()?;
    let mut folder = Folder::open(&options.settings)?;
    let serial = device::serial(&options.record);
    std::fs::create_dir_all(&options.run)?;
    let mut control = Control::private(&options.run)?;
    // The control directory belongs to Base's user. Create the second,
    // private listener here, before giving up that user's privileges.
    let door = crate::bluetooth::Door::bind(&options.run);
    let radio = if options.ports.is_empty() {
        Some(door?)
    } else {
        door.ok()
    };
    if is_root() {
        folder.give_to(USER)?;
        folder = folder.enter()?;
        become_user(USER, GROUP)?;
    }
    let identity = prepare(&folder, note)?;
    let device = Device::new(serial, identity.certificate(), note);
    let address = |port: &u16| SocketAddr::from((options.address, *port));
    let addresses: Vec<_> = options.ports.iter().map(address).collect();
    let config = identity.config()?;
    let mut radio = radio.map(|door| door.serve(config.clone()));
    let mut server = Server::open(config, &addresses)?;
    for port in server.taken() {
        note(&format!(
            "another program has port {port}, so phones only find the first one"
        ));
    }
    let mut announcement = if let Some(&port) = options.ports.first() {
        let mut chance = [0; 4];
        let done = SystemRandom::new().fill(&mut chance);
        done.map_err(|_| Error::other("no random numbers"))?;
        let own = announce::Options {
            net: options.net.clone(),
            host: device::host(identity.certificate()),
            port,
            own_port: announce::PORT,
        };
        let chance = u32::from_ne_bytes(chance);
        Some(Announcement::new(own, chance, Instant::now()))
    } else {
        None
    };
    let mut interface = Interface {
        base: Box::new(Neighbor(options.base)),
        net: if announcement.is_some() {
            Box::new(Neighbor(options.net))
        } else {
            Box::new(Offline)
        },
        choice: None,
        later: Default::default(),
        phones: Phones::open(folder, note),
        pairing: Pairing::default(),
        #[cfg(feature = "bluetooth-setup")]
        setup: crate::setup::Setup::new(identity.certificate()),
        pace: Default::default(),
        pointers: Default::default(),
        keyboards: Default::default(),
        library: Default::default(),
        device,
    };
    loop {
        let next = [
            server.deadline(),
            radio.as_ref().and_then(crate::bluetooth::Remote::deadline),
            interface.deadline(),
            announcement.as_ref().and_then(Announcement::deadline),
        ];
        let next = next.into_iter().flatten().min();
        let time = next.map(|next| next.saturating_duration_since(Instant::now()));
        let mut files = vec![(end.as_fd(), false)];
        if let Some(announcement) = &announcement {
            files.extend(announcement.files().map(|file| (file, false)));
        }
        files.extend(control.files().map(|file| (file, false)));
        files.extend(server.files());
        if let Some(radio) = &radio {
            files.extend(radio.files());
        }
        let ready = wait(&files, time.unwrap_or(LONGEST_WAIT))?;
        if ready[0] {
            interface.end();
            if let Some(announcement) = &mut announcement {
                announcement.end();
            }
            return Ok(());
        }
        let now = Instant::now();
        interface.go_on(now);
        for (client, line) in control.news().lines {
            let answer = interface.page(&line);
            answer.iter().for_each(|line| control.say(client, line));
            // One of them can have the secret of a code.
            #[cfg(feature = "bluetooth-setup")]
            answer.into_iter().for_each(|mut line| {
                lumo_line::erase::erase_text(&mut line);
            });
        }
        server.go_on(now, |request, pending| {
            interface.deliver(request, now, pending)
        });
        if let Some(radio) = &mut radio {
            radio.follow(now, &mut interface);
        }
        if let Some(announcement) = &mut announcement {
            announcement.go_on(now, || interface.name());
        }
    }
}

/// Tell the owner something, in the log of the TV.
fn note(text: &str) {
    eprintln!("{text}");
}
