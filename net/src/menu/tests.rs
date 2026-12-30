// SPDX-License-Identifier: GPL-2.0-or-later
//! What a person sees and does on the pages, from the first look to a connection.
mod address;
mod check;
mod person;

use super::*;
use crate::firewall::Guard;
use lumo_line::page::Value;
use person::{Person, RADIO, WPA2, join, network, went_to};
use std::net::Ipv4Addr;

const PASSWORD: &str = "a phrase for the lab";
const CABLE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);

#[test]
fn the_first_page_says_what_connects_the_tv() {
    let mut person = Person::new();
    let alone = ["Connection: Not Connected", "Wi-Fi: Not Connected >"];
    assert_eq!(person.rows(""), alone);
    person.cable = true;
    assert_eq!(person.rows("")[0], "Connection: Connecting");
    person.cable_address = Some(CABLE);
    let cable = [
        "Connection: Cable",
        "Address: 192.0.2.7 >",
        "Wi-Fi: Not Connected >",
        "Connection Test:  >",
    ];
    assert_eq!(person.rows(""), cable);
    assert_eq!(person.page("").summary, "Cable");
    person.joins("Home");
    assert_eq!(person.rows("")[2], "Wi-Fi: Home >");
    (person.cable, person.cable_address) = (false, None);
    let radio = [
        "Connection: Home",
        "Address: 198.51.100.8 >",
        "Wi-Fi: Home >",
        "Connection Test:  >",
    ];
    assert_eq!(person.rows(""), radio);
    assert_eq!(person.page("").summary, "Home");
    person.radio_address = None;
    let waiting = ["Connection: Connecting", "Wi-Fi: Connecting >"];
    assert_eq!(person.rows(""), waiting);
    for (air, summary) in [(State::Off, "Off"), (State::Missing, "Not Ready")] {
        person.air = air;
        assert_eq!(person.rows("")[1], format!("Wi-Fi: {summary} >"));
    }
    assert!(person.menu.orders().is_empty(), "nobody looks at the list");
}

#[test]
fn blocked_packets_count_from_the_opening_of_network() {
    let mut person = Person::new();
    person.firewall = Some(Guard::On);
    person.dropped = Some(17);
    let no_count = |page: lumo_line::page::Page| page.rows.iter().all(|row| row.id != "drops");
    assert!(no_count(person.page("")));
    let read = |p: &mut Person, page| p.row(page, "drops").value;
    assert_eq!(read(&mut person, "drops 1"), Value::Fact("17 (+0)".into()));
    person.dropped = Some(445);
    assert_eq!(
        read(&mut person, "drops 1"),
        Value::Fact("445 (+428)".into())
    );
    assert_eq!(read(&mut person, "drops 2"), Value::Fact("445 (+0)".into()));
    person.dropped = Some(2);
    assert_eq!(read(&mut person, "drops 2"), Value::Fact("2 (+0)".into()));
    person.dropped = Some(u64::MAX);
    assert_eq!(
        read(&mut person, "drops 2"),
        Value::Fact("999999+ (+999999+)".into())
    );
    person.dropped = None;
    assert!(no_count(person.page("drops 2")));
    person.dropped = Some(3);
    for state in [Some(Guard::Off), Some(Guard::Broken), None] {
        person.firewall = state;
        assert!(no_count(person.page("drops 2")));
    }
}

#[test]
fn the_firewall_has_a_switch_where_there_is_one() {
    let mut person = Person::new();
    for (guard, row) in [
        (Guard::On, "Firewall: true"),
        (Guard::Off, "Firewall: false"),
        // It is still what the person wants.
        (Guard::Broken, "Firewall: true"),
    ] {
        person.firewall = Some(guard);
        assert_eq!(person.rows("").last().unwrap(), row);
    }
    let choose = |page: &str, on| PageOrder::Choose {
        page: page.into(),
        row: FIREWALL.into(),
        choice: Choice::Switch(on),
    };
    assert_eq!(person.menu.firewall(), None);
    for on in [false, true] {
        person.tell(choose("", on));
        assert_eq!(person.menu.firewall(), Some(on));
        assert_eq!(person.menu.firewall(), None, "it counts once");
    }
    // The name of a network can be anything, also the one of this row.
    person.tell(choose("net x", false));
    assert_eq!(person.menu.firewall(), None);
    assert!(person.menu.orders().is_empty());
}

#[test]
fn the_list_begins_with_the_network_in_use_and_the_strongest() {
    let mut person = Person::among(&[
        network("Attic", -80, WPA2),
        network("Home", -70, WPA2),
        network("Cafe", -40, Security::Open),
        network("Office", -45, Security::Other),
        network("", -30, WPA2),
        network("Home", -60, WPA2),
        network("Home", -20, Security::Open),
    ]);
    person.known = vec![b"Attic".to_vec(), b"Lake".to_vec()];
    let rows = [
        "Wi-Fi: true",
        "Cafe: No Password >",
        "Office:  >",
        "Home:  >",
        "Attic: Saved >",
        "Lake: Out of Reach >",
        "Hidden Network: [Name of the Network]",
    ];
    assert_eq!(person.rows(WIFI), rows);
    assert_eq!(
        person.row(WIFI, "net Home").help,
        "Strong signal. It needs a password."
    );
    assert_ne!(person.row(WIFI, "net Office").obstacle, "");
    assert_eq!(person.page(WIFI).about, "");
    person.joins("Attic");
    assert_eq!(person.rows(WIFI)[1], "Attic: Connected >");
    assert_eq!(person.page(WIFI).about, "Attic: Connected");
}

#[test]
fn rows_stay_while_somebody_goes_through_them() {
    let list = |signals: [i32; 3]| {
        let names = ["A", "B", "C"].into_iter().zip(signals);
        let list = names.map(|(name, signal)| network(name, signal, WPA2));
        list.collect::<Vec<_>>()
    };
    let names = |person: &mut Person| -> String {
        let rows = person.page(WIFI).rows.into_iter();
        let rows = rows.filter(|row| row.id.starts_with(NETWORK));
        rows.map(|row| row.title).collect()
    };
    let mut person = Person::among(&list([-50, -60, -70])[..2]);
    assert_eq!(names(&mut person), "AB");
    person.found(&list([-60, -50, -40]));
    assert_eq!(names(&mut person), "ABC");
    // For somebody who comes back later, the strongest one is the first again.
    person.now += Duration::from_secs(60);
    names(&mut person);
    person.found(&list([-60, -50, -40]));
    assert_eq!(names(&mut person), "CBA");
}

#[test]
fn a_page_without_networks_says_why() {
    let mut person = Person::new();
    let looking = [
        "Wi-Fi: true",
        "Looking for Networks: ",
        "Hidden Network: [Name of the Network]",
    ];
    assert_eq!(person.rows(WIFI), looking);
    person.found(&[]);
    assert_eq!(person.rows(WIFI)[1], "No Networks Found: ");
    person.air = State::Missing;
    let missing = ["Wi-Fi: true", "Wi-Fi Is Not Ready: "];
    assert_eq!(person.rows(WIFI), missing);
    assert_eq!(person.choose(WIFI, "on", Choice::Switch(false)).why, None);
    assert!(person.order().1 == Order::Switch(false));
    person.air = State::Off;
    assert_eq!(person.rows(WIFI), ["Wi-Fi: false"]);
}

#[test]
fn the_tv_searches_only_while_somebody_looks() {
    let mut person = Person::new();
    person.page("");
    person.page("net Home");
    assert!(person.menu.orders().is_empty());
    person.page(WIFI);
    let (number, order) = person.order();
    assert!(order == Order::Scan);
    for _ in 0..20 {
        person.page(WIFI);
    }
    assert!(person.menu.orders().is_empty(), "it has not ended yet");
    let failure = Err(Failure::Other("busy".into()));
    person.hear(number, failure);
    let mut pause = 0;
    while person.menu.orders().is_empty() {
        person.page(WIFI);
        pause += 1;
    }
    assert_eq!(pause, AGAIN.as_secs());
    for air in [State::Off, State::Missing, State::Joining(b"Home".to_vec())] {
        let mut person = Person::new();
        person.air = air;
        person.page(WIFI);
        assert!(person.menu.orders().is_empty());
    }
}

#[test]
fn a_person_joins_a_network_with_the_second_password() {
    let mut person = Person::among(&[network("Home", -50, WPA2)]);
    let page = "net Home";
    assert_eq!(person.rows(page), ["Connect: [Password for Home]"]);
    let Value::Text(question) = person.row(page, "password").value else {
        panic!("it is no question")
    };
    assert_eq!((question.shortest, question.longest), (8, 63));
    assert!(question.secret && question.text.is_empty());

    let wrong = "not the password";
    assert_eq!(person.type_in(page, "password", wrong), went_to(WIFI));
    let (number, order) = person.order();
    assert!(order == join("Home", Some(wrong), false));
    assert_eq!(person.rows(WIFI)[1], "Home: Connecting >");
    assert_eq!(person.page(WIFI).about, "Home: Connecting");
    person.hear(number, Err(Failure::WrongPassphrase));
    assert_eq!(person.rows(WIFI)[1], "Home: Wrong Password >");
    assert_eq!(person.page(WIFI).about, "Home: Wrong Password");
    assert_eq!(person.page(page).about, "Wrong Password");

    assert_eq!(person.type_in(page, "password", PASSWORD), went_to(WIFI));
    let (number, order) = person.order();
    assert!(order == join("Home", Some(PASSWORD), false));
    assert_eq!(person.rows(WIFI)[1], "Home: Connecting >");
    person.joins("Home");
    person.known.push(b"Home".to_vec());
    person.radio_address = None;
    person.hear(number, Ok(()));
    assert_eq!(person.rows(WIFI)[1], "Home: Connecting >", "no address yet");
    person.radio_address = Some(RADIO);
    assert_eq!(person.rows(WIFI)[1], "Home: Connected >");
    let rows = ["Signal: Strong", "Address: 198.51.100.8 >", "Forget:  >"];
    assert_eq!(person.rows(page), rows);
    for text in [wrong, PASSWORD] {
        assert!(!person.heard.contains(text), "{}", person.heard);
    }
}

#[test]
fn a_person_who_ordered_it_on_a_phone_learns_the_reason_too() {
    let text = sentence(b"Home", &Failure::WrongPassphrase);
    assert_eq!(text, "Wrong Password: the TV cannot join Home");
    let longest = sentence(&[b'x'; LONGEST_NAME], &Failure::WrongPassphrase);
    assert!(longest.len() <= 80, "{longest}");
}

#[test]
fn every_failure_says_what_to_do() {
    for why in [
        Failure::NotFound,
        Failure::Protection,
        Failure::WrongPassphrase,
        Failure::Refused(17),
        Failure::NoAnswer,
        Failure::Contradiction,
        Failure::Other("a word from the kernel".into()),
    ] {
        for known in [false, true] {
            let mut person = Person::among(&[network("Home", -50, WPA2)]);
            person.known.extend(known.then(|| b"Home".to_vec()));
            person.type_in("net Home", "password", PASSWORD);
            let (number, _) = person.order();
            person.hear(number, Err(why.clone()));
            let row = person.row(WIFI, "net Home");
            let Value::Page { summary, .. } = row.value else {
                panic!("{row:?}")
            };
            assert_eq!(person.page(WIFI).about, format!("Home: {summary}"));
            assert!(!summary.is_empty() && row.help.ends_with('.'), "{why:?}");
            assert!(!person.heard.contains("kernel"), "that is for the log");
        }
    }
}

#[test]
fn a_bad_password_or_name_is_refused_at_once() {
    let mut person = Person::among(&[network("Home", -50, WPA2)]);
    let long = "x".repeat(64);
    for text in ["", "short", "p\u{e4}ssword", &long] {
        let answer = person.type_in("net Home", "password", text);
        assert!(answer.why.is_some_and(|why| (1..=80).contains(&why.len())));
    }
    for name in ["", "a name with more than 32 letters."] {
        assert!(person.type_in(WIFI, "hidden", name).why.is_some());
    }
    assert!(person.menu.orders().is_empty());
}

#[test]
fn a_known_network_needs_no_password() {
    let mut person = Person::among(&[network("Home", -50, WPA2)]);
    person.known = vec![b"Home".to_vec(), b"Lake".to_vec()];
    let rows = [
        "Connect: !",
        "New Password: [Password for Home]",
        "Forget:  >",
    ];
    assert_eq!(person.rows("net Home"), rows);
    assert_eq!(person.rows("net Lake"), ["Connect: !", "Forget:  >"]);
    let answer = person.choose("net Home", "connect", Choice::Action);
    assert_eq!(answer, went_to(WIFI));
    assert!(person.order().1 == join("Home", None, false));
}

#[test]
fn a_person_sees_why_the_tv_does_not_come_back_by_itself() {
    let tried = |why| State::Alone(Some((b"Home".to_vec(), why)));
    let mut person = Person::among(&[network("Home", -50, WPA2)]);
    person.known = vec![b"Home".to_vec()];
    person.air = tried(Failure::WrongPassphrase);
    let row = person.row(WIFI, "net Home");
    assert!(row.help.contains("enter the new one"), "{}", row.help);
    person.air = tried(Failure::NoAnswer);
    assert_eq!(person.rows(WIFI)[1], "Home: No Answer >");
    // Now its router is off.
    person.found(&[]);
    assert_eq!(person.rows(WIFI)[1], "Home: Out of Reach >");
    assert_eq!(person.page(WIFI).about, "");
}

#[test]
fn a_hidden_network_stays_a_hidden_one() {
    let mut person = Person::among(&[network("Cafe", -50, Security::Open)]);
    let answer = person.type_in(WIFI, "hidden", "Attic");
    assert_eq!(answer, went_to("net Attic"));
    let rows = [
        "Connect With Password: [Password for Attic]",
        "Connect Without Password: !",
    ];
    assert_eq!(person.rows("net Attic"), rows);
    assert_eq!(person.page("net Attic").about, "Hidden Network");
    person.type_in("net Attic", "password", "not the password");
    let (number, order) = person.order();
    assert!(order == join("Attic", Some("not the password"), true));
    assert_eq!(person.rows(WIFI)[1], "Attic: Connecting >");
    // The radio has asked for its name, so now it is in the list.
    person
        .menu
        .take(vec![network("Attic", -60, WPA2)], person.now);
    person.hear(number, Err(Failure::WrongPassphrase));
    let rows = ["Connect: [Password for Attic]"];
    assert_eq!(person.rows("net Attic"), rows);
    person.type_in("net Attic", "password", PASSWORD);
    assert!(person.order().1 == join("Attic", Some(PASSWORD), true));
    // This one shows its name, whatever somebody has typed.
    let mut person = Person::among(&[network("Cafe", -50, Security::Open)]);
    assert_eq!(person.type_in(WIFI, "hidden", "Cafe"), went_to("net Cafe"));
    person.choose("net Cafe", "connect", Choice::Action);
    assert!(person.order().1 == join("Cafe", None, false));
}

#[test]
fn a_name_that_nobody_has_found_stays_in_the_list_with_its_failure() {
    let mut person = Person::among(&[network("Cafe", -50, Security::Open)]);
    person.type_in(WIFI, "hidden", "Atic");
    person.choose("net Atic", "connect", Choice::Action);
    let (number, order) = person.order();
    assert!(order == join("Atic", None, true));
    person.hear(number, Err(Failure::NotFound));
    assert_eq!(person.rows(WIFI)[1], "Atic: Out of Reach >");
    let row = person.row(WIFI, "net Atic");
    assert!(row.help.contains("capital and small"), "{}", row.help);
}

#[test]
fn a_failure_is_shown_until_the_person_has_seen_it() {
    let mut person = Person::among(&[network("Home", -50, WPA2)]);
    person.type_in("net Home", "password", PASSWORD);
    let (number, _) = person.order();
    let away = Duration::from_secs(60);
    person.now += away;
    person.hear(number, Err(Failure::NoAnswer));
    person.now += away;
    for _ in 0..10 {
        assert_eq!(person.page(WIFI).about, "Home: No Answer");
    }
    person.now += away;
    assert_eq!(person.page(WIFI).about, "");
    // Whoever switches the radio off knows why the attempt has ended.
    person.menu.orders();
    person.type_in("net Home", "password", PASSWORD);
    let (number, _) = person.order();
    person.hear(number, Err(Failure::NoRadio));
    assert_eq!(person.page(WIFI).about, "");
}

#[test]
fn a_network_is_forgotten_only_after_a_question() {
    let mut person = Person::among(&[network("Home", -50, WPA2)]);
    person.known = vec![b"Home".to_vec()];
    person.joins("Home");
    let ask = Value::Page {
        id: "forget Home".into(),
        summary: String::new(),
    };
    assert_eq!(person.row("net Home", "forget").value, ask);
    person.menu.orders();
    let too_soon = person.choose("net Home", "forget", Choice::Action);
    assert!(too_soon.why.is_some());
    assert_eq!(person.rows("forget Home"), ["Cancel: <", "Forget: !"]);
    let answer = person.choose("forget Home", "forget", Choice::Action);
    assert_eq!(answer, went_to(WIFI));
    assert!(person.order().1 == Order::Forget(b"Home".to_vec()));
    person.known.clear();
    assert!(person.look("forget Home").is_none());
}

#[test]
fn no_name_can_pass_for_something_else() {
    let bytes = [0xff, 0x00, b'"', 0x1b];
    let names: [&[u8]; 12] = [
        b"on",
        b"hidden",
        b"connect",
        b"net on",
        b"forget Home",
        b"none",
        b"a \"quoted\" \\ name",
        b"{\"done\":\"page\"}",
        b"hex:41",
        b"   ",
        &bytes,
        &[0xe2; 32],
    ];
    let named = |name: &[u8]| Network {
        name: name.to_vec(),
        ..network("", -50, WPA2)
    };
    let mut person = Person::among(&names.map(named));
    let page = person.page(WIFI);
    assert_eq!(page.rows.len(), 2 + names.len());
    assert!(page.rows.iter().all(|row| !row.title.trim().is_empty()));
    for (row, name) in page.rows[1..].iter().zip(names) {
        let Value::Page { id, .. } = &row.value else {
            panic!("{row:?}")
        };
        assert_eq!(person.type_in(id, "password", PASSWORD), went_to(WIFI));
        let order = person.menu.orders().pop().unwrap().1;
        let Order::Join { name: joined, .. } = order else {
            panic!("{}", order.word())
        };
        assert_eq!(joined, name);
        // A network cannot switch anything by its name.
        let row = row.id.strip_prefix(NETWORK).unwrap();
        assert!(person.choose("", row, Choice::Action).why.is_some());
    }
    for id in ["net ", "net hex:f", "forget Home", "other", "net"] {
        assert!(person.look(id).is_none(), "{id}");
    }
}

#[test]
fn an_old_answer_changes_nothing() {
    let networks = [network("Home", -50, WPA2), network("Cafe", -60, WPA2)];
    let mut person = Person::among(&networks);
    person.type_in("net Home", "password", PASSWORD);
    let (first, _) = person.order();
    person.type_in("net Cafe", "password", PASSWORD);
    let (second, _) = person.order();
    person.hear(first, Err(Failure::Replaced));
    assert_eq!(person.page(WIFI).about, "Cafe: Connecting");
    // Another program has chosen a network in the meantime.
    person.hear(second, Err(Failure::Replaced));
    assert_eq!(person.page(WIFI).about, "");
    assert!(
        !person.menu.hear(1, &Ok(()), person.now),
        "that is a client"
    );
}
