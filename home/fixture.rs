// SPDX-License-Identifier: GPL-2.0-or-later
//! One synthetic platform shared by the Android and virtual phone checks.
use lumo_home::{
    Home, Message, PORTS, Page, Reply,
    audio::{self, Field},
    extra::page::{Change, Row},
    inputs::{Input, Snapshot, Sources},
    launch::{LaunchPlan, LocalApp, LocalPage, current_reply},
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
    catalog: [LocalApp; 2],
    sent: Option<u64>,
    report: u64,
    change: Option<(u8, Change)>,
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
        Self::with_sources(Sources::new(10))
    }

    pub fn with_sources(sources: Sources) -> Self {
        let mut lab = Fixture {
            home: Home::new(Duration::from_secs(8)),
            seq: 0,
            selected: 1,
            sources,
            catalog: [
                LocalApp::new(5, "demo".to_owned().try_into().unwrap(), LocalPage::Guide),
                LocalApp::new(
                    5,
                    "signal".to_owned().try_into().unwrap(),
                    LocalPage::Signal,
                ),
            ],
            sent: None,
            report: 0,
            change: None,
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

    fn information(&self) -> Value {
        let before = self.snapshot();
        let source = if self.selected == 0 { "Cast" } else { "HDMI" };
        let fields = [
            item("source_type", source.into()),
            item("resolution", "1080p".into()),
            item("vertical_frequency", 120.into()),
            item("hdr", "NO".into()),
        ];
        match Video::observe(&before, &fields, &self.snapshot()) {
            Some(video) => video.reply(),
            None if self.selected == 0 => items(vec![item("source_type", "Cast".into())]),
            None => items(Vec::new()),
        }
    }

    fn select(&mut self, n: u8, id: Option<u64>) -> Reply {
        self.selected = n;
        self.seq += 1;
        let snapshot = self.snapshot();
        self.sources.observe(Some(&snapshot));
        let view = observe_signal(
            &snapshot.list(),
            &self.information(),
            &self.snapshot().list(),
        )
        .expect("consistent synthetic source");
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
        if let Reply::Change {
            report,
            row,
            change,
        } = event
        {
            assert_eq!(report, self.report, "a choice from an older list");
            self.change = Some((row, change));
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

    /// The owner's choice on the page for extras, once. The caller carries it
    /// out and then reports what is installed. Only one lab has extras.
    #[allow(dead_code)]
    pub fn take_change(&mut self) -> Option<(u8, Change)> {
        self.change.take()
    }

    #[allow(dead_code)]
    pub fn report(&mut self, rows: Vec<Row>) {
        self.report += 1;
        let report = self.report;
        self.home
            .handle(Message::Extras { report, rows }, Instant::now());
    }

    /// HTTP success does not make a screen visible. Only the separate
    /// display can acknowledge a revision after receiving the full frame.
    pub fn take_frame(&mut self) -> Option<(u64, Vec<u8>)> {
        let screen = self.home.screen();
        if screen.page == Page::Closed || screen.ready || self.sent == Some(screen.revision) {
            return None;
        }
        let frame = render::frame(screen, self.home.extras());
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
            assert!(self.catalog.contains(visible));
            assert!(reported_app(
                &self.snapshot().list(),
                &current_reply(Some(visible)),
                &visible.identity()
            ));
        }
        true
    }

    /// Invalidate the prior phone's input version even if the source
    /// itself has not changed. Keep the monotonic counters intact.
    pub fn release_control(&mut self) {
        self.sources.observe(None);
        self.home.release_control();
        self.sent = None;
    }

    pub fn exchange(&mut self, cmd: Exchange) -> (&'static str, Value) {
        let blocked = || ("declined", json!({"STATUS":{"RESULT":"BLOCKED"}}));
        let ordinary = |r| ("fixture", r);
        if cmd.method == "GET"
            && let Some(query) = audio::Query::get(&cmd.path)
        {
            if !cmd.body.is_null() {
                return blocked();
            }
            // A muted TV with Auto speakers distinguishes real decoding
            // from a client that defaults missing fields to false or Off.
            let meter = query.reply(|field| {
                Some(match field {
                    Field::Volume => 80.into(),
                    Field::Mute | Field::Indicator => "On".into(),
                    Field::Speakers => "Auto".into(),
                })
            });
            return ordinary(meter.expect("complete synthetic audio settings"));
        }
        match (cmd.method.as_str(), cmd.path.as_str()) {
            ("GET", POWER) => ordinary(items(vec![item("power_mode", 1.into())])),
            ("GET", INPUTS) => ordinary(self.snapshot().list()),
            ("GET", INPUT) => self
                .sources
                .current(&self.snapshot())
                .map(ordinary)
                .unwrap_or_else(blocked),
            ("GET", INFO) => ordinary(self.information()),
            ("GET", APP) if cmd.body.is_null() => {
                ordinary(current_reply(self.home.visible_local()))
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
                let Some(plan) = LaunchPlan::begin(&self.catalog, &cmd.body, self.snapshot())
                else {
                    return blocked();
                };
                if self.home.deadline().is_some() {
                    return blocked();
                }
                if plan.switch().is_some() {
                    self.select(0, None);
                }
                let Some(app) = plan.confirm_source(Some(&self.snapshot())) else {
                    return blocked();
                };
                let launch = Message::Launch { app };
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
