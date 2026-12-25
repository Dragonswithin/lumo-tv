// SPDX-License-Identifier: GPL-2.0-or-later
//! Throws damaged messages at the program. Everybody in the home network can send it some,
//! and everybody in the range of the radio can describe a network to it. One panic would
//! take the network away from the TV.
//!
//! `lumo_line::dice` has the chance for this. The tests of `handshake`, `clock`, `neighbor`
//! and `way` use it, too.
use crate::dhcp::{Change, Client};
use crate::lease::answer;
use crate::network::{AES, Network, wish};
use crate::order::{Order, networks};
use crate::packet::{unwrap, wrap};
use lumo_line::dice::{Dice, rounds};
use lumo_line::json::{read_name, show_name};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::{Duration, Instant};

#[test]
fn the_tv_gets_an_address_after_any_messages() {
    const SERVER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
    const ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 9);
    let options: [(u8, &[u8]); 9] = [
        (54, &SERVER.octets()),
        (51, &[0, 0, 3, 32]),
        (58, &[0, 0, 1, 144]),
        (59, &[0, 0, 2, 188]),
        (1, &[255, 255, 255, 0]),
        (3, &SERVER.octets()),
        (6, &[10, 0, 0, 1, 9, 9, 9, 9]),
        (15, b"home.lan"),
        (42, &SERVER.octets()),
    ];
    let mut dice = Dice::new();
    let mut now = Instant::now();
    let mut client = Client::new([2, 3, 4, 5, 6, 7], Some("tv".into()), None, 1000, now);
    let mut question = Vec::new();
    for _ in 0..rounds(20_000) {
        now += Duration::from_millis(dice.below(5000) as u64);
        if let Some(send) = client.tick(now).send {
            question = send.message;
        }
        // An offer, a lease or a refusal.
        let mut message = answer(&question, *dice.pick(&[2, 5, 5, 6]), ADDRESS, &options);
        dice.damage(&mut message);
        client.take(&message, now);
        let ends = [67, 68].map(|port| SocketAddrV4::new(SERVER, port));
        let mut packet = wrap(ends[0], ends[1], &message);
        assert_eq!(unwrap(&packet), Some(&message[..]));
        dice.damage(&mut packet);
        unwrap(&packet);
    }
    // Only the true server speaks now. The client can have a lease for many years, so the
    // time goes on to its next question.
    let got = (0..20).find_map(|_| {
        now = now.max(client.next());
        let question = client.tick(now).send?.message;
        let kind = if question[242] == 1 { 2 } else { 5 };
        let answer = answer(&question, kind, ADDRESS, &options);
        client.take(&answer, now).change
    });
    let Some(Change::Got(lease)) = got else {
        panic!("no address");
    };
    assert_eq!(
        (lease.address.address, lease.router),
        (ADDRESS, Some(SERVER))
    );
}

#[test]
fn any_radio_network_can_be_shown() {
    let name = b"\0\x04Home";
    let first = [221, 6, 0, 0x50, 0xf2, 1, 1, 0];
    let mut dice = Dice::new();
    let mut found = Vec::new();
    for _ in 0..rounds(20_000) {
        let mut list = [&name[..], &wish(AES), &first].concat();
        dice.damage(&mut list);
        let abilities = dice.below(1 << 16) as u16;
        let network = Network::read([2; 6], 5180, -50, abilities, &list);
        let shown = show_name(&network.name);
        assert_eq!(read_name(&shown).as_ref(), Some(&network.name));
        found.push(network);
    }
    for found in found.chunks(500) {
        let line = networks(found, &[b"Home".to_vec()]).to_string();
        assert!(!line.contains(char::is_control));
    }
}

#[test]
fn an_order_can_be_anything() {
    let mut dice = Dice::new();
    let orders = [
        r#"{"order":"join","name":"Home","passphrase":"12345678","hidden":true}"#,
        r#"{"order":"forget","name":"hex:00ff"}"#,
        r#"{"order":"state", "n":-5, "k":null, "e":"\ud83d\ude00\n"}"#,
    ];
    for _ in 0..rounds(20_000) {
        let mut line = dice.pick(&orders).as_bytes().to_vec();
        dice.damage(&mut line);
        if let Some(order) = Order::read(&String::from_utf8_lossy(&line)) {
            assert!(!order.word().is_empty());
        }
    }
}
