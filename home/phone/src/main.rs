// SPDX-License-Identifier: GPL-2.0-or-later
//! A virtual handset lab. No radio, device files or TCP listener.
//! The harness supplies a local socket for one TLS stream per channel
//! and an anonymous, separate monitor for test assertions.
#![forbid(unsafe_code)]

#[path = "../../fixture.rs"]
mod fixture;
#[path = "../../../m60/init/handset.rs"]
mod handset;
#[allow(dead_code)]
#[path = "../../../m60/init/https.rs"]
mod https;
#[path = "../../../m60/init/pin.rs"]
mod pin;
mod saved;

mod tv {
    pub use lumo_home::setup::Link;
}

use fixture::{Exchange, Fixture};
use handset::{Grant, Pairing};
use https::{Reply, Request};
use lumo_home::inputs::Sources;
use lumo_home::render::setup_frame;
use lumo_home::setup::{Button, Setup};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};
use tv::Link;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, &'static str>;

/// No permission, or one that the owner has removed. The phone has to pair again.
const PAIR: &str = "REQUIRES_PAIRING";

struct Service {
    transport: Link,
    setup: Setup,
    flow: Pairing,
    owner: Option<Grant>,
    store: Option<saved::Store>,
    lab: Fixture,
}

impl Service {
    fn deadline(&self) -> Option<Instant> {
        [self.flow.expires(), self.lab.home.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Frame bytes and their receipts never travel over the phone API.
    fn present(&mut self, display: &mut UnixStream) -> io::Result<()> {
        if let Some((revision, pixels)) = self.lab.take_frame() {
            writeln!(
                display,
                "{}",
                json!({"pending":self.lab.home.screen(),"bytes":pixels.len()})
            )?;
            display.write_all(&pixels)?;
            let mut reply = [0; 8];
            display.read_exact(&mut reply)?;
            let shown = u64::from_be_bytes(reply);
            if self.lab.presented(shown) && shown != revision {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(())
    }

    fn press(&mut self, button: Button) -> io::Result<()> {
        if !self.setup.press(button) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.flow.expire(self.setup.selected(), Instant::now());
        Ok(())
    }

    /// A separate private stream carries complete pixels and receives
    /// simulated rear buttons. No HTTP request can choose the transport.
    fn select(&mut self, display: &mut UnixStream) -> io::Result<()> {
        loop {
            let frame = setup_frame(self.setup, None).ok_or(io::ErrorKind::InvalidData)?;
            writeln!(
                display,
                "{}",
                json!({"setup":self.setup,"bytes":frame.len()})
            )?;
            display.write_all(&frame)?;
            let mut button = [0];
            display.read_exact(&mut button)?;
            if !self.setup.presented(self.setup.revision()) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            match button {
                [b'u'] => self.press(Button::VolumeUp)?,
                [b'd'] => self.press(Button::VolumeDown)?,
                [b'i'] => self.press(Button::Input)?,
                [b'+'] if self.setup.selected() == Some(self.transport) => return Ok(()),
                _ => return Err(io::ErrorKind::InvalidInput.into()),
            }
        }
    }

    fn run(&mut self, q: Request, now: Instant) -> Result<Value> {
        if q.link != self.transport {
            return Err("PAIRING_DENIED");
        }
        self.flow.expire(self.setup.selected(), now);
        let pair = q.path.starts_with("/pairing/");
        // One owner at a time. Finishing the flow closes the enrollment window.
        if pair && (self.owner.is_some() || self.setup.selected() != Some(q.link)) {
            return Err("PAIRING_DENIED");
        }
        match (q.method.as_str(), q.path.as_str()) {
            ("GET", "/state/device/deviceinfo") => {
                return Ok(json!({"ITEMS":[{"VALUE":{"NAME":"Lumo TV",
                    "MODEL_NAME":"M60-D1","SETTINGS_ROOT":"tv_settings"}}]}));
            }
            ("PUT", "/pairing/start") => return self.flow.start(q.link, &q.body, now),
            ("PUT", "/pairing/cancel") => return self.flow.cancel(q.link, &q.body),
            ("PUT", "/pairing/pair") => {
                let (grant, response) = self.flow.pair(q.link, &q.body, now)?;
                let mut complete = self.setup;
                if !complete.finish(q.link) {
                    return Err("PAIRING_DENIED");
                }
                if let Some(store) = &mut self.store {
                    store.save(Some(grant)).map_err(|_| "PAIRING_DENIED")?;
                }
                self.setup = complete;
                self.owner = Some(grant);
                return Ok(response);
            }
            _ => {}
        }
        if !self
            .owner
            .as_ref()
            .zip(q.auth.as_deref())
            .is_some_and(|(grant, value)| grant.accepts(q.link, value))
        {
            return Err(PAIR);
        }
        let (_, response) = self.lab.exchange(Exchange {
            method: q.method,
            path: q.path,
            body: q.body,
        });
        Ok(response)
    }

    fn reply(&mut self, request: Request) -> Reply {
        match self.run(request, Instant::now()) {
            Ok(mut response) => {
                if response.get("STATUS").is_none() {
                    response["STATUS"] = json!({"RESULT":"SUCCESS"});
                }
                response.into()
            }
            Err(error) => Reply {
                status: if error == PAIR {
                    "403 Forbidden"
                } else {
                    "200 OK"
                },
                body: json!({"STATUS":{"RESULT":error}}),
            },
        }
    }

    /// A local administrative event on the lab monitor only. The phone
    /// cannot request revocation or a new enrollment window over HTTPS.
    fn remove_owner(&mut self) -> io::Result<()> {
        self.owner.take().ok_or(io::ErrorKind::InvalidInput)?;
        if let Some(store) = &mut self.store {
            store.save(None)?;
        }
        self.flow = Pairing::default();
        self.lab.release_control();
        self.setup = Setup::default();
        Ok(())
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let transport = match args.next().as_deref() {
        Some("--virtual-bluetooth") => Link::Bluetooth,
        Some("--virtual-wifi") => Link::Wifi,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let restart = match (args.next().as_deref(), args.next()) {
        (Some("--restart-lab"), None) => true,
        (None, None) => false,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let listener = UnixListener::from(io::stdin().as_fd().try_clone_to_owned()?);
    let mut monitor = UnixStream::from(io::stdout().as_fd().try_clone_to_owned()?);
    if !listener
        .local_addr()?
        .as_pathname()
        .is_some_and(|p| p.ends_with("virtual-phone.sock"))
        || !monitor.local_addr()?.is_unnamed()
        || !monitor.peer_addr()?.is_unnamed()
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let limit = Some(Duration::from_secs(5));
    monitor.set_read_timeout(limit)?;
    monitor.set_write_timeout(limit)?;
    let (store, owner, tls, lab) = if restart {
        let address = listener.local_addr()?;
        let path = address.as_pathname().ok_or(io::ErrorKind::InvalidInput)?;
        let (store, owner, tls) = saved::Store::start(path, transport, &mut monitor)?;
        let generation = store.generation();
        let sources = Sources::for_start(generation).ok_or(io::ErrorKind::InvalidData)?;
        monitor.write_all(&generation.to_be_bytes())?;
        monitor.write_all(&[u8::from(owner.is_some())])?;
        (Some(store), owner, tls, Fixture::with_sources(sources))
    } else {
        (None, None, saved::Identity::fresh()?.tls()?, Fixture::new())
    };
    let mut service = Service {
        transport,
        setup: owner.map_or_else(Setup::default, |grant| Setup::paired(grant.link)),
        flow: Pairing::default(),
        owner,
        store,
        lab,
    };
    if service.owner.is_none() {
        service.select(&mut monitor)?;
    }
    loop {
        // Owner removal and setup buttons take priority over a simultaneous
        // phone request. An unconfirmed local launch has its own deadline.
        let event = lumo_wait::readable([monitor.as_fd(), listener.as_fd()], service.deadline())?;
        service.lab.home.expire(Instant::now());
        let previous = service
            .flow
            .pin()
            .map(|code| Zeroizing::new(code.to_owned()));
        match event {
            None => service
                .flow
                .expire(service.setup.selected(), Instant::now()),
            Some(0) => {
                let mut key = [0];
                monitor.read_exact(&mut key)?;
                if &key == b"r" {
                    service.remove_owner()?;
                    service.select(&mut monitor)?;
                    continue;
                }
                let button = match key {
                    [b'u'] => Button::VolumeUp,
                    [b'd'] => Button::VolumeDown,
                    _ => return Err(io::ErrorKind::InvalidInput.into()),
                };
                if service.owner.is_none() {
                    service.press(button)?;
                    service.select(&mut monitor)?;
                }
                continue;
            }
            Some(1) => {
                let (stream, _) = listener.accept()?;
                stream.set_read_timeout(limit)?;
                stream.set_write_timeout(limit)?;
                https::handle(stream, transport, tls.clone(), &mut |request| {
                    service.reply(request)
                })?;
            }
            _ => unreachable!(),
        }
        service.present(&mut monitor)?;
        let digits = service.flow.pin();
        let frame = if previous.as_ref().map(|s| s.as_str()) != digits && service.owner.is_none() {
            Zeroizing::new(setup_frame(service.setup, digits).ok_or(io::ErrorKind::InvalidData)?)
        } else {
            Zeroizing::new(Vec::new())
        };
        // Only the private test display can see the freshly generated digits.
        // Never save or print pairing codes or phone tokens.
        writeln!(
            monitor,
            "{}",
            json!({
                "pin":digits, "paired":service.owner.is_some(),
                "setup":service.setup, "bytes":frame.len(),
                "screen":service.lab.home.screen()
            })
        )?;
        monitor.write_all(&frame)?;
        drop(frame);
        let mut next = [0];
        monitor.read_exact(&mut next)?;
        match next {
            [b'+'] => continue,
            [b'.'] => break,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
    }
    Ok(())
}
