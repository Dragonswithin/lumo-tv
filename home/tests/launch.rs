// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::{
    Choice, Home, Message, Observation, Page, Reply,
    foreground::{Query, Visibility},
    inputs::{AppsInput, Input, Snapshot},
    launch::{LaunchPlan, LocalApp, LocalPage},
    port, remote,
};
use lumo_manager::{Signal, Source};
use serde_json::json;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(4);
fn app(page: LocalPage) -> LocalApp {
    let id = if page == LocalPage::Guide {
        "guide"
    } else {
        "signal"
    };
    LocalApp::new(5, id.to_owned().try_into().unwrap(), page)
}

fn rows(ids: &[&str], selected: usize) -> Vec<Input> {
    ids.iter()
        .enumerate()
        .map(|(index, &id)| Input {
            cname: id.to_owned(),
            name: id.to_uppercase(),
            custom_name: String::new(),
            selected: selected == index,
            enabled: true,
            visible: true,
        })
        .collect()
}

fn inputs(ids: &[&str], selected: usize, edit: impl FnOnce(&mut [Input])) -> Snapshot {
    let mut rows = rows(ids, selected);
    edit(&mut rows);
    Snapshot::reconcile(rows.clone(), ids[selected], &rows).unwrap()
}

fn plan(before: Snapshot) -> Option<LaunchPlan> {
    let app = app(LocalPage::Guide);
    let body = json!({"VALUE": app.identity()});
    LaunchPlan::begin(&[app], &body, before)
}

#[test]
fn only_a_requested_cast_layout_can_leave_the_physical_leaf_on_hdmi1() {
    let ids = ["hdmi1", "cast", "hdmi5"];
    let start = inputs(&ids, 0, |_| {});
    let active = rows(&ids, 1);
    assert!(Snapshot::reconcile(active.clone(), "hdmi1", &active).is_none());
    for unsupported in [
        inputs(&ids, 1, |_| {}),
        inputs(&ids, 2, |_| {}),
        inputs(&ids, 0, |list| list[0].enabled = false),
        inputs(&ids, 0, |list| list[0].visible = false),
        inputs(&["hdmi1", "smartcast"], 0, |_| {}),
    ] {
        assert!(plan(unsupported).unwrap().cast_on_hdmi1().is_none());
    }

    let pending = plan(start).unwrap();
    let overlay = pending.cast_on_hdmi1().unwrap();
    let sample = overlay
        .sample(active.clone(), "hdmi1", "CAST", &active)
        .unwrap();
    let (next, observation) = sample.confirm(&active, "hdmi1", "CAST", &active).unwrap();
    assert_eq!(observation, inputs(&ids, 1, |_| {}));
    assert_eq!(observation.view().source, Source::Apps);
    assert_eq!(
        pending.confirm_source(Some(&observation)),
        Some(app(LocalPage::Guide))
    );
    let sample = next
        .sample(active.clone(), "hdmi1", "CAST", &active)
        .unwrap();
    assert!(sample.confirm(&active, "hdmi5", "CAST", &active).is_none());
}

#[test]
fn a_cast_layout_needs_four_matching_lists_and_two_physical_readings() {
    let ids = ["hdmi1", "cast", "hdmi5"];
    let active = rows(&ids, 1);
    let overlay = || {
        plan(inputs(&ids, 0, |_| {}))
            .unwrap()
            .cast_on_hdmi1()
            .unwrap()
    };
    let sample = || {
        overlay()
            .sample(active.clone(), "hdmi1", "CAST", &active)
            .unwrap()
    };
    for kind in [
        "",
        "unknown",
        "HDMI",
        "SmartCast",
        "Application",
        "cast name",
        "cast ",
    ] {
        assert!(
            overlay()
                .sample(active.clone(), "hdmi1", kind, &active)
                .is_none()
        );
        assert!(sample().confirm(&active, "hdmi1", kind, &active).is_none());
    }
    for other in ["", "cast", "hdmi5", "HDMI-1", "unknown"] {
        assert!(
            overlay()
                .sample(active.clone(), other, "CAST", &active)
                .is_none()
        );
        assert!(sample().confirm(&active, other, "CAST", &active).is_none());
    }
    let changed = |edit: fn(&mut Vec<Input>)| {
        let mut v = active.clone();
        edit(&mut v);
        v
    };
    for bad in [
        rows(&ids, 0),
        rows(&ids, 2),
        rows(&ids, 3),
        vec![],
        changed(|v| v[0].selected = true),
        changed(|v| v[1].visible = false),
        changed(|v| v[2].enabled = false),
        changed(|v| v[2].custom_name = "New name".into()),
        changed(|v| v[0].name = "Different".into()),
        changed(|v| v[2].cname = "cast".into()),
        changed(|v| v.push(v[1].clone())),
        changed(|v| v.swap(0, 2)),
    ] {
        assert!(
            overlay()
                .sample(bad.clone(), "hdmi1", "CAST", &bad)
                .is_none()
        );
        assert!(
            overlay()
                .sample(active.clone(), "hdmi1", "CAST", &bad)
                .is_none()
        );
        assert!(
            overlay()
                .sample(bad.clone(), "hdmi1", "CAST", &active)
                .is_none()
        );
        assert!(sample().confirm(&bad, "hdmi1", "CAST", &active).is_none());
        assert!(sample().confirm(&active, "hdmi1", "CAST", &bad).is_none());
        assert!(sample().confirm(&bad, "hdmi1", "CAST", &bad).is_none());
    }
}

#[test]
fn one_visible_apps_source_and_a_fresh_read_are_required() {
    for (alias, target) in [
        ("cast", AppsInput::Cast),
        ("smartcast", AppsInput::SmartCast),
    ] {
        let ids = ["hdmi1", alias, "hdmi5"];
        let hdmi = inputs(&ids, 0, |_| {});
        let apps = inputs(&ids, 1, |_| {});
        let first = plan(hdmi.clone()).unwrap();
        assert_eq!(first.switch(), Some(target));
        assert_eq!(
            first.confirm_source(Some(&apps)),
            Some(app(LocalPage::Guide))
        );
        let second = plan(apps.clone()).unwrap();
        assert_eq!(second.switch(), None);
        assert_eq!(
            second.confirm_source(Some(&apps)),
            Some(app(LocalPage::Guide))
        );
        assert!(plan(hdmi.clone()).unwrap().confirm_source(None).is_none());
        for next in [
            hdmi.clone(),
            inputs(&ids, 2, |_| {}),
            inputs(&ids, 1, |v| v[1].visible = false),
            inputs(&ids, 1, |v| v[0].enabled = false),
            inputs(&ids, 1, |v| v[2].custom_name = "Other".into()),
            inputs(&[alias, "hdmi1", "hdmi5"], 0, |_| {}),
            inputs(&[alias], 0, |_| {}),
        ] {
            assert!(
                plan(hdmi.clone())
                    .unwrap()
                    .confirm_source(Some(&next))
                    .is_none()
            );
        }
    }
}

#[test]
fn a_hidden_ambiguous_or_missing_apps_row_cannot_start_a_launch() {
    for before in [
        inputs(&["hdmi1", "cast"], 0, |v| v[1].visible = false),
        inputs(&["hdmi1", "smartcast"], 1, |v| v[1].enabled = false),
        inputs(&["hdmi1", "cast", "smartcast"], 0, |_| {}),
        inputs(&["hdmi1", "other"], 0, |v| {
            v[1].custom_name = "SmartCast".into()
        }),
        inputs(&["hdmi1"], 0, |_| {}),
    ] {
        assert!(plan(before).is_none());
    }
    let unknown = json!({"VALUE":{"NAME_SPACE":5,"APP_ID":"other","MESSAGE":null}});
    assert!(
        LaunchPlan::begin(
            &[app(LocalPage::Guide)],
            &unknown,
            inputs(&["hdmi1", "cast"], 0, |_| {})
        )
        .is_none()
    );
}
fn source(seq: u64, source: Source) -> Message {
    Message::Observe {
        seq,
        id: None,
        view: Observation {
            source,
            signal: Signal::Unknown,
            video: None,
            available: [true; 5],
        },
    }
}
fn fixture(t: Instant) -> Home {
    let mut home = Home::new(TIMEOUT);
    assert_eq!(home.handle(source(1, Source::Apps), t), Reply::Snapshot);
    home
}
fn press(code: u8) -> Message {
    Message::Remote {
        method: "PUT".into(),
        path: remote::KEYS.into(),
        body: json!({"KEYLIST":[{"CODESET":4,"CODE":code,"ACTION":"KEYPRESS"}]}),
    }
}
fn presented(home: &mut Home, t: Instant) -> u64 {
    let revision = home.screen().revision;
    assert!(home.visible_local().is_none());
    assert_eq!(
        home.handle(Message::Presented { revision }, t),
        Reply::Ready
    );
    assert_eq!(home.deadline(), None);
    revision
}

#[test]
fn removing_control_closes_an_app_without_touching_the_source() {
    let t = Instant::now();
    let guide = app(LocalPage::Guide);
    for confirmed in [false, true] {
        let mut home = fixture(t);
        assert_eq!(home.launch_local(&guide, t), Reply::Paint);
        let before = home.screen();
        if confirmed {
            presented(&mut home, t);
            assert_eq!(home.visible_local(), Some(&guide));
        }
        home.release_control();
        let closed = home.screen();
        assert_eq!(closed.page, Page::Closed);
        assert_eq!(closed.input, before.input);
        assert!(closed.revision > before.revision);
        assert!(home.visible_local().is_none());
        assert!(home.deadline().is_none());
        home.release_control();
        assert_eq!(home.screen(), closed);
        assert_eq!(
            home.handle(
                Message::Presented {
                    revision: before.revision
                },
                t
            ),
            Reply::Ignored
        );
        assert_eq!(home.screen(), closed);
    }
}

#[test]
fn fresh_query_tracks_the_page_and_its_display_receipt() {
    let t = Instant::now();
    let guide = app(LocalPage::Guide);
    let mut home = fixture(t);
    let ids = ["hdmi1", "hdmi2", "hdmi3", "hdmi4", "hdmi5", "cast"];
    let selected = inputs(&ids, 5, |_| {});
    let read = |home: &mut Home, serial| {
        let query = Query::begin(serial, &guide, &selected).unwrap();
        let before = home.screen();
        let message = serde_json::to_value(query.message()).unwrap();
        assert_eq!(message, json!({"op":"foreground","request":serial}));
        let result = home.handle(serde_json::from_value(message).unwrap(), t);
        let mut response = serde_json::to_value(result).unwrap();
        assert_eq!(before, home.screen());
        response["screen"] = serde_json::to_value(home.screen()).unwrap();
        response["bytes"] = json!(0);
        if let Some(visible) = home.visible_local() {
            response["current_app"] = visible.identity();
        }
        query.finish(&serde_json::to_vec(&response).unwrap(), Some(&selected))
    };
    assert_eq!(read(&mut home, 1), Visibility::Empty);
    let message = serde_json::to_vec(&Message::Launch { app: guide.clone() }).unwrap();
    assert_eq!(
        home.handle(serde_json::from_slice(&message).unwrap(), t),
        Reply::Paint
    );
    assert_eq!(read(&mut home, 2), Visibility::Empty);
    presented(&mut home, t);
    assert_eq!(read(&mut home, 3), Visibility::Current(&guide));
    home.handle(press(0), t);
    assert_eq!(read(&mut home, 4), Visibility::Empty);
}

#[test]
fn hdmi_wins_even_if_the_guide_receipt_is_late() {
    let t = Instant::now();
    let guide = app(LocalPage::Guide);
    let ids = ["hdmi1", "hdmi2", "hdmi3", "hdmi4", "hdmi5", "cast"];
    let apps = inputs(&ids, 5, |_| {});
    let hdmi = inputs(&ids, 0, |_| {});
    for late in [false, true] {
        let mut home = fixture(t);
        assert_eq!(home.launch_local(&guide, t), Reply::Paint);
        if !late {
            presented(&mut home, t);
        }
        let in_flight = Query::begin(1, &guide, &apps).unwrap();
        // The manager sees HDMI before the presenter learns of the change.
        assert!(Query::begin(2, &guide, &hdmi).is_none());
        if late {
            presented(&mut home, t);
        }
        assert_eq!(home.visible_local(), Some(&guide));
        let mut reply = serde_json::to_value(home.handle(in_flight.message(), t)).unwrap();
        reply["screen"] = serde_json::to_value(home.screen()).unwrap();
        reply["bytes"] = json!(0);
        reply["current_app"] = guide.identity();
        assert_eq!(
            in_flight.finish(&serde_json::to_vec(&reply).unwrap(), Some(&hdmi)),
            Visibility::Unavailable
        );
        assert!(Query::begin(3, &guide, &hdmi).is_none());
        assert_eq!(home.handle(source(2, hdmi.view().source), t), Reply::Closed);
        assert!(home.visible_local().is_none());
        home.handle(source(3, Source::Apps), t);
        assert!(home.visible_local().is_none());
    }
}

#[test]
fn old_or_inconsistent_screen_cannot_confirm_a_launch() {
    let t = Instant::now();
    let guide = app(LocalPage::Guide);
    let ids = ["hdmi1", "hdmi2", "hdmi3", "hdmi4", "hdmi5", "cast"];
    let selected = inputs(&ids, 5, |_| {});
    let hdmi = inputs(&ids, 0, |_| {});
    let changed = inputs(&ids, 5, |rows| rows[2].custom_name = "Desk".into());
    assert!(Query::begin(1, &guide, &hdmi).is_none());
    assert!(Query::begin(0, &guide, &selected).is_none());
    let mut home = fixture(t);
    home.launch_local(&guide, t);
    presented(&mut home, t);
    let ready = json!({"event":"foreground","request":1,"bytes":0,
        "screen":home.screen(),"current_app":guide.identity()});
    let query = || Query::begin(1, &guide, &selected).unwrap();
    for (field, bad) in [
        ("/event", json!("snapshot")),
        ("/request", json!(2)),
        ("/bytes", json!(1)),
        ("/current_app/APP_ID", json!("signal")),
        ("/current_app/MESSAGE", json!("other")),
        ("/screen/ready", json!(false)),
        ("/screen/revision", json!(0)),
        ("/screen/page", json!("signal")),
        ("/screen/focus", json!("signal")),
        ("/screen/input/source", json!({"hdmi":1})),
        ("/screen/pending", json!(1)),
        ("/screen/notice", json!("unavailable")),
    ] {
        let mut invalid = ready.clone();
        *invalid.pointer_mut(field).unwrap() = bad;
        assert_eq!(
            query().finish(&serde_json::to_vec(&invalid).unwrap(), Some(&selected)),
            Visibility::Unavailable,
            "{field}"
        );
    }
    for after in [None, Some(&hdmi), Some(&changed)] {
        assert_eq!(
            query().finish(&serde_json::to_vec(&ready).unwrap(), after),
            Visibility::Unavailable
        );
    }
    let mut line = serde_json::to_vec(&ready).unwrap();
    for buf in [&line[..0], &line[..line.len() - 1]] {
        assert_eq!(
            query().finish(buf, Some(&selected)),
            Visibility::Unavailable
        );
    }
    line.resize(1025, b' ');
    assert_eq!(
        query().finish(&line, Some(&selected)),
        Visibility::Unavailable
    );
}

#[test]
fn the_same_payload_cannot_resolve_to_multiple_handlers() {
    let guide = app(LocalPage::Guide);
    let signal = app(LocalPage::Signal);
    let command = json!({"VALUE": signal.identity()});
    let duplicate = LocalApp::new(5, "signal".to_owned().try_into().unwrap(), LocalPage::Guide);
    assert!(LocalApp::resolve(&[], &command).is_none());
    assert_eq!(
        LocalApp::resolve(&[guide, signal.clone()], &command),
        Some(&signal)
    );
    assert!(LocalApp::resolve(&[duplicate, signal.clone()], &command).is_none());
    assert!(LocalApp::resolve(&[signal.clone(), signal], &command).is_none());
}

#[test]
fn only_exact_local_catalog_entry_matches() {
    let guide = app(LocalPage::Guide);
    let command = json!({"VALUE":{"APP_ID":"guide","NAME_SPACE":5,"MESSAGE":null}});
    assert!(guide.requested(&command));
    for (key, value) in [
        ("APP_ID", json!("different")),
        ("NAME_SPACE", json!(4)),
        ("MESSAGE", json!("extra")),
    ] {
        let mut wrong = command.clone();
        wrong["VALUE"][key] = value;
        assert!(!guide.requested(&wrong));
    }
    assert!(!guide.requested(&json!({"VALUE":guide.identity(),"other":true})));
}

#[test]
fn wait_for_this_revision_then_close_on_back_exit_and_home() {
    let t = Instant::now();
    let guide = app(LocalPage::Guide);
    for (code, page) in [(0, Page::Home), (3, Page::Closed), (15, Page::Home)] {
        let mut home = fixture(t);
        assert_eq!(home.launch_local(&guide, t), Reply::Paint);
        assert_eq!(home.screen().page, Page::Guide);
        assert_eq!(home.deadline(), Some(t + TIMEOUT));
        let late = home.screen().revision - 1;
        assert_eq!(
            home.handle(Message::Presented { revision: late }, t),
            Reply::Ignored
        );
        assert_eq!(home.launch_local(&guide, t), Reply::Ignored);
        presented(&mut home, t);
        assert_eq!(home.visible_local(), Some(&guide));
        assert_eq!(home.expire(t + TIMEOUT), None);
        home.handle(press(code), t + TIMEOUT);
        assert_eq!(home.screen().page, page);
        if code == 0 {
            assert_eq!(home.screen().focus, Choice::Guide)
        }
        assert!(home.visible_local().is_none());
    }
}

#[test]
fn timeout_drawing_failure_and_notification_loss_clear_identity() {
    let t = Instant::now();
    let mut home = fixture(t);
    let guide = app(LocalPage::Guide);
    home.launch_local(&guide, t);
    let first = home.screen().revision;
    assert_eq!(
        home.handle(Message::Presented { revision: first }, t + TIMEOUT),
        Reply::Closed
    );
    assert_eq!(home.deadline(), None);
    assert!(home.visible_local().is_none());
    home.launch_local(&guide, t + TIMEOUT);
    let failure = home.screen().revision;
    assert_eq!(home.end_local(failure), Reply::Closed);
    assert_eq!(
        home.handle(Message::Presented { revision: failure }, t + TIMEOUT),
        Reply::Ignored
    );
    home.launch_local(&guide, t + TIMEOUT);
    presented(&mut home, t + TIMEOUT);
    assert_eq!(home.handle(Message::Lost, t + TIMEOUT), Reply::Lost);
    assert_eq!(home.screen().page, Page::Closed);
    assert!(home.visible_local().is_none());
    assert_eq!(home.launch_local(&guide, t + TIMEOUT), Reply::Ignored);
}

#[test]
fn stale_close_cannot_dismiss_another_page_or_revive_after_hdmi() {
    let t = Instant::now();
    let mut home = fixture(t);
    let signal = app(LocalPage::Signal);
    home.launch_local(&app(LocalPage::Guide), t);
    let old = presented(&mut home, t);
    home.launch_local(&signal, t);
    let current = presented(&mut home, t);
    assert_eq!(home.end_local(old), Reply::Ignored);
    assert_eq!(home.visible_local(), Some(&signal));
    assert_eq!(
        home.handle(source(2, Source::Hdmi(port(5))), t),
        Reply::Closed
    );
    assert!(home.visible_local().is_none());
    assert_eq!(home.launch_local(&signal, t), Reply::Ignored);
    home.handle(source(3, Source::Apps), t);
    assert_eq!(
        home.handle(Message::Presented { revision: current }, t),
        Reply::Ignored
    );
    assert!(home.visible_local().is_none());
}

#[test]
fn refresh_cannot_report_a_page_before_it_has_been_redrawn() {
    let t = Instant::now();
    let mut home = fixture(t);
    let guide = app(LocalPage::Guide);
    home.launch_local(&guide, t);
    let old = presented(&mut home, t);
    let changed = Observation {
        source: Source::Apps,
        signal: Signal::Unknown,
        video: None,
        available: [true, false, true, true, true],
    };
    assert_eq!(
        home.handle(
            Message::Observe {
                seq: 2,
                id: None,
                view: changed
            },
            t
        ),
        Reply::Paint
    );
    assert!(home.visible_local().is_none());
    assert_eq!(home.deadline(), Some(t + TIMEOUT));
    assert_eq!(
        home.handle(Message::Presented { revision: old }, t),
        Reply::Ignored
    );
    presented(&mut home, t);
    assert_eq!(home.visible_local(), Some(&guide));
}

#[test]
fn further_source_updates_cannot_postpone_a_stalled_redraw() {
    let t = Instant::now();
    let mut home = fixture(t);
    home.launch_local(&app(LocalPage::Signal), t);
    presented(&mut home, t);
    let start = t + TIMEOUT;
    for (seq, now) in [(2, start), (3, start + TIMEOUT / 2)] {
        let refresh = Message::Observe {
            seq,
            id: None,
            view: Observation {
                source: Source::Apps,
                signal: Signal::Unknown,
                video: None,
                available: [true, seq == 3, true, true, true],
            },
        };
        assert_eq!(home.handle(refresh, now), Reply::Paint);
        assert_eq!(home.deadline(), Some(start + TIMEOUT));
        assert!(home.visible_local().is_none());
    }
    assert_eq!(home.expire(start + TIMEOUT), Some(Reply::Closed));
    assert_eq!(home.screen().page, Page::Closed);
}

#[test]
fn internal_launch_event_accepts_only_known_pages_and_valid_catalog_ids() {
    let mut entry = json!({"page":"guide","namespace":5,"id":"local.guide"});
    for (field, value) in [
        ("page", json!("player")),
        ("id", json!("invalid/id")),
        ("namespace", json!(-1)),
        ("message", json!("extra")),
    ] {
        let mut invalid = entry.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<Message>(json!({"op":"launch","app":invalid})).is_err());
    }
    entry["id"] = json!("signal");
    entry["page"] = json!("signal");
    let t = Instant::now();
    let mut home = fixture(t);
    let launch = serde_json::from_value(json!({"op":"launch","app":entry})).unwrap();
    assert_eq!(home.handle(launch, t), Reply::Paint);
    let revision = presented(&mut home, t);
    assert_eq!(home.visible_local(), Some(&app(LocalPage::Signal)));
    assert_eq!(home.handle(Message::Ended { revision }, t), Reply::Closed);
    assert!(home.visible_local().is_none());
}
