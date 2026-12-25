// SPDX-License-Identifier: GPL-2.0-or-later
//! Looks at the address of the TV like a person whose phone has given it a fixed one.
use super::person::{Person, RADIO};
use super::*;
use crate::fixed::{Fixed, example};
use crate::link::Address;
use crate::menu::address::AUTOMATIC;
use crate::ports::Medium;
use crate::wish::Obstacle;

const AT_CABLE: &str = "address cable";
const AT_RADIO: &str = "address radio";

fn with_a_cable() -> Person {
    let mut person = Person::new();
    (person.cable, person.cable_address) = (true, Some(CABLE));
    person
}

#[test]
fn the_page_has_everything_that_belongs_to_the_address() {
    let mut person = with_a_cable();
    let rows = [
        "Address: 192.0.2.7",
        "Network Mask: 255.255.255.0",
        "Router: 192.0.2.1",
        "Name Server: 192.0.2.1",
        "Name Server: 198.51.100.200",
        "MAC: 02:00:00:00:00:01",
    ];
    assert_eq!(person.rows(AT_CABLE), rows);
    let page = person.page(AT_CABLE);
    assert_eq!(
        (page.title.as_str(), page.about.as_str()),
        ("Address", "Cable")
    );
    let help = person.row(AT_CABLE, AUTOMATIC).help;
    assert!(help.starts_with("The router has chosen"), "{help}");
    // The other side has its own page.
    assert!(person.look(AT_RADIO).is_none());
    person.joins("Home");
    assert_eq!(person.page(AT_RADIO).about, "Home");
    assert_eq!(person.rows(AT_RADIO)[0], "Address: 198.51.100.8");
    assert_eq!(person.rows("")[1], "Address: 192.0.2.7 >", "the one in use");
    for page in ["address", "address ", "address air"] {
        assert!(person.look(page).is_none(), "{page}");
    }
}

#[test]
fn a_person_lets_the_router_choose_again() {
    let mut person = with_a_cable();
    assert!(person.choose("", AUTOMATIC, Choice::Action).why.is_some());
    person.fixed = Some((Medium::Cable, example(), None));
    person.cable_address = Some(example().address().address);
    person.is_lent = false;
    let rows = ["Address: 192.0.2.50", "Let the Router Choose: !"];
    assert_eq!(person.rows(AT_CABLE)[..2], rows);
    let help = person.row(AT_CABLE, "address").help;
    assert!(help.starts_with("You have chosen"), "{help}");
    let answer = person.choose(AT_CABLE, AUTOMATIC, Choice::Action);
    assert_eq!((answer.go, answer.why), (None, None));
    assert!(person.order().1 == Order::Automatic(Medium::Cable));
    // The TV does not let go of its address before it has another one.
    person.fixed = None;
    assert_eq!(
        person.rows(AT_CABLE)[..2],
        [rows[0], "Network Mask: 255.255.255.0"]
    );
    // The focus goes along, because the row has the same name as the last one.
    let help = person.row(AT_CABLE, AUTOMATIC).help;
    assert!(help.starts_with("The TV keeps it"), "{help}");
}

#[test]
fn the_page_says_why_a_fixed_address_is_not_used() {
    // The longest words, to see whether they fit.
    let address = Address {
        address: [192, 168, 100, 150].into(),
        prefix: 24,
    };
    let longest = Fixed::new(address, [192, 168, 100, 254].into(), Vec::new()).unwrap();
    for (obstacle, why) in [
        (None, "as soon as the router 192.168.100.254 answers"),
        (Some(Obstacle::Taken), "Another device has 192.168.100.150"),
        (Some(Obstacle::Elsewhere), "does not belong to this network"),
    ] {
        let mut person = Person::new();
        person.joins("Home");
        person.fixed = Some((Medium::Radio, longest.clone(), obstacle));
        let first = person.row("", "address");
        assert!(first.help.starts_with("Your fixed address is not used"));
        assert_eq!(person.row("net Home", "address").help, first.help);
        let rows = [
            "Fixed Address: Not Used",
            "Let the Router Choose: !",
            "Address: 198.51.100.8",
        ];
        assert_eq!(person.rows(AT_RADIO)[..3], rows);
        let help = person.row(AT_RADIO, "fixed").help;
        assert!(help.contains(why), "{help}");
        // Without an address from the router, the way back is still there.
        person.radio_address = None;
        assert_eq!(person.rows("")[1], "Address: None >");
        assert_eq!(person.rows(AT_RADIO)[..2], rows[..2]);
        assert_eq!(person.rows(AT_RADIO)[2], "Address: None");
        person.choose(AT_RADIO, AUTOMATIC, Choice::Action);
        let orders = person.menu.orders();
        let back = Order::Automatic(Medium::Radio);
        assert!(orders.iter().any(|(_, order)| *order == back));
        person.radio_address = Some(RADIO);
    }
}
