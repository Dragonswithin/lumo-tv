// SPDX-License-Identifier: GPL-2.0-or-later
//! Every row of "When something goes wrong" in the contract, with the real base, the real
//! connection of Phone Control and a phone that does its own sums. Only the radio is missing:
//! the phone is at the private socket, where the base passes its bytes on.
use super::*;
use crate::api::tests::{Lab, request};
use crate::bluetooth::{Door, Remote};
use crate::identity::tests::pair;
use crate::store::tests::Scratch;
use crate::{keys, pairing};
use lumo_base::guest::Reply as Heard;
use lumo_base::keys::{Button, Key};
use lumo_base::settings::general::{BLUETOOTH, CONTROL_WITHOUT_WIFI, NETWORK, PHONE_CONTROL};
use lumo_base::tv::Tv;
use lumo_line::transport::{LIMIT, Replies};
use ring::hmac;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection};
use std::io::{ErrorKind, Read, Write};
use std::net::Ipv4Addr;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

const DOWN: Key = Key::Button(Button::Quieter);
const CHOOSE: Key = Key::Button(Button::Input);
const POWER: &str = "/state/device/power_mode";
const NEW: (&str, &str) = ("phone-2", "Küche");
const NOT_FINISHED: &str = "The phone didn’t finish. Show a new code.";
const ENDED: &str = "The code has ended. Show a new one.";

/// A TV, somebody in front of it with its three buttons, and whoever comes over Bluetooth.
struct Room {
    lab: Lab,
    remote: Remote,
    folder: Scratch,
    client: Arc<ClientConfig>,
    /// What a camera read last.
    secret: [u8; 16],
}

/// One phone with a connection.
struct Link {
    pipe: UnixStream,
    replies: Replies,
    tls: ClientConnection,
    text: Vec<u8>,
    ended: bool,
}

impl Room {
    fn new(name: &str) -> Self {
        let folder = Scratch::new(&format!("{name}-pipe"));
        let mut private = std::fs::DirBuilder::new();
        private.mode(0o700).create(folder.path()).unwrap();
        let (config, client) = pair();
        let remote = Door::bind(folder.path()).unwrap().serve(config);
        let room = Self {
            lab: Lab::new(name),
            remote,
            folder,
            client,
            secret: [0; 16],
        };
        room.tv(|tv, _| tv.found(vec![&NETWORK, &PHONE_CONTROL, &BLUETOOTH]));
        room
    }

    fn now(&self) -> Instant {
        Instant::now() + self.lab.base.borrow().ahead
    }

    fn tv<T>(&self, act: impl FnOnce(&mut Tv, Instant) -> T) -> T {
        let now = self.now();
        act(&mut self.lab.base.borrow_mut().tv, now)
    }

    /// Both programs do what they have to do now.
    fn turn(&mut self) {
        let now = self.now();
        self.remote.follow(now, &mut self.lab.interface);
        self.lab.interface.go_on(now);
        for _ in 0..3 {
            let asks = self.tv(|tv, now| {
                tv.pass(now);
                tv.asks()
            });
            for ask in asks {
                let line = ask.order.line();
                // Any other question is about a page of the menu.
                let Some(lines) = self.lab.interface.setup_page(&line, now) else {
                    continue;
                };
                if let Some(code) = lines.first().filter(|line| line.contains("\"code\"")) {
                    let code: Value = serde_json::from_str(code).unwrap();
                    let bytes = lumo_line::json::read_hex(code["code"].as_str().unwrap()).unwrap();
                    self.secret = bytes[..16].try_into().unwrap();
                    assert_eq!(bytes[16..], digest(&SHA256, b"a certificate").as_ref()[..]);
                }
                let lines = Some(lines);
                self.tv(|tv, now| tv.hear_guest(&Heard { ask, lines }, now));
            }
        }
    }

    fn wait(&mut self, seconds: u64) {
        for _ in 0..seconds * 2 {
            self.lab.base.borrow_mut().ahead += Duration::from_millis(500);
            self.turn();
        }
    }

    fn press(&mut self, keys: &[Key]) {
        for key in keys {
            self.tv(|tv, now| {
                tv.physical_press(*key, now);
                tv.release();
            });
            self.turn();
        }
    }

    /// Show Code, the first row of the page.
    fn show(&mut self) {
        self.press(&[CHOOSE]);
        self.tv(|tv, _| tv.lab_radio(Some([0xc1, 2, 3, 4, 5, 6])));
        self.turn();
        assert!(self.tv(|tv, _| tv.lab_shows_code()));
    }

    fn with_code(name: &str) -> Self {
        let mut room = Self::new(name);
        room.tv(|tv, now| tv.offer_phone_setup(now));
        room.show();
        room
    }

    /// Somebody looks at the question for a second and presses these keys.
    fn answers(&mut self, keys: &[Key]) {
        self.tv(|tv, now| tv.lab_drawn(now));
        self.wait(1);
        self.press(keys);
    }

    fn link(&mut self) -> Link {
        let pipe = UnixStream::connect(self.folder.path().join("bluetooth")).unwrap();
        pipe.set_nonblocking(true).unwrap();
        let name = ServerName::from(Ipv4Addr::LOCALHOST);
        let mut link = Link {
            pipe,
            replies: Replies::default(),
            tls: ClientConnection::new(self.client.clone(), name).unwrap(),
            text: Vec::new(),
            ended: false,
        };
        for _ in 0..10 {
            self.carry(&mut link);
        }
        link
    }

    /// Carry everything between the two ends once.
    fn carry(&mut self, link: &mut Link) {
        while link.tls.wants_write() && !link.ended {
            link.ended = link.tls.write_tls(&mut link.pipe).is_err();
        }
        self.turn();
        let mut bytes = [0; LIMIT];
        loop {
            match link.replies.take(&mut link.pipe, &mut bytes) {
                Ok(None) => {}
                Ok(Some((count, _))) => {
                    let mut wire = &bytes[..count];
                    while !wire.is_empty() {
                        link.tls.read_tls(&mut wire).unwrap();
                        link.tls.process_new_packets().unwrap();
                    }
                }
                Err(error) => {
                    link.ended |= error.kind() != ErrorKind::WouldBlock;
                    break;
                }
            }
        }
        // An end without the farewell of TLS is an error here, after what came before it.
        let _ = link.tls.reader().read_to_end(&mut link.text);
    }

    fn ask(&mut self, link: &mut Link, key: &str, uri: &str, body: &str) -> (u16, Value) {
        let method = if body.is_empty() { "GET" } else { "PUT" };
        let auth = match key {
            "" => String::new(),
            key => format!("AUTH: {key}\r\n"),
        };
        let length = body.len();
        let head = format!("{method} {uri} HTTP/1.1\r\nHost: lumo\r\n{auth}");
        let all = format!("{head}Content-Length: {length}\r\n\r\n{body}");
        link.tls.writer().write_all(all.as_bytes()).unwrap();
        for _ in 0..20 {
            self.carry(link);
            let text = String::from_utf8(link.text.clone()).unwrap();
            if let Some((head, body)) = text.split_once("\r\n\r\n")
                && let Ok(body) = serde_json::from_str(body)
            {
                link.text.clear();
                self.carry(link);
                return (head[9..12].parse().unwrap(), body);
            }
        }
        panic!("no answer to {uri}");
    }

    /// One step of the contract. The answer is its state, or why not.
    fn step(&mut self, link: &mut Link, key: &str, body: Value) -> (String, Value) {
        let (code, answer) = self.ask(link, key, PATH, &body.to_string());
        assert_eq!(code, 200);
        let result = answer["STATUS"]["RESULT"].as_str().unwrap().to_owned();
        if result != "SUCCESS" {
            assert!(answer.get("ITEM").is_none());
            return (result, Value::Null);
        }
        assert_eq!(answer["ITEM"]["VERSION"], 1);
        let state = answer["ITEM"]["STATE"].as_str().unwrap().to_owned();
        (state, answer["ITEM"].clone())
    }

    fn op(&mut self, link: &mut Link, op: &str) -> (String, Value) {
        self.step(link, "", json!({"VERSION": 1, "OP": op}))
    }

    fn finish(&mut self, link: &mut Link, key: &str) -> (String, Value) {
        self.step(link, key, json!({"VERSION": 1, "OP": "FINISH"}))
    }

    /// The sums of the contract, apart from `proof`. The answer has the number too.
    fn sums(&self, link: &Link, (id, name): (&str, &str)) -> (Value, String) {
        let channel = link
            .tls
            .export_keying_material([0; 32], b"EXPERIMENTAL lumo setup 1", None);
        let mut bound = [&[0][..], &channel.unwrap()].concat();
        for text in [id, name] {
            bound.extend((text.len() as u16).to_be_bytes());
            bound.extend(text.as_bytes());
        }
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.secret);
        let sign = |label: &[u8]| hmac::sign(&key, &[label, &bound].concat());
        let proof = hex(sign(b"lumo setup proof 1").as_ref());
        let first = sign(b"lumo setup number 1").as_ref()[..4]
            .try_into()
            .unwrap();
        let number = format!("{:04}", u32::from_be_bytes(first) % 10_000);
        let body = json!({"VERSION": 1, "OP": "PROVE", "DEVICE_ID": id,
            "DEVICE_NAME": name, "PROOF": proof});
        (body, number)
    }

    fn prove(&mut self, link: &mut Link, who: (&str, &str)) -> String {
        let (body, number) = self.sums(link, who);
        let (state, _) = self.step(link, "", body);
        if state == "ASKING" {
            let known = self.lab.interface.phones.list();
            let again = known.iter().any(|phone| phone.id == who.0);
            assert_eq!(self.tv(|tv, _| tv.lab_question()), Some((number, again)));
        }
        state
    }

    /// A phone has proved itself and waits.
    fn asking(name: &str, who: (&str, &str)) -> (Self, Link) {
        let mut room = Self::with_code(name);
        let mut link = room.link();
        assert_eq!(room.prove(&mut link, who), "ASKING");
        (room, link)
    }

    /// Somebody has allowed it, and the phone has its key.
    fn allowed(name: &str, who: (&str, &str)) -> (Self, Link, String) {
        let (mut room, mut link) = Self::asking(name, who);
        room.answers(&[DOWN, CHOOSE]);
        let (state, item) = room.op(&mut link, "WAIT");
        assert_eq!(state, "ALLOWED");
        let key = item["AUTH_TOKEN"].as_str().unwrap().to_owned();
        assert_eq!(key.len(), 64);
        (room, link, key)
    }

    fn knows(&self, key: &str) -> bool {
        self.lab.interface.phones.find(key).is_some()
    }

    fn message(&self) -> &'static str {
        self.tv(|tv, _| tv.lab_message()).unwrap_or_default()
    }

    /// Nothing of the new phone is left, and Bluetooth is as before.
    fn is_as_before(&mut self) {
        self.wait(4);
        assert!(!self.lab.interface.setup.is_open());
        assert!(self.knows(self.lab.key()));
        assert_eq!(self.lab.interface.phones.list().len(), 1);
        assert!(!self.file().contains(NEW.0));
        self.tv(|tv, _| {
            assert_eq!(tv.value(&CONTROL_WITHOUT_WIFI), 0);
            assert!(!tv.setup_holds_radio());
        });
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.lab.scratch.path().join("phones.json")).unwrap()
    }
}

#[test]
fn a_phone_pairs_without_a_network_and_controls_the_tv() {
    let (mut room, mut link) = Room::asking("setup-whole", NEW);
    // It has the right to ask for the state, and for nothing else.
    assert_eq!(room.op(&mut link, "WAIT").0, "ASKING");
    room.answers(&[DOWN, CHOOSE]);
    let (state, item) = room.op(&mut link, "WAIT");
    let key = item["AUTH_TOKEN"].as_str().unwrap().to_owned();
    assert_eq!(
        (state.as_str(), room.op(&mut link, "WAIT").1),
        ("ALLOWED", item)
    );
    assert!(!room.knows(&key) && !room.file().contains(NEW.0));
    assert_eq!(room.tv(|tv, _| tv.value(&CONTROL_WITHOUT_WIFI)), 0);
    for _ in 0..2 {
        let (state, item) = room.finish(&mut link, &key);
        assert_eq!(state, "PAIRED");
        assert_eq!(item["SERIAL"], room.lab.interface.device.serial);
        assert!(item["NAME"].is_string() && item["MODEL"].is_string());
    }
    assert!(!room.file().contains(&key), "only its digest");
    assert!(room.lab.interface.phones.is_unfinished(NEW.0));
    assert_eq!(room.tv(|tv, _| tv.value(&CONTROL_WITHOUT_WIFI)), 1);
    assert_eq!(room.message(), "Lumo Remote can control this TV now.");
    // The first ordinary request on the same connection.
    let up = r#"{"KEYLIST":[{"CODESET":3,"CODE":8,"ACTION":"KEYPRESS"}]}"#;
    for (uri, body) in [(POWER, ""), (keys::PATH, up)] {
        let (code, answer) = room.ask(&mut link, &key, uri, body);
        assert_eq!(
            (code, &answer["STATUS"]["RESULT"]),
            (200, &json!("SUCCESS"))
        );
    }
    assert!(!room.lab.interface.phones.is_unfinished(NEW.0));
    assert!(!link.ended);
    // The code is used up.
    assert_eq!(room.prove(&mut link, NEW), "BLOCKED");
}

#[test]
fn an_expired_a_closed_and_a_used_code_are_blocked() {
    // No code has ever been there.
    let mut room = Room::new("setup-none");
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "BLOCKED");
    assert!(link.ended);
    let mut room = Room::with_code("setup-closed");
    room.press(&[Key::Back]);
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "BLOCKED");
    // A photo of the last code while the next one is there.
    let old = room.secret;
    room.tv(|tv, now| tv.offer_phone_setup(now));
    room.show();
    let new = std::mem::replace(&mut room.secret, old);
    assert_ne!(new, old);
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "CHALLENGE_INCORRECT");
    room.secret = new;
    room.wait(119);
    assert!(room.tv(|tv, _| tv.lab_shows_code()));
    room.wait(2);
    assert_eq!(room.message(), ENDED);
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "BLOCKED");
    room.is_as_before();
    // Used, and refused.
    let (mut room, mut link) = Room::asking("setup-used", NEW);
    room.answers(&[CHOOSE]);
    assert_eq!(room.op(&mut link, "WAIT").0, "PAIRING_DENIED");
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "BLOCKED");
    room.is_as_before();
}

#[test]
fn a_wrong_proof_ends_the_link_and_the_third_one_the_code() {
    let mut room = Room::with_code("setup-wrong");
    // The proof of one connection is worth nothing on another.
    let first = room.link();
    let (copied, _) = room.sums(&first, NEW);
    drop(first);
    room.turn();
    for (turn, expected) in ["CHALLENGE_INCORRECT", "CHALLENGE_INCORRECT"]
        .iter()
        .enumerate()
    {
        let mut link = room.link();
        assert_eq!(
            room.step(&mut link, "", copied.clone()).0,
            *expected,
            "{turn}"
        );
        assert!(link.ended && room.tv(|tv, _| tv.lab_shows_code()));
    }
    let mut link = room.link();
    assert_eq!(
        room.step(&mut link, "", copied).0,
        "MAX_CHALLENGES_EXCEEDED"
    );
    assert!(link.ended);
    assert_eq!(room.message(), ENDED);
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "BLOCKED");
    room.is_as_before();
}

#[test]
fn two_wrong_proofs_do_not_stop_the_right_phone() {
    let mut room = Room::with_code("setup-two-wrong");
    for bad in ["", "00"] {
        let mut link = room.link();
        let (mut body, _) = room.sums(&link, NEW);
        body["PROOF"] = bad.into();
        assert_eq!(room.step(&mut link, "", body).0, "CHALLENGE_INCORRECT");
    }
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "ASKING");
}

#[test]
fn whoever_is_faster_gets_the_question_and_the_other_phone_no_number() {
    let (mut room, mut stranger) = Room::asking("setup-faster", ("stranger", "Elsewhere"));
    // The TV holds one link, so the second phone has none at all.
    let own = room.link();
    assert!(own.ended && own.tls.is_handshaking());
    assert_eq!(room.op(&mut stranger, "WAIT").0, "ASKING");
    room.answers(&[CHOOSE]);
    assert_eq!(room.op(&mut stranger, "WAIT").0, "PAIRING_DENIED");
    assert!(stranger.ended);
    let mut own = room.link();
    assert_eq!(room.prove(&mut own, NEW), "BLOCKED");
    room.is_as_before();
}

#[test]
fn a_paired_phone_hears_busy_and_costs_the_code_nothing() {
    // Lumo Remote 1.8.0 does not know this rule. It asks for the state and tries again.
    let mut room = Room::with_code("setup-busy");
    let key = room.lab.key().to_owned();
    for _ in 0..5 {
        let mut old = room.link();
        let (code, answer) = room.ask(&mut old, &key, POWER, "");
        assert_eq!((code, &answer["STATUS"]["RESULT"]), (200, &json!("BUSY")));
        assert!(old.ended, "closed at once");
    }
    // A key that nobody knows gets no other answer than ever.
    let mut other = room.link();
    assert_eq!(room.ask(&mut other, "0123", POWER, "").0, 403);
    drop(other);
    room.turn();
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "ASKING");
    room.answers(&[CHOOSE]);
    assert_eq!(room.op(&mut link, "WAIT").0, "PAIRING_DENIED");
    let mut old = room.link();
    assert_eq!(room.ask(&mut old, &key, POWER, "").0, 200);
    assert!(!old.ended, "its key is as good as before");
    room.is_as_before();
}

#[test]
fn a_link_lost_before_the_proof_leaves_the_code() {
    let mut room = Room::with_code("setup-lost-early");
    drop(room.link());
    room.turn();
    // Nobody proves anything for five seconds.
    let mut silent = room.link();
    room.wait(5);
    room.carry(&mut silent);
    assert!(silent.ended && room.tv(|tv, _| tv.lab_shows_code()));
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "ASKING");
}

#[test]
fn a_link_lost_during_the_question_closes_it() {
    let (mut room, link) = Room::asking("setup-lost", NEW);
    drop(link);
    room.turn();
    assert!(room.tv(|tv, _| tv.lab_question()).is_none());
    assert_eq!(room.message(), NOT_FINISHED);
    let mut link = room.link();
    assert_eq!(room.op(&mut link, "WAIT").0, "BLOCKED");
    room.is_as_before();
    // The link is there, but the phone asks nothing any more.
    let (mut room, mut link) = Room::asking("setup-silent", NEW);
    room.wait(4);
    assert_eq!(room.op(&mut link, "WAIT").0, "ASKING");
    room.wait(4);
    assert!(room.tv(|tv, _| tv.lab_question()).is_some());
    room.wait(2);
    assert_eq!(room.message(), NOT_FINISHED);
    room.carry(&mut link);
    assert!(link.ended);
    room.is_as_before();
}

#[test]
fn a_minute_without_an_answer_is_a_no() {
    let (mut room, mut link) = Room::asking("setup-minute", NEW);
    for _ in 0..59 {
        room.wait(1);
        assert_eq!(room.op(&mut link, "WAIT").0, "ASKING");
    }
    room.wait(1);
    assert_eq!(room.op(&mut link, "WAIT").0, "PAIRING_DENIED");
    assert!(link.ended);
    assert_eq!(room.message(), ENDED);
    room.is_as_before();
}

#[test]
fn a_full_list_is_said_before_the_question() {
    let mut room = Room::with_code("setup-full");
    let phones = &mut room.lab.interface.phones;
    for number in 0.. {
        if !phones.has_room(NEW.0) {
            break;
        }
        phones.add(&format!("other-{number}"), "Another").unwrap();
    }
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, NEW), "TOO_MANY_PAIRED_DEVICES");
    assert!(link.ended && room.tv(|tv, _| tv.lab_question()).is_none());
    assert_eq!(
        room.message(),
        "Too many devices are paired. Remove one first."
    );
    // One of them can still renew its key.
    room.show();
    let mut link = room.link();
    assert_eq!(room.prove(&mut link, ("other-0", "Another")), "ASKING");
}

#[test]
fn the_phone_or_the_tv_can_give_up() {
    let (mut room, mut link) = Room::asking("setup-cancel", NEW);
    assert_eq!(room.op(&mut link, "CANCEL").0, "CLOSED");
    assert!(link.ended);
    assert_eq!(room.message(), NOT_FINISHED);
    room.is_as_before();
    let (mut room, mut link) = Room::asking("setup-back", NEW);
    room.press(&[Key::Back]);
    room.carry(&mut link);
    assert!(link.ended);
    room.is_as_before();
}

#[test]
fn a_key_is_worth_nothing_after_standby_or_twenty_seconds() {
    let (mut room, mut link, key) = Room::allowed("setup-standby", NEW);
    room.press(&[Key::Off]);
    room.carry(&mut link);
    let mut link = room.link();
    assert_eq!(room.finish(&mut link, &key).0, "BLOCKED");
    room.is_as_before();
    let (mut room, link, key) = Room::allowed("setup-twenty", NEW);
    drop(link);
    room.wait(19);
    assert!(room.tv(|tv, _| tv.lab_waits()));
    room.wait(2);
    assert_eq!(room.message(), NOT_FINISHED);
    let mut link = room.link();
    assert_eq!(room.finish(&mut link, &key).0, "BLOCKED");
    room.is_as_before();
}

#[test]
fn a_phone_that_loses_its_link_after_allow_comes_back_for_its_key() {
    let (mut room, link, key) = Room::allowed("setup-back-again", NEW);
    drop(link);
    room.turn();
    // The worker of the radio has ended as well, and there is a new one.
    room.tv(|tv, _| tv.lab_radio(None));
    room.turn();
    assert!(room.tv(|tv, _| tv.lab_waits()));
    let mut link = room.link();
    let wrong = "0".repeat(64);
    assert_eq!(room.finish(&mut link, &wrong).0, "BLOCKED");
    let mut link = room.link();
    assert_eq!(room.finish(&mut link, &key).0, "PAIRED");
    // Nobody heard that, so it asks again.
    drop(link);
    room.turn();
    let mut link = room.link();
    assert_eq!(room.finish(&mut link, &key).0, "PAIRED");
    assert_eq!(room.lab.interface.phones.list().len(), 2);
    assert_eq!(room.tv(|tv, _| tv.value(&CONTROL_WITHOUT_WIFI)), 1);
}

#[test]
fn each_half_of_a_pairing_can_be_repeated() {
    // The base ends between the key and the switch.
    let (mut room, mut link, key) = Room::allowed("setup-half", NEW);
    room.lab.base.borrow_mut().runs = false;
    assert_eq!(room.finish(&mut link, &key).0, "BUSY");
    assert!(link.ended && room.knows(&key));
    room.lab.base.borrow_mut().runs = true;
    let mut link = room.link();
    assert_eq!(room.finish(&mut link, &key).0, "PAIRED");
    assert_eq!(room.tv(|tv, _| tv.value(&CONTROL_WITHOUT_WIFI)), 1);
    // The list of phones cannot be written. The key is as good as before for its time.
    let (mut room, mut link, key) = Room::allowed("setup-list", NEW);
    let draft = room.lab.scratch.path().join("phones.new");
    let before = room.file();
    std::fs::create_dir(&draft).unwrap();
    assert_eq!(room.finish(&mut link, &key).0, "FAILURE");
    assert!(!room.knows(&key) && room.file() == before);
    assert_eq!(room.tv(|tv, _| tv.value(&CONTROL_WITHOUT_WIFI)), 0);
    std::fs::remove_dir(&draft).unwrap();
    assert_eq!(room.finish(&mut link, &key).0, "PAIRED");
}

#[test]
fn a_switch_that_cannot_be_saved_takes_only_the_new_key_away() {
    // The same phone as the one that is paired already.
    let (mut room, mut link, key) = Room::allowed("setup-undo", ("phone-1", "A phone"));
    let old = room.lab.key().to_owned();
    room.lab.base.borrow_mut().saves = false;
    assert_eq!(room.finish(&mut link, &key).0, "BLOCKED");
    assert!(!room.knows(&key) && room.knows(&old));
    assert_eq!(room.message(), "The TV can’t save a phone right now.");
    room.lab.base.borrow_mut().saves = true;
    let mut link = room.link();
    assert_eq!(room.finish(&mut link, &key).0, "BLOCKED");
    room.is_as_before();
}

#[test]
fn a_phone_that_pairs_again_keeps_its_old_key_until_it_uses_the_new_one() {
    let (mut room, mut link, key) = Room::allowed("setup-again", ("phone-1", "A phone"));
    let old = room.lab.key().to_owned();
    assert_eq!(room.finish(&mut link, &key).0, "PAIRED");
    assert!(room.knows(&key) && room.knows(&old));
    assert_eq!(room.ask(&mut link, &key, POWER, "").0, 200);
    assert!(room.knows(&key) && !room.knows(&old));
    assert_eq!(room.lab.interface.phones.list().len(), 1);
}

#[test]
fn the_network_an_older_protocol_and_a_pin_have_no_part_in_it() {
    let mut room = Room::with_code("setup-network");
    let key = room.lab.key().to_owned();
    let link = room.link();
    let (body, _) = room.sums(&link, NEW);
    let body = body.to_string();
    let now = room.now();
    let api = &mut room.lab.interface;
    // Over Wi-Fi nobody has even heard of this path.
    let answer = api.answer(&request(None, "PUT", PATH, &body), now);
    assert_eq!(answer.code, 403);
    let answer = api.answer(&request(Some(&key), "PUT", PATH, &body), now);
    assert_eq!(answer.body["STATUS"]["RESULT"], "URI_NOT_FOUND");
    let own = &mut Visit::default();
    let answer = api.set_up(&request(None, "PUT", PATH, &body), now, own, None);
    assert_eq!((answer.reply.code, answer.last), (403, true));
    let start = json!({"DEVICE_ID": "other", "DEVICE_NAME": "Other"}).to_string();
    let answer = api.answer(&request(None, "PUT", pairing::START, &start), now);
    assert_eq!(answer.body["STATUS"]["RESULT"], "BLOCKED");
    assert!(api.pairing.deadline().is_none());
    assert!(room.tv(|tv, _| tv.lab_shows_code() && tv.pin().is_none()));
    drop(link);
    room.turn();
    // Nothing that is not of the contract counts as a try or as a step.
    for (body, expected) in [
        (json!({"VERSION": 2, "OP": "PROVE"}), "INVALID_PARAMETER"),
        (json!({"VERSION": 1, "OP": "ALLOW"}), "INVALID_PARAMETER"),
        (json!({"VERSION": 1, "OP": "PROVE"}), "INVALID_PARAMETER"),
        (json!({"VERSION": 1, "OP": "WAIT"}), "BLOCKED"),
        (json!({"VERSION": 1, "OP": "FINISH"}), "BLOCKED"),
        (json!({"VERSION": 1, "OP": "CANCEL"}), "BLOCKED"),
    ] {
        let mut link = room.link();
        assert_eq!(room.step(&mut link, "", body).0, expected);
        assert!(link.ended && room.tv(|tv, _| tv.lab_shows_code()));
    }
}

#[test]
fn a_code_that_the_tv_forgot_ends_here_as_well() {
    let (mut room, link) = Room::asking("setup-forgotten", NEW);
    room.lab.base.borrow_mut().runs = false;
    let now = room.now();
    let api = &mut room.lab.interface;
    assert!(api.deadline().unwrap() <= now + SILENCE);
    api.expire_setup(now + SILENCE);
    assert!(!api.setup.is_open());
    drop(link);
    let mut room = Room::with_code("setup-forgotten-code");
    let now = room.now();
    room.lab.interface.expire_setup(now + CODE);
    assert!(!room.lab.interface.setup.is_open());
}
