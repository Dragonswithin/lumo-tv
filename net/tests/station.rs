// SPDX-License-Identifier: GPL-2.0-or-later
//! Plays the radio and the access points for `Station` and checks what it does with them.
//!
//! The messages about keys come from a recorded exchange with fixed random numbers, so
//! the station gets its keys only if every answer has exactly the right bytes. Time is a
//! number here and passes at once.
use lumo_net::handshake::{GroupKey, ManagementKey, Nonce};
use lumo_net::link::Hardware;
use lumo_net::network::{Network, Proof, Security, wish};
use lumo_net::order::{Failure, State};
use lumo_net::radio::Event;
use lumo_net::station::{Air, Report, Station};
use lumo_net::store::{Known, Store};
use std::cell::RefCell;
use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const NAME: &str = "SX7A Lab";
const PASSPHRASE: &str = "a phrase for the lab";
const FIRST: &str = "0203007502008a00100000000000000001a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000016dd14000fac0477777777777777777777777777777777";
const THIRD: &str = "020300970213ca00100000000000000002a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf00000000000000000000000000000000090807060504000000000000000000006d2a42ef2c80955f283be55a24ef02ff00382d278d4f3994e4f0451da70c1254991acae347211efac4a0871a7e2858cf5b07c7bbd8a97d4ce191f30fd7a6522ce98b89682c255855fa92";

/// The same two messages from an access point that insists on protected management packets.
const GUARDED_FIRST: &str = "0203005f02008b00100000000000000001a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";
const GUARDED_THIRD: &str = "020300bf0213cb00100000000000000002a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000009080706050400000000000000000000aad723052204b8354627571595b167fe0060ddc8300ff635e3f477c73c154e8cbe571134b1fd4f1a6e9d56826cb6b6dfa4e1c74ebada7439434d508bfb25e5b9146ed59c4f6f6e36589711210db320113a3dab7cca7688e81a5b1d27a33c9ebe6eef416b31bae745d8253150302a09715b18";

const OWN: Hardware = [2, 0x57, 7, 0x21, 5, 1];
/// The access point of the recorded exchange, and another one of the same network.
const POINT: Hardware = [2, 0x57, 7, 0x21, 5, 2];
const OTHER: Hardware = [2, 0x57, 7, 0x21, 5, 3];
const JOIN_WITH_KEYS: [&str; 7] = [
    "connect SX7A Lab at 2",
    "random",
    "random",
    "send 121",
    "random",
    "send 99",
    "pair key",
];

fn hex(text: &str) -> Vec<u8> {
    let digit = |i: usize| u8::from_str_radix(&text[i..i + 2], 16).unwrap();
    (0..text.len()).step_by(2).map(digit).collect()
}

/// What the radio finds, what it refuses, and everything that it was asked to do.
#[derive(Default)]
struct Radio {
    networks: Vec<Network>,
    error: Option<i32>,
    /// Only this order fails.
    refused: Option<&'static str>,
    calls: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Radio>>);

impl Fake {
    fn call(&self, text: impl Into<String>) -> Result<()> {
        let mut radio = self.0.borrow_mut();
        radio.calls.push(text.into());
        let refused = radio
            .refused
            .filter(|order| radio.calls.ends_with(&[order.to_string()]));
        match radio.error.or(refused.map(|_| libc::EINVAL)) {
            Some(code) => Err(Error::from_raw_os_error(code)),
            None => Ok(()),
        }
    }
}

impl Air for Fake {
    fn search(&mut self, hidden: &[&[u8]]) -> Result<()> {
        let names: String = hidden
            .iter()
            .map(|n| format!(" {}", n.escape_ascii()))
            .collect();
        self.call(format!("search{names}"))
    }
    fn networks(&mut self) -> Result<Vec<Network>> {
        Ok(self.0.borrow().networks.clone())
    }
    fn connect(&mut self, network: &Network, name: &[u8]) -> Result<()> {
        self.call(format!(
            "connect {} at {}",
            name.escape_ascii(),
            network.point[5]
        ))
    }
    fn disconnect(&mut self) -> Result<()> {
        self.call("disconnect")
    }
    fn send(&mut self, _: Hardware, message: &[u8]) -> Result<()> {
        self.call(format!("send {}", message.len()))
    }
    fn set_pair_key(&mut self, _: Hardware, _: &[u8; 16]) -> Result<()> {
        self.call("pair key")
    }
    fn set_group_key(&mut self, _: &GroupKey) -> Result<()> {
        self.call("group key")
    }
    fn set_management_key(&mut self, _: &ManagementKey) -> Result<()> {
        self.call("management key")
    }
    fn authorize(&mut self, _: Hardware) {
        self.call("authorize").unwrap();
    }
    fn signal(&mut self, _: Hardware) -> Option<i32> {
        None
    }
    fn random(&mut self) -> Result<Nonce> {
        self.call("random")?;
        Ok(std::array::from_fn(|i| 0x50 + i as u8))
    }
}

fn network(name: &str, point: Hardware, signal: i32, security: Security) -> Network {
    let open = security == Security::Open;
    Network {
        name: name.into(),
        point,
        frequency: 2412,
        signal,
        security,
        protection: (!open).then(|| security.wish().unwrap_or_else(|| wish(4))),
    }
}

fn home(point: Hardware, signal: i32) -> Network {
    network(NAME, point, signal, Security::Passphrase { group: 4 })
}

fn known(name: &str, passphrase: &str) -> Known {
    Known::new(name.into(), passphrase, false).unwrap()
}

struct Lab {
    fake: Fake,
    station: Station<Fake>,
    now: Instant,
    folder: PathBuf,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Lab {
    fn new(networks: Vec<Network>, known: Vec<Known>) -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("lumo-net-station-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let mut store = Store::open(&folder);
        known.into_iter().rev().for_each(|k| store.add(k).unwrap());
        let (fake, now) = (Fake::default(), Instant::now());
        fake.0.borrow_mut().networks = networks;
        let station = Station::new(fake.clone(), OWN, store, now);
        Self {
            fake,
            station,
            now,
            folder,
        }
    }

    /// Everything that the radio was asked to do since the last call.
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.fake.0.borrow_mut().calls)
    }

    /// Let time pass until the station has something to do. The answer is how long.
    fn sleep(&mut self) -> Duration {
        let next = self.station.next().expect("it waits for something");
        let time = next.saturating_duration_since(self.now);
        self.now = self.now.max(next);
        self.station.tick(self.now).unwrap();
        time
    }

    fn event(&mut self, event: Event) {
        self.station.event(event, self.now).unwrap();
    }

    fn message(&mut self, from: Hardware, text: &str) {
        self.station.message(from, &hex(text), self.now).unwrap();
    }

    fn connected(&mut self, point: Hardware) {
        let wish = None;
        self.event(Event::Connected { point, wish });
    }

    /// Search, and connect to the access point of the recorded exchange.
    fn join(&mut self) {
        self.sleep();
        self.event(Event::Found);
        self.sleep();
        self.connected(POINT);
        self.message(POINT, FIRST);
        self.message(POINT, THIRD);
        assert!(self.is_joined(), "{:?}", self.station.state());
        self.calls();
    }

    fn is_joined(&mut self) -> bool {
        matches!(self.station.state(), State::Joined { .. })
    }

    fn answers(&mut self) -> Vec<Report> {
        let mut reports = self.station.reports();
        reports.retain(|report| matches!(report, Report::Answer(..)));
        reports
    }
}

#[test]
fn a_known_network_is_joined() {
    let networks = vec![home(OTHER, -80), home(POINT, -50)];
    let mut lab = Lab::new(networks, vec![known(NAME, PASSPHRASE)]);
    lab.sleep();
    assert_eq!(lab.calls(), ["search"]);
    lab.event(Event::Found);
    lab.sleep();
    lab.connected(POINT);
    assert_eq!(lab.station.state(), State::Joining(NAME.into()));
    lab.message(POINT, FIRST);
    lab.message(POINT, THIRD);
    let calls = lab.calls();
    assert_eq!(calls[..7], JOIN_WITH_KEYS);
    assert_eq!(calls[7..], ["group key", "authorize"]);
    assert!(lab.is_joined());
    assert_eq!(lab.station.next(), None, "it is quiet now");
}

#[test]
fn a_network_with_protected_management_gets_its_third_key() {
    let security = Security::Guarded(Proof::Sha256);
    let networks = vec![network(NAME, POINT, -50, security)];
    let mut lab = Lab::new(networks, vec![known(NAME, PASSPHRASE)]);
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.calls();
    lab.connected(POINT);
    lab.message(POINT, GUARDED_FIRST);
    lab.message(POINT, GUARDED_THIRD);
    let calls = lab.calls();
    let keys = ["pair key", "group key", "management key", "authorize"];
    assert_eq!(calls[calls.len() - 4..], keys);
    assert!(lab.is_joined());
    // A radio that cannot take one of the keys is not left half protected.
    let networks = vec![network(NAME, POINT, -50, security)];
    let mut lab = Lab::new(networks, vec![known(NAME, PASSPHRASE)]);
    lab.fake.0.borrow_mut().refused = Some("management key");
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.connected(POINT);
    lab.message(POINT, GUARDED_FIRST);
    lab.message(POINT, GUARDED_THIRD);
    assert!(!lab.is_joined());
    assert_eq!(lab.calls().last().unwrap(), "disconnect");
}

#[test]
fn messages_can_come_before_the_news_of_the_connection() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.message(OTHER, THIRD);
    lab.message(POINT, FIRST);
    lab.connected(POINT);
    lab.message(POINT, THIRD);
    assert!(lab.is_joined());
}

#[test]
fn without_a_known_network_the_radio_is_silent() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![]);
    assert_eq!(lab.station.next(), None);
    assert_eq!(lab.station.state(), State::Alone(None));
    lab.station.search(5, lab.now).unwrap();
    lab.event(Event::Found);
    assert_eq!(lab.calls(), ["search"]);
    let reports = lab.station.reports();
    assert!(reports.contains(&Report::Found(vec![home(POINT, -50)])));
    assert!(reports.contains(&Report::Answer(5, "scan", Ok(()))));
    assert_eq!(lab.station.next(), None);
}

#[test]
fn a_new_network_is_remembered_after_it_has_worked() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![]);
    let new = known(NAME, PASSPHRASE);
    lab.station.join(7, new.clone(), lab.now).unwrap();
    lab.event(Event::Found);
    lab.sleep();
    lab.connected(POINT);
    lab.message(POINT, FIRST);
    assert!(lab.station.store().networks().is_empty() && lab.answers().is_empty());
    lab.message(POINT, THIRD);
    assert_eq!(lab.station.store().networks(), [new]);
    assert_eq!(lab.answers(), [Report::Answer(7, "join", Ok(()))]);
}

#[test]
fn a_wrong_passphrase_changes_nothing() {
    let cafe = network("Cafe", OTHER, -60, Security::Open);
    let networks = vec![home(POINT, -50), home([9; 6], -55), cafe];
    let mut lab = Lab::new(networks, vec![known("Cafe", "")]);
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.connected(OTHER);
    assert!(lab.is_joined());
    lab.calls();
    // The results are fresh enough for a second network.
    let wrong = known(NAME, "not the right one");
    lab.station.join(7, wrong, lab.now).unwrap();
    assert_eq!(lab.sleep(), Duration::from_millis(500));
    lab.connected(POINT);
    lab.message(POINT, FIRST);
    lab.message(POINT, THIRD);
    lab.event(Event::Gone(15));
    let failure = Err(Failure::WrongPassphrase);
    assert_eq!(lab.answers(), [Report::Answer(7, "join", failure)]);
    assert_eq!(lab.station.store().networks(), [known("Cafe", "")]);
    // It does not try the same at the second access point, and returns.
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.connected(OTHER);
    assert!(lab.is_joined());
    let calls: Vec<_> = lab
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("connect"))
        .collect();
    assert_eq!(calls, ["connect SX7A Lab at 2", "connect Cafe at 3"]);
}

#[test]
fn an_open_network_with_the_same_name_is_not_joined() {
    let open = network(NAME, OTHER, -30, Security::Open);
    let mut lab = Lab::new(vec![open.clone()], vec![known(NAME, PASSPHRASE)]);
    lab.sleep();
    lab.event(Event::Found);
    lab.station
        .join(7, known(NAME, PASSPHRASE), lab.now)
        .unwrap();
    lab.event(Event::Found);
    let failure = Err(Failure::Protection);
    assert_eq!(lab.answers(), [Report::Answer(7, "join", failure)]);
    // Even if the radio changes to it by itself.
    lab.fake.0.borrow_mut().networks = vec![home(POINT, -50)];
    lab.join();
    lab.fake.0.borrow_mut().networks = vec![open];
    let (point, wish) = (OTHER, None);
    lab.event(Event::Moved { point, wish });
    assert_eq!(lab.calls(), ["disconnect"]);
    assert!(!lab.is_joined());
}

#[test]
fn the_next_access_point_is_tried_after_a_refusal() {
    let networks = vec![home(OTHER, -50), home(POINT, -70)];
    let mut lab = Lab::new(networks, vec![known(NAME, PASSPHRASE)]);
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.event(Event::Refused(17));
    assert_eq!(lab.sleep(), Duration::from_millis(500));
    // News about the connection before, which came late.
    lab.event(Event::Gone(1));
    let expected = [
        "search",
        "connect SX7A Lab at 3",
        "disconnect",
        "connect SX7A Lab at 2",
    ];
    assert_eq!(lab.calls(), expected);
    // This one says nothing at all.
    assert_eq!(lab.sleep(), Duration::from_secs(10));
    let failed = Some((NAME.into(), Failure::NoAnswer));
    assert_eq!(lab.station.state(), State::Alone(failed));
}

#[test]
fn the_pauses_become_longer() {
    let mut lab = Lab::new(vec![], vec![known(NAME, PASSPHRASE)]);
    let mut pauses = Vec::new();
    for _ in 0..7 {
        pauses.push(lab.sleep().as_secs());
        lab.event(Event::Found);
    }
    assert_eq!(pauses, [0, 5, 10, 20, 40, 60, 60]);
    // A radio that does not answer is no reason to stop.
    lab.sleep();
    assert_eq!(lab.sleep(), Duration::from_secs(15));
    assert_eq!(lab.sleep(), Duration::from_secs(60));
}

#[test]
fn a_lost_network_is_joined_again() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.join();
    lab.event(Event::Gone(4));
    assert_eq!(lab.station.state(), State::Alone(None));
    assert_eq!(
        lab.station.next(),
        Some(lab.now + Duration::from_millis(500))
    );
    lab.join();
}

#[test]
fn another_access_point_does_not_interrupt_the_network() {
    let networks = vec![home(OTHER, -50), home(POINT, -40)];
    let mut lab = Lab::new(networks, vec![known(NAME, PASSPHRASE)]);
    lab.join();
    let point = |lab: &mut Lab| match lab.station.state() {
        State::Joined { point, .. } => point,
        state => panic!("{state:?}"),
    };
    let (new, wish) = (OTHER, None);
    lab.event(Event::Moved { point: new, wish });
    // The keys are still missing.
    assert_eq!(point(&mut lab), POINT);
    let (new, wish) = (POINT, None);
    lab.event(Event::Moved { point: new, wish });
    lab.message(POINT, FIRST);
    lab.message(POINT, THIRD);
    assert_eq!(point(&mut lab), POINT);
    assert_eq!(lab.station.next(), None);
}

#[test]
fn a_network_that_is_not_there_leaves_the_present_one_alone() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.join();
    let mut hidden = known("Attic", "12345678");
    hidden.hidden = true;
    lab.now += Duration::from_secs(60);
    lab.station.join(7, hidden, lab.now).unwrap();
    assert_eq!(lab.calls(), ["search Attic"]);
    lab.event(Event::Found);
    let failure = Err(Failure::NotFound);
    assert_eq!(lab.answers(), [Report::Answer(7, "join", failure)]);
    assert!(lab.is_joined() && lab.calls().is_empty());
}

#[test]
fn old_results_are_not_used() {
    let cafe = network("Cafe", OTHER, -60, Security::Open);
    let networks = vec![home(POINT, -50), cafe];
    let mut lab = Lab::new(networks, vec![known(NAME, PASSPHRASE)]);
    lab.join();
    lab.now += Duration::from_secs(60);
    lab.station.join(7, known("Cafe", ""), lab.now).unwrap();
    assert_eq!(lab.calls(), ["search"]);
}

#[test]
fn a_wanted_network_is_not_mixed_up_with_the_present_one() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.join();
    lab.now += Duration::from_secs(60);
    lab.station
        .join(7, known(NAME, "a new passphrase"), lab.now)
        .unwrap();
    // While the search runs, the present network gets new keys at another access point.
    let (point, wish) = (OTHER, None);
    lab.event(Event::Moved { point, wish });
    let (point, wish) = (POINT, None);
    lab.event(Event::Moved { point, wish });
    lab.message(POINT, FIRST);
    lab.message(POINT, THIRD);
    assert!(lab.is_joined() && lab.answers().is_empty());
    assert_eq!(lab.station.store().networks(), [known(NAME, PASSPHRASE)]);
    // Then those are refused, and the search still decides about the wanted one.
    let (point, wish) = (OTHER, None);
    lab.event(Event::Moved { point, wish });
    lab.event(Event::Gone(1));
    assert!(lab.answers().is_empty());
    lab.event(Event::Found);
    lab.sleep();
    lab.connected(POINT);
    lab.message(POINT, FIRST);
    lab.event(Event::Gone(15));
    let failure = Err(Failure::WrongPassphrase);
    assert_eq!(lab.answers(), [Report::Answer(7, "join", failure)]);
}

#[test]
fn only_the_right_access_point_gets_answers() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    // From an earlier connection.
    lab.message(POINT, FIRST);
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.connected(POINT);
    lab.calls();
    lab.message(OTHER, FIRST);
    assert_eq!(lab.calls(), [""; 0]);
    // It has not asked for a proof, so nothing is known about the passphrase.
    lab.event(Event::Gone(2));
    let failed = Some((NAME.into(), Failure::Refused(2)));
    assert_eq!(lab.station.state(), State::Alone(failed));
}

#[test]
fn the_present_network_is_not_interrupted() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.join();
    let present = known(NAME, PASSPHRASE);
    lab.station.join(7, present, lab.now).unwrap();
    assert_eq!(lab.answers(), [Report::Answer(7, "join", Ok(()))]);
    assert_eq!(lab.calls(), [""; 0]);
}

#[test]
fn the_radio_may_finish_before_a_connection_ends() {
    let cafe = network("Cafe", OTHER, -60, Security::Open);
    let networks = vec![home(POINT, -50), cafe];
    let (point, wish) = (POINT, None);
    let results = [
        Some(Event::Connected { point, wish }),
        Some(Event::Refused(1)),
        None,
    ];
    for result in results {
        let mut lab = Lab::new(networks.clone(), vec![known(NAME, PASSPHRASE)]);
        lab.sleep();
        lab.event(Event::Found);
        lab.sleep();
        lab.calls();
        lab.station.join(7, known("Cafe", ""), lab.now).unwrap();
        assert_eq!(lab.station.state(), State::Alone(None));
        assert_eq!(lab.calls(), [""; 0]);
        match result {
            Some(event) => lab.event(event),
            None => assert_eq!(lab.sleep(), Duration::from_secs(3)),
        }
        assert_eq!(lab.calls(), ["disconnect"]);
        assert_eq!(lab.sleep(), Duration::from_millis(500));
        assert_eq!(lab.calls(), ["connect Cafe at 3"]);
        lab.connected(OTHER);
        assert_eq!(lab.answers(), [Report::Answer(7, "join", Ok(()))]);
    }
}

#[test]
fn switching_off_also_lets_the_radio_finish() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.sleep();
    lab.event(Event::Found);
    lab.sleep();
    lab.calls();
    lab.station.switch(false, lab.now).unwrap();
    assert_eq!(lab.station.state(), State::Off);
    // On and off again changes nothing about that.
    lab.station.switch(true, lab.now).unwrap();
    lab.station.switch(false, lab.now).unwrap();
    assert_eq!(lab.calls(), [""; 0]);
    lab.connected(POINT);
    assert_eq!(lab.calls(), ["disconnect"]);
    assert!(lab.station.next().is_none() && lab.station.state() == State::Off);
}

#[test]
fn a_search_is_not_forgotten_after_a_failure() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![]);
    lab.station
        .join(1, known(NAME, PASSPHRASE), lab.now)
        .unwrap();
    lab.event(Event::Found);
    lab.sleep();
    lab.station.search(2, lab.now).unwrap();
    assert_eq!(lab.sleep(), Duration::from_secs(10));
    lab.calls();
    lab.sleep();
    assert_eq!(lab.calls(), ["search"]);
    lab.event(Event::Found);
    let failed = Report::Answer(1, "join", Err(Failure::NoAnswer));
    assert_eq!(lab.answers(), [failed, Report::Answer(2, "scan", Ok(()))]);
}

#[test]
fn nobody_waits_for_a_radio_that_is_gone() {
    let mut lab = Lab::new(vec![], vec![]);
    lab.station.search(1, lab.now).unwrap();
    lab.station
        .join(2, known(NAME, PASSPHRASE), lab.now)
        .unwrap();
    let refused = |client, word| Report::Answer(client, word, Err(Failure::NoRadio));
    let next = Station::new(lab.fake.clone(), OWN, Store::open(&lab.folder), lab.now);
    let last = std::mem::replace(&mut lab.station, next).end();
    assert_eq!(last, [refused(1, "scan"), refused(2, "join")]);
}

#[test]
fn the_last_order_counts() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![]);
    lab.station.join(1, known("Attic", ""), lab.now).unwrap();
    lab.station
        .join(2, known(NAME, PASSPHRASE), lab.now)
        .unwrap();
    assert_eq!(lab.calls(), ["search"]);
    let replaced = Report::Answer(1, "join", Err(Failure::Replaced));
    assert_eq!(lab.answers(), [replaced]);
    lab.event(Event::Found);
    lab.sleep();
    assert_eq!(lab.station.state(), State::Joining(NAME.into()));
}

#[test]
fn an_order_for_the_joined_network_ends_the_one_before() {
    let networks = vec![
        home(POINT, -50),
        network("Attic", OTHER, -60, Security::Open),
    ];
    let mut lab = Lab::new(networks, vec![known(NAME, PASSPHRASE)]);
    lab.join();
    lab.now += Duration::from_secs(60);
    lab.station.join(1, known("Attic", ""), lab.now).unwrap();
    assert_eq!(lab.calls(), ["search"]);
    lab.station
        .join(2, known(NAME, PASSPHRASE), lab.now)
        .unwrap();
    let replaced = Report::Answer(1, "join", Err(Failure::Replaced));
    assert_eq!(lab.answers(), [replaced, Report::Answer(2, "join", Ok(()))]);
    lab.event(Event::Found);
    assert_eq!(lab.calls(), [""; 0]);
    assert!(lab.is_joined());
}

#[test]
fn a_switched_off_radio_does_nothing() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.join();
    lab.station.switch(false, lab.now).unwrap();
    assert_eq!(lab.calls(), ["disconnect"]);
    assert_eq!(lab.station.state(), State::Off);
    assert_eq!(lab.station.next(), None);
    lab.station.search(1, lab.now).unwrap();
    lab.station
        .join(2, known(NAME, PASSPHRASE), lab.now)
        .unwrap();
    assert_eq!(lab.calls(), [""; 0]);
    let refused = |client, word| Report::Answer(client, word, Err(Failure::NoRadio));
    assert_eq!(lab.answers(), [refused(1, "scan"), refused(2, "join")]);
    assert!(!Store::open(&lab.folder).radio());
    lab.station.switch(true, lab.now).unwrap();
    lab.join();
}

#[test]
fn a_forgotten_network_is_left() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.join();
    assert!(!lab.station.forget(b"Attic", lab.now).unwrap());
    assert!(lab.is_joined());
    assert!(lab.station.forget(NAME.as_bytes(), lab.now).unwrap());
    assert_eq!(lab.calls(), ["disconnect"]);
    assert_eq!(
        (lab.station.state(), lab.station.next()),
        (State::Alone(None), None)
    );
}

#[test]
fn only_a_missing_radio_is_an_error() {
    let mut lab = Lab::new(vec![home(POINT, -50)], vec![known(NAME, PASSPHRASE)]);
    lab.fake.0.borrow_mut().error = Some(libc::EIO);
    lab.sleep();
    assert_eq!(lab.sleep(), Duration::from_secs(5));
    lab.fake.0.borrow_mut().error = Some(libc::ENODEV);
    lab.now += Duration::from_secs(10);
    let error = lab.station.tick(lab.now).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ENODEV));
    assert_ne!(error.kind(), ErrorKind::TimedOut);
}
