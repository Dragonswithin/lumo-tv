// SPDX-License-Identifier: GPL-2.0-or-later
//! Asks about the network, with a `lumo-net` that has no network but its own words.
use super::*;
use crate::api::tests::Lab;
use crate::program::Failure;
use lumo_net::network::{self, Security};
use lumo_net::order::{Order, State, networks};
use lumo_net::ports::Medium;
use lumo_net::way::{Fault, Part, Reach};

const LIVE: &str = "/menu_native/dynamic/tv_settings";
const PASSPHRASE: Security = Security::Passphrase { group: 4 };

/// What `lumo-net` says and hears.
pub(crate) struct Net {
    pub state: Value,
    pub found: Option<Value>,
    /// Every order that is no question, the oldest first.
    pub orders: Vec<Order>,
    /// Whether it answers.
    pub runs: bool,
    /// Why it refuses every fixed address, if it does.
    pub refusal: Option<&'static str>,
}

/// The line of the program as other programs read it.
fn read(line: impl ToString) -> Value {
    serde_json::from_str(&line.to_string()).unwrap()
}

impl Net {
    /// A TV with a cable, and with a radio that is in no network.
    pub fn new() -> Self {
        let state = json!({
            "used": "cable",
            "cable": {"link": true, "hardware": "02:00:00:00:00:01", "address": "10.0.2.15/24",
                "router": "10.0.2.2"},
            "radio": {"link": "alone", "hardware": "02:00:00:00:00:02"},
            "names": ["10.0.2.3"],
            "clock": null,
            "test": null,
            "known": [],
        });
        Self {
            state,
            found: None,
            orders: Vec::new(),
            runs: true,
            refusal: None,
        }
    }

    /// Remember an order for the address, and say what is chosen now.
    fn choose(&mut self, order: &Value) -> Result<(), Failure> {
        let order = Order::read(&order.to_string());
        let order = order.ok_or(Failure::Refused("not an order".into()))?;
        let (medium, fixed) = match &order {
            Order::Fix(medium, fixed) => {
                let refusal = self.refusal.map(|why| Failure::Refused(why.into()));
                refusal.map_or(Ok(()), Err)?;
                let fields = lumo_line::json::Value::Object(fixed.fields());
                (medium, read(fields))
            }
            Order::Automatic(medium) => (medium, Value::Null),
            _ => panic!("nobody waits for the end of this order"),
        };
        self.state[Medium::word(*medium)]["fixed"] = fixed;
        self.orders.push(order);
        Ok(())
    }

    /// Let the radio be in this state.
    pub fn radio(&mut self, state: State) {
        let fields = state.fields();
        self.state["radio"] = read(lumo_line::json::Value::Object(fields));
        self.state["radio"]["hardware"] = "02:00:00:00:00:02".into();
    }

    /// Let the TV have its address from this radio network, without a cable.
    pub fn join(&mut self, name: &str, signal: i32) {
        self.radio(State::Joined {
            name: name.into(),
            point: [2; 6],
            frequency: 5180,
            signal,
            security: PASSPHRASE,
        });
        self.state["radio"]["address"] = "192.0.2.77/20".into();
        self.state["radio"]["router"] = "192.0.2.1".into();
        self.state["cable"] = json!({"link": false, "hardware": "02:00:00:00:00:01"});
        self.state["used"] = "radio".into();
        self.state["names"] = json!(["192.0.2.1", "192.0.2.2"]);
    }

    /// Let the last search have found these networks.
    pub fn find(&mut self, found: &[(&str, i32, u32, Security)], known: &[&str]) {
        let found = found.iter().map(|(name, signal, frequency, security)| {
            let name = name.as_bytes().to_vec();
            network::Network {
                name,
                point: [3; 6],
                frequency: *frequency,
                signal: *signal,
                security: *security,
                protection: None,
            }
        });
        let known: Vec<_> = known.iter().map(|name| name.as_bytes().to_vec()).collect();
        self.found = Some(read(networks(&found.collect::<Vec<_>>(), &known)));
    }
}

impl Program for Net {
    fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
        if self.runs && order["order"] != "state" {
            self.choose(order)?;
        }
        let greeting = [json!({"state": {"used": null}})].into_iter();
        let lines = greeting.chain(self.found.clone());
        let lines = lines.chain([json!({"state": self.state})]).collect();
        self.runs.then_some(lines).ok_or(Failure::Silent)
    }

    fn tell(&mut self, order: &Value) -> Result<(), Failure> {
        let order = Order::read(&order.to_string()).expect("an order of lumo-net");
        self.orders.push(order);
        self.runs.then_some(()).ok_or(Failure::Silent)
    }
}

/// Every value in a folder of the network.
pub(crate) fn values(lab: &mut Lab, folder: &str) -> Value {
    let listing = lab.get(&format!("{LIVE}/{folder}"));
    let items = listing["ITEMS"].as_array().unwrap().iter();
    let items = items.filter(|item| item.get("VALUE").is_some());
    items
        .map(|item| {
            (
                item["CNAME"].as_str().unwrap().to_owned(),
                item["VALUE"].clone(),
            )
        })
        .collect()
}

#[test]
fn a_tv_with_a_cable_tells_its_addresses() {
    let mut lab = Lab::new("network-cable");
    let form = json!({
        "DHCP_MODE": "On", "IP_ADDRESS": "10.0.2.15", "SUBNET_MASK": "255.255.255.0",
        "DEFAULT_GATEWAY": "10.0.2.2", "PREF_DNS": "10.0.2.3", "ALT_DNS": "0.0.0.0",
    });
    let expected = json!({
        "connection_type": "Ethernet", "connection_status": "Connected", "dhcp_mode": "On",
        "ip_address": "10.0.2.15", "manual_setup": form, "wireless_access_points": [],
        "current_access_point": [], "hidden_network": [], "set_wifi_password": "",
        "start_ap_search": "T_ACTION_V1", "stop_ap_search": "T_ACTION_V1",
        "forget_wifi_network": "T_ACTION_V1",
    });
    assert_eq!(values(&mut lab, "network"), expected);
    let expected = json!({
        "dhcp": "On", "ip_address": "10.0.2.15", "subnet_mask": "255.255.255.0",
        "default_gateway": "10.0.2.2", "pref_dns_server": "10.0.2.3",
        "rj45_mac_address": "02:00:00:00:00:01", "wireless_mac_address": "02:00:00:00:00:02",
    });
    assert_eq!(values(&mut lab, "network/manual_setup_info"), expected);
    let expected = json!({
        "connection_type": "Ethernet", "ip_address": "10.0.2.15", "gateway": "10.0.2.2",
        "subnet_mask": "255.255.255.0", "preferred_dns_server": "10.0.2.3",
        "rj45_mac_address": "02:00:00:00:00:01", "wlan_mac_address": "02:00:00:00:00:02",
    });
    let folder = "system/system_information/network_information";
    assert_eq!(values(&mut lab, folder), expected);
    // Without a radio, or while it is off, there is nothing to choose.
    let expected = json!({
        "connection_type": "Ethernet", "connection_status": "Connected", "dhcp_mode": "On",
        "ip_address": "10.0.2.15", "manual_setup": form,
    });
    for state in [State::Missing, State::Off] {
        lab.net.borrow_mut().radio(state);
        assert_eq!(values(&mut lab, "network"), expected);
    }
    // A phone that is still connected can ask before the TV has its next address.
    lab.net.borrow_mut().state["used"] = Value::Null;
    lab.net.borrow_mut().state["cable"] = json!({"link": true});
    let expected = json!({"connection_type": "Ethernet", "connection_status": "Disconnected",
        "dhcp_mode": "On"});
    assert_eq!(values(&mut lab, "network"), expected);
}

#[test]
fn a_tv_on_the_radio_tells_its_network() {
    let mut lab = Lab::new("network-radio");
    lab.net.borrow_mut().join("Home", -52);
    let row = json!({"NAME": "Home", "RSSI": -52, "BAND": "5 GHz", "EM": "WPA2-PSK/AES",
        "OPEN": "FALSE"});
    let form = json!({
        "DHCP_MODE": "On", "IP_ADDRESS": "192.0.2.77", "SUBNET_MASK": "255.255.240.0",
        "DEFAULT_GATEWAY": "192.0.2.1", "PREF_DNS": "192.0.2.1", "ALT_DNS": "192.0.2.2",
    });
    let expected = json!({
        "connection_type": "Wi-Fi", "connection_status": "Connected", "dhcp_mode": "On",
        "ip_address": "192.0.2.77", "manual_setup": form, "current_ssid_name": "Home",
        "wireless_access_points": [], "current_access_point": [row], "hidden_network": [],
        "set_wifi_password": "", "start_ap_search": "T_ACTION_V1",
        "stop_ap_search": "T_ACTION_V1", "forget_wifi_network": "T_ACTION_V1",
    });
    assert_eq!(values(&mut lab, "network"), expected);
    let expected = json!({
        "connection_type": "Wi-Fi", "ssid": "Home", "security_type": "WPA2-PSK/AES",
        "ip_address": "192.0.2.77", "gateway": "192.0.2.1", "subnet_mask": "255.255.240.0",
        "preferred_dns_server": "192.0.2.1", "alternate_dns_server": "192.0.2.2",
        "wifi_signal_strength": "Strong", "rssi": "-52 dBm", "wifi_channel": "36",
        "rj45_mac_address": "02:00:00:00:00:01", "wlan_mac_address": "02:00:00:00:00:02",
    });
    let folder = "system/system_information/network_information";
    assert_eq!(values(&mut lab, folder), expected);
    let expected = json!({
        "dhcp": "On", "ip_address": "192.0.2.77", "subnet_mask": "255.255.240.0",
        "default_gateway": "192.0.2.1", "pref_dns_server": "192.0.2.1",
        "alt_dns_server": "192.0.2.2", "rj45_mac_address": "02:00:00:00:00:01",
        "wireless_mac_address": "02:00:00:00:00:02",
    });
    assert_eq!(values(&mut lab, "network/manual_setup_info"), expected);
}

#[test]
fn numbers_of_the_network_have_the_form_of_the_interface() {
    let signals = [-90, -75, -74, -65, -64, -20];
    let words = ["Weak", "Weak", "Good", "Good", "Strong", "Strong"];
    assert_eq!(signals.map(quality), words);
    for (frequency, expected) in [
        (2412, Some(1)),
        (2472, Some(13)),
        (2484, Some(14)),
        (5180, Some(36)),
        (5825, Some(165)),
        (900, None),
    ] {
        assert_eq!(channel(&json!({"frequency": frequency})), expected);
    }
}

/// Change an entry of the network as the app does, and return the word of the answer.
pub(crate) fn change(lab: &mut Lab, name: &str, value: Value) -> String {
    let uri = format!("{LIVE}/network/{name}");
    let item = lab.get(&uri)["ITEMS"][0].clone();
    let request = match item["TYPE"] == "T_ACTION_V1" {
        true => "ACTION",
        false => "MODIFY",
    };
    let body = json!({"REQUEST": request, "VALUE": value, "HASHVAL": item["HASHVAL"]});
    let reply = lab.ask("PUT", &uri, &body.to_string());
    reply.body["STATUS"]["RESULT"].as_str().unwrap().into()
}

fn start(lab: &mut Lab, name: &str) -> String {
    change(lab, name, "T_ACTION_V1".into())
}

fn named(name: &str) -> Value {
    json!([{"NAME": name}])
}

fn joins(name: &str, passphrase: Option<&str>, hidden: bool) -> Order {
    Order::Join {
        name: name.into(),
        passphrase: passphrase.map(Into::into),
        hidden,
    }
}

/// The orders since the last call.
fn orders(lab: &mut Lab) -> Vec<Order> {
    lab.interface.go_on(Instant::now() + HEAD_START);
    std::mem::take(&mut lab.net.borrow_mut().orders)
}

#[test]
fn the_answer_leaves_before_the_tv_leaves_the_network() {
    let mut lab = Lab::new("network-later");
    lab.net.borrow_mut().join("Home", -52);
    let start = Instant::now();
    assert_eq!(
        change(&mut lab, "forget_wifi_network", "T_ACTION_V1".into()),
        "SUCCESS"
    );
    assert_eq!(
        change(&mut lab, "start_ap_search", "T_ACTION_V1".into()),
        "SUCCESS"
    );
    let time = lab.interface.deadline().unwrap();
    assert!(time >= start + HEAD_START && time <= Instant::now() + HEAD_START);
    lab.interface.go_on(time - Duration::from_millis(1));
    assert!(lab.net.borrow().orders.is_empty());
    lab.interface.go_on(time);
    assert!(lab.net.borrow().orders == [Order::Forget(b"Home".to_vec())]);
    // The rest does not get lost if somebody switches phone control off now.
    lab.interface.end();
    assert!(orders(&mut lab) == [Order::Forget(b"Home".to_vec()), Order::Scan]);
    assert_eq!(lab.interface.deadline(), None);
}

#[test]
fn a_phone_can_choose_a_radio_network() {
    let mut lab = Lab::new("network-choose");
    let list = [
        ("Home", -60, 2437, PASSPHRASE),
        ("Home", -40, 5180, PASSPHRASE),
        ("Café", -70, 2412, Security::Open),
        ("Office", -50, 5745, Security::Other),
        ("Friends", -80, 2462, PASSPHRASE),
    ];
    assert_eq!(start(&mut lab, "start_ap_search"), "SUCCESS");
    lab.net.borrow_mut().find(&list, &["Friends"]);
    let points = lab.get(&format!("{LIVE}/network/wireless_access_points"));
    let points = points["ITEMS"][0]["VALUE"].as_array().unwrap();
    let rows = points.iter().map(|point| {
        let fields = ["NAME", "BAND", "EM", "OPEN"].map(|name| point[name].as_str().unwrap());
        (point["RSSI"].as_i64().unwrap(), fields)
    });
    let expected = [
        (-40, ["Home", "5 GHz", "WPA2-PSK/AES", "FALSE"]),
        (-50, ["Office", "5 GHz", "UNKNOWN", "FALSE"]),
        (-70, ["Café", "2.4 GHz", "WEP/NONE", "TRUE"]),
        (-80, ["Friends", "2.4 GHz", "WPA2-PSK/AES", "FALSE"]),
    ];
    assert_eq!(rows.collect::<Vec<_>>(), expected);
    // The TV waits for the passphrase, and a second one can follow a wrong one.
    assert_eq!(
        change(&mut lab, "current_access_point", named("Home")),
        "SUCCESS"
    );
    assert_eq!(
        change(&mut lab, "set_wifi_password", "".into()),
        "NET_WIFI_MISSING_PASSWORD"
    );
    assert!(orders(&mut lab) == [Order::Scan]);
    for passphrase in ["a wrong one", "a phrase"] {
        assert_eq!(
            change(&mut lab, "set_wifi_password", passphrase.into()),
            "SUCCESS"
        );
        assert!(orders(&mut lab) == [joins("Home", Some(passphrase), false)]);
    }
    assert_eq!(start(&mut lab, "stop_ap_search"), "SUCCESS");
    // An open network needs none, and neither does one that the TV knows. The app sends an
    // empty one after its choice.
    for name in ["Café", "Friends"] {
        assert_eq!(
            change(&mut lab, "current_access_point", named(name)),
            "SUCCESS"
        );
        assert!(orders(&mut lab) == [joins(name, None, false)]);
        assert_eq!(change(&mut lab, "set_wifi_password", "".into()), "SUCCESS");
        assert!(orders(&mut lab).is_empty());
    }
    let whole = json!([{"NAME": "Home", "PASSWORD": "a phrase"}]);
    assert_eq!(change(&mut lab, "current_access_point", whole), "SUCCESS");
    let hidden = json!([{"NAME": "Nobody sees it", "PASSWORD": "a phrase"}]);
    assert_eq!(change(&mut lab, "hidden_network", hidden), "SUCCESS");
    let expected = [
        joins("Home", Some("a phrase"), false),
        joins("Nobody sees it", Some("a phrase"), true),
    ];
    assert!(orders(&mut lab) == expected);
}

#[test]
fn a_phone_hears_why_a_network_is_no_choice() {
    let mut lab = Lab::new("network-refuse");
    let empty = change(&mut lab, "set_wifi_password", "a phrase".into());
    assert_eq!(empty, "NET_WIFI_NEEDS_VALID_SSID");
    assert_eq!(start(&mut lab, "forget_wifi_network"), "FAILURE");
    let list = [
        ("Home", -60, 2437, PASSPHRASE),
        ("Other", -60, 2437, PASSPHRASE),
        ("Twice", -50, 2437, Security::Open),
        ("Twice", -60, 5180, PASSPHRASE),
        ("Office", -50, 5745, Security::Other),
        ("Changing", -50, 5745, Security::Other),
        ("Changing", -60, 2437, PASSPHRASE),
    ];
    lab.net.borrow_mut().find(&list, &[]);
    for (value, word) in [
        (named("Nowhere"), "NET_WIFI_NOT_EXISTED"),
        (named(""), "NET_WIFI_NOT_EXISTED"),
        (named("Office"), "NET_WIFI_CONNECTION_ERROR"),
        (named("Changing"), "SUCCESS"),
        (json!([]), "INVALID_PARAMETER"),
        (json!([{"EM": "Home"}]), "INVALID_PARAMETER"),
        (json!({"NAME": "Home"}), "TYPE_ERROR"),
        ("Home".into(), "TYPE_ERROR"),
        (named("Home"), "SUCCESS"),
    ] {
        assert_eq!(change(&mut lab, "current_access_point", value), word);
    }
    let text = "The TV needs WPA2 with a password to join Office";
    let said = json!({"order": "say", "text": text});
    assert_eq!(lab.base.borrow_mut().done(), [said]);
    // Somebody else can give an open network the name of a protected one.
    let twice = change(&mut lab, "current_access_point", named("Twice"));
    assert!(twice == "SUCCESS" && orders(&mut lab).is_empty());
    let empty = change(&mut lab, "set_wifi_password", "".into());
    assert_eq!(empty, "NET_WIFI_MISSING_PASSWORD");
    let key = "0f".repeat(32);
    let no_key = "0f".repeat(31) + "0g";
    for (passphrase, word) in [
        ("short", "NET_WIFI_AUTH_REJECTED"),
        ("nächtlich", "NET_WIFI_AUTH_REJECTED"),
        (&no_key, "VALUE_OUT_OF_RANGE"),
        (&"x".repeat(63), "SUCCESS"),
        (&key, "SUCCESS"),
    ] {
        assert_eq!(
            change(&mut lab, "set_wifi_password", passphrase.into()),
            word
        );
    }
    assert_eq!(orders(&mut lab).len(), 2);
    lab.net.borrow_mut().join("Home", -60);
    let joined = change(&mut lab, "current_access_point", named("Home"));
    assert_eq!(joined, "NET_WIFI_ALREADY_CONNECTED");
    assert_eq!(start(&mut lab, "forget_wifi_network"), "SUCCESS");
    assert!(orders(&mut lab) == [Order::Forget(b"Home".to_vec())]);
}

#[test]
fn a_change_goes_on_while_the_signal_is_moving() {
    let mut lab = Lab::new("network-signal");
    let list = [("Other", -60, 2437, PASSPHRASE)];
    lab.net.borrow_mut().find(&list, &[]);
    lab.net.borrow_mut().join("Home", -52);
    let uri = format!("{LIVE}/network/current_access_point");
    let hash = lab.get(&uri)["ITEMS"][0]["HASHVAL"].clone();
    lab.net.borrow_mut().join("Home", -60);
    let body = json!({"REQUEST": "MODIFY", "VALUE": named("Other"), "HASHVAL": hash});
    let reply = lab.ask("PUT", &uri, &body.to_string());
    assert_eq!(reply.body["STATUS"]["RESULT"], "SUCCESS");
    lab.net.borrow_mut().join("Other", -60);
    let reply = lab.ask("PUT", &uri, &body.to_string());
    assert_eq!(reply.body["STATUS"]["RESULT"], "HASHVAL_ERROR");
}

#[test]
fn everything_else_works_without_the_network_program() {
    let mut lab = Lab::new("network-silent");
    lab.net.borrow_mut().runs = false;
    for (place, word) in [
        ("network", "URI_NOT_FOUND"),
        ("network/ip_address", "URI_NOT_FOUND"),
        (
            "system/system_information/network_information",
            "URI_NOT_FOUND",
        ),
        ("system/system_information", "SUCCESS"),
        ("picture", "SUCCESS"),
    ] {
        let reply = lab.get(&format!("{LIVE}/{place}"));
        assert_eq!(reply["STATUS"]["RESULT"], word, "{place}");
    }
    let root = lab.get(LIVE);
    let names = root["ITEMS"].as_array().unwrap().iter();
    let names: Vec<_> = names.map(|item| item["CNAME"].as_str().unwrap()).collect();
    assert!(names.contains(&"picture") && !names.contains(&"network"));
}

#[test]
fn only_pages_about_the_network_ask_for_it() {
    for (place, expected) in [
        ("", true),
        ("network", true),
        ("network/ip_address", true),
        ("system", true),
        ("system/system_information", true),
        ("system/system_information/network_information/ssid", true),
        ("system/system_information/tv_information", false),
        ("system/cast_name", false),
        ("net", false),
        ("picture/backlight", false),
    ] {
        assert_eq!(concerns(place), expected, "{place}");
    }
}

/// What a phone reads when the last test got as far as this.
fn results(lab: &mut Lab, reach: Reach) -> Value {
    let test = read(lumo_line::json::Value::Object(reach.fields()));
    lab.net.borrow_mut().state["test"] = test;
    values(lab, "network/test_connection")["test_connection_results"].clone()
}

#[test]
fn a_phone_can_test_the_connection() {
    let mut lab = Lab::new("network-test");
    let folder = "network/test_connection";
    let nothing = json!({
        "test_connection": "T_ACTION_V1", "test_connection_results": [], "retest": "T_ACTION_V1",
    });
    assert_eq!(values(&mut lab, folder), nothing);
    for name in ["test_connection", "retest"] {
        assert_eq!(
            start(&mut lab, &format!("test_connection/{name}")),
            "SUCCESS"
        );
        // It begins before the phone has its answer, so that the phone sees no old result.
        assert!(lab.net.borrow().orders == [Order::Test]);
        lab.net.borrow_mut().orders.clear();
    }
    let running = json!([
        {"ETHERNET": "Connected"}, {"GATEWAY": "Works"}, {"STATUS": "Testing"},
    ]);
    assert_eq!(results(&mut lab, Reach::Testing(Part::Names)), running);
    let lost = json!([
        {"ETHERNET": "Connected"}, {"GATEWAY": "Works"}, {"DNS": "Finds Nothing"},
    ]);
    assert_eq!(
        results(&mut lab, Reach::Broken(Part::Names, Fault::NotFound)),
        lost
    );
    let everything = json!([
        {"ETHERNET": "Connected"}, {"GATEWAY": "Works"}, {"DNS": "Works"}, {"INTERNET": "Works"},
    ]);
    assert_eq!(results(&mut lab, Reach::Everything), everything);
    let silent = json!([{"ETHERNET": "Connected"}, {"GATEWAY": "No Answer"}]);
    assert_eq!(
        results(&mut lab, Reach::Broken(Part::Router, Fault::Silent)),
        silent
    );
    lab.net.borrow_mut().join("Home", -50);
    let radio = results(&mut lab, Reach::Broken(Part::Router, Fault::Missing));
    assert_eq!(
        radio,
        json!([{"WIRELESS": "Connected"}, {"GATEWAY": "None"}])
    );
}
