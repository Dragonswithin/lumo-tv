// SPDX-License-Identifier: GPL-2.0-or-later
//! Throws damaged messages and odd values at the program. Everybody in the home network
//! can send it anything, and one panic would end the control by phone for all.
//!
//! `lumo_line::dice` has the chance for this.
use crate::about::{DEVICE, POWER};
use crate::api::tests::{Lab, request};
use crate::dns::{ANY, Message, Name, POINTER, Question};
use crate::http;
use crate::keys;
use crate::mcp;
use crate::pairing::{CANCEL, PAIR, START};
use crate::program::{Failure, Program};
use crate::reply::Reply;
use crate::responder::{Responder, Service};
use crate::settings::table::{Entry, ROOT, table};
use lumo_line::dice::{Dice, rounds};
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

/// Odd values, and answers with them.
trait Spoil {
    fn odd(&mut self) -> Value;
    fn spoil(&mut self, value: &mut Value);
}

impl Spoil for Dice {
    fn odd(&mut self) -> Value {
        let odd = json!([
            null, true, false, 0, 1, -1, 7, 101, 1000, 0.5, 1e300, i64::MIN, i64::MAX, u64::MAX,
            "", " ", "a", "1", "*", "TRUE", "On", "Off", "Custom", "Standard*", "hdmi1", "HDMI-5",
            "radio", "joined", "10.0.2.15/24", "1.2.3.4/33", "/", "/-1", "a/b/c", "\0", "\r\n",
            "\u{1f4fa}", "ü".repeat(128), "x".repeat(3000), [], [null], ["a", "a"], [[[]]], {},
            {"NAME": "a"}, {"NAME": 1, "PASSWORD": null}, [{"NAME": "a", "PASSWORD": "12345678"}],
        ]);
        self.pick(odd.as_array().unwrap()).clone()
    }

    /// Replace or remove something, at any depth.
    fn spoil(&mut self, value: &mut Value) {
        let is_here = self.below(5) == 0;
        let is_gone = self.below(3) == 0;
        match value {
            Value::Array(list) if !is_here && !list.is_empty() => {
                let place = self.below(list.len());
                if is_gone {
                    list.remove(place);
                } else {
                    self.spoil(&mut list[place]);
                }
            }
            Value::Object(fields) if !is_here && !fields.is_empty() => {
                let names: Vec<_> = fields.keys().cloned().collect();
                let name = self.pick(&names);
                if is_gone {
                    fields.remove(name);
                } else {
                    self.spoil(&mut fields[name]);
                }
            }
            _ => *value = self.odd(),
        }
    }
}

/// Every answer says how it went, and has a form in which it can leave.
fn check(reply: &Reply) {
    let result = &reply.body["STATUS"]["RESULT"];
    assert!(result.is_string(), "{}", reply.body);
    let bytes = http::answer(reply.code, &reply.body, false);
    assert!(bytes.starts_with(b"HTTP/1.1 "));
}

#[test]
fn the_tv_is_found_after_any_messages() {
    let mut dice = Dice::new();
    let mut now = Instant::now();
    let service = |last| Service {
        title: "Living Room".into(),
        host: "lumo-tv".into(),
        address: [192, 0, 2, last].into(),
        port: 7345,
        fields: ["dt=0", "name=Living Room"].map(Into::into).into(),
    };
    // Another TV has the same names, so its messages are about them.
    let (mut tv, mut other) = (
        Responder::new(service(1), 1, now),
        Responder::new(service(2), 2, now),
    );
    let mut messages = Vec::new();
    for _ in 0..20 {
        now += Duration::from_secs(1);
        messages.extend(other.tick(now));
    }
    messages.extend(other.end());
    let known = messages.last().unwrap().answers.clone();
    let ask = |kind| Message {
        questions: known
            .iter()
            .map(|record| Question {
                name: record.name.clone(),
                kind,
                is_private: false,
            })
            .collect(),
        ..Message::default()
    };
    messages.extend([ask(ANY), ask(POINTER)]);
    let messages: Vec<_> = messages.iter().map(Message::write).collect();
    for _ in 0..rounds(20_000) {
        let mut bytes = dice.pick(&messages).clone();
        dice.damage(&mut bytes);
        now += Duration::from_millis(dice.below(300) as u64);
        let mut answers = tv.tick(now);
        if let Some(message) = Message::read(&bytes) {
            assert_eq!(Message::read(&message.write()).as_ref(), Some(&message));
            answers.extend(tv.hear(&message, dice.below(2) == 0, now));
        }
        for answer in answers {
            assert_eq!(Message::read(&answer.write()), Some(answer));
        }
    }
    // The others are quiet now. It may have another name after all that.
    for _ in 0..30 {
        now += Duration::from_secs(1);
        tv.tick(now);
    }
    let question = Message {
        questions: vec![Question {
            name: Name::new(&["_viziocast", "_tcp", "local"]),
            kind: POINTER,
            is_private: false,
        }],
        ..Message::default()
    };
    assert!(tv.hear(&question, true, now).is_some());
}

/// The entry and everything below it.
fn all(entry: &'static Entry) -> Vec<&'static Entry> {
    let below = table().below(entry).flat_map(all);
    [entry].into_iter().chain(below).collect()
}

fn uris() -> Vec<String> {
    let entries = all(table().find(ROOT).unwrap());
    let place = |entry: &Entry| format!("/menu_native/dynamic/{}", entry.path);
    let fixed = [DEVICE, POWER, keys::PATH, START, PAIR, CANCEL].map(Into::into);
    entries.into_iter().map(place).chain(fixed).collect()
}

#[test]
fn any_request_gets_an_answer() {
    let mut dice = Dice::new();
    let mut lab = Lab::new("hostile-requests");
    let uris = uris();
    let phone = json!({"DEVICE_ID": "a", "DEVICE_NAME": "b", "CHALLENGE_TYPE": 1,
        "PAIRING_REQ_TOKEN": 1, "RESPONSE_VALUE": "1000"});
    let bodies = [
        phone.to_string(),
        json!({"REQUEST": "MODIFY", "VALUE": 1, "HASHVAL": 1}).to_string(),
        json!({"KEYLIST": [{"CODESET": 5, "CODE": 0, "ACTION": "KEYPRESS"}]}).to_string(),
        String::new(),
    ];
    let mut answered = 0;
    for _ in 0..rounds(3000) {
        let (uri, body) = (dice.pick(&uris), dice.pick(&bodies));
        let method = dice.pick(&["GET", "PUT", "PUT"]);
        let query = dice.pick(&["", "", "?FLAT=TRUE&HELPTEXT=TRUE&HASHONLY=TRUE"]);
        let length = body.len();
        let request = format!(
            "{method} {uri}{query} HTTP/1.1\r\nHost: tv\r\nAUTH: {}\r\n\
            Connection: keep-alive\r\nContent-Length: {length}\r\n\r\n{body}",
            lab.key()
        );
        let mut input = request.repeat(1 + dice.below(2)).into_bytes();
        dice.damage(&mut input);
        while let Ok(Some(request)) = http::take(&mut input) {
            check(&lab.interface.answer(&request, Instant::now()));
            answered += 1;
        }
    }
    assert!(answered > rounds(1000), "only {answered}");
}

/// Ask about an entry, and change it to each odd value with the right number.
fn change(lab: &mut Lab, uri: &str, value: &Value) {
    let answer = lab.get(uri);
    let item = &answer["ITEMS"][0];
    let request = if item["TYPE"] == "T_ACTION_V1" {
        "ACTION"
    } else {
        "MODIFY"
    };
    let body = json!({"REQUEST": request, "VALUE": value, "HASHVAL": item["HASHVAL"]});
    check(&lab.ask("PUT", uri, &body.to_string()));
}

#[test]
fn any_value_gets_an_answer() {
    let mut dice = Dice::new();
    let mut lab = Lab::new("hostile-values");
    let uris = uris();
    let names = [
        "REQUEST", "VALUE", "HASHVAL", "KEYLIST", "CODESET", "CODE", "ACTION",
    ];
    let more = [
        "DEVICE_ID",
        "DEVICE_NAME",
        "CHALLENGE_TYPE",
        "PAIRING_REQ_TOKEN",
        "RESPONSE_VALUE",
    ];
    for _ in 0..rounds(1500) {
        let uri = dice.pick(&uris);
        let value = dice.odd();
        change(&mut lab, uri, &value);
        let mut body = Map::new();
        for name in names.iter().chain(&more) {
            body.insert((*name).into(), dice.odd());
        }
        let keys: Vec<_> = (0..dice.below(4))
            .map(|_| Value::from(body.clone()))
            .collect();
        if !keys.is_empty() {
            body.insert("KEYLIST".into(), keys.into());
        }
        check(&lab.ask("PUT", uri, &Value::from(body).to_string()));
        check(&lab.ask("PUT", uri, &value.to_string()));
    }
}

/// A program of Lumo that says something else each time.
struct Odd {
    dice: Dice,
    lines: Value,
}

impl Program for Odd {
    fn ask(&mut self, _: &Value) -> Result<Vec<Value>, Failure> {
        let mut lines = self.lines.clone();
        for _ in 0..self.dice.below(4) {
            self.dice.spoil(&mut lines);
        }
        Ok(lines.as_array().cloned().unwrap_or_default())
    }

    fn tell(&mut self, order: &Value) -> Result<(), Failure> {
        self.ask(order).map(drop)
    }
}

#[test]
fn the_other_programs_can_say_anything() {
    let mut dice = Dice::new();
    let mut lab = Lab::new("hostile-programs");
    lab.show((1920, 1080), true, 60);
    lab.net.borrow_mut().join("Home", -50);
    let state = json!({"order": "state"});
    let base = Value::from(lab.interface.base.ask(&state).unwrap());
    let net = Value::from(lab.interface.net.ask(&state).unwrap());
    let odd = |dice: &mut Dice, lines: &Value| {
        let dice = dice.another();
        Box::new(Odd {
            dice,
            lines: lines.clone(),
        })
    };
    lab.interface.base = odd(&mut dice, &base);
    lab.interface.net = odd(&mut dice, &net);
    let uris = uris();
    let everything = format!("/menu_native/dynamic/{ROOT}?FLAT=TRUE");
    for _ in 0..rounds(150) {
        check(&lab.ask("GET", &everything, ""));
        for _ in 0..10 {
            let uri = dice.pick(&uris);
            let value = dice.odd();
            change(&mut lab, uri, &value);
            check(&lab.ask("GET", uri, ""));
        }
        lab.interface.name();
        lab.interface.go_on(Instant::now() + Duration::from_secs(1));
    }
}

const TOOLS: [&str; 10] = [
    "tv_status",
    "tv_settings",
    "tv_screen",
    "tv_change_setting",
    "tv_switch_input",
    "tv_set_volume",
    "tv_press_keys",
    "tv_type_text",
    "tv_power",
    "tv_show_message",
];

/// A TV with an assistant that may change something, and its key.
fn lab_with_assistant(name: &str) -> (Lab, String) {
    let mut lab = Lab::new(name);
    let phones = &mut lab.interface.phones;
    let key = phones.add_assistant("ai-1", "Helper").unwrap();
    phones.allow("ai-1", true).unwrap();
    (lab, key)
}

/// Every answer to an assistant is one of the protocol, or nothing at all.
fn check_call(reply: &Reply) {
    let body = &reply.body;
    let is_answer =
        body["jsonrpc"] == "2.0" && body["result"].is_object() != body["error"].is_object();
    assert!(is_answer || reply.code == 202 && body.is_null(), "{body}");
    let bytes = http::answer(reply.code, body, false);
    assert!(bytes.starts_with(b"HTTP/1.1 "));
}

/// A call that is all right.
fn call(tool: &str, arguments: Value) -> Value {
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let parameters = json!({"name": tool, "arguments": arguments, "_meta": meta});
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": parameters})
}

/// Arguments that a tool takes, as long as nobody was there first.
fn arguments(lab: &mut Lab, tool: &str) -> Value {
    let screen = lab.base.ask(&json!({"order": "screen"})).unwrap()[0]["screen"].take();
    match tool {
        "tv_settings" => json!({"page": "Picture", "search": "light"}),
        "tv_change_setting" => json!({"path": "picture/backlight", "value": 5, "from": 70}),
        "tv_switch_input" => json!({"input": "hdmi2", "from": screen["input"]["id"]}),
        "tv_set_volume" => json!({"level": 20, "from": 20, "muted": true}),
        "tv_press_keys" => json!({"keys": ["menu", "down", "ok"], "seen": screen["mark"]}),
        "tv_type_text" => json!({"text": "a", "replace": true, "seen": screen["mark"]}),
        "tv_power" => json!({"to": "screen_off", "from": "on", "even_without_return": false}),
        "tv_show_message" => json!({"text": "Hello"}),
        _ => json!({}),
    }
}

#[test]
fn any_call_of_an_assistant_gets_an_answer() {
    let mut dice = Dice::new();
    let (mut lab, key) = lab_with_assistant("hostile-calls");
    let mut now = Instant::now();
    let mut answered = 0;
    for _ in 0..rounds(3000) {
        let tool = *dice.pick(&TOOLS);
        let arguments = arguments(&mut lab, tool);
        let mut call = call(tool, arguments);
        match dice.below(4) {
            0 => {}
            1 => dice.spoil(&mut call),
            _ => dice.spoil(&mut call["params"]["arguments"]),
        }
        let body = call.to_string();
        let length = body.len();
        let request = format!(
            "POST {} HTTP/1.1\r\nHost: tv\r\nAuthorization: Bearer {key}\r\n\
            MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\nMcp-Name: {tool}\r\n\
            Content-Length: {length}\r\n\r\n{body}",
            mcp::PATH
        );
        let mut input = request.into_bytes();
        if dice.below(2) == 0 {
            dice.damage(&mut input);
        }
        while let Ok(Some(request)) = http::take(&mut input) {
            // The path can be a damaged one, which is for phones.
            let reply = lab.interface.answer(&request, now);
            if request.path() == mcp::PATH {
                check_call(&reply);
                answered += 1;
            } else {
                check(&reply);
            }
        }
        now += Duration::from_secs(1);
    }
    assert!(answered > rounds(1500), "only {answered}");
}

#[test]
fn an_assistant_gets_an_answer_whatever_the_base_says() {
    let mut dice = Dice::new();
    let (mut lab, key) = lab_with_assistant("hostile-base");
    lab.show((1920, 1080), true, 60);
    lab.base
        .ask(&json!({"order": "press", "key": "menu"}))
        .unwrap();
    // The tools ask for all three, and find each of them in the same lines.
    let orders = ["state", "settings", "screen"].map(|order| json!({"order": order}));
    let lines = orders.iter().flat_map(|order| lab.base.ask(order).unwrap());
    let lines = Value::from_iter(lines);
    let calls: Vec<_> = TOOLS
        .iter()
        .map(|tool| (*tool, arguments(&mut lab, tool)))
        .collect();
    let dice_of_base = dice.another();
    lab.interface.base = Box::new(Odd {
        dice: dice_of_base,
        lines,
    });
    let mut now = Instant::now();
    for _ in 0..rounds(1500) {
        let (tool, arguments) = dice.pick(&calls).clone();
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}});
        let request = request(Some(&key), "POST", mcp::PATH, &body.to_string());
        check_call(&lab.interface.answer(&request, now));
        now += Duration::from_secs(1);
    }
}
