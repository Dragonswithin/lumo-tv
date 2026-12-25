// SPDX-License-Identifier: GPL-2.0-or-later
//! Speaks with the TV as the programs of assistants do, with the real base behind it. This
//! file has the protocol, and `tests/tools` what an assistant can do.
use super::*;
use crate::api::tests::{Lab, request};

mod tools;

const LOOKS: usize = 3;

/// A TV with an assistant.
struct Room {
    lab: Lab,
    key: String,
    now: Instant,
}

impl Room {
    fn new(name: &str) -> Self {
        let mut lab = Lab::new(name);
        let key = lab.interface.phones.add_assistant("ai-1", "Helper");
        Self {
            lab,
            key: key.unwrap(),
            now: Instant::now(),
        }
    }

    /// The owner lets the assistant change something.
    fn allow(mut self) -> Self {
        assert!(self.lab.interface.phones.allow("ai-1", true).unwrap());
        self
    }

    /// Send a message with these headers.
    fn send(&mut self, headers: &[(&'static str, &str)], message: &Value) -> Reply {
        let mut request = request(Some(&self.key), "POST", PATH, &message.to_string());
        request.headers = headers
            .iter()
            .map(|(name, value)| (*name, (*value).into()))
            .collect();
        self.lab.interface.answer(&request, self.now)
    }

    /// Call a method in the newest version.
    fn call(&mut self, method: &str, mut parameters: Value) -> Reply {
        let name = parameters["name"].as_str().map(ToOwned::to_owned);
        parameters["_meta"] = json!({VERSION: NEWEST, CAPABILITIES: {}});
        let message = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": parameters});
        let mut headers = vec![("MCP-Protocol-Version", NEWEST), ("Mcp-Method", method)];
        headers.extend(name.iter().map(|name| ("Mcp-Name", name.as_str())));
        self.send(&headers, &message)
    }

    /// The same in an older version.
    fn call_older(&mut self, method: &str, parameters: Value) -> Reply {
        let message = json!({"jsonrpc": "2.0", "id": "a", "method": method, "params": parameters});
        self.send(&[], &message)
    }

    /// Use a tool. The answer is its result, or what went wrong.
    fn tool(&mut self, name: &str, arguments: Value) -> Result<Value, Value> {
        let reply = self.call("tools/call", json!({"name": name, "arguments": arguments}));
        assert_eq!(reply.code, 200, "{}", reply.body);
        let result = &reply.body["result"];
        let content = &result["structuredContent"];
        let text = result["content"][0]["text"].as_str().unwrap();
        if result["isError"] == true {
            assert_eq!(text, content["error"]);
            return Err(content.clone());
        }
        assert_eq!(&serde_json::from_str::<Value>(text).unwrap(), content);
        Ok(content.clone())
    }

    /// The code of a tool that does not do it.
    fn refusal(&mut self, name: &str, arguments: Value) -> String {
        let error = self.tool(name, arguments).unwrap_err();
        error["code"].as_str().unwrap().into()
    }
}

/// The two codes of an answer without a result.
fn codes(reply: &Reply) -> (u16, i64) {
    assert_eq!(reply.body["result"], Value::Null);
    (reply.code, reply.body["error"]["code"].as_i64().unwrap())
}

#[test]
fn only_a_paired_assistant_comes_in() {
    let mut room = Room::new("mcp-enter");
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
    let phone = room.lab.key().to_owned();
    let key = room.key.clone();
    for (key, code) in [(None, 401), (Some("other"), 401), (Some(&*phone), 403)] {
        let reply = room.lab.ask_with(key, "POST", PATH, &list);
        assert_eq!(reply.code, code, "{key:?}");
        assert_eq!(reply.body["result"], Value::Null);
    }
    assert_eq!(room.lab.ask_with(Some(&key), "POST", PATH, &list).code, 200);
    for method in ["GET", "PUT", "DELETE", "OPTIONS"] {
        let reply = room.lab.ask_with(Some(&key), method, PATH, "");
        assert_eq!(reply.code, 405, "{method}");
    }
    let message = serde_json::from_str(&list).unwrap();
    for origin in ["https://example.com", "null", ""] {
        assert_eq!(room.send(&[("Origin", origin)], &message).code, 403);
    }
    room.lab.interface.phones.switch_assistants(false).unwrap();
    assert_eq!(room.send(&[], &message).code, 403);
    room.lab.interface.phones.switch_assistants(true).unwrap();
    assert_eq!(room.send(&[], &message).code, 200);
    room.lab.interface.phones.remove("ai-1").unwrap();
    assert_eq!(room.send(&[], &message).code, 401);
}

#[test]
fn the_key_of_an_assistant_opens_nothing_else() {
    let mut room = Room::new("mcp-key").allow();
    let key = room.key.clone();
    let press = json!({"KEYLIST": [{"CODESET": 5, "CODE": 1, "ACTION": "KEYPRESS"}]}).to_string();
    let uris = [
        ("GET", "/menu_native/dynamic/tv_settings/picture", ""),
        ("PUT", "/key_command/", &*press),
    ];
    for (method, uri, body) in uris {
        assert_eq!(room.lab.ask(method, uri, body).code, 200, "{uri}");
        let reply = room.lab.ask_with(Some(&key), method, uri, body);
        assert_eq!(reply.code, 403, "{uri}");
        assert_eq!(reply.body["STATUS"]["RESULT"], "REQUIRES_PAIRING");
    }
}

#[test]
fn the_newest_version_needs_no_start() {
    let mut room = Room::new("mcp-newest");
    let reply = room.call("server/discover", json!({}));
    assert_eq!(reply.code, 200);
    assert_eq!(
        (&reply.body["id"], &reply.body["jsonrpc"]),
        (&json!(7), &json!("2.0"))
    );
    let result = &reply.body["result"];
    assert_eq!(result["supportedVersions"][0], NEWEST);
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["resultType"], "complete");
    let server = json!({"name": "lumo-tv", "title": "Lumo TV", "version": "1.2.3"});
    assert_eq!(result["_meta"][SERVER], server);
    assert!(result["ttlMs"].is_u64() && result["cacheScope"] == "private");
    assert!(
        result["instructions"]
            .as_str()
            .unwrap()
            .contains("tv_status")
    );
    let result = &room.call("tools/list", json!({})).body["result"];
    assert_eq!(result["tools"].as_array().unwrap().len(), LOOKS);
    assert!(result["ttlMs"].is_u64() && result["cacheScope"] == "private");
    let result = &room.call("tools/call", json!({"name": "tv_status"})).body["result"];
    assert_eq!(
        (&result["isError"], &result["resultType"]),
        (&json!(false), &json!("complete"))
    );
    for method in ["ping", "initialize", "resources/list", ""] {
        assert_eq!(
            codes(&room.call(method, json!({}))),
            (404, -32601),
            "{method}"
        );
    }
}

#[test]
fn headers_have_to_repeat_the_body() {
    let mut room = Room::new("mcp-headers");
    let meta = json!({VERSION: NEWEST, CAPABILITIES: {}});
    let parameters = json!({"name": "tv_status", "_meta": meta});
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": parameters});
    let good = [
        ("MCP-Protocol-Version", NEWEST),
        ("Mcp-Method", "tools/call"),
        ("Mcp-Name", "tv_status"),
    ];
    assert_eq!(room.send(&good, &message).code, 200);
    for (place, others) in [
        (0, [None, Some("2025-11-25"), Some("")]),
        (1, [None, Some("tools/list"), Some("Tools/Call")]),
        (
            2,
            [None, Some("tv_screen"), Some("=?base64?dHZfc2NyZWVu?=")],
        ),
    ] {
        for other in others {
            let mut headers = good.to_vec();
            match other {
                Some(other) => headers[place].1 = other,
                None => drop(headers.remove(place)),
            }
            let reply = room.send(&headers, &message);
            assert_eq!(codes(&reply), (400, -32020), "{headers:?}");
            assert_eq!(reply.body["id"], 1);
        }
    }
    let mut headers = good;
    headers[2].1 = "=?base64?dHZfc3RhdHVz?=";
    assert_eq!(room.send(&headers, &message).code, 200);
}

#[test]
fn a_program_learns_which_versions_there_are() {
    let mut room = Room::new("mcp-versions");
    let mut message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}});
    let expected = json!({"supported": ["2026-07-28", "2025-11-25", "2025-06-18", "2024-11-05"],
        "requested": "2099-01-01"});
    let headers = [
        ("MCP-Protocol-Version", "2099-01-01"),
        ("Mcp-Method", "tools/list"),
    ];
    for meta in [
        Value::Null,
        json!({VERSION: "2099-01-01", CAPABILITIES: {}}),
    ] {
        message["params"]["_meta"] = meta;
        let reply = room.send(&headers, &message);
        assert_eq!(codes(&reply), (400, -32022));
        assert_eq!(reply.body["error"]["data"], expected);
    }
    let headers = [
        ("MCP-Protocol-Version", NEWEST),
        ("Mcp-Method", "tools/list"),
    ];
    for meta in [
        Value::Null,
        json!([]),
        json!({VERSION: 5}),
        json!({VERSION: NEWEST}),
        json!({CAPABILITIES: {}}),
        json!({VERSION: NEWEST, CAPABILITIES: null}),
    ] {
        message["params"]["_meta"] = meta.clone();
        assert_eq!(
            codes(&room.send(&headers, &message)),
            (400, -32602),
            "{meta}"
        );
    }
}

#[test]
fn an_older_program_begins_with_initialize() {
    let mut room = Room::new("mcp-older");
    for (wanted, given) in [
        (json!("2025-11-25"), "2025-11-25"),
        (json!("2025-06-18"), "2025-06-18"),
        (json!("2024-11-05"), "2024-11-05"),
        (json!("2025-03-26"), "2025-11-25"),
        (json!(NEWEST), "2025-11-25"),
        (Value::Null, "2025-11-25"),
    ] {
        let parameters = json!({"protocolVersion": wanted, "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}});
        let reply = room.call_older("initialize", parameters);
        let result = &reply.body["result"];
        assert_eq!(
            (reply.code, &result["protocolVersion"]),
            (200, &json!(given))
        );
        assert_eq!(result["serverInfo"]["name"], "lumo-tv");
        assert_eq!(result["capabilities"], json!({"tools": {}}));
        assert!(result["instructions"].is_string());
        assert_eq!(result["resultType"], Value::Null);
    }
    let started = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let version = [("MCP-Protocol-Version", "2025-11-25")];
    let reply = room.send(&version, &started);
    assert_eq!((reply.code, reply.body), (202, Value::Null));
    assert_eq!(room.call_older("ping", json!({})).body["result"], json!({}));
    let list = room.call_older("tools/list", json!({})).body["result"].clone();
    assert_eq!(list["tools"].as_array().unwrap().len(), LOOKS);
    let result = room.call_older("tools/call", json!({"name": "tv_status"}));
    assert_eq!(result.body["result"]["structuredContent"]["power"], "on");
    for method in ["server/discover", "resources/list"] {
        assert_eq!(
            codes(&room.call_older(method, json!({}))),
            (200, -32601),
            "{method}"
        );
    }
}

#[test]
fn what_is_no_call_gets_a_reason() {
    let mut room = Room::new("mcp-wrong");
    let key = room.key.clone();
    for body in ["", "{", "\"\\ud800\""] {
        let reply = room.lab.ask_with(Some(&key), "POST", PATH, body);
        assert_eq!(codes(&reply), (400, -32700), "{body}");
        assert_eq!(reply.body.get("id"), None);
    }
    for message in [
        json!([]),
        json!([{"jsonrpc": "2.0", "id": 1, "method": "ping"}]),
        json!("ping"),
        json!({"id": 1, "method": "ping"}),
        json!({"jsonrpc": "1.0", "id": 1, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": null, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": 1.5, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": 1}),
        json!({"jsonrpc": "2.0", "id": 1, "result": {}}),
    ] {
        assert_eq!(codes(&room.send(&[], &message)), (400, -32600), "{message}");
    }
    for parameters in [json!([]), json!("a"), Value::Null] {
        let reply = room.call_older("ping", parameters.clone());
        assert_eq!(codes(&reply), (400, -32602), "{parameters}");
    }
    for parameters in [json!({}), json!({"name": 1}), json!({"name": "tv_reset"})] {
        let reply = room.call_older("tools/call", parameters.clone());
        assert_eq!(codes(&reply), (200, -32602), "{parameters}");
    }
    let reply = room.call("tools/call", json!({"name": "tv_reset"}));
    assert_eq!(codes(&reply), (400, -32602));
}

#[test]
fn a_header_can_be_coded() {
    assert_eq!(plain("tv_status"), "tv_status");
    assert_eq!(plain("=?base64?YQ==?="), "a");
    assert_eq!(plain("=?base64?w7zwn5O6?="), "ü📺");
    for same in [
        "=?base64?YQ=?=",
        "=?base64?Y===?=",
        "=?base64?Y Q=?=",
        "=?BASE64?YQ==?=",
        "=?base64?/w==?=",
    ] {
        assert_eq!(plain(same), same);
    }
}

#[test]
fn a_program_that_goes_astray_has_to_wait() {
    let mut room = Room::new("mcp-pace");
    for _ in 0..MOST_CALLS {
        room.tool("tv_screen", json!({})).unwrap();
    }
    assert_eq!(room.refusal("tv_screen", json!({})), "busy");
    room.now += PACE;
    room.tool("tv_screen", json!({})).unwrap();
}
