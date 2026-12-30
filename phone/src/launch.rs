// SPDX-License-Identifier: GPL-2.0-or-later
//! A shortcut never supplies code, a URI or a button sequence. Ask
//! Base for the named Apps row. Only after its display confirmation
//! may this same connection choose the row, at most once. Complete
//! the reply only after the actual program reports a visible frame.
use crate::inputs::{self, app_namespace};
use crate::program::Program;
use crate::reply::{Delivery, Fields, Pending, Refusal, Reply};
use crate::state::State;
use lumo_line::hub;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(crate) const PATH: &str = "/app/launch";
// The remote waits six seconds for a response. Leave it room for
// transport. The shorter row deadline is enforced separately by Base.
const PATIENCE: Duration = Duration::from_secs(4);

pub(crate) struct Launch {
    id: String,
    // Consumed before sending the only possible confirmation.
    ticket: Option<String>,
    until: Instant,
    pub next: Instant,
}

fn target(body: &Value) -> Result<&str, Refusal> {
    let app = &body["VALUE"];
    let id = app["APP_ID"].as_str().ok_or(Refusal::INVALID_PARAMETER)?;
    let namespace = app["NAME_SPACE"]
        .as_u64()
        .ok_or(Refusal::INVALID_PARAMETER)?;
    if !hub::program(id)
        || id == hub::ID
        || app_namespace(id).map(u64::from) != Some(namespace)
        || !app["MESSAGE"].is_null()
        || body.get("TYPE").is_some_and(|v| v != "T_APP_V1")
        || app.as_object().is_none_or(|fields| {
            fields
                .keys()
                .any(|k| !matches!(k.as_str(), "NAME_SPACE" | "APP_ID" | "MESSAGE"))
        })
    {
        return Err(Refusal::INVALID_PARAMETER);
    }
    Ok(id)
}

impl Launch {
    fn begin(base: &mut dyn Program, body: &Value, now: Instant) -> Result<Option<Self>, Refusal> {
        let id = target(body)?;
        let tv = State::ask(base)?;
        if !tv.has_shortcuts() {
            return Err(Refusal::URI_NOT_FOUND);
        }
        if inputs::presented(&tv)? == Some(id) {
            return Ok(None);
        }
        // No key press or input change is a substitute for an older
        // Base that does not implement a ticket.
        let replies = base.ask(&json!({"order":"app","id":id}))?;
        let [answer] = replies.as_slice() else {
            return Err(Refusal::FAILURE);
        };
        let ticket = answer["ticket"]
            .as_str()
            .filter(|t| t.parse::<u64>().is_ok_and(|n| n.to_string() == *t))
            .ok_or(Refusal::FAILURE)?;
        Ok(Some(Self {
            id: id.into(),
            ticket: Some(ticket.into()),
            until: now + PATIENCE,
            next: now,
        }))
    }

    fn advance(mut self, base: &mut dyn Program, now: Instant) -> Result<Option<Self>, Refusal> {
        if now >= self.until {
            return Err(Refusal::BUSY);
        }
        let tv = State::ask(base)?;
        if let Some(ticket) = &self.ticket {
            if tv.shortcut_ready(ticket)? {
                let confirm = json!({"order":"app","id":self.id,"ticket":self.ticket.take()});
                base.ask(&confirm)?;
            }
        } else {
            match inputs::presented(&tv)? {
                Some(id) if id == self.id => return Ok(None),
                Some(_) => return Err(Refusal::FAILURE),
                None => (),
            }
        }
        // Only this connection waits. The initial row changes quickly.
        // A first Web frame can take seconds and needs fewer reads.
        let interval = if self.ticket.is_some() { 25 } else { 75 };
        self.next = self.until.min(now + Duration::from_millis(interval));
        Ok(Some(self))
    }

    #[cfg(test)]
    pub(crate) fn waiting(next: Instant) -> Self {
        Self {
            id: String::new(),
            ticket: None,
            until: next + PATIENCE,
            next,
        }
    }
}

pub(crate) fn reply(
    base: &mut dyn Program,
    now: Instant,
    body: &[u8],
    pending: Option<Launch>,
) -> Delivery {
    let outcome = match pending {
        Some(launch) => launch.advance(base, now),
        None => match serde_json::from_slice(body) {
            Ok(ref body) => Launch::begin(base, body, now),
            Err(_) => return Delivery::Now(Reply::unreadable(PATH)),
        },
    };
    match outcome {
        Ok(Some(launch)) => Delivery::Later(Pending::Launch(launch)),
        result => Delivery::Now(Reply::new(PATH, result.map(|_| ()), Fields::new())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::tests::{Lab, request};
    use crate::program::Failure;
    use lumo_base::settings::general::HUB;

    struct Fake {
        foreground: Value,
        ready: bool,
        ticket: String,
        orders: Vec<Value>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                foreground: Value::Null,
                ready: false,
                ticket: "2".into(),
                orders: vec![],
            }
        }
    }
    impl Program for Fake {
        fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
            if order["order"] == "state" {
                return Ok(vec![json!({"state":{"on":true,"screen":true,
                    "inputs":[{"id":"lumohub"}],
                    "settings":[{"path":"devices/current_input","value":"Lumo Hub"}],
                    "foreground":self.foreground,
                    "shortcut":{"ready":self.ready,"ticket":self.ticket}}})]);
            }
            self.orders.push(order.clone());
            Ok(vec![json!({"ticket": self.ticket})])
        }
        fn tell(&mut self, _: &Value) -> Result<(), Failure> {
            panic!()
        }
    }

    fn body() -> Value {
        json!({"VALUE":{"NAME_SPACE":4,"APP_ID":"web.photos","MESSAGE":null}})
    }

    #[test]
    fn only_an_installed_program_identity_can_be_requested() {
        for (ns, id) in [(3, "app.hdmi1"), (3, "lumoplayer"), (4, "web.photos-1")] {
            assert_eq!(
                target(&json!({"VALUE":{"NAME_SPACE":ns,"APP_ID":id}})),
                Ok(id)
            );
        }
        for (ns, id) in [
            (8, "hdmi1"),
            (3, "lumohub"),
            (3, "app.a.1"),
            (4, "app.test"),
            (3, "web.photos"),
            (4, "17"),
            (4, "web.screen"),
            (4, lumo_line::desktop::CARD),
            (0, "lumoplayer"),
        ] {
            let value = json!({"VALUE":{"NAME_SPACE":ns,"APP_ID":id}});
            assert_eq!(target(&value), Err(Refusal::INVALID_PARAMETER));
        }
        for (key, value) in [
            ("MESSAGE", json!("https://example.invalid")),
            ("NAME_SPACE", json!("4")),
            ("URI", json!("private")),
            ("APP_ID", Value::Null),
        ] {
            let mut want = body();
            want["VALUE"][key] = value;
            assert_eq!(target(&want), Err(Refusal::INVALID_PARAMETER));
        }
    }

    #[test]
    fn a_foreground_report_alone_cannot_start_an_app() {
        // Some Base versions can name the app but have no launch order.
        struct ReadOnly;
        impl Program for ReadOnly {
            fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
                assert_eq!(order, &json!({"order":"state"}));
                Ok(vec![json!({"state":{
                    "on":true, "screen":true, "foreground":"hdmi5",
                    "inputs":[{"id":"hdmi5"}],
                    "settings":[{"path":"devices/current_input","value":"HDMI-5"}]
                }})])
            }
            fn tell(&mut self, _: &Value) -> Result<(), Failure> {
                panic!()
            }
        }

        let mut base = ReadOnly;
        let state = State::ask(&mut base).unwrap();
        assert_eq!(inputs::presented(&state), Ok(Some("hdmi5")));
        assert!(matches!(
            Launch::begin(&mut base, &body(), Instant::now()),
            Err(Refusal::URI_NOT_FOUND)
        ));
    }

    #[test]
    fn confirm_once_and_require_the_first_picture() {
        let mut base = Fake::new();
        let now = Instant::now();
        let run = Launch::begin(&mut base, &body(), now).unwrap().unwrap();
        let run = run.advance(&mut base, now).unwrap().unwrap();
        assert_eq!(base.orders.len(), 1);
        base.ready = true;
        let run = run.advance(&mut base, now).unwrap().unwrap();
        let run = run.advance(&mut base, now).unwrap().unwrap();
        assert_eq!(
            base.orders,
            vec![
                json!({"order":"app","id":"web.photos"}),
                json!({"order":"app","id":"web.photos","ticket":"2"})
            ]
        );
        base.foreground = "web.photos".into();
        assert!(run.advance(&mut base, now).unwrap().is_none());
        assert!(Launch::begin(&mut base, &body(), now).unwrap().is_none());
        assert_eq!(base.orders.len(), 2);
    }

    #[test]
    fn no_second_attempt_after_a_replaced_ticket_or_deadline() {
        let mut base = Fake::new();
        let now = Instant::now();
        let run = Launch::begin(&mut base, &body(), now).unwrap().unwrap();
        base.ticket = "3".into();
        base.ready = true;
        assert!(matches!(run.advance(&mut base, now), Err(Refusal::FAILURE)));
        assert_eq!(base.orders.len(), 1);
        let run = Launch::begin(&mut base, &body(), now).unwrap().unwrap();
        let run = run.advance(&mut base, now).unwrap().unwrap();
        assert!(matches!(
            run.advance(&mut base, now + PATIENCE),
            Err(Refusal::BUSY)
        ));
        assert_eq!(base.orders.len(), 3);
    }

    #[test]
    fn pairing_is_checked_again_before_a_confirmation() {
        let mut lab = Lab::new("pending-app");
        lab.base.borrow_mut().tv.found(vec![&HUB]);
        let now = Instant::now();
        let ask = request(Some(lab.key()), "PUT", PATH, &body().to_string());
        let assistant = lab
            .interface
            .phones
            .add_assistant("reader", "Reader")
            .unwrap();
        for key in [None, Some(assistant.as_str())] {
            assert_eq!(
                lab.ask_with(key, "PUT", PATH, &body().to_string()).code,
                403
            );
        }
        assert!(lab.base.borrow().orders.is_empty());
        let Delivery::Later(run) = lab.interface.deliver(&ask, now, None) else {
            panic!()
        };
        lab.interface.phones.remove("phone-1").unwrap();
        let Delivery::Now(denied) = lab.interface.deliver(&ask, now, Some(run)) else {
            panic!()
        };
        assert_eq!(denied.code, 403);
        assert_eq!(
            lab.base.borrow_mut().done(),
            [json!({"order":"app","id":"web.photos"})]
        );
    }
}
