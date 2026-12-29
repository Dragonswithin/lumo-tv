// SPDX-License-Identifier: GPL-2.0-or-later
//! A lab tool for the bare system in the emulator. It is never part of a TV.
//!
//! The emulated radio knows only an open network. This tool pretends that the network
//! asks for a passphrase, and joins it with the station of `lumo-net` and the real
//! driver. An access point behind the emulated radio plays the other side. So the whole
//! exchange of keys passes the kernel and its driver. Nothing is encrypted, because the
//! emulated radio cannot do that.
//!
//! In a virtual machine with a real access point it does the same without pretending.
//! There it can also ask the access point for new keys, which is a right of a station
//! that `lumo-net` itself has no use for.
//!
//! As root it first gives up the same rights as `lumo-net`, so it also shows that the others are
//! enough for the keys.
//!
//! The arguments are the interface, the name of the network, the passphrase, how many
//! seconds to stay, and seconds after which it asks for a new `group` or `pair` key, such
//! as `group:3`. One line follows for each thing that happens. `lumo-net` must not use
//! the radio meanwhile.
use lumo_line::process::is_root;
use lumo_line::wait;
use lumo_net::handshake::{GroupKey, ManagementKey, Nonce};
use lumo_net::link::{Hardware, links};
use lumo_net::netlink::Netlink;
use lumo_net::network::{AES, Network, Security, wish};
use lumo_net::order::State;
use lumo_net::packet::{ACCESS, Packets};
use lumo_net::radio::Radio;
use lumo_net::rights;
use lumo_net::secret::{expand, hmac};
use lumo_net::station::{Air, Report, Station};
use lumo_net::store::{Known, Store};
use std::io::{ErrorKind, Result};
use std::path::Path;
use std::time::{Duration, Instant};

/// The radio, the start of the program, and the last answer with the TV's own number.
struct Pretend(Radio, Instant, Vec<u8>);

/// The place of the random number in a message about keys.
const NONCE: std::ops::Range<usize> = 17..49;

impl Pretend {
    fn note<T: std::fmt::Debug>(&self, what: &str, result: Result<T>) -> Result<T> {
        let time = self.1.elapsed().as_secs_f64();
        match &result {
            Ok(_) => println!("{time:.3} {what}"),
            Err(e) => println!("{time:.3} {what} FAILED {e}"),
        }
        result
    }
}

impl Air for Pretend {
    fn search(&mut self, hidden: &[&[u8]]) -> Result<()> {
        let done = self.0.search(hidden);
        self.note("search", done)
    }
    fn networks(&mut self) -> Result<Vec<Network>> {
        let mut networks = self.0.networks()?;
        let open = |network: &&mut Network| network.security == Security::Open;
        for network in networks.iter_mut().filter(open) {
            network.security = Security::Passphrase { group: AES };
            network.protection = Some(wish(AES));
        }
        self.note(&format!("{} networks", networks.len()), Ok(networks))
    }
    fn connect(&mut self, network: &Network, name: &[u8]) -> Result<()> {
        let done = self.0.connect(network, name);
        self.note("connect", done)
    }
    fn disconnect(&mut self) -> Result<()> {
        let done = self.0.disconnect();
        self.note("disconnect", done)
    }
    fn send(&mut self, to: Hardware, message: &[u8]) -> Result<()> {
        if message[NONCE] != [0; 32] {
            self.2 = message.to_vec();
        }
        let done = self.0.send(to, message);
        self.note(&format!("send {} bytes", message.len()), done)
    }
    fn set_pair_key(&mut self, point: Hardware, key: &[u8; 16]) -> Result<()> {
        let done = self.0.set_pair_key(point, key);
        self.note("pair key", done)
    }
    fn set_group_key(&mut self, key: &GroupKey) -> Result<()> {
        let done = self.0.set_group_key(key);
        self.note(&format!("group key {}", key.number), done)
    }
    fn set_management_key(&mut self, key: &ManagementKey) -> Result<()> {
        let done = self.0.set_management_key(key);
        self.note(&format!("management key {}", key.number), done)
    }
    fn authorize(&mut self, point: Hardware) {
        self.0.authorize(point);
        let _ = self.note("authorize", Ok(()));
    }
    fn signal(&mut self, point: Hardware) -> Option<i32> {
        self.0.signal(point)
    }
    fn random(&mut self) -> Result<Nonce> {
        self.0.random()
    }
}

/// A signed request for a new key. `theirs` is the last message with the access point's
/// number, and `count` is higher each time.
fn request(
    what: &str,
    own: Hardware,
    point: Hardware,
    known: &Known,
    mine: &[u8],
    theirs: &[u8],
    count: u8,
) -> Vec<u8> {
    let (one, two) = (&mine[NONCE], &theirs[NONCE]);
    let data = [
        &own.min(point)[..],
        &own.max(point),
        one.min(two),
        one.max(two),
    ]
    .concat();
    let keys: [u8; 48] = expand(&known.key.unwrap(), b"Pairwise key expansion", &data);
    let mut message = vec![0; 99];
    message[..5].copy_from_slice(&[1, 3, 0, 95, 2]);
    message[5..7].copy_from_slice(&[0x0b, if what == "pair" { 0x0a } else { 0x02 }]);
    message[16] = count;
    let sum = hmac(&keys[..16], &[&message]);
    message[81..97].copy_from_slice(&sum[..16]);
    message
}

fn run(
    interface: &str,
    name: &str,
    passphrase: &str,
    seconds: u64,
    requests: &[String],
) -> Result<()> {
    let settings = Path::new("/tmp/keys");
    if is_root() {
        rights::hand_over(&[settings])?;
        rights::give_up()?;
    }
    let start = Instant::now();
    let mut kernel = Netlink::open(libc::NETLINK_ROUTE)?;
    let link = links(&mut kernel)?
        .into_iter()
        .find(|l| l.name == interface);
    let link = link.ok_or(ErrorKind::NotFound)?;
    let air = Pretend(Radio::open(link.index)?, start, Vec::new());
    let store = Store::open(settings);
    let mut station = Station::new(air, link.hardware, store, start);
    let before = Instant::now();
    let known = Known::new(name.into(), passphrase, false)?;
    println!("the key took {} ms", before.elapsed().as_millis());
    station.join(1, known.clone(), Instant::now())?;
    let mut requests: Vec<_> = requests.iter().filter_map(|r| r.split_once(':')).collect();
    let (mut theirs, mut count) = (Vec::new(), 0);
    while start.elapsed().as_secs() < seconds {
        for report in station.reports() {
            match report {
                Report::Changed => println!("  {:?}", station.state()),
                Report::Answer(_, _, outcome) => println!("  answer: {outcome:?}"),
                Report::Found(_) => {}
            }
        }
        let time = station.next().map(|next| next - Instant::now());
        let most = Duration::from_millis(100);
        wait(&station.air().0.files(), time.unwrap_or(most).min(most))?;
        for event in station.air().0.events()? {
            println!("{:.3} {event:?}", start.elapsed().as_secs_f64());
            station.event(event, Instant::now())?;
        }
        while let Some((message, from)) = station.air().0.message()? {
            println!(
                "{:.3} message of {} bytes",
                start.elapsed().as_secs_f64(),
                message.len()
            );
            if message[NONCE] != [0; 32] {
                theirs.clone_from(&message);
            }
            station.message(from, &message, Instant::now())?;
        }
        station.tick(Instant::now())?;
        let due = |time: &str| {
            time.parse()
                .is_ok_and(|time| start.elapsed().as_secs() >= time)
        };
        if let (State::Joined { point, .. }, Some((what, time))) =
            (station.state(), requests.first())
            && due(time)
        {
            count += 1;
            let mine = station.air().2.clone();
            let message = request(what, link.hardware, point, &known, &mine, &theirs, count);
            println!(
                "{:.3} ask for a new {what} key",
                start.elapsed().as_secs_f64()
            );
            Packets::open(link.index, ACCESS)?.send(point, &message)?;
            requests.remove(0);
        }
    }
    station.forget(name.as_bytes(), Instant::now()).map(drop)
}

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [interface, name, passphrase, seconds, requests @ ..] = &arguments[..] else {
        return eprintln!(
            "usage: keys INTERFACE NAME PASSPHRASE SECONDS [group:SECOND|pair:SECOND]..."
        );
    };
    let seconds = seconds.parse().unwrap_or(10);
    if let Err(e) = run(interface, name, passphrase, seconds, requests) {
        println!("FAILED {e}");
    }
}
