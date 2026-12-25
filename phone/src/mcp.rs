// SPDX-License-Identifier: GPL-2.0-or-later
//! The door for AI assistants: they can look at the TV, and change something if its owner
//! allows that.
//!
//! An assistant speaks the Model Context Protocol, as
//! <https://modelcontextprotocol.io/specification> describes it, with requests to one path
//! of the interface. In the newest version each request stands for itself and names the
//! version. Programs with an older one begin with `initialize`. Nothing is remembered for
//! them either: the key in each request says who asks, and the TV what it is doing.
//!
//! An assistant is paired like a phone, see `pairing`. Its key is good for nothing but this,
//! and the key of a phone does not count here. What an assistant can do is in `tools`.
use crate::api::Interface;
use crate::http::Request;
use crate::phones::Rights;
use crate::reply::Reply;
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tools::Caller;

mod schema;
mod tools;

pub const PATH: &str = "/mcp";

const NEWEST: &str = "2026-07-28";
/// Those that begin with `initialize`, the newest first. 2025-03-26 is missing, because a
/// server has to take several calls in one body there.
const OLDER: [&str; 3] = ["2025-11-25", "2025-06-18", "2024-11-05"];

/// What the newest version adds to each request and to each answer.
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// How long a program can keep the list of the tools, in milliseconds. The owner can change
/// what an assistant may do at any time.
const KEEP: u32 = 60_000;
/// More calls than that within this time are no help for anybody, and only a program that
/// has gone astray makes them.
const MOST_CALLS: usize = 50;
const PACE: Duration = Duration::from_secs(10);

/// Why a request is no call that the TV understands: the HTTP code, and the code, the
/// sentence and the details in the answer.
struct Fault(u16, i32, String, Value);

/// The codes of JSON-RPC, and two of the protocol itself.
const NO_JSON: i32 = -32700;
const NO_CALL: i32 = -32600;
const NO_METHOD: i32 = -32601;
const WRONG_PARAMETERS: i32 = -32602;
const OTHER_HEADER: i32 = -32020;
const OTHER_VERSION: i32 = -32022;

fn fault(http: u16, code: i32, text: impl Into<String>) -> Fault {
    Fault(http, code, text.into(), Value::Null)
}

impl Fault {
    fn reply(self, id: Option<&Value>) -> Reply {
        let Self(http, code, message, data) = self;
        let mut error = json!({"code": code, "message": message});
        if !data.is_null() {
            error["data"] = data;
        }
        let mut body = json!({"jsonrpc": "2.0", "error": error});
        if let Some(id) = id {
            body["id"] = id.clone();
        }
        Reply { code: http, body }
    }
}

/// Counts the calls of the last seconds, of all assistants together.
#[derive(Default)]
pub struct Pace(VecDeque<Instant>);

impl Pace {
    /// Whether one more call is all right.
    fn has_room(&mut self, now: Instant) -> bool {
        while self.0.pop_front_if(|time| *time + PACE <= now).is_some() {}
        let has_room = self.0.len() < MOST_CALLS;
        if has_room {
            self.0.push_back(now);
        }
        has_room
    }
}

/// One call of a program.
struct Call<'a> {
    method: &'a str,
    /// An object, or null if there are none.
    parameters: &'a Value,
    is_newest: bool,
}

pub fn answer(interface: &mut Interface, request: &Request, now: Instant) -> Reply {
    let caller = match enter(interface, request) {
        Ok(caller) => caller,
        Err(fault) => return fault.reply(None),
    };
    let message: Value = match serde_json::from_slice(&request.body) {
        Ok(message) => message,
        Err(_) => return fault(400, NO_JSON, "The body is not JSON.").reply(None),
    };
    let id = message.get("id");
    let is_id = |id: &Value| id.is_string() || id.is_i64() || id.is_u64();
    let method = message["method"]
        .as_str()
        .filter(|_| message["jsonrpc"] == "2.0");
    let Some(method) = method.filter(|_| id.is_none_or(is_id)) else {
        return fault(400, NO_CALL, "The body is not one JSON-RPC 2.0 request.").reply(None);
    };
    let Some(id) = id else {
        // This is only news, and there is none that the TV has to know.
        return Reply {
            code: 202,
            body: Value::Null,
        };
    };
    let outcome = Call::read(request, method, &message).and_then(|call| {
        call.answer(interface, &caller, now)
            .map(|result| (call, result))
    });
    match outcome {
        Err(fault) => fault.reply(Some(id)),
        Ok((call, mut result)) => {
            if call.is_newest {
                result.insert("resultType".into(), "complete".into());
                result.insert("_meta".into(), json!({SERVER: server(interface)}));
            }
            let body = json!({"jsonrpc": "2.0", "id": id, "result": result});
            Reply { code: 200, body }
        }
    }
}

/// Who asks, if it is an assistant that can come in.
fn enter(interface: &Interface, request: &Request) -> Result<Caller, Fault> {
    // Only a browser says where a request comes from. Pages of the internet have no
    // business here, even if somebody at home opens them.
    if request.header("Origin").is_some() {
        return Err(fault(403, 403, "A page in a browser cannot use this."));
    }
    let phones = &interface.phones;
    let key = request.key.as_deref();
    let Some(phone) = key.and_then(|key| phones.find(key)) else {
        let text = "This assistant is not paired with the TV.";
        return Err(fault(401, 401, text));
    };
    let Rights::Assist { may_change } = phone.rights else {
        return Err(fault(403, 403, "This is the key of a phone."));
    };
    if !phones.takes_assistants() {
        let text = "The owner of the TV has switched AI assistants off.";
        return Err(fault(403, 403, text));
    }
    if request.method != "POST" {
        return Err(fault(405, 405, "Each message is a POST request."));
    }
    Ok(Caller {
        name: phone.name.clone(),
        may_change,
    })
}

/// What this server calls itself.
fn server(interface: &Interface) -> Value {
    let version = interface.device.version;
    json!({"name": "lumo-tv", "title": "Lumo TV", "version": version})
}

impl<'a> Call<'a> {
    fn read(request: &Request, method: &'a str, message: &'a Value) -> Result<Self, Fault> {
        let parameters = message.get("params").unwrap_or(&Value::Null);
        if !parameters.is_object() && message.get("params").is_some() {
            return Err(fault(400, WRONG_PARAMETERS, "`params` is no object."));
        }
        let header = request.header("MCP-Protocol-Version");
        let meta = &parameters["_meta"];
        let named = &meta[VERSION];
        let is_newest = !named.is_null() || header == Some(NEWEST);
        let supported = || std::iter::once(NEWEST).chain(OLDER).collect::<Vec<_>>();
        let other = |version: &str| {
            let data = json!({"supported": supported(), "requested": version});
            let text = "This version of the protocol is not supported.";
            Err(Fault(400, OTHER_VERSION, text.into(), data))
        };
        if is_newest {
            let Some(named) = named.as_str() else {
                let text = format!("`_meta` has no `{VERSION}`.");
                return Err(fault(400, WRONG_PARAMETERS, text));
            };
            agree("MCP-Protocol-Version", header, Some(named))?;
            if named != NEWEST {
                return other(named);
            }
            if !meta[CAPABILITIES].is_object() {
                let text = format!("`_meta` has no `{CAPABILITIES}`.");
                return Err(fault(400, WRONG_PARAMETERS, text));
            }
            agree("Mcp-Method", request.header("Mcp-Method"), Some(method))?;
            if method == "tools/call" {
                let name = request.header("Mcp-Name").map(plain);
                agree("Mcp-Name", name.as_deref(), parameters["name"].as_str())?;
            }
        } else if let Some(version) = header
            && !OLDER.contains(&version)
        {
            return other(version);
        }
        Ok(Self {
            method,
            parameters,
            is_newest,
        })
    }

    fn answer(
        &self,
        interface: &mut Interface,
        caller: &Caller,
        now: Instant,
    ) -> Result<Map<String, Value>, Fault> {
        let abilities = json!({"tools": {}});
        let instructions = tools::instructions(caller);
        let result = match (self.method, self.is_newest) {
            ("server/discover", true) => {
                let versions: Vec<_> = std::iter::once(NEWEST).chain(OLDER).collect();
                json!({"supportedVersions": versions, "capabilities": abilities,
                    "instructions": instructions, "ttlMs": KEEP, "cacheScope": "private"})
            }
            ("initialize", false) => {
                let wanted = &self.parameters["protocolVersion"];
                let known = OLDER.into_iter().find(|known| wanted == known);
                json!({"protocolVersion": known.unwrap_or(OLDER[0]), "capabilities": abilities,
                    "serverInfo": server(interface), "instructions": instructions})
            }
            ("ping", false) => json!({}),
            ("tools/list", true) => {
                json!({"tools": tools::list(caller), "ttlMs": KEEP, "cacheScope": "private"})
            }
            ("tools/list", false) => json!({"tools": tools::list(caller)}),
            ("tools/call", _) => self.use_tool(interface, caller, now)?,
            (method, is_newest) => {
                let http = if is_newest { 404 } else { 200 };
                let text = format!("There is no method `{method}`.");
                return Err(fault(http, NO_METHOD, text));
            }
        };
        match result {
            Value::Object(result) => Ok(result),
            _ => unreachable!("each of them is an object"),
        }
    }

    fn use_tool(
        &self,
        interface: &mut Interface,
        caller: &Caller,
        now: Instant,
    ) -> Result<Value, Fault> {
        // The newest version has a code for this in HTTP, too.
        let http = if self.is_newest { 400 } else { 200 };
        let wrong = |text: String| fault(http, WRONG_PARAMETERS, text);
        let name = self.parameters["name"].as_str();
        let name = name.ok_or_else(|| wrong("The call has no `name`.".into()))?;
        let tool = tools::find(name).ok_or_else(|| wrong(format!("Unknown tool: {name}")))?;
        let nothing = json!({});
        let arguments = self.parameters.get("arguments").unwrap_or(&nothing);
        let outcome = match interface.pace.has_room(now) {
            true => tool.call(&mut *interface.base, caller, arguments),
            false => Err(tools::Failure::busy()),
        };
        let (result, is_error) = match outcome {
            Ok(result) => (result, false),
            Err(failure) => (failure.json(), true),
        };
        // Programs that do not know the second form show the first one.
        let text = match result["error"].as_str().filter(|_| is_error) {
            Some(error) => error.to_owned(),
            None => result.to_string(),
        };
        Ok(json!({"content": [{"type": "text", "text": text}],
            "structuredContent": result, "isError": is_error}))
    }
}

/// A header has to repeat what the body says, so that nobody on the way can mistake a call.
fn agree(name: &str, header: Option<&str>, body: Option<&str>) -> Result<(), Fault> {
    if header.is_some() && header == body {
        return Ok(());
    }
    let header = header.map_or("is missing".into(), |header| format!("is `{header}`"));
    let body = body.map_or("nothing".into(), |body| format!("`{body}`"));
    let text = format!("The header {name} {header}, but the body has {body}.");
    Err(fault(400, OTHER_HEADER, text))
}

/// The value of a header that can be written in Base64.
fn plain(header: &str) -> String {
    let coded = header.strip_prefix("=?base64?");
    let coded = coded.and_then(|rest| rest.strip_suffix("?="));
    let Some(coded) = coded else {
        return header.into();
    };
    // Without a meaning, the value is certainly not the one in the body.
    decode(coded).unwrap_or_else(|| header.into())
}

fn decode(text: &str) -> Option<String> {
    let digits = text.trim_end_matches('=');
    if !text.len().is_multiple_of(4) || text.len() - digits.len() > 2 {
        return None;
    }
    let (mut bytes, mut bits, mut count) = (Vec::new(), 0u32, 0);
    for digit in digits.bytes() {
        let value = match digit {
            b'A'..=b'Z' => digit - b'A',
            b'a'..=b'z' => digit - b'a' + 26,
            b'0'..=b'9' => digit - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests;
