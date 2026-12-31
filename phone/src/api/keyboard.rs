// SPDX-License-Identifier: GPL-2.0-or-later
//! A paired phone types into Lumo Desktop, see docs/phone-api.md. This checks the shape of a
//! request and gives Base one `lumo_line::typing::Batch`. Base knows whether the desktop is
//! in front and which batches it has had. Nothing here keeps or logs what somebody types,
//! and a refusal never repeats it.
use super::{Fields, Instant, Interface, Refusal, Reply, Request, Value, json};
use crate::program::Failure;
use lumo_line::typing::{Batch, Event, LIMIT, MODIFIERS, Stroke};
use std::time::Duration;

pub(crate) const PATH: &str = "/lumo/keyboard";
/// The whole request, with every escape in it.
const LONGEST: usize = 1024;
/// A phone sends one batch at a time and repeats a held key ten times.
const PER_SECOND: usize = 60;

pub(super) fn answer(api: &mut Interface, request: &Request, now: Instant) -> Reply {
    let mut fields = Fields::new();
    let result = match request.method.as_str() {
        "GET" => send(api, now, None).map(|available| {
            fields.insert("ITEM".into(), json!({"VERSION":1,"AVAILABLE":available}));
        }),
        "PUT" if request.body.len() > LONGEST => Err(Refusal::INVALID_PARAMETER),
        "PUT" => {
            let Ok(body) = serde_json::from_slice(&request.body) else {
                return Reply::unreadable(PATH);
            };
            batch(&body, &request.body)
                .ok_or(Refusal::INVALID_PARAMETER)
                .and_then(|batch| send(api, now, Some(batch)).map(drop))
        }
        _ => Err(Refusal::NOT_SUPPORTED),
    };
    Reply::new(PATH, result, fields)
}

fn send(api: &mut Interface, now: Instant, batch: Option<Batch>) -> Result<bool, Refusal> {
    let times = &mut api.keyboards;
    while times
        .pop_front_if(|time| *time + Duration::from_secs(1) <= now)
        .is_some()
    {}
    if times.len() >= PER_SECOND {
        return Err(Refusal::BUSY);
    }
    times.push_back(now);
    let mut order = json!({"order":"keyboard"});
    if let Some(batch) = batch {
        order["batch"] = batch.line().into();
    }
    // Too much waits. Base has taken nothing of the batch, so the phone sends it again.
    let lines = api.base.ask(&order).map_err(|failure| match failure {
        Failure::Refused(why) if why == "busy" => Refusal::BUSY,
        failure => failure.into(),
    })?;
    let [line] = lines.as_slice() else {
        return Err(Refusal::FAILURE);
    };
    line["keyboard"].as_bool().ok_or(Refusal::FAILURE)
}

fn batch(body: &Value, raw: &[u8]) -> Option<Batch> {
    let mut count = body.as_object()?.len();
    if count != 4 || body["VERSION"].as_u64()? != 1 {
        return None;
    }
    let visit = u32::try_from(body["VISIT"].as_u64()?).ok()?;
    let seq = body["SEQ"].as_i64().filter(|&seq| seq > 0)?;
    let list = body["EVENTS"].as_array()?;
    if !(1..=LIMIT).contains(&list.len()) {
        return None;
    }
    let mut events = Vec::with_capacity(list.len());
    for item in list {
        let size = item.as_object()?.len();
        count += size;
        events.push(match item["T"].as_str()? {
            "S" if size == 2 => Event::text(item["TEXT"].as_str()?)?,
            "K" if size == 2 => Event::Stroke(Stroke::named(item["KEY"].as_str()?, 0)?),
            "K" if size == 3 => {
                let mods = modifiers(item["MODS"].as_array()?)?;
                Event::Stroke(Stroke::named(item["KEY"].as_str()?, mods)?)
            }
            _ => return None,
        });
    }
    // serde_json keeps only the last of repeated fields.
    (members(raw) == count).then_some(Batch {
        visit,
        seq: seq as u64,
        events,
    })
}

fn modifiers(names: &[Value]) -> Option<u8> {
    let mut mods = 0;
    for name in names {
        let name = name.as_str()?;
        let (_, bit, _) = MODIFIERS.iter().find(|(known, ..)| *known == name)?;
        if mods & bit != 0 {
            return None;
        }
        mods |= bit;
    }
    Some(mods)
}

/// The fields of all objects in a valid JSON text, one for each colon outside its strings.
fn members(raw: &[u8]) -> usize {
    let (mut count, mut in_text, mut escaped) = (0, false, false);
    for byte in raw {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => in_text = !in_text,
            b':' if !in_text => count += 1,
            _ => {}
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::tests::{Lab, request};
    use crate::program::{Program, understand};
    use std::cell::RefCell;
    use std::rc::Rc;

    const HELLO: &str = r#"{"VERSION":1,"VISIT":7,"SEQ":1,"EVENTS":[{"T":"S","TEXT":"a"}]}"#;

    fn read(raw: &str) -> Option<String> {
        batch(&serde_json::from_str(raw).unwrap(), raw.as_bytes()).map(|batch| batch.line())
    }

    #[test]
    fn only_a_paired_controller_can_ask_or_type() {
        let mut lab = Lab::new("keyboard-rights");
        let assistant = lab
            .interface
            .phones
            .add_assistant("local", "Helper")
            .unwrap();
        for may_change in [false, true] {
            assert!(lab.interface.phones.allow("local", may_change).unwrap());
            for key in [None, Some("unknown"), Some(assistant.as_str())] {
                assert_eq!(lab.ask_with(key, "GET", PATH, "").code, 403);
                assert_eq!(lab.ask_with(key, "PUT", PATH, HELLO).code, 403);
            }
        }
        assert!(lab.interface.keyboards.is_empty());
        assert!(lab.base.borrow().orders.is_empty());
    }

    #[test]
    fn a_tv_without_an_open_desktop_says_so_and_types_nothing() {
        let mut lab = Lab::new("keyboard-none");
        let read = lab.get(PATH);
        assert_eq!(read["ITEM"], json!({"VERSION":1,"AVAILABLE":false}));
        let reply = lab.ask("PUT", PATH, HELLO).body;
        assert_eq!(reply["STATUS"], Refusal::FAILURE.status());
        assert!(!reply.to_string().contains("TEXT"));
        assert_eq!(
            lab.base.borrow_mut().done(),
            [
                json!({"order":"keyboard"}),
                json!({"order":"keyboard","batch":"7 1 S 1 a"}),
            ]
        );
        assert_eq!(
            lab.ask("DELETE", PATH, "").body["STATUS"],
            Refusal::NOT_SUPPORTED.status()
        );
    }

    /// Base with a desktop in front, as far as its answers go. The last one is the next.
    struct Desktop {
        answers: Vec<&'static str>,
        batches: Vec<Value>,
    }

    impl Program for Desktop {
        fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
            self.batches.push(order["batch"].clone());
            let answer = self.answers.pop().ok_or(Failure::Silent)?;
            understand(&answer.lines().map(str::to_owned).collect::<Vec<_>>())
        }

        fn tell(&mut self, order: &Value) -> Result<(), Failure> {
            self.ask(order).map(drop)
        }
    }

    #[test]
    fn only_a_batch_that_can_come_again_is_busy() {
        let mut lab = Lab::new("keyboard-full");
        let desktop = Rc::new(RefCell::new(Desktop {
            answers: vec![
                r#"{"failed":"keyboard","why":"unavailable"}"#,
                "{\"keyboard\":true}\n{\"done\":\"keyboard\"}",
                r#"{"failed":"keyboard","why":"busy"}"#,
            ],
            batches: Vec::new(),
        }));
        lab.interface.base = Box::new(desktop.clone());
        // No room, the same batch again, a menu over the desktop, and no answer at all.
        for result in ["BUSY", "SUCCESS", "FAILURE", "BUSY"] {
            let reply = lab.ask("PUT", PATH, HELLO);
            assert_eq!(
                (reply.code, &reply.body["STATUS"]["RESULT"]),
                (200, &json!(result))
            );
        }
        assert_eq!(desktop.borrow().batches, vec![json!("7 1 S 1 a"); 4]);
    }

    #[test]
    fn a_text_can_contain_what_looks_like_json() {
        let body = json!({"VERSION":1,"VISIT":u32::MAX,"SEQ":i64::MAX,"EVENTS":[
            {"T":"S","TEXT":"{\"T\": \\\" 🌍: \""},
            {"T":"K","KEY":"C","MODS":["CTRL"]},
            {"T":"K","KEY":"TAB","MODS":[]},
            {"T":"K","KEY":"SUPER"},
        ]});
        let line = read(&body.to_string()).unwrap();
        assert_eq!(
            line,
            "4294967295 9223372036854775807 S 13 {\"T\": \\\" 🌍: \" K 46 1 K 15 0 K 125 0"
        );
        let escaped = HELLO.replace("\"a\"", r#""\u00e9\ud83c\udf0d""#);
        assert_eq!(read(&escaped).unwrap(), "7 1 S 2 é🌍");
    }

    #[test]
    fn the_longest_request_reaches_base_and_a_longer_one_nobody() {
        let mut lab = Lab::new("keyboard-long");
        let list: Vec<_> = (0..4)
            .map(|_| json!({"T":"S","TEXT":"\"".repeat(100)}))
            .collect();
        let mut body = json!({"VERSION":1,"VISIT":1,"SEQ":1,"EVENTS":list}).to_string();
        body.extend(std::iter::repeat_n(' ', LONGEST - body.len()));
        lab.ask("PUT", PATH, &body);
        assert_eq!(lab.base.borrow_mut().done().len(), 1);
        body.push(' ');
        assert_eq!(
            lab.ask("PUT", PATH, &body).body["STATUS"],
            Refusal::INVALID_PARAMETER.status()
        );
        assert!(lab.base.borrow().orders.is_empty());
    }

    #[test]
    fn a_bad_part_refuses_everything_before_base_hears_of_it() {
        let mut lab = Lab::new("keyboard-shape");
        let mut refused = |raw: &str| {
            assert_eq!(
                lab.ask("PUT", PATH, raw).body["STATUS"],
                Refusal::INVALID_PARAMETER.status(),
                "{raw}"
            );
            assert!(lab.base.borrow().orders.is_empty());
        };
        let valid: Value = serde_json::from_str(HELLO).unwrap();
        for (key, value) in [
            ("VERSION", json!(2)),
            ("VISIT", json!(4294967296_u64)),
            ("SEQ", json!(0)),
            ("SEQ", json!("1")),
            ("EVENTS", json!([])),
            (
                "EVENTS",
                json!(vec![json!({"T":"K","KEY":"UP"}); LIMIT + 1]),
            ),
            ("MORE", json!(1)),
        ] {
            let mut body = valid.clone();
            body[key] = value;
            refused(&body.to_string());
        }
        for bad in [
            json!({"T":"S","TEXT":""}),
            json!({"T":"S","TEXT":"a\n"}),
            json!({"T":"S","TEXT":"a".repeat(257)}),
            json!({"T":"S","TEXT":"a","MODS":[]}),
            json!({"T":"K","KEY":"A"}),
            json!({"T":"K","KEY":"A","MODS":["SHIFT"]}),
            json!({"T":"K","KEY":"a","MODS":["CTRL"]}),
            json!({"T":"K","KEY":"A","MODS":["CTRL","CTRL"]}),
            json!({"T":"K","KEY":"A","MODS":["HYPER"]}),
            json!({"T":"K","KEY":"A","MODS":"CTRL"}),
            json!({"T":"K","KEY":"F2","MODS":["CTRL","ALT"]}),
            json!({"T":"K","KEY":"BACKSPACE","MODS":["ALT","SHIFT","CTRL"]}),
            json!({"T":"M","DX":1,"DY":1}),
            json!("S"),
        ] {
            let mut body = valid.clone();
            body["EVENTS"] = json!([{"T":"S","TEXT":"a"}, bad]);
            refused(&body.to_string());
        }
        refused(&HELLO.replace("\"SEQ\":1", "\"SEQ\":2,\"SEQ\":1"));
        refused(&HELLO.replace("\"TEXT\"", "\"TEXT\":\"b\",\"TEXT\""));
        assert_eq!(lab.ask("PUT", PATH, "{").code, 400);
    }

    #[test]
    fn sixty_requests_fit_into_a_second() {
        let mut lab = Lab::new("keyboard-rate");
        let start = Instant::now();
        let ask = request(Some(lab.key()), "GET", PATH, "");
        let mut result = |at: Instant| {
            let status = lab.interface.answer(&ask, at).body["STATUS"].clone();
            status["RESULT"].as_str().unwrap().to_owned()
        };
        for _ in 0..PER_SECOND {
            assert_eq!(result(start), "SUCCESS");
        }
        assert_eq!(result(start + Duration::from_millis(999)), "BUSY");
        assert_eq!(result(start + Duration::from_secs(1)), "SUCCESS");
    }
}
