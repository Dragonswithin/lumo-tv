// SPDX-License-Identifier: GPL-2.0-or-later
//! The program: one thread that waits for whatever happens next and reacts to it.
//!
//! First it gives the kernel the rules of `firewall`, while no interface has an address. Then it
//! switches on the one inside the TV, because nothing else does. The kernel tells when a cable is
//! plugged in or pulled, and the radio's own thread (`wireless`) when the TV has joined a network.
//! Then `ports` takes care of the addresses, and the program of the name servers and of the time.
//! `firewall` hears of every new address and name server. A fault in one part is written to
//! standard error, and everything else goes on.
//!
//! The clients on the socket hear the state as `{"state":{...}}` with these parts:
//!
//! - `used`: `cable`, `radio` or null.
//! - `cable`: `link` says whether a cable is plugged in. `address` and `router` are there
//!   as long as the TV has an address, and `hardware` as long as there is a socket for the
//!   cable. If a person has chosen an address for this network, `fixed` has it in the form of
//!   the order `fix`. As long as the TV cannot use it there, `why` in `fixed` is `in use` if
//!   another device has it, or `other network` if it does not fit into this one. If there is
//!   no `why`, but `address` is another one or none, its router has not answered yet.
//! - `radio`: what `order::State` says, and the other four as for the cable.
//! - `names`: the name servers in use.
//! - `clock`: when the TV last got the time from the network, in seconds since 1970. Before
//!   that it is null.
//! - `test`: how far the TV got in the last test of the connection, see `way::Reach`. It is
//!   null if there was none that still counts.
//! - `known`: the names of the known radio networks.
//!
//! The base also asks for the pages of `menu` on this socket.
use crate::check::Checks;
use crate::clock::Clock;
use crate::complain;
use crate::firewall::{self, Firewall};
use crate::hardware::Recorded;
use crate::lease::Lease;
use crate::link;
use crate::menu::{Menu, View, sentence};
use crate::names;
use crate::netlink::Netlink;
use crate::order::{Failure, Order, Outcome, State, networks, outcome};
use crate::ports::{Medium, Ports};
use crate::system::end_signal;
use crate::wireless::{self, News, Wireless};
use lumo_line::client::Client;
use lumo_line::json::{Value, show_name};
use lumo_line::page;
use lumo_line::server::Server;
use lumo_line::wait;
use std::io::Result;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The kernel's state is read again after this time, even if no event has arrived.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// How long the others can still use the network when it has to end. The program for phones
/// hears of the end at the same time and says goodbye to them.
const LAST_WORDS: Duration = Duration::from_millis(300);
/// The base takes a sentence for the screen at once, unless it hangs.
const BASE_PATIENCE: Duration = Duration::from_secs(1);

/// What the owner of the program decides.
pub struct Options {
    /// The folder for things that end with the TV: the name servers and the socket.
    pub run: PathBuf,
    /// The name of the TV for the network. Without one the TV does not tell any.
    pub host: Option<String>,
    pub cable: String,
    /// The hardware address of the cable from the maker's record.
    pub recorded: Recorded,
    pub radio: wireless::Options,
    /// The name of a public time server, or nothing.
    pub time: String,
    /// The folder with the socket of the base, which owns the clock and the screen.
    pub base: PathBuf,
    /// Something that is there only if Lumo is the only system. Then there is a firewall.
    pub alone: PathBuf,
}

pub struct Program {
    run: PathBuf,
    base: PathBuf,
    recorded: Recorded,
    /// Tells when something is different about an interface.
    events: Netlink,
    end: OwnedFd,
    firewall: Firewall,
    ports: Ports,
    clock: Clock,
    clock_set: Option<i64>,
    /// The name of a public time server.
    time: String,
    checks: Checks,
    wireless: Wireless,
    /// What the radio is doing, and the names of the known networks.
    air: State,
    known: Vec<Vec<u8>>,
    menu: Menu,
    server: Server,
    /// The client that has ordered to join a network last, and the name of that network.
    joining: Option<(u64, Vec<u8>)>,
    /// What the name servers and the clock were taken from. `None` before the first time.
    used: Option<Option<Lease>>,
    /// The state that the clients have heard last.
    said: String,
    /// What the last search has found, for new clients.
    found: Option<String>,
}

impl Program {
    pub fn new(options: Options) -> Result<Self> {
        let end = end_signal()?;
        std::fs::create_dir_all(&options.run)?;
        // Before anything has an address, also the TV for itself.
        let mut firewall = Firewall::new(options.alone, &options.radio.settings);
        firewall.follow();
        let mut events = Netlink::open(libc::NETLINK_ROUTE)?;
        // Nothing of Lumo needs it, but the page of Google's Cast receiver asks its own program that way.
        link::switch(&mut events, link::INSIDE, true).unwrap_or_else(complain);
        events.join(link::EVENTS)?;
        for group in firewall::EVENTS {
            // Without them the firewall only follows more slowly.
            events.join(group).unwrap_or_else(complain);
        }
        let names = [options.cable, options.radio.interface.clone()];
        let ports = Ports::new(names, options.host, &options.radio.settings)?;
        Ok(Self {
            server: Server::open(&options.run)?,
            run: options.run,
            base: options.base.clone(),
            recorded: options.recorded,
            events,
            end,
            firewall,
            ports,
            clock: Clock::start(options.time.clone(), options.base)?,
            clock_set: None,
            time: options.time,
            checks: Checks::default(),
            wireless: Wireless::start(options.radio)?,
            air: State::Missing,
            known: Vec::new(),
            menu: Menu::default(),
            joining: None,
            used: None,
            said: String::new(),
            found: None,
        })
    }

    /// Work until somebody asks the program to end.
    pub fn run(&mut self) -> Result<()> {
        self.ports.identify_cable(&self.recorded);
        self.look();
        loop {
            self.publish();
            let next = self.ports.next();
            let time = next.map_or(LONGEST_WAIT, |next| next - Instant::now());
            let mut files = vec![self.end.as_fd(), self.events.as_fd()];
            files.extend([self.clock.as_fd(), self.wireless.as_fd()]);
            files.extend(self.ports.files());
            files.extend(self.checks.file());
            files.extend(self.server.files());
            let ready = wait(&files, time.min(LONGEST_WAIT))?;
            if ready[0] {
                self.leave();
                return Ok(());
            }
            if ready[1] || !ready.contains(&true) {
                // The events only say that something is different. Even if some of them
                // are lost, the state is read as a whole.
                self.events.events().map(drop).unwrap_or_else(complain);
                self.look();
            }
            self.hear_clock();
            self.hear_test();
            self.hear_radio();
            self.hear_clients();
            self.ports.work(Instant::now());
            self.hear_ports();
        }
    }

    /// Take the TV off its networks. After a fault nobody does that, so the addresses are
    /// still there for the next start.
    fn leave(&mut self) {
        std::thread::sleep(LAST_WORDS);
        self.ports.end();
        names::publish(&self.run, None).unwrap_or_else(complain);
    }

    fn look(&mut self) {
        self.firewall.follow();
        self.ports.look(match &self.air {
            State::Joined { name, .. } => Some(name),
            _ => None,
        });
    }

    fn hear_clock(&mut self) {
        while let Some(result) = self.clock.result() {
            match result {
                Ok(time) => self.clock_set = Some(time.as_secs() as i64),
                Err(e) => eprintln!("time: {e}"),
            }
        }
    }

    fn hear_ports(&mut self) {
        let answers = self.ports.answers();
        if !answers.is_empty() {
            // The state has the new address before the client asks for it.
            self.publish();
        }
        for (client, outcome) in answers {
            self.answer(client, "fix", &outcome);
        }
    }

    fn hear_test(&mut self) {
        let clients = self.checks.hear();
        if !clients.is_empty() {
            // The answer to an order comes after its effect.
            self.publish();
        }
        for client in clients {
            self.answer(client, "test", &Ok(()));
        }
    }

    fn hear_radio(&mut self) {
        while let Some(news) = self.wireless.news() {
            match news {
                News::State(state, known) => {
                    self.known = known;
                    let before = std::mem::replace(&mut self.air, state);
                    self.look();
                    if let (State::Joined { point: old, .. }, State::Joined { point: new, .. }) =
                        (&before, &self.air)
                        && old != new
                    {
                        self.ports.roam(Instant::now());
                    }
                    // The answer to an order comes after its effect.
                    self.publish();
                }
                News::Found(found) => {
                    let line = networks(&found, &self.known).to_string();
                    self.server.say_to_all(&line);
                    self.found = Some(line);
                    self.menu.take(found, Instant::now());
                }
                News::Answer(client, word, result) => self.answer(client, word, &result),
            }
        }
    }

    fn hear_clients(&mut self) {
        let news = self.server.news();
        for &client in &news.clients {
            self.server.say(client, &self.said);
            if let Some(found) = &self.found {
                self.server.say(client, found);
            }
        }
        for (client, line) in &news.lines {
            let client = *client;
            if let Some(order) = page::Order::read(line) {
                self.hear_menu(client, &order);
                continue;
            }
            match Order::read(line) {
                Some(order) if !order.is_for(news.user(client)) => {
                    let failure = Err(Failure::Other("only for root".into()));
                    self.answer(client, order.word(), &failure);
                }
                Some(order) => {
                    if let Order::Join { name, .. } = &order {
                        self.joining = Some((client, name.clone()));
                    }
                    self.obey(client, order);
                }
                None => {
                    let failure = Err(Failure::Other("not an order".into()));
                    self.answer(client, "order", &failure);
                }
            }
        }
    }

    /// Begin what a client or the menu wants. The radio has its own thread for that.
    fn obey(&mut self, client: u64, order: Order) {
        match order {
            // Only a radio in a network has something to add, which is a fresh signal. The
            // others can be busy for a long time.
            Order::State if !matches!(self.air, State::Joined { .. }) => {
                self.answer(client, order.word(), &Ok(()));
            }
            Order::Test => {
                let way = self.ports.way(&self.time);
                let begun = self.checks.start(way, client, Instant::now());
                if begun.is_err() {
                    self.answer(client, order.word(), &begun);
                }
            }
            Order::Fix(medium, fixed) => self.ports.fix(client, medium, fixed),
            Order::Users => {
                let holds = self.firewall.holds();
                let holds = holds.map_err(|error| Failure::Other(error.to_string()));
                self.answer(client, order.word(), &holds);
            }
            Order::Automatic(medium) => {
                let outcome = self.ports.automatic(medium, Instant::now());
                self.publish();
                self.answer(client, "automatic", &outcome);
            }
            _ => {
                self.prepare(&order);
                self.wireless.order(client, order);
            }
        }
    }

    /// Show a page to the base, or do what a person has chosen there.
    fn hear_menu(&mut self, client: u64, order: &page::Order) {
        let firewall = self.firewall.guard();
        let dropped = match order {
            page::Order::Page(id)
                if id.starts_with(page::NETWORK_DROPS) && firewall == Some(firewall::Guard::On) =>
            {
                crate::filter::dropped()
            }
            _ => None,
        };
        let view = View {
            has_cable: self.ports.has_cable(),
            cable: self.ports.about(Medium::Cable),
            air: &self.air,
            radio: self.ports.about(Medium::Radio),
            known: &self.known,
            test: self.checks.last(),
            firewall,
            dropped,
        };
        for line in self.menu.answer(order, &view, Instant::now()) {
            self.server.say(client, &line);
        }
        for (number, order) in self.menu.orders() {
            self.obey(number, order);
        }
        if let Some(on) = self.menu.firewall() {
            // The page shows how it is, so a person sees if this did not work.
            self.firewall.turn(on).unwrap_or_else(complain);
        }
    }

    /// Tell a client, or the menu, how its order has ended.
    fn answer(&mut self, client: u64, word: &str, result: &Outcome) {
        if self.menu.hear(client, result, Instant::now()) {
            return;
        }
        if word == "state" {
            self.server.say(client, &self.state().to_string());
        }
        self.server.say(client, &outcome(word, result).to_string());
        let is_last = |(last, _): &mut (u64, _)| *last == client && word == "join";
        if let Some((_, name)) = self.joining.take_if(is_last)
            && let Err(why) = result
            && *why != Failure::Replaced
            && !self.server.has(client)
        {
            self.explain(&name, why).unwrap_or_else(complain);
        }
    }

    /// Tell the person in front of the TV why it is not in a network. A phone cannot wait
    /// for that, because it can lose the TV over it.
    fn explain(&self, name: &[u8], why: &Failure) -> Result<()> {
        let text = sentence(name, why);
        let order = Value::Object(vec![("order", "say".into()), ("text", text.into())]);
        Client::open(&self.base, BASE_PATIENCE)?.tell(&order.to_string())
    }

    /// The radio needs some time for an order. The address goes back while the network is
    /// still there, if the order ends that. Everybody already sees what comes of it.
    fn prepare(&mut self, order: &Order) {
        if let Order::Forget(gone) = order {
            self.known.retain(|known| known != gone);
            self.ports.forget(gone);
        }
        let (next, joined) = match (order, &self.air) {
            (Order::Forget(gone), State::Joined { name, .. }) if gone == name => {
                (State::Alone(None), true)
            }
            (Order::Switch(false), air) => (State::Off, matches!(air, State::Joined { .. })),
            (Order::Switch(true), State::Off) => (State::Alone(None), false),
            _ => return,
        };
        if joined {
            self.ports.leave(Instant::now());
        }
        self.air = next;
    }

    /// Tell everybody what has changed.
    fn publish(&mut self) {
        let used = self.ports.used().map(|(_, lease)| lease.clone());
        if is_news(self.used.as_ref(), used.as_ref(), self.ports.is_unsure()) {
            names::publish(&self.run, used.as_ref()).unwrap_or_else(complain);
            let names = used.as_ref().map(|lease| &lease.names[..]);
            self.firewall.use_names(names.unwrap_or_default());
            let clocks = used.as_ref().map(|lease| lease.clocks.clone());
            self.clock.network(clocks);
            self.used = Some(used);
        }
        let way = self.ports.way(&self.time);
        let in_vain = self.checks.follow(way.as_ref(), Instant::now());
        let state = self.state().to_string();
        if state != self.said {
            self.server.say_to_all(&state);
            self.said = state;
        }
        for client in in_vain {
            self.answer(client, "test", &Err(Failure::Replaced));
        }
    }

    fn state(&self) -> Value {
        let mut cable = vec![("link", self.ports.has_cable().into())];
        cable.extend(self.ports.fields(Medium::Cable));
        let mut radio = self.air.fields();
        radio.extend(self.ports.fields(Medium::Radio));
        let used = self.ports.used();
        let names = used.iter().flat_map(|(_, lease)| &lease.names);
        let names = names.map(|name| name.to_string().into()).collect();
        let known = self.known.iter().map(|name| show_name(name).into());
        let test = self.checks.last();
        let test = test.map(|(_, reach)| Value::Object(reach.fields()));
        let state = Value::Object(vec![
            ("used", used.map(|(medium, _)| medium.word()).into()),
            ("cable", Value::Object(cable)),
            ("radio", Value::Object(radio)),
            ("names", Value::List(names)),
            ("clock", self.clock_set.into()),
            ("test", test.into()),
            ("known", Value::List(known.collect())),
        ]);
        Value::Object(vec![("state", state)])
    }
}

/// Whether the name servers, the rules for them and the clock have to hear about the network in
/// use. `told` is what they know, and `None` after a start. The old name servers stay then until
/// the network has answered. Its answer always counts, even if it is the same as before.
fn is_news(told: Option<&Option<Lease>>, used: Option<&Lease>, unsure: bool) -> bool {
    told.is_none_or(|told| told.as_ref() != used) && !(used.is_none() && unsure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;
    use crate::link::Address;

    #[test]
    fn after_a_restart_the_same_name_servers_count_again_without_an_order() {
        let address = Address {
            address: [192, 0, 2, 50].into(),
            prefix: 24,
        };
        let router = [192, 0, 2, 1].into();
        let lease = Fixed::new(address, router, Vec::new()).unwrap().lease();
        assert_eq!(lease.names, [router]);
        // The rules know no name server yet, and the address waits for the network.
        assert!(!is_news(None, None, true));
        assert!(is_news(None, Some(&lease), false));
        assert!(is_news(None, Some(&lease), true), "the other port may wait");
        // From here on only a change counts.
        let told = Some(lease.clone());
        assert!(!is_news(Some(&told), Some(&lease), false));
        assert!(is_news(Some(&told), None, false));
        assert!(!is_news(Some(&told), None, true));
        assert!(is_news(Some(&None), Some(&lease), false));
        // No network at all is an answer as well.
        assert!(is_news(None, None, false) && !is_news(Some(&None), None, false));
    }
}
