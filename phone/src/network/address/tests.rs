// SPDX-License-Identifier: GPL-2.0-or-later
//! Changes the address of the TV like the app: it reads the form, sends all of it and reads
//! it once more.
use super::*;
use crate::api::tests::Lab;
use crate::network::tests::{change, values};
use lumo_net::order::Order;
use lumo_net::ports::Medium;

const PLACE: &str = "manual_setup";

fn form(lab: &mut Lab) -> Value {
    values(lab, "network")[PLACE].clone()
}

/// The form for a fixed address in the network of the test, with other values in some fields.
fn fixed(others: Value) -> Value {
    let mut form = json!({
        "DHCP_MODE": "Off", "IP_ADDRESS": "10.0.2.50", "SUBNET_MASK": "255.255.255.0",
        "DEFAULT_GATEWAY": "10.0.2.2", "PREF_DNS": "10.0.2.3", "ALT_DNS": "9.9.9.9",
    });
    for (name, value) in others.as_object().unwrap() {
        form[name] = value.clone();
    }
    form
}

/// The orders since the last call, in the words of `lumo-net`.
fn orders(lab: &mut Lab) -> Vec<Order> {
    std::mem::take(&mut lab.net.borrow_mut().orders)
}

fn read(order: Value) -> Order {
    Order::read(&order.to_string()).expect("an order of lumo-net")
}

#[test]
fn a_field_without_a_value_is_empty() {
    let mut lab = Lab::new("address-lent");
    let lent = form(&mut lab);
    assert_eq!(lent["IP_ADDRESS"], "10.0.2.15");
    assert_eq!(
        (&lent["PREF_DNS"], &lent["ALT_DNS"]),
        (&json!("10.0.2.3"), &json!(NOTHING))
    );
    lab.net.borrow_mut().state["cable"]["router"] = Value::Null;
    lab.net.borrow_mut().state["names"] = json!([]);
    let alone = form(&mut lab);
    assert_eq!(alone["DEFAULT_GATEWAY"], NOTHING);
    assert_eq!(alone["PREF_DNS"], NOTHING);
    lab.net.borrow_mut().state["cable"]["address"] = Value::Null;
    assert_eq!(form(&mut lab), Value::Null);
}

#[test]
fn a_phone_reads_what_it_has_chosen() {
    let mut lab = Lab::new("address-fixed");
    for (others, names) in [
        (json!({}), "10.0.2.3 9.9.9.9"),
        (json!({"ALT_DNS": NOTHING}), "10.0.2.3"),
        (json!({"PREF_DNS": NOTHING, "ALT_DNS": NOTHING}), ""),
    ] {
        let wanted = fixed(others);
        assert_eq!(change(&mut lab, PLACE, wanted.clone()), "SUCCESS");
        let order = json!({"order": "fix", "medium": "cable", "address": "10.0.2.50/24",
            "router": "10.0.2.2", "names": names});
        assert!(orders(&mut lab) == [read(order)]);
        // The TV still has the other address, and the phone compares already.
        assert_eq!(form(&mut lab), wanted);
        assert_eq!(values(&mut lab, "network")["dhcp_mode"], "On");
    }
    lab.net.borrow_mut().state["cable"]["address"] = "10.0.2.50/24".into();
    assert_eq!(values(&mut lab, "network")["dhcp_mode"], "Off");
    assert_eq!(values(&mut lab, "network/manual_setup_info")["dhcp"], "Off");
    // The app sends the old address together with the new word.
    let automatic = fixed(json!({"DHCP_MODE": "On"}));
    assert_eq!(change(&mut lab, PLACE, automatic), "SUCCESS");
    assert!(orders(&mut lab) == [Order::Automatic(Medium::Cable)]);
    assert_eq!(form(&mut lab)["DHCP_MODE"], "On");
}

#[test]
fn each_side_has_its_own_address() {
    let mut lab = Lab::new("address-radio");
    lab.net.borrow_mut().join("Home", -50);
    let automatic = json!({"DHCP_MODE": "On"});
    assert_eq!(change(&mut lab, PLACE, automatic), "SUCCESS");
    assert!(orders(&mut lab) == [Order::Automatic(Medium::Radio)]);
    let wanted = fixed(
        json!({"IP_ADDRESS": "192.0.2.9", "SUBNET_MASK": "255.255.240.0",
        "DEFAULT_GATEWAY": "192.0.2.1"}),
    );
    assert_eq!(change(&mut lab, PLACE, wanted.clone()), "SUCCESS");
    let order = json!({"order": "fix", "medium": "radio", "address": "192.0.2.9/20",
        "router": "192.0.2.1", "names": "10.0.2.3 9.9.9.9"});
    assert!(orders(&mut lab) == [read(order)]);
    assert_eq!(form(&mut lab), wanted);
}

#[test]
fn the_tv_says_why_an_address_does_not_work() {
    let mut lab = Lab::new("address-refused");
    let before = form(&mut lab);
    lab.base.borrow_mut().done();
    for (why, word, text) in [
        (
            "in use",
            "NET_IP_MANUAL_CONFIG_ERROR",
            Some("Another device has the address 10.0.2.50. Choose a free one."),
        ),
        (
            "no router",
            "NET_IP_MANUAL_CONFIG_ERROR",
            Some("No router answers at 10.0.2.2. The TV keeps its address."),
        ),
        ("no network", "FAILURE", None),
        ("replaced", "FAILURE", None),
    ] {
        lab.net.borrow_mut().refusal = Some(why);
        assert_eq!(change(&mut lab, PLACE, fixed(json!({}))), word);
        let said = text.map(|text| json!({"order": "say", "text": text}));
        assert_eq!(lab.base.borrow_mut().done(), Vec::from_iter(said));
        assert_eq!(form(&mut lab), before);
    }
    // The longest sentence fits on the screen.
    let longest = json!({"address": "192.168.100.150/24", "router": "192.168.100.254"});
    for why in ["in use", "no router"] {
        let text = explain(why, &longest).1.unwrap();
        assert!(text.contains("192.168.100") && text.len() <= 80, "{text}");
    }
}

#[test]
fn a_form_that_cannot_work_changes_nothing() {
    let mut lab = Lab::new("address-wrong");
    let mut short = fixed(json!({}));
    short.as_object_mut().unwrap().remove("DEFAULT_GATEWAY");
    let wrong = "INVALID_PARAMETER";
    for (value, word) in [
        ("10.0.2.50".into(), "TYPE_ERROR"),
        (json!([]), "TYPE_ERROR"),
        (json!({}), wrong),
        (short, wrong),
        (fixed(json!({"DHCP_MODE": "Manual DNS"})), wrong),
        (fixed(json!({"DHCP_MODE": true})), wrong),
        (fixed(json!({"IP_ADDRESS": "10.0.2"})), wrong),
        (fixed(json!({"IP_ADDRESS": 5})), wrong),
        (fixed(json!({"HOSTNAME": "10.0.2.50"})), wrong),
        (fixed(json!({"SUBNET_MASK": "255.0.255.0"})), wrong),
        (fixed(json!({"SUBNET_MASK": "255.255.255.255"})), wrong),
        (fixed(json!({"DEFAULT_GATEWAY": "10.0.3.2"})), wrong),
        (fixed(json!({"DEFAULT_GATEWAY": "10.0.2.50"})), wrong),
        (fixed(json!({"PREF_DNS": NOTHING})), wrong),
    ] {
        assert_eq!(change(&mut lab, PLACE, value.clone()), word, "{value}");
    }
    assert!(orders(&mut lab).is_empty());
    assert_eq!(form(&mut lab)["DHCP_MODE"], "On");
}

#[test]
fn the_size_of_a_network_has_two_forms() {
    for (number, expected) in [
        ("0", Some(NOTHING)),
        ("8", Some("255.0.0.0")),
        ("23", Some("255.255.254.0")),
        ("32", Some("255.255.255.255")),
        ("33", None),
        ("", None),
    ] {
        assert_eq!(mask(number).as_deref(), expected);
        let again = expected.and_then(size).map(|size| size.to_string());
        assert_eq!(again.as_deref(), expected.map(|_| number));
    }
    assert_eq!(size("255.255.0.255"), None);
}
