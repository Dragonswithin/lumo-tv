// SPDX-License-Identifier: GPL-2.0-or-later
//! Paired touchpad. Only the base owns the visit, buttons and release timer.
use super::{Fields, Instant, Interface, Refusal, Reply, Request, Value, json};
use lumo_line::pointer::{Batch, Event, LIMIT};
use std::time::Duration;

pub(crate) const PATH: &str = "/lumo/pointer";
// One move per 60 Hz frame and room for immediate button or wheel changes.
const PER_SECOND: usize = 120;

pub(super) fn answer(api: &mut Interface, request: &Request, now: Instant) -> Reply {
    let mut fields = Fields::new();
    let result = match request.method.as_str() {
        "GET" => send(api, now, None).map(|available| {
            fields.insert("ITEM".into(), json!({"VERSION":1,"AVAILABLE":available}));
        }),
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
    // Never prevent a release. A release mixed with other events still counts.
    if !batch
        .as_ref()
        .is_some_and(|b| matches!(b.events.as_slice(), [Event::Cancel]))
    {
        let times = &mut api.pointers;
        while times
            .pop_front_if(|time| *time + Duration::from_secs(1) <= now)
            .is_some()
        {}
        if times.len() >= PER_SECOND {
            return Err(Refusal::BUSY);
        }
        times.push_back(now);
    }
    let mut order = json!({"order":"pointer"});
    if let Some(batch) = batch {
        order["batch"] = batch.line().into();
    }
    let lines = api.base.ask(&order)?;
    let [line] = lines.as_slice() else {
        return Err(Refusal::FAILURE);
    };
    line["pointer"].as_bool().ok_or(Refusal::FAILURE)
}

fn batch(body: &Value, raw: &[u8]) -> Option<Batch> {
    if body.as_object()?.len() != 4 || body["VERSION"].as_u64()? != 1 {
        return None;
    }
    let visit = u32::try_from(body["VISIT"].as_u64()?).ok()?;
    let seq = body["SEQ"].as_i64()?;
    let list = body["EVENTS"].as_array()?;
    if seq <= 0 || list.len() > LIMIT {
        return None;
    }
    let mut members = 4;
    let mut events = Vec::with_capacity(list.len());
    for item in list {
        let size = item.as_object()?.len();
        members += size;
        let delta = |axis: &str| i32::try_from(item[axis].as_i64()?).ok();
        events.push(match item["T"].as_str()? {
            "M" if size == 3 => Event::Motion {
                dx: delta("DX")?,
                dy: delta("DY")?,
            },
            "W" if size == 3 => Event::Wheel {
                x: delta("DX")?,
                y: delta("DY")?,
            },
            kind @ ("D" | "U") if size == 2 => {
                let button = match item["B"].as_u64()? {
                    1 => 1,
                    2 => 2,
                    _ => return None,
                };
                Event::Button {
                    button,
                    down: kind == "D",
                }
            }
            "X" if size == 1 => Event::Cancel,
            _ => return None,
        });
    }
    // serde_json keeps only the last of repeated fields. All names and
    // strings above are fixed words without a colon, so each colon must
    // account for exactly one field, including inside an event.
    if raw.iter().filter(|&&b| b == b':').count() != members {
        return None;
    }
    Some(Batch {
        visit,
        seq: seq as u64,
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::tests::{Lab, request};

    const HEARTBEAT: &str = r#"{"VERSION":1,"VISIT":0,"SEQ":1,"EVENTS":[]}"#;
    const MENU: &str = r#"{"KEYLIST":[{"CODESET":4,"CODE":8,"ACTION":"KEYPRESS"}]}"#;

    #[test]
    fn only_a_paired_controller_can_read_or_write() {
        let mut lab = Lab::new("pointer-rights");
        let assistant = lab
            .interface
            .phones
            .add_assistant("local", "Helper")
            .unwrap();
        for may_change in [false, true] {
            assert!(lab.interface.phones.allow("local", may_change).unwrap());
            for key in [None, Some("unknown"), Some(assistant.as_str())] {
                assert_eq!(lab.ask_with(key, "GET", PATH, "").code, 403);
                assert_eq!(lab.ask_with(key, "PUT", PATH, HEARTBEAT).code, 403);
            }
        }
        assert!(lab.interface.phones.remove("phone-1").unwrap());
        assert_eq!(lab.ask("PUT", PATH, HEARTBEAT).code, 403);
        assert!(lab.interface.pointers.is_empty());
        assert!(lab.base.borrow().orders.is_empty());
    }

    #[test]
    fn capability_and_one_ordered_write_have_no_echo_or_retry() {
        let mut lab = Lab::new("pointer-pad");
        assert_eq!(
            lab.get(PATH)["ITEM"],
            json!({"VERSION":1,"AVAILABLE":false})
        );
        assert_eq!(
            lab.ask("PUT", PATH, HEARTBEAT).body["STATUS"],
            Refusal::FAILURE.status()
        );
        lab.ask("PUT", crate::keys::PATH, MENU);
        lab.base.borrow_mut().done();
        let read = lab.get(PATH);
        assert_eq!(read["ITEM"], json!({"VERSION":1,"AVAILABLE":true}));
        let body = json!({"VERSION":1,"VISIT":u32::MAX,"SEQ":1,"EVENTS":[
            {"T":"D","B":1},{"T":"M","DX":-7,"DY":18},{"T":"U","B":1},
            {"T":"W","DX":0,"DY":-120},{"T":"D","B":2},{"T":"U","B":2},{"T":"X"}
        ]});
        let reply = lab.ask("PUT", PATH, &body.to_string()).body;
        assert_eq!(reply["STATUS"]["RESULT"], "SUCCESS");
        assert_eq!(reply["URI"], PATH);
        assert_eq!(reply.as_object().unwrap().len(), 2);
        assert_eq!(
            lab.base.borrow_mut().done(),
            [
                json!({"order":"pointer"}),
                json!({"order":"pointer","batch":"4294967295 1 D 1 M -7 18 U 1 W 0 -120 D 2 U 2 X"}),
            ]
        );
        lab.base.borrow_mut().runs = false;
        assert_eq!(lab.get(PATH)["STATUS"], Refusal::BUSY.status());
    }

    #[test]
    fn a_full_batch_and_a_keepalive_fit_the_same_protocol() {
        let heartbeat = serde_json::from_str(HEARTBEAT).unwrap();
        assert_eq!(
            batch(&heartbeat, HEARTBEAT.as_bytes()).unwrap().line(),
            "0 1"
        );
        let movement = json!({"T":"M","DX":i32::MIN,"DY":i32::MAX});
        let full =
            json!({"VERSION":1,"VISIT":u32::MAX,"SEQ":i64::MAX,"EVENTS":vec![movement; LIMIT]});
        let raw = full.to_string();
        let mut wire = format!(
            "PUT {PATH} HTTP/1.1\r\nHost: tv\r\nContent-Length: {}\r\n\r\n{raw}",
            raw.len(),
        )
        .into_bytes();
        let ask = crate::http::take(&mut wire).unwrap().unwrap();
        let line = batch(&full, &ask.body).unwrap().line();
        assert_eq!(Batch::read(&line).unwrap().events.len(), LIMIT);
    }

    #[test]
    fn reject_invalid_fields_or_a_bad_tail_before_any_action() {
        let mut lab = Lab::new("pointer-shape");
        let valid: Value = serde_json::from_str(HEARTBEAT).unwrap();
        for (key, value) in [
            ("VERSION", json!(2)),
            ("VERSION", json!(true)),
            ("VISIT", json!(-1)),
            ("VISIT", json!(4294967296_u64)),
            ("SEQ", json!(0)),
            ("SEQ", json!("1")),
            ("SEQ", json!(9223372036854775808_u64)),
            ("EVENTS", json!(null)),
            ("EVENTS", json!(vec![json!({"T":"X"}); LIMIT + 1])),
            ("order", json!("key")),
        ] {
            let mut body = valid.clone();
            body[key] = value;
            assert_eq!(
                lab.ask("PUT", PATH, &body.to_string()).body["STATUS"],
                Refusal::INVALID_PARAMETER.status()
            );
        }
        for bad in [
            json!({"T":"M","DX":0}),
            json!({"T":"M","DX":0.5,"DY":1}),
            json!({"T":"M","DX":2147483648_i64,"DY":0}),
            json!({"T":"W","DX":0,"DY":-2147483649_i64}),
            json!({"T":"D","B":0}),
            json!({"T":"U","B":3}),
            json!({"T":"U","B":true}),
            json!({"T":"X","B":1}),
            json!({"T":"KEY"}),
            json!(null),
        ] {
            let mut body = valid.clone();
            body["EVENTS"] = json!([{"T":"D","B":1}, bad]);
            assert_eq!(
                lab.ask("PUT", PATH, &body.to_string()).body["STATUS"],
                Refusal::INVALID_PARAMETER.status()
            );
        }
        for raw in [
            r#"{"VERSION":2,"VERSION":1,"VISIT":0,"SEQ":1,"EVENTS":[]}"#,
            r#"{"VERSION":1,"VISIT":0,"SEQ":1,"EVENTS":[{"T":"D","B":3,"B":1}]}"#,
        ] {
            assert_eq!(
                lab.ask("PUT", PATH, raw).body["STATUS"],
                Refusal::INVALID_PARAMETER.status()
            );
        }
        assert_eq!(lab.ask("PUT", PATH, "{").code, 400);
        assert!(lab.base.borrow().orders.is_empty());
    }

    #[test]
    fn only_a_release_alone_can_exceed_the_sliding_limit() {
        let mut lab = Lab::new("pointer-rate");
        lab.ask("PUT", crate::keys::PATH, MENU);
        lab.base.borrow_mut().done();
        let start = Instant::now();
        let ask = request(Some(lab.key()), "GET", PATH, "");
        for _ in 0..PER_SECOND {
            assert_eq!(
                lab.interface.answer(&ask, start).body["STATUS"]["RESULT"],
                "SUCCESS"
            );
        }
        let held = request(Some(lab.key()), "PUT", PATH, HEARTBEAT);
        let release = request(
            Some(lab.key()),
            "PUT",
            PATH,
            r#"{"VERSION":1,"VISIT":0,"SEQ":1,"EVENTS":[{"T":"X"}]}"#,
        );
        let until = start + Duration::from_millis(999);
        assert_eq!(
            lab.interface.answer(&held, until).body["STATUS"],
            Refusal::BUSY.status()
        );
        assert_eq!(
            lab.interface.answer(&release, until).body["STATUS"]["RESULT"],
            "SUCCESS"
        );
        assert_eq!(lab.base.borrow().orders.len(), PER_SECOND + 1);
        let next = start + Duration::from_secs(1);
        assert_eq!(
            lab.interface.answer(&ask, next).body["STATUS"]["RESULT"],
            "SUCCESS"
        );
        assert_eq!(lab.interface.pointers.len(), 1);
    }
}
