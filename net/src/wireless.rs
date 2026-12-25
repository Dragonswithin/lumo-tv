// SPDX-License-Identifier: GPL-2.0-or-later
//! The radio's part of the program, in a thread of its own.
//!
//! The driver can need seconds for a request, and nothing else may wait for that. The
//! thread gives the chip its firmware (`chip`), loads the kernel's drivers, and then lets
//! a `Station` work with the real radio. If the radio is gone, it begins again.
//!
//! The rest of the program only passes on orders and hears what has happened. It also
//! takes care of the address behind the radio, exactly as for the cable.
//!
//! Nothing here says in which country the TV is. The chip would not hear of it, and the
//! limits of its transmitter are in its own files, see `chip`.
use crate::chip;
use crate::link::{Hardware, Link, links, switch};
use crate::netlink::Netlink;
use crate::network::Network;
use crate::order::{Failure, Order, Outcome, State};
use crate::radio::Radio;
use crate::station::{Air, Report, Station};
use crate::store::{Known, Store};
use crate::system::load_module;
use lumo_line::mailbox::{Mailbox, Slot, mailbox};
use lumo_line::wait;
use std::ffi::CStr;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The kernel's drivers for the chip, in this order, with their parameters.
const DRIVERS: [(&str, &CStr); 2] = [
    ("/drivers/cfg80211.ko", c""),
    ("/drivers/brcm/bcmdhd.ko", c"iface_name=mlan"),
];
/// How long the driver can take to show the radio.
const START: Duration = Duration::from_secs(20);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// The pauses between attempts to start the radio.
const SHORTEST_PAUSE: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

pub struct Options {
    /// The interface of the radio. If it exists already, no driver is needed.
    pub interface: String,
    /// The folder with the chip's firmware.
    pub firmware: PathBuf,
    /// The folder for the known networks.
    pub settings: PathBuf,
}

pub enum News {
    /// What the radio is doing now, and the names of all known networks.
    State(State, Vec<Vec<u8>>),
    Found(Vec<Network>),
    /// How an order of this client has ended.
    Answer(u64, &'static str, Outcome),
}

/// The end of the rest of the program.
pub struct Wireless {
    orders: Slot<(u64, Order)>,
    news: Mailbox<News>,
}

impl Wireless {
    pub fn start(options: Options) -> Result<Self> {
        let (orders, inbox) = mailbox()?;
        let (outbox, news) = mailbox()?;
        let worker = Worker {
            options,
            orders: inbox,
            news: outbox,
            said: None,
        };
        std::thread::Builder::new()
            .name("radio".into())
            .spawn(move || worker.work())?;
        Ok(Self { orders, news })
    }

    /// Give an order for a client. An answer follows for each one.
    pub fn order(&mut self, client: u64, order: Order) {
        self.orders.put((client, order));
    }

    pub fn news(&mut self) -> Option<News> {
        self.news.take()
    }
}

impl AsFd for Wireless {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.news.as_fd()
    }
}

struct Worker {
    options: Options,
    orders: Mailbox<(u64, Order)>,
    news: Slot<News>,
    /// The state and the known networks that the rest of the program has heard last.
    said: Option<(State, Vec<Vec<u8>>)>,
}

impl Worker {
    fn work(mut self) {
        let mut pause = SHORTEST_PAUSE;
        let mut complaint = String::new();
        loop {
            let store = Store::open(&self.options.settings);
            let error = match self.start() {
                Ok((radio, own)) => {
                    pause = SHORTEST_PAUSE;
                    complaint.clear();
                    let mut station = Station::new(radio, own, store, Instant::now());
                    let error = loop {
                        if let Err(e) = self.step(&mut station) {
                            break e;
                        }
                    };
                    for report in station.end() {
                        self.pass_on(report);
                    }
                    error
                }
                Err(e) => e,
            };
            // Without a chip there is nothing new to say every minute.
            let text = error.to_string();
            if text != complaint {
                eprintln!("radio: {text}");
                complaint = text;
            }
            self.pause(Instant::now() + pause);
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    fn find(&self, kernel: &mut Netlink) -> Result<Option<Link>> {
        let mut links = links(kernel)?.into_iter();
        Ok(links.find(|link| link.name == self.options.interface))
    }

    /// Bring the radio up. The answer has its hardware address, too.
    fn start(&self) -> Result<(Radio, Hardware)> {
        let mut kernel = Netlink::open(libc::NETLINK_ROUTE)?;
        if self.find(&mut kernel)?.is_none() {
            chip::prepare(&self.options.firmware)?;
            for (path, parameters) in DRIVERS {
                let done = File::open(path).and_then(|file| load_module(&file, parameters));
                match done {
                    Err(e) if e.raw_os_error() == Some(libc::EEXIST) => {}
                    Err(e) => return Err(Error::new(e.kind(), format!("{path}: {e}"))),
                    Ok(()) => {}
                }
            }
        }
        let begin = Instant::now();
        let link = loop {
            if let Some(link) = self.find(&mut kernel)? {
                break link;
            }
            if begin.elapsed() > START {
                return Err(Error::new(ErrorKind::TimedOut, "the driver shows no radio"));
            }
            std::thread::sleep(LOOK_AGAIN);
        };
        if !link.up {
            switch(&mut kernel, link.index, true)?;
        }
        let mut radio = Radio::open(link.index)?;
        // An earlier run can have left a connection whose keys nobody has any more.
        radio.disconnect()?;
        if let Err(e) = radio.stay_awake() {
            eprintln!("radio: it sleeps between packets: {e}");
        }
        // The driver can learn the address of the chip only while it switches it on.
        let own = self.find(&mut kernel)?.map(|link| link.hardware);
        Ok((radio, own.ok_or(ErrorKind::NotFound)?))
    }

    /// Tell the rest of the program about the state if it is new.
    fn tell(&mut self, state: State, store: &Store) {
        let known = store.networks().iter().map(|known| known.name.clone());
        let now = (state, known.collect());
        if self.said.as_ref() != Some(&now) {
            self.news.put(News::State(now.0.clone(), now.1.clone()));
            self.said = Some(now);
        }
    }

    fn pass_on(&mut self, report: Report) {
        self.news.put(match report {
            Report::Changed => return,
            Report::Found(networks) => News::Found(networks),
            Report::Answer(client, word, outcome) => News::Answer(client, word, outcome),
        });
    }

    /// Pass on what the station says, and its state if that is new.
    fn listen(&mut self, station: &mut Station<Radio>) {
        for report in station.reports() {
            if report == Report::Changed {
                let state = station.state();
                self.tell(state, station.store());
            }
            self.pass_on(report);
        }
    }

    /// Wait for the next thing that happens and let the station react. An error means
    /// that the radio is gone.
    fn step(&mut self, station: &mut Station<Radio>) -> Result<()> {
        self.listen(station);
        let [events, messages] = station.air().files();
        let files = [self.orders.as_fd(), events, messages];
        let time = station.next().map(|next| next - Instant::now());
        wait(&files, time.unwrap_or(LONGEST_PAUSE))?;
        while let Some((client, order)) = self.orders.take() {
            self.follow(station, client, order)?;
        }
        for event in station.air().events()? {
            station.event(event, Instant::now())?;
        }
        while let Some((message, from)) = station.air().message()? {
            station.message(from, &message, Instant::now())?;
        }
        station.tick(Instant::now())
    }

    fn follow(&mut self, station: &mut Station<Radio>, client: u64, order: Order) -> Result<()> {
        let (word, now) = (order.word(), Instant::now());
        let outcome = match order {
            Order::State => {
                let state = station.state();
                self.tell(state, station.store());
                Ok(())
            }
            // The program does this without the radio.
            Order::Test | Order::Fix(..) | Order::Automatic(_) => Ok(()),
            Order::Scan => return station.search(client, now),
            Order::Join {
                name,
                passphrase,
                hidden,
            } => match known(station.store(), name, passphrase, hidden) {
                Ok(known) => return station.join(client, known, now),
                Err(e) => Err(Failure::Other(e.to_string())),
            },
            Order::Forget(name) => match station.forget(&name, now)? {
                true => Ok(()),
                false => Err(Failure::NotFound),
            },
            Order::Switch(on) => {
                station.switch(on, now)?;
                Ok(())
            }
        };
        // The answer comes after the effect.
        self.listen(station);
        self.news.put(News::Answer(client, word, outcome));
        Ok(())
    }

    /// Take care of the orders while there is no radio, until this time.
    fn pause(&mut self, end: Instant) {
        let mut store = Store::open(&self.options.settings);
        loop {
            let state = if store.radio() {
                State::Missing
            } else {
                State::Off
            };
            self.tell(state, &store);
            let left = end - Instant::now();
            if left.is_zero() || wait(&[self.orders.as_fd()], left).is_err() {
                return;
            }
            while let Some((client, order)) = self.orders.take() {
                let word = order.word();
                let done = |done: Result<()>| done.map_err(|e| Failure::Other(e.to_string()));
                let outcome = match order {
                    Order::State | Order::Test | Order::Fix(..) | Order::Automatic(_) => Ok(()),
                    Order::Scan | Order::Join { .. } => Err(Failure::NoRadio),
                    Order::Forget(name) => done(store.remove(&name).map(drop)),
                    Order::Switch(on) => done(store.set_radio(on)),
                };
                self.news.put(News::Answer(client, word, outcome));
            }
        }
    }
}

/// The network of an order. Without a passphrase, what is known about it counts. A known
/// network that hides its name still does so with a new passphrase.
fn known(store: &Store, name: Vec<u8>, passphrase: Option<String>, hidden: bool) -> Result<Known> {
    let known = store.networks().iter().find(|known| known.name == name);
    match (passphrase, known) {
        (None, Some(known)) => Ok(known.clone()),
        (passphrase, known) => {
            let hidden = hidden || known.is_some_and(|known| known.hidden);
            Known::new(name, &passphrase.unwrap_or_default(), hidden)
        }
    }
}
