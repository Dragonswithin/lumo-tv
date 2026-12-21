// SPDX-License-Identifier: GPL-2.0-or-later
//! One synthetic platform shared by the Android and virtual phone checks.
use lumo_home::{
    Home, Message, PORTS, Page, Reply,
    inputs::{Input, Snapshot, Sources},
    launch::{LocalApp, LocalPage},
    number,
    remote::*,
    render,
    signal::Video,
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
    example: LocalApp,
    sent: Option<u64>,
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
            example: LocalApp::new(5, "demo".to_owned().try_into().unwrap(), LocalPage::Guide),
            sent: None,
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

    fn video(&self, before: &Snapshot) -> Option<Video> {
        let source = if self.selected == 0 { "Cast" } else { "HDMI" };
        let fields = [
            item("source_type", source.into()),
            item("resolution", "1080p".into()),
            item("vertical_frequency", 120.into()),
            item("hdr", "NO".into()),
        ];
        Video::observe(before, &fields, &self.snapshot())
    }

    fn select(&mut self, n: u8, id: Option<u64>) -> Reply {
        self.selected = n;
        self.seq += 1;
        let snapshot = self.snapshot();
        self.sources.observe(Some(&snapshot));
        let mut view = snapshot.view();
        if let Some(video) = self.video(&snapshot) {
            view = view.with_video(video);
        }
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
        "lumo"
    }

    /// HTTP success does not make a screen visible. Only the separate
    /// display can acknowledge a revision after receiving the full frame.
    pub fn take_frame(&mut self) -> Option<(u64, Vec<u8>)> {
        let screen = self.home.screen();
        if screen.page == Page::Closed || screen.ready || self.sent == Some(screen.revision) {
            return None;
        }
        let frame = render::frame(screen);
        assert_eq!(frame.len(), lumo_home::PIXEL_BYTES);
        assert!(frame.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        self.sent = Some(screen.revision);
        Some((screen.revision, frame))
    }

    pub fn presented(&mut self, revision: u64) -> bool {
        if self.sent != Some(revision)
            || self
                .home
                .handle(Message::Presented { revision }, Instant::now())
                != Reply::Ready
        {
            return false;
        }
        if let Some(visible) = self.home.visible_local() {
            let mut r = ok();
            r["ITEM"] = item("current", visible.identity());
            assert!(reported_app(
                &self.snapshot().list(),
                &r,
                &self.example.identity()
            ));
        }
        true
    }

    pub fn exchange(&mut self, cmd: Exchange) -> (&'static str, Value) {
        let blocked = || ("declined", json!({"STATUS":{"RESULT":"BLOCKED"}}));
        let ordinary = |r| ("fixture", r);
        match (cmd.method.as_str(), cmd.path.as_str()) {
            ("GET", POWER) => ordinary(items(vec![item("power_mode", 1.into())])),
            ("GET", INPUTS) => ordinary(self.snapshot().list()),
            ("GET", INPUT) => ordinary(self.sources.current(&self.snapshot()).unwrap()),
            ("GET", INFO) => {
                let before = self.snapshot();
                let info = self.video(&before);
                ordinary(match info {
                    Some(video) => video.reply(),
                    None if self.selected == 0 => items(vec![item("source_type", "Cast".into())]),
                    None => items(Vec::new()),
                })
            }
            ("GET", APP) => {
                let mut reply = ok();
                let visible = self.home.visible_local().map(LocalApp::identity);
                reply["ITEM"] = item("current", visible.unwrap_or(Value::Null));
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
                // One local test entry, no external player or arbitrary payload.
                if !self.example.requested(&cmd.body) || self.home.deadline().is_some() {
                    return blocked();
                }
                self.select(0, None);
                let launch = Message::Launch {
                    app: self.example.clone(),
                };
                if self.home.handle(launch, Instant::now()) != Reply::Paint {
                    return blocked();
                }
                assert!(self.home.visible_local().is_none());
                ordinary(ok())
            }
            // Remaining paths are never consumed by Home. Let the test
            // identify them, without manufacturing a successful read/write.
            _ => ("platform", Value::Null),
        }
    }
}
