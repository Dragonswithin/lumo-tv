// SPDX-License-Identifier: GPL-2.0-or-later
//! What Home Assistant asks of a VIZIO TV, said in Lumo's own phone API.
//!
//! Home Assistant's built-in VIZIO integration uses the same API as Lumo
//! Remote, with a few differences. `answer` translates only those and hands
//! every other request on unchanged. It has no rights and no state: whatever it
//! wants to know or do, it has to ask Lumo, which treats the question like a
//! request from a paired phone.
//!
//! src/main.rs connects this to Lumo. Nothing in Lumo's base refers to it, so
//! the folder can be left out or deleted. README.md lists the differences.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MENUS: &str = "/menu_native/dynamic/tv_settings";
const NAMES: &str = "/menu_native/dynamic/tv_settings/devices/name_input";
const INPUT: &str = "/menu_native/dynamic/tv_settings/devices/current_input";
const INPUTS: &str = "/menu_native/dynamic/tv_settings/devices/current_inputs";
const LAUNCH: &str = "/app/launch";
const KEYS: &str = "/key_command/";

/// One request of the phone API, without its sender's permission.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: Value,
}

fn request(method: &str, path: &str, body: Value) -> Request {
    Request {
        method: method.into(),
        path: path.into(),
        body,
    }
}

fn items(rows: Vec<Value>) -> Value {
    json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":rows})
}

/// The rows of Lumo's input list, or nothing if the reply is not one.
fn rows(list: &Value) -> Option<&Vec<Value>> {
    (list["STATUS"]["RESULT"] == "SUCCESS")
        .then(|| list["ITEMS"][0]["VALUE"].as_array())
        .flatten()
}

/// Home Assistant offers every input in this list, so it must hold only those
/// that Lumo will switch to. `VALUE` is the owner's own name for the input.
fn names(list: Value) -> Value {
    let Some(rows) = rows(&list) else {
        return list;
    };
    let usable = rows
        .iter()
        .filter(|row| row["ENABLED"] == true && row["VISIBLE"] == true);
    let named = usable.map(|row| {
        let label = match row["CUSTOM_NAME"].as_str() {
            Some(own) if !own.is_empty() => &row["CUSTOM_NAME"],
            _ => &row["NAME"],
        };
        json!({"CNAME":row["CNAME"],"NAME":row["NAME"],"TYPE":"T_DEVICE_V1",
               "VALUE":{"NAME":label,"METADATA":""}})
    });
    items(named.collect())
}

/// Home Assistant names an input by its short ID, such as `hdmi1`. Lumo takes
/// the displayed name. Anything else stays as it is, for Lumo to refuse.
fn by_name(list: &Value, mut body: Value) -> Value {
    let row = rows(list).and_then(|rows| rows.iter().find(|row| row["CNAME"] == body["VALUE"]));
    if let Some(row) = row {
        body["VALUE"] = row["NAME"].clone();
    }
    body
}

/// VIZIO's own home screen, which Home Assistant always offers as an app.
fn is_home(body: &Value) -> bool {
    body["VALUE"]["APP_ID"] == "1" && body["VALUE"]["NAME_SPACE"] == 4
}

/// Answer one request. `None` means that Lumo did not reply to a question.
pub fn answer(wanted: Request, ask: &mut impl FnMut(Request) -> Option<Value>) -> Option<Value> {
    match (wanted.method.as_str(), wanted.path.as_str()) {
        // Asked only to see whether the permission is still valid. Lumo has
        // checked that already. These are the two menus with replies.
        ("GET", MENUS) => Some(items(vec![
            json!({"CNAME":"audio","NAME":"Audio","TYPE":"T_MENU_V1"}),
            json!({"CNAME":"devices","NAME":"Devices","TYPE":"T_MENU_V1"}),
        ])),
        ("GET", NAMES) => Some(names(ask(request("GET", INPUTS, Value::Null))?)),
        ("PUT", INPUT) => {
            let list = ask(request("GET", INPUTS, Value::Null))?;
            ask(request("PUT", INPUT, by_name(&list, wanted.body)))
        }
        ("PUT", LAUNCH) if is_home(&wanted.body) => {
            let home = json!({"KEYLIST":[{"CODESET":4,"CODE":15,"ACTION":"KEYPRESS"}]});
            ask(request("PUT", KEYS, home))
        }
        _ => ask(wanted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Value {
        let row = |id: &str, name: &str, own: &str, enabled: bool, visible: bool| {
            json!({"CNAME":id,"NAME":name,"CUSTOM_NAME":own,"ENABLED":enabled,
                   "VISIBLE":visible,"SELECTED":id == "hdmi1"})
        };
        items(vec![json!({"CNAME":"current_inputs","VALUE":[
            row("hdmi1", "HDMI-1", "", true, true), row("hdmi2", "HDMI-2", "", true, false),
            row("hdmi3", "HDMI-3", "", false, true), row("hdmi5", "HDMI-5", "Desk", true, true),
            row("cast", "SmartCast", "", true, true)]})])
    }

    /// Runs one request against a Lumo that only knows its inputs.
    fn exchange(wanted: Request) -> (Option<Value>, Vec<Request>) {
        let mut asked = Vec::new();
        let reply = answer(wanted, &mut |question| {
            let reply = match question.path.as_str() {
                INPUTS => list(),
                _ => json!({"STATUS":{"RESULT":"SUCCESS"}}),
            };
            asked.push(question);
            Some(reply)
        });
        (reply, asked)
    }

    #[test]
    fn only_inputs_that_can_be_chosen_are_offered() {
        let (reply, asked) = exchange(request("GET", NAMES, Value::Null));
        let reply = reply.unwrap();
        let shown = reply["ITEMS"].as_array().unwrap().iter();
        let shown: Vec<_> = shown
            .map(|row| (row["CNAME"].as_str(), row["VALUE"]["NAME"].as_str()))
            .collect();
        let named = |id, name| (Some(id), Some(name));
        assert_eq!(
            shown,
            [
                named("hdmi1", "HDMI-1"),
                named("hdmi5", "Desk"),
                named("cast", "SmartCast")
            ]
        );
        assert_eq!(asked, [request("GET", INPUTS, Value::Null)]);
    }

    #[test]
    fn a_failed_input_list_is_not_turned_into_an_empty_one() {
        let busy = json!({"STATUS":{"RESULT":"BLOCKED"}});
        let wanted = request("GET", NAMES, Value::Null);
        let reply = answer(wanted, &mut |_| Some(busy.clone()));
        assert_eq!(reply, Some(busy));
    }

    #[test]
    fn a_short_input_id_becomes_the_name_and_nothing_else_changes() {
        for (value, sent) in [("hdmi5", "HDMI-5"), ("HDMI-5", "HDMI-5"), ("Desk", "Desk")] {
            let body = |value| json!({"REQUEST":"MODIFY","HASHVAL":7,"VALUE":value});
            let (_, asked) = exchange(request("PUT", INPUT, body(value)));
            assert_eq!(asked.len(), 2);
            assert_eq!(asked[1], request("PUT", INPUT, body(sent)));
        }
    }

    #[test]
    fn the_stock_home_screen_opens_lumo_home_and_other_apps_pass_through() {
        let app = |id, space| json!({"VALUE":{"APP_ID":id,"NAME_SPACE":space,"MESSAGE":null}});
        let (_, asked) = exchange(request("PUT", LAUNCH, app("1", 4)));
        let [key] = asked.as_slice() else { panic!() };
        assert_eq!(key.path, KEYS);
        assert_eq!(key.body["KEYLIST"][0]["CODE"], 15);
        for other in [app("1", 3), app("demo", 5)] {
            let wanted = request("PUT", LAUNCH, other);
            assert_eq!(exchange(wanted.clone()).1, [wanted]);
        }
    }

    #[test]
    fn everything_else_goes_to_lumo_unchanged() {
        for (method, path) in [
            ("GET", "/state/device/power_mode"),
            ("GET", "/state_extended"),
            ("GET", "/app/current"),
            ("GET", INPUT),
            ("PUT", KEYS),
            ("PUT", NAMES),
        ] {
            let wanted = request(method, path, json!({"any":"thing"}));
            assert_eq!(exchange(wanted.clone()).1, [wanted]);
        }
    }

    #[test]
    fn a_missing_answer_from_lumo_is_never_replaced_by_a_guess() {
        for (method, path) in [("GET", NAMES), ("PUT", INPUT), ("PUT", KEYS)] {
            let wanted = request(method, path, Value::Null);
            assert_eq!(answer(wanted, &mut |_| None), None);
        }
    }
}
