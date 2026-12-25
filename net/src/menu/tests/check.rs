// SPDX-License-Identifier: GPL-2.0-or-later
//! Tests the connection like a person who looks at the page for that.
use super::person::Person;
use super::*;
use crate::way::{Fault, Part, Reach, Way};

fn way() -> Way {
    Way {
        index: 2,
        hardware: [2; 6],
        own: CABLE,
        router: Some([192, 0, 2, 1].into()),
        names: vec![[192, 0, 2, 1].into(), [198, 51, 100, 200].into()],
        far: "time.lumo.test".into(),
    }
}

fn with_a_cable() -> Person {
    let mut person = Person::new();
    (person.cable, person.cable_address) = (true, Some(CABLE));
    person
}

/// What the program has to do since the last time.
fn orders(person: &mut Person) -> Vec<&'static str> {
    let orders = person.menu.orders().into_iter();
    orders.map(|(_, order)| order.word()).collect()
}

#[test]
fn opening_the_page_starts_one_test() {
    let mut person = with_a_cable();
    person.page("");
    assert!(orders(&mut person).is_empty());
    assert_eq!(person.rows(TEST), ["Result: Testing"]);
    assert_eq!(orders(&mut person), ["test"]);
    person.test = Some((way(), Reach::Everything));
    for _ in 0..20 {
        person.page(TEST);
        assert!(orders(&mut person).is_empty());
    }
    // Somebody who leaves the page and comes back wants to know how it is now.
    person.page("");
    person.page(TEST);
    assert_eq!(orders(&mut person), ["test"]);
    person.now += AWAY;
    person.page(TEST);
    assert_eq!(orders(&mut person), ["test"]);
    // The TV is in another network, and the old result has gone with the last one.
    person.test = None;
    person.page(TEST);
    assert_eq!(orders(&mut person), ["test"]);
}

#[test]
fn without_a_network_there_is_nothing_to_test() {
    let mut person = Person::new();
    assert_eq!(person.rows(TEST), ["Result: Not Connected"]);
    assert_ne!(person.row(TEST, "result").help, "");
    person.cable = true;
    assert_eq!(person.rows(TEST), ["Result: Connecting"]);
    assert!(orders(&mut person).is_empty());
}

#[test]
fn the_page_shows_how_far_the_tv_gets() {
    let mut person = with_a_cable();
    person.test = Some((way(), Reach::Testing(Part::Names)));
    let running = [
        "Result: Testing",
        "Router: Works",
        "Name Server: Testing",
        "Internet: ",
        "Test Again: !",
    ];
    assert_eq!(person.rows(TEST), running);
    assert_eq!(person.page(TEST).about, "Cable");
    assert_ne!(person.row(TEST, "again").obstacle, "");
    orders(&mut person);
    person.test = Some((way(), Reach::Broken(Part::Names, Fault::NotFound)));
    let broken = [
        "Result: No Internet",
        "Router: Works",
        "Name Server: Finds Nothing",
        "Internet: Not Tested",
        "Test Again: !",
    ];
    assert_eq!(person.rows(TEST), broken);
    let [result, again] = ["result", "again"].map(|id| person.row(TEST, id));
    assert_eq!((again.help, again.obstacle), (result.help, String::new()));
    assert_eq!(person.choose(TEST, "again", Choice::Action).why, None);
    // The old result is not there any more, although the test has yet to begin.
    assert_eq!(
        person.rows(TEST)[..2],
        ["Result: Testing", "Router: Testing"]
    );
    assert_eq!(orders(&mut person), ["test"]);
    // A weak signal can be the reason for everything else.
    (person.cable, person.cable_address) = (false, None);
    person.joins("Home");
    person.test = Some((way(), Reach::Everything));
    let radio = [
        "Result: Everything Works",
        "Signal: Strong",
        "Router: Works",
    ];
    assert_eq!(person.rows(TEST)[..3], radio);
    assert_eq!(person.page(TEST).about, "Home");
}

/// `Person` looks whether each help fits on the screen.
#[test]
fn every_fault_has_an_explanation() {
    let mut person = with_a_cable();
    let mut longest = way();
    let address = Ipv4Addr::new(192, 168, 100, 200);
    (longest.router, longest.names) = (Some(address), vec![address; 3]);
    let nowhere = Way {
        router: None,
        names: Vec::new(),
        ..way()
    };
    for part in Part::ALL {
        for fault in [Fault::Missing, Fault::Silent, Fault::NotFound] {
            for way in [&longest, &nowhere] {
                person.test = Some((way.clone(), Reach::Broken(part, fault)));
                let result = person.row(TEST, "result");
                assert!(result.help.ends_with(['.']), "{part:?} {fault:?}");
            }
        }
    }
}
