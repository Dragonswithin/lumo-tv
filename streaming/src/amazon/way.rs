// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-streaming amazon-way PID`: the way of Amazon's server to the internet, for the lists of a film
//! and its pieces, which its player fetches itself.
//!
//! The server has no network, see `super`, and so it cannot read the address of the TV's network card,
//! which its player would note. Its player takes a proxy from its environment, `PROXY`. This process
//! listens for it on the loopback in the server's space, as SOCKS version 5, and connects from the TV's
//! own space. It has a user of its own, for which `net/src/going.rs` lets through ports 80 and 443 of
//! the internet and the search for names, and neither the TV itself nor the home.
//!
//! What passes is Amazon's own encrypted connection or pieces of a sealed film. Nothing of it is kept.
//! The log has the name of each place once, `PLACES` at most, and each failure.
use super::carry;
use crate::cage::{self, check as done};
use shared::asked;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::AsRawFd;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// The word that asks for this process.
pub const WAY: &str = "amazon-way";
/// What the server's player gets. With this form its curl leaves the search for names to this process.
pub const PROXY: &str = "socks5h://127.0.0.1:1080";
const PORT: u16 = 1080;
/// The user, `AMAZON` in `net/src/going.rs`.
const USER: u32 = 26214;
const PATIENCE: Duration = Duration::from_secs(10);
const PLACES: usize = 24;

/// The desktop's relay has these two for its tabs. Its check of addresses needs the TV's routes, which
/// the packet filter knows better here.
#[path = "../../../desktop/src/network"]
#[allow(dead_code, reason = "the desktop uses more of it")]
mod shared {
    mod address;
    mod request;
    use std::io::{Read, Result, Write};
    use std::net::{SocketAddr, ToSocketAddrs};

    /// What the player asks for: the name for the log, and the addresses to try.
    pub fn asked(player: &mut (impl Read + Write)) -> Result<(String, Vec<SocketAddr>)> {
        let request::Request { host, port } = request::read(player)?;
        let name = match host {
            request::Host::Address(address) => address.to_string(),
            request::Host::Name(name) => name,
        };
        let found = (name.as_str(), port).to_socket_addrs();
        Ok((format!("{name}, port {port}"), found?.collect()))
    }

    pub fn answer(player: &mut impl Write, is_there: bool) -> Result<()> {
        request::reply(player, is_there)
    }
}

/// The network of this thread is the one of `space` from here on.
fn enter(space: &File) -> Result<()> {
    // SAFETY: the call changes only what this thread sees.
    done(unsafe { libc::setns(space.as_raw_fd(), libc::CLONE_NEWNET) })
}

fn space(server: u32) -> Result<File> {
    File::open(format!("/proc/{server}/ns/net"))
}

/// Until the launcher ends it. It starts with all rights.
pub fn run(server: &str) -> Result<()> {
    let server = server.parse().map_err(|_| ErrorKind::InvalidInput)?;
    let own = File::open("/proc/self/ns/net")?;
    let space = space(server)?;
    // The listener stays in the space in which it is made.
    enter(&space)?;
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)));
    enter(&own)?;
    drop((own, space));
    cage::change_user(USER)?;
    cage::end_with_parent()?;
    serve(listener?);
    Ok(())
}

/// Ask in the server's space for a place that nobody may reach, the TV itself, and hear the refusal.
pub fn check(server: u32) -> Result<()> {
    let asked = thread::spawn(move || {
        enter(&space(server)?)?;
        let mut way = TcpStream::connect((Ipv4Addr::LOCALHOST, PORT))?;
        way.set_read_timeout(Some(2 * PATIENCE))?;
        way.write_all(&[5, 1, 0, 5, 1, 0, 1, 127, 0, 0, 1, 0, 9])?;
        let mut answer = [0; 12];
        way.read_exact(&mut answer)?;
        match answer[..4] {
            [5, 0, 5, why] if why != 0 => Ok(()),
            _ => Err(Error::other("the way out does not refuse the TV itself")),
        }
    });
    asked.join().map_err(|_| Error::other("a thread ended"))?
}

fn serve(listener: TcpListener) {
    for player in listener.incoming().flatten() {
        thread::spawn(move || {
            if let Err(error) = pass(player) {
                eprintln!("lumo-streaming: Prime Video's player: {error}");
            }
        });
    }
}

fn pass(mut player: TcpStream) -> Result<()> {
    player.set_read_timeout(Some(PATIENCE))?;
    let reached = asked(&mut player).and_then(|(name, addresses)| reach(&name, &addresses));
    shared::answer(&mut player, reached.is_ok())?;
    let place = reached?;
    player.set_read_timeout(None)?;
    let (from_player, to_place) = (player.try_clone()?, place.try_clone()?);
    let up = thread::spawn(move || carry(from_player, to_place, |_| {}));
    carry(place, player, |_| {});
    let _ = up.join();
    Ok(())
}

fn reach(name: &str, addresses: &[impl ToSocketAddrs]) -> Result<TcpStream> {
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut why = Error::other("no address");
    for address in addresses
        .iter()
        .flat_map(|it| it.to_socket_addrs())
        .flatten()
    {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(place) => {
                let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
                if seen.len() < PLACES && seen.insert(name.to_string()) {
                    eprintln!("lumo-streaming: Prime Video's player reaches {name}");
                }
                return Ok(place);
            }
            Err(error) => why = error,
        }
    }
    Err(Error::new(why.kind(), format!("{name}: {why}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_reaches_a_place_and_hears_when_there_is_none() {
        let listen = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let (way, place) = (listen(), listen());
        let (at, port) = (
            way.local_addr().unwrap(),
            place.local_addr().unwrap().port(),
        );
        thread::spawn(move || serve(way));
        let ask = |port: u16| {
            let mut player = TcpStream::connect(at).unwrap();
            let words = [
                &[5, 1, 0, 5, 1, 0, 1, 127, 0, 0, 1][..],
                &port.to_be_bytes(),
            ];
            player.write_all(&words.concat()).unwrap();
            let mut answer = [0; 12];
            player.read_exact(&mut answer).unwrap();
            (player, answer[3])
        };
        let (mut player, answer) = ask(port);
        assert_eq!(answer, 0);
        let (mut other, _) = place.accept().unwrap();
        player.write_all(b"which piece").unwrap();
        let mut heard = [0; 11];
        other.read_exact(&mut heard).unwrap();
        assert_eq!(&heard, b"which piece");
        other.write_all(b"this one").unwrap();
        drop(other);
        let mut said = String::new();
        player.read_to_string(&mut said).unwrap();
        assert_eq!(said, "this one");

        drop(place);
        assert_eq!(ask(port).1, 1, "nobody is there any more");
    }
}
