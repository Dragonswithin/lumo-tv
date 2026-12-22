// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo's phone service with several paired clients and one optional part.
//!
//! The virtual phone lab (src/main.rs) covers the first setup with one owner.
//! This lab starts after that setup. It asks what happens when more clients are
//! paired and one of them belongs to an extra (home/src/extra.rs).
//! home/assistant/lab.py drives it with Home Assistant's own library.
//!
//! `Service::run` holds the rules. Anyone in the home network may read what the
//! TV is, including the serial number: Lumo Remote finds the TV with it after
//! its address has changed, before it sends its key. Everything else needs a
//! permission. A client that belongs to an installed extra goes through that
//! extra. While the extra is off, its client is declined and cannot pair.
//!
//! The owner turns the extra off or removes it on its page in Home, with the
//! keys of a paired phone. `Service::settle` carries that out and then reports
//! what is installed, so the page always shows the result and not the wish.
//!
//! The harness hands over a listening loopback socket as standard input and one
//! end of an anonymous socket pair as standard output. This program opens no
//! address itself. The pair stands for someone in front of the TV: `Owner`
//! lists the commands, one JSON line each. Every reply shows what the TV really
//! does, so a check never has to trust what a client was told.
//!
//! Permissions and the owner's choice live in memory only. Inputs, screens and
//! audio are the synthetic ones of home/fixture.rs. One connection is served at
//! a time.
//!
//! Usage: `lumo-home-network-lab EXTRA SERIAL FIRMWARE`. EXTRA is the folder of
//! the optional part. It may be missing, or come and go.
#![forbid(unsafe_code)]

#[allow(dead_code)]
#[path = "../../../fixture.rs"]
mod fixture;
#[path = "../../../../m60/init/handset.rs"]
mod handset;
#[allow(dead_code)]
#[path = "../../../../m60/init/https.rs"]
mod https;
#[path = "../../../../m60/init/pin.rs"]
mod pin;

mod tv {
    pub use lumo_home::setup::Link;
}

use fixture::{Exchange, Fixture};
use handset::{Grant, Pairing};
use lumo_home::{
    extra::{Extra, page::Change},
    remote,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, ErrorKind, Write},
    net::TcpListener,
    os::{fd::AsFd, unix::net::UnixStream},
    path::PathBuf,
    time::{Duration, Instant},
};
use tv::Link;

type Result<T> = std::result::Result<T, &'static str>;

const DEVICE: &str = "/state/device/deviceinfo";
const CLIENTS: usize = 8;
/// No permission, or one that was removed. The client has to pair again.
const PAIR: &str = "REQUIRES_PAIRING";
/// Not now. The client can try again later with the same permission.
const BUSY: &str = "BUSY";

/// What someone in front of the TV can do without a phone.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Owner {
    Look,
    /// Remove one client. The page for this is not built yet.
    Forget {
        client: String,
    },
}

struct Client {
    id: String,
    grant: Grant,
}

/// The base system as a paired client sees it.
struct Television {
    lab: Fixture,
    /// Keys that Home left to the platform, since the owner last looked.
    keys: Vec<Value>,
}

struct Service {
    tv: Television,
    clients: Vec<Client>,
    flow: Pairing,
    extra: Extra,
    /// The folder of the extra.
    folder: PathBuf,
    /// The reply to anyone who asks what this TV is.
    known: Value,
}

fn refused(reason: &str) -> Value {
    json!({"STATUS":{"RESULT":reason}})
}

/// The HTTP status of a refusal, like home/src/fastcgi.rs. Home Assistant
/// takes a refused update with status 200 for a TV that is off.
fn status(reason: &str) -> &'static str {
    match reason {
        PAIR => "403 Forbidden",
        BUSY => "503 Service Unavailable",
        _ => "200 OK",
    }
}

impl Television {
    /// The display confirms at once. The phone lab tests late receipts.
    fn show(&mut self) {
        if let Some((revision, _)) = self.lab.take_frame() {
            assert!(self.lab.presented(revision));
        }
    }

    fn request(&mut self, method: &str, path: &str, body: &Value) -> Value {
        let (owner, reply) = self.lab.exchange(Exchange {
            method: method.into(),
            path: path.into(),
            body: body.clone(),
        });
        self.show();
        if owner != "platform" {
            return reply;
        }
        if method == "PUT" && path == remote::KEYS {
            self.keys.push(body["KEYLIST"].clone());
            return reply;
        }
        // The stock word for a path that this TV does not have. A client can
        // then use another one instead of taking the reply for a state.
        let mut missing = refused("URI_NOT_FOUND");
        missing["URI"] = path.into();
        missing
    }

    fn input(&mut self) -> Value {
        let list = self.request("GET", remote::INPUTS, &Value::Null);
        let rows = list["ITEMS"][0]["VALUE"].as_array().cloned();
        rows.unwrap_or_default()
            .into_iter()
            .find(|row| row["SELECTED"] == true)
            .map_or(Value::Null, |row| row["CNAME"].clone())
    }
}

impl Service {
    fn deadline(&self) -> Option<Instant> {
        let screen = self.tv.lab.home.deadline();
        [self.flow.expires(), screen].into_iter().flatten().min()
    }

    fn run(&mut self, q: https::Request, now: Instant) -> Result<Value> {
        self.flow.expire(Some(q.link), now);
        let id = q.body["DEVICE_ID"].as_str().unwrap_or_default();
        match (q.method.as_str(), q.path.as_str()) {
            ("GET", DEVICE) => return Ok(self.known.clone()),
            ("PUT", "/pairing/start") => {
                if self.extra.serves(id) && !self.extra.available(now) {
                    return Err(BUSY);
                }
                return self.flow.start(q.link, &q.body, now);
            }
            ("PUT", "/pairing/cancel") => return self.flow.cancel(q.link, &q.body),
            ("PUT", "/pairing/pair") => {
                let others = self.clients.iter().filter(|client| client.id != id);
                if others.count() >= CLIENTS {
                    return Err("BLOCKED");
                }
                let (grant, reply) = self.flow.pair(q.link, &q.body, now)?;
                // A client that pairs again gives up its earlier permission.
                self.clients.retain(|client| client.id != id);
                let id = id.into();
                self.clients.push(Client { id, grant });
                return Ok(reply);
            }
            _ => {}
        }
        let client = self.clients.iter().find(|client| {
            let token = q.auth.as_deref();
            token.is_some_and(|token| client.grant.accepts(q.link, token))
        });
        let tv = &mut self.tv;
        if !self.extra.serves(&client.ok_or(PAIR)?.id) {
            return Ok(tv.request(&q.method, &q.path, &q.body));
        }
        let reply = self
            .extra
            .answer(now, &q.method, &q.path, &q.body, |question| {
                let text = |name| question[name].as_str().unwrap_or_default();
                tv.request(text("method"), text("path"), &question["body"])
            });
        // Still paired. It works again as soon as the owner turns the extra on.
        reply.ok_or(BUSY)
    }

    fn reply(&mut self, q: https::Request) -> https::Reply {
        match self.run(q, Instant::now()) {
            Ok(mut reply) => {
                if reply.get("STATUS").is_none() {
                    reply["STATUS"] = json!({"RESULT":"SUCCESS"});
                }
                reply.into()
            }
            Err(reason) => https::Reply {
                status: status(reason),
                body: refused(reason),
            },
        }
    }

    /// Carry out what the owner has chosen on the page for extras, then report
    /// what is installed now. This runs after a request has been answered: it
    /// may have been the extra's own client that pressed the key.
    fn settle(&mut self) {
        match self.tv.lab.take_change() {
            Some((_, Change::Remove)) => {
                // First the permission, so it is gone even if deleting fails.
                // The report says whether the folder is still there.
                self.clients.retain(|known| !self.extra.serves(&known.id));
                self.extra.turn(false);
                let _ = fs::remove_dir_all(&self.folder);
            }
            Some((_, change)) => self.extra.turn(change == Change::On),
            None => {}
        }
        let installed = self.extra.row(Instant::now());
        self.tv.lab.report(installed.into_iter().collect());
        self.tv.show();
    }

    fn owner(&mut self, command: Owner) -> Value {
        if let Owner::Forget { client } = command {
            self.clients.retain(|known| known.id != client);
        }
        let clients: Vec<_> = self.clients.iter().map(|client| &client.id).collect();
        let screen = self.tv.lab.home.screen();
        json!({
            "pin": self.flow.pin(), "clients": clients, "input": self.tv.input(),
            "page": screen.page, "notice": screen.notice,
            "extras": self.tv.lab.home.extras(), "process": self.extra.process(),
            "keys": std::mem::take(&mut self.tv.keys)
        })
    }
}

fn main() -> io::Result<()> {
    let mut arguments = std::env::args().skip(1);
    let (Some(folder), Some(serial), Some(firmware), None) = (
        arguments.next(),
        arguments.next(),
        arguments.next(),
        arguments.next(),
    ) else {
        return Err(ErrorKind::InvalidInput.into());
    };
    let folder = PathBuf::from(folder);
    let listener = TcpListener::from(io::stdin().as_fd().try_clone_to_owned()?);
    let mut monitor = UnixStream::from(io::stdout().as_fd().try_clone_to_owned()?);
    if !listener.local_addr()?.ip().is_loopback() || !monitor.peer_addr()?.is_unnamed() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut commands = BufReader::new(monitor.try_clone()?);
    let pair = rcgen::generate_simple_self_signed(vec!["lumo.local".into()]);
    let pair = pair.map_err(io::Error::other)?;
    let tls = https::identity(pair.cert.der(), &pair.signing_key.serialize_der());
    let tls = tls.map_err(io::Error::other)?;
    let mut service = Service {
        tv: Television {
            lab: Fixture::new(),
            keys: Vec::new(),
        },
        clients: Vec::new(),
        flow: Pairing::default(),
        extra: Extra::new(folder.clone(), true),
        folder,
        known: json!({"ITEMS":[{"VALUE":{"NAME":"Lumo TV","MODEL_NAME":"M60-D1",
            "SETTINGS_ROOT":"tv_settings",
            "SYSTEM_INFO":{"SERIAL_NUMBER":serial,"VERSION":firmware}}}]}),
    };
    let limit = Some(Duration::from_secs(5));
    loop {
        service.settle();
        // The owner comes first if a client asks at the same moment.
        let ready = lumo_wait::readable([monitor.as_fd(), listener.as_fd()], service.deadline())?;
        let now = Instant::now();
        service.tv.lab.home.expire(now);
        service.flow.expire(Some(Link::Wifi), now);
        match ready {
            Some(0) => {
                let mut line = String::new();
                if commands.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                let seen = service.owner(serde_json::from_str(&line)?);
                writeln!(monitor, "{seen}")?;
            }
            Some(_) => {
                let (stream, _) = listener.accept()?;
                stream.set_read_timeout(limit)?;
                stream.set_write_timeout(limit)?;
                // A client that hangs up must not end the service.
                let _ = https::handle(stream, Link::Wifi, tls.clone(), &mut |request| {
                    service.reply(request)
                });
            }
            None => {}
        }
    }
}
