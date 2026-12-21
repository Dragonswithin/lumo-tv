// SPDX-License-Identifier: GPL-2.0-or-later
//! One synthetic platform shared by the Android and virtual phone checks.
use lumo_home::{
    Home, Message, PORTS, Page, Reply,
    inputs::{Input, Snapshot, Sources},
    number,
    remote::*,
    render,
};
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
    sources: Sources,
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
            sources: Sources::new(10),
            app: Value::Null,
        };
        lab.select(1, None);
        lab
    }

    fn snapshot(&self) -> Snapshot {
        let mut rows: Vec<_> = PORTS
            .into_iter()
            .map(|n| Input {
                cname: format!("hdmi{n}"),
                name: format!("HDMI-{n}"),
                custom_name: if n == 5 { "Desk" } else { "" }.into(),
                enabled: n != 3,
                visible: n != 2,
                selected: self.selected == n,
            })
            .collect();
        rows.push(Input {
            cname: "cast".into(),
            name: "SmartCast".into(),
            custom_name: String::new(),
            enabled: true,
            visible: true,
            selected: self.selected == 0,
        });
        let active = rows.iter().find(|row| row.selected).unwrap();
        Snapshot::reconcile(rows.clone(), &active.cname, &rows).unwrap()
    }

    fn select(&mut self, n: u8, id: Option<u64>) -> Reply {
        self.selected = n;
        self.seq += 1;
        let snapshot = self.snapshot();
        self.sources.observe(Some(&snapshot));
        let view = snapshot.view();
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
            ("GET", INPUTS) => ordinary(self.snapshot().list()),
            ("GET", INPUT) => ordinary(self.sources.current(&self.snapshot()).unwrap()),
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
                let Some(target) = self.sources.request(&self.snapshot(), &cmd.body) else {
                    return blocked();
                };
                self.select(number(target), None);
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
                assert!(reported_app(&self.snapshot().list(), &r, &self.app));
                ordinary(ok())
            }
            // Remaining paths are never consumed by Home. Let the test
            // identify them, without manufacturing a successful read/write.
            _ => ("platform", Value::Null),
        }
    }
}
