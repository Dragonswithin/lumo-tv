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

mod tv {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Link {
        Bluetooth,
        Wifi,
    }
}

use fixture::{Exchange, Fixture};
use handset::{Grant, Pairing};
use https::Request;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};
use tv::Link;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, &'static str>;

struct Service {
    transport: Link,
    flow: Pairing,
    owner: Option<Grant>,
    lab: Fixture,
}

impl Service {
    fn run(&mut self, q: Request, now: Instant) -> Result<Value> {
        if q.link != self.transport {
            return Err("PAIRING_DENIED");
        }
        self.flow.expire(Some(q.link), now);
        let pair = q.path.starts_with("/pairing/");
        // One phone per run. Finishing the flow closes the enrollment window.
        if pair && self.owner.is_some() {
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
            return Err("INVALID_AUTH");
        }
        let (owner, response) = self.lab.exchange(Exchange {
            method: q.method,
            path: q.path,
            body: q.body,
        });
        if owner == "platform" {
            return Err("NOT_SUPPORTED");
        }
        Ok(response)
    }

    fn reply(&mut self, request: Request) -> Value {
        match self.run(request, Instant::now()) {
            Ok(mut response) => {
                if response.get("STATUS").is_none() {
                    response["STATUS"] = json!({"RESULT":"SUCCESS"});
                }
                response
            }
            Err(error) => json!({"STATUS":{"RESULT":error}}),
        }
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let transport = match (args.next().as_deref(), args.next()) {
        (Some("--virtual-bluetooth"), None) => Link::Bluetooth,
        (Some("--virtual-wifi"), None) => Link::Wifi,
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
    let id = rcgen::generate_simple_self_signed(vec!["lumo.local".into()])
        .map_err(|_| io::ErrorKind::InvalidData)?;
    let secret = Zeroizing::new(id.signing_key.serialize_der());
    let tls = https::identity(id.cert.der(), &secret).map_err(io::Error::other)?;
    drop(secret);
    drop(id);
    let mut service = Service {
        transport,
        flow: Pairing::default(),
        owner: None,
        lab: Fixture::new(),
    };
    for stream in listener.incoming() {
        let stream = stream?;
        stream.set_read_timeout(limit)?;
        stream.set_write_timeout(limit)?;
        https::handle(stream, transport, tls.clone(), &mut |request| {
            service.reply(request)
        })?;
        // Only the private test display can see the freshly generated digits.
        // No pairing material is ever written to a log or to the filesystem.
        writeln!(
            monitor,
            "{}",
            json!({
                "pin":service.flow.pin(), "paired":service.owner.is_some(),
                "screen":service.lab.home.screen()
            })
        )?;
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
