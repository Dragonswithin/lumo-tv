// SPDX-License-Identifier: GPL-2.0-or-later
//! One selected origin. No implicit proxy, cross-origin request or redirect.
use super::{bad, remaining};
use std::io::{Error, ErrorKind, Result};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{
    OnceLock,
    mpsc::{SyncSender, sync_channel},
};
use std::time::Instant;

#[derive(Clone)]
pub(crate) struct Origin {
    pub host: String,
    pub authority: String,
    pub tls: bool,
    port: u16,
    prefix: String,
}

fn valid_host(host: &str) -> bool {
    let edge = |b: u8| b.is_ascii_alphanumeric();
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && edge(label.as_bytes()[0])
                && edge(label.as_bytes()[label.len() - 1])
                && label.bytes().all(|b| edge(b) || b == b'-')
        })
}

/// A text as a value in the query of a path.
pub(crate) fn quote(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// Where another server is if it runs on the same computer as this one. A server behind a name with
/// HTTPS says nothing about its neighbors.
pub(crate) fn neighbor(address: &str, port: u16) -> Option<String> {
    let origin = Origin::read(address, port).ok().filter(|o| !o.tls)?;
    let host = match origin.host.contains(':') {
        true => format!("[{}]", origin.host),
        false => origin.host,
    };
    Some(format!("{host}:{port}"))
}

impl Origin {
    /// `usual` is the port of a local server without one in its address.
    pub(crate) fn read(address: &str, usual: u16) -> Result<Self> {
        let address = address.trim();
        if address.len() > 512 {
            return Err(bad());
        }
        // The on-screen keyboard starts with a capital. URL schemes
        // are case-insensitive, but a reverse proxy's path is not.
        let scheme = |prefix: &str| {
            let (scheme, rest) = address.split_at_checked(prefix.len())?;
            scheme.eq_ignore_ascii_case(prefix).then_some(rest)
        };
        let (tls, rest, default) = if let Some(rest) = scheme("https://") {
            (true, rest, 443)
        } else if let Some(rest) = scheme("http://") {
            (false, rest, 80)
        } else {
            (false, address, usual)
        };
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let prefix = path.trim_end_matches('/');
        if !prefix.is_empty()
            && !prefix.split('/').all(|part| {
                !matches!(part, "" | "." | "..")
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
            })
        {
            return Err(bad());
        }
        let (name, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (ip, after) = v6.split_once(']').ok_or_else(bad)?;
            if !matches!(ip.parse(), Ok(IpAddr::V6(_))) {
                return Err(bad());
            }
            let port = if after.is_empty() {
                None
            } else {
                Some(after.strip_prefix(':').ok_or_else(bad)?)
            };
            (ip, port)
        } else {
            let (name, port) = authority
                .split_once(':')
                .map_or((authority, None), |(h, p)| (h, Some(p)));
            if !valid_host(name) {
                return Err(bad());
            }
            (name, port)
        };
        let port = match port {
            Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => {
                p.parse::<u16>().ok().filter(|p| *p != 0).ok_or_else(bad)?
            }
            Some(_) => return Err(bad()),
            None => default,
        };
        let host = name.to_ascii_lowercase();
        let authority = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let prefix = if prefix.is_empty() {
            String::new()
        } else {
            format!("/{prefix}")
        };
        let origin = Self {
            host,
            authority,
            tls,
            port,
            prefix,
        };
        if let Ok(ip) = origin.host.parse()
            && !origin.allowed(ip)
        {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(origin)
    }

    fn allowed(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        if ip.is_unspecified() || ip.is_multicast() {
            return false;
        }
        let local = match ip {
            IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
            IpAddr::V6(v6) => v6.is_unique_local() || v6.is_loopback(),
        };
        self.tls || local
    }

    pub(crate) fn address(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}{}", self.authority, self.prefix)
    }

    /// A discovery reply may name a host behind a proxy or container.
    /// Only the packet's sender can be offered in the address editor.
    pub(crate) fn at_sender(&self, sender: std::net::Ipv4Addr) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{sender}:{}{}", self.port, self.prefix)
    }

    pub(super) fn path(&self, path: &str) -> Result<String> {
        let plain = path.split('?').next().unwrap_or_default();
        if !path.starts_with('/')
            || plain.contains("//")
            || path.len() > 8192
            || !path
                .bytes()
                .all(|b| b.is_ascii_graphic() && !b"#\\".contains(&b))
            || plain
                .split('/')
                .any(|p| matches!(p, "." | "..") || p.contains('%'))
        {
            return Err(bad());
        }
        // Some installations include the base path in delivery URLs.
        if plain
            .strip_prefix(&self.prefix)
            .is_some_and(|rest| rest.starts_with('/'))
        {
            Ok(path.to_owned())
        } else {
            Ok(format!("{}{path}", self.prefix))
        }
    }

    pub(super) fn connect(&self, until: Instant) -> Result<TcpStream> {
        let addresses = match self.host.parse::<IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, self.port)],
            Err(_) => resolve(self.host.clone(), self.port, until)?,
        };
        let mut last = Error::from(ErrorKind::AddrNotAvailable);
        let mut usable = addresses
            .into_iter()
            .filter(|a| self.allowed(a.ip()))
            .peekable();
        while let Some(addr) = usable.next() {
            let mut wait = remaining(until)?;
            if usable.peek().is_some() {
                wait = wait.min(std::time::Duration::from_secs(2));
            }
            match TcpStream::connect_timeout(&addr, wait) {
                Ok(stream) => return Ok(stream),
                Err(error) => last = error,
            }
        }
        Err(last)
    }
}

// A blocked system resolver cannot hold up the visit or accumulate
// unbounded threads when somebody tries again.
struct Lookup(String, u16, Instant, SyncSender<Result<Vec<SocketAddr>>>);

// Whole-library assistant reads can still start one query per source
// alongside a cover request before the resolver has even been scheduled.
fn lookups() -> (SyncSender<Lookup>, std::sync::mpsc::Receiver<Lookup>) {
    sync_channel(crate::library::Source::ALL.len() + 1)
}

fn answer(lookup: Lookup, addresses: impl FnOnce(&str, u16) -> Result<Vec<SocketAddr>>) {
    let Lookup(name, port, until, reply) = lookup;
    if Instant::now() < until {
        let _ = reply.send(addresses(&name, port));
    }
}
fn resolve(name: String, port: u16, until: Instant) -> Result<Vec<SocketAddr>> {
    static NAMES: OnceLock<Option<SyncSender<Lookup>>> = OnceLock::new();
    let names = NAMES
        .get_or_init(|| {
            let (tx, rx) = lookups();
            std::thread::Builder::new()
                .name("player-dns".into())
                .spawn(move || {
                    while let Ok(lookup) = rx.recv() {
                        answer(lookup, |host, port| {
                            (host, port)
                                .to_socket_addrs()
                                .map(|addrs| addrs.take(8).collect())
                        });
                    }
                })
                .ok()
                .map(|_| tx)
        })
        .as_ref()
        .ok_or(ErrorKind::NotConnected)?;
    let (reply, result) = sync_channel(1);
    names
        .try_send(Lookup(name, port, until, reply))
        .map_err(|_| ErrorKind::WouldBlock)?;
    result
        .recv_timeout(remaining(until)?)
        .map_err(|_| ErrorKind::TimedOut)?
}

#[test]
fn room_for_each_source_and_art_before_the_worker_runs() {
    let (tx, rx) = lookups();
    let (send, answers) = sync_channel(1);
    let try_one = |until| tx.try_send(Lookup("example.invalid".into(), 443, until, send.clone()));
    for _ in crate::library::Source::ALL {
        assert!(try_one(Instant::now()).is_ok());
    }
    let later = Instant::now() + std::time::Duration::from_secs(60);
    assert!(try_one(later).is_ok());
    assert!(try_one(later).is_err());
    for _ in crate::library::Source::ALL {
        answer(rx.recv().unwrap(), |_, _| panic!("expired"));
    }
    answer(rx.recv().unwrap(), |_, _| Ok(Vec::new()));
    assert!(answers.try_recv().unwrap().unwrap().is_empty());
}
