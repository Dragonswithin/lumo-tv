// SPDX-License-Identifier: GPL-2.0-or-later
//! Exercise the handoff between the independent readers and the TV worker
//! through the same two private connections as Base.
use super::*;
use crate::{logins::tests::Room, sample::Sample};
use lumo_line::{
    page::{Order, Page},
    player, server,
};
use std::io::{BufRead, BufReader, Write};
use std::os::{fd::AsFd, unix::net::UnixStream};

const HANDLE: &str = "abcdeffedcba0000abcdeffedcba0000";

#[test]
fn live_art_and_one_use_selection_travel_through_the_private_service() {
    let lab = Room::new("phone-launch");
    let mut server = Server::private(&lab.0).unwrap();
    let connect = || UnixStream::connect(server::socket(&lab.0)).unwrap();
    let mut owner = connect();
    let mut service = Service::new(
        Box::new(Sample::default()),
        lab.0.join("media"),
        server::user_of(&owner).unwrap(),
        lab.access(),
    )
    .unwrap();
    writeln!(owner, "{}", player::Order::Visit(29, None).line()).unwrap();
    let mut send = |name: &str| {
        let mut peer = connect();
        writeln!(peer, "{}", Order::Page(name.into()).line()).unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            service.run(&mut server).unwrap();
            if lumo_line::wait(&[peer.as_fd()], Duration::from_millis(2)).unwrap()[0] {
                break;
            }
            assert!(Instant::now() < until);
        }
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut lines = Vec::new();
        for line in BufReader::new(peer).lines() {
            let s = line.unwrap();
            if s.starts_with("{\"done\":") {
                break;
            }
            if s.starts_with("{\"failed\":") {
                return vec![];
            }
            lines.push(s);
        }
        lines
    };
    let query = |mut body: Value, seq: u32, radio: u8| {
        body["VISIT"] = HANDLE.into();
        body["VERSION"] = 1.into();
        body["SEQ"] = seq.into();
        format!("library 29 {radio} {body}")
    };
    let data = |lines: Vec<String>| serde_json::from_str::<Value>(&lines[0]).unwrap();
    let root = data(send(&query(
        json!({"OP":"LIST","REF":"ROOT","LIMIT":8,"OFFSET":0}),
        1,
        0,
    )));
    let list = data(send(&query(
        json!({"OP":"SEARCH","REF":root["ROWS"][0]["REF"],"QUERY":"Harbor Wall","LIMIT":8,"OFFSET":0}),
        2,
        0,
    )));
    let reference = &list["ROWS"][0]["REF"];
    let art = json!({"OP":"ART","REF":reference});
    assert_eq!(
        data(send(&query(art.clone(), 3, 1)))["STATE"],
        "UNAVAILABLE"
    );
    let cover = data(send(&query(art, 4, 0)));
    assert_eq!(cover["STATE"], "ART");
    assert!(cover["JPEG"].as_str().unwrap().starts_with("/9j/"));
    let play = json!({"OP":"PLAY","LIST":list["LIST"],"REF":reference,"MODE":"START"});
    let selection = data(send(&query(play.clone(), 5, 1)));
    assert_eq!(selection["STATE"], "OPEN");
    let address = player::address(29, selection["PAGE"].as_str().unwrap());
    // The old page can still reload on Back before the handoff.
    let old = player::address(29, player::ROOT);
    assert!(Page::read(&send(&old), &old).is_some());
    let open = Page::read(&send(&address), &address).unwrap();
    assert_eq!(open.rows[0].id, "start");
    let next = data(send(&query(play, 6, 0)));
    assert_eq!(next["STATE"], "OPEN");
    let next = player::address(29, next["PAGE"].as_str().unwrap());
    assert_ne!(address, next);
    writeln!(owner, "{}", json!({"order":"library-end","visit":HANDLE})).unwrap();
    assert!(send(&next).is_empty());
    assert!(service.transport.playing().is_none());
}
