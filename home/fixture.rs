// SPDX-License-Identifier: GPL-2.0-or-later
//! One synthetic platform shared by the Android and virtual phone checks.
use lumo_home::{Home, Message, PORTS, Page, Reply, number, port, remote::*, render};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: Value,
}

pub struct Fixture {
    pub home: Home,
    seq: u64,
    selected: u8, // 0 is the apps input in this synthetic fixture.
    version: u64,
    app: Value,
}

fn ok() -> Value {
    json!({"STATUS":{"RESULT":"SUCCESS"}})
}
fn item(key: &str, value: Value) -> Value {
    json!({"CNAME":key,"VALUE":value})
}
fn items(values: Vec<Value>) -> Value {
    let mut reply = ok();
    reply["ITEMS"] = values.into();
    reply
}

impl Fixture {
    pub fn new() -> Self {
        let mut lab = Fixture {
            home: Home::new(Duration::from_secs(8)),
            seq: 0,
            selected: 1,
            version: 10,
            app: Value::Null,
        };
        lab.select(1, None);
        lab
    }

    fn list(&self) -> Value {
        let mut rows: Vec<_> = PORTS
            .into_iter()
            .map(|n| {
                json!({
                    "CNAME":format!("hdmi{n}"),"NAME":format!("HDMI-{n}"),
                    "CUSTOM_NAME":if n==5 {"Desk"} else {""},
                    "ENABLED":n!=3,"VISIBLE":n!=2,"SELECTED":self.selected==n
                })
            })
            .collect();
        rows.push(json!({"CNAME":"cast","NAME":"SmartCast","ENABLED":"TRUE",
                         "SELECTED":if self.selected==0 {"TRUE"}else{"FALSE"}}));
        items(vec![item("current_inputs", rows.into())])
    }

    fn current(&self) -> Value {
        let value = if self.selected == 0 {
            "SmartCast".into()
        } else {
            format!("HDMI-{}", self.selected)
        };
        items(vec![
            json!({"CNAME":"current_input","VALUE":value,"HASHVAL":self.version,
                         "READONLY":"FALSE","ENABLED":"TRUE"}),
        ])
    }

    fn select(&mut self, n: u8, id: Option<u64>) -> Reply {
        self.selected = n;
        self.version += 1;
        self.seq += 1;
        let view = observe(&self.list()).unwrap();
        self.home.handle(
            Message::Observe {
                seq: self.seq,
                id,
                view,
            },
            Instant::now(),
        )
    }

    fn press(&mut self, cmd: Exchange) -> &'static str {
        let mut event = self.home.handle(
            Message::Remote {
                method: cmd.method,
                path: cmd.path,
                body: cmd.body,
            },
            Instant::now(),
        );
        if event == Reply::Pass {
            return "platform";
        }
        if let Reply::Switch { id, port } = event {
            // An emulated driver acknowledges once. A separate input list
            // observation must confirm the same port.
            assert_eq!(
                self.home
                    .handle(Message::Ack { id, accepted: true }, Instant::now()),
                Reply::Waiting
            );
            event = self.select(number(port), Some(id));
            assert_eq!(event, Reply::Confirmed { id });
        }
        if event == Reply::Paint {
            let screen = self.home.screen();
            assert_ne!(screen.page, Page::Closed);
            assert!(
                render::frame(screen)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|px| px[3] == 255)
            );
            let shown = Message::Presented {
                revision: screen.revision,
            };
            assert_eq!(self.home.handle(shown, Instant::now()), Reply::Ready);
        }
        "lumo"
    }

    pub fn exchange(&mut self, cmd: Exchange) -> (&'static str, Value) {
        let blocked = || ("declined", json!({"STATUS":{"RESULT":"BLOCKED"}}));
        let ordinary = |r| ("fixture", r);
        match (cmd.method.as_str(), cmd.path.as_str()) {
            ("GET", POWER) => ordinary(items(vec![item("power_mode", 1.into())])),
            ("GET", INPUTS) => ordinary(self.list()),
            ("GET", INPUT) => ordinary(self.current()),
            ("GET", INFO) => ordinary(items(vec![
                item(
                    "source_type",
                    if self.selected == 0 { "Cast" } else { "HDMI" }.into(),
                ),
                item("resolution", "1080p".into()),
                item("vertical_frequency", 120.into()),
                item("hdr", "NO".into()),
            ])),
            ("GET", APP) => {
                // Model the known stale identity after leaving the apps input.
                let mut reply = ok();
                reply["ITEM"] = item("current", self.app.clone());
                ordinary(reply)
            }
            ("PUT", KEYS) => (self.press(cmd), ok()),
            ("PUT", INPUT) => {
                let list = self.list();
                let current = self.current();
                let found = PORTS.into_iter().find(|&n| {
                    switch_body(&list, &current, &list, port(n)).as_ref() == Some(&cmd.body)
                });
                let Some(n) = found else {
                    return blocked();
                };
                self.select(n, None);
                ordinary(ok())
            }
            ("PUT", LAUNCH) => {
                // This is only a catalog identity. There is no web or media player.
                let wanted = json!({"NAME_SPACE":5,"APP_ID":"demo","MESSAGE":null});
                if cmd.body != json!({"VALUE":wanted}) {
                    return blocked();
                }
                self.app = wanted;
                self.select(0, None);
                let mut r = ok();
                r["ITEM"] = item("current", self.app.clone());
                assert!(reported_app(&self.list(), &r, &self.app));
                ordinary(ok())
            }
            // Remaining paths are never consumed by Home. Let the test
            // identify them, without manufacturing a successful read/write.
            _ => ("platform", Value::Null),
        }
    }
}
