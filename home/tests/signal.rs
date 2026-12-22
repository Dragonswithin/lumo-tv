// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::{
    Home, Message, Observation, Page, Reply,
    inputs::{Input, Snapshot},
    port, remote, render,
    signal::Video,
};
use lumo_manager::Signal;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn snapshot(id: &str) -> Snapshot {
    let rows = ["hdmi1", "hdmi5", "cast"]
        .into_iter()
        .map(|s| Input {
            cname: s.into(),
            name: s.to_uppercase(),
            custom_name: String::new(),
            enabled: true,
            visible: true,
            selected: id == s,
        })
        .collect::<Vec<_>>();
    Snapshot::reconcile(rows.clone(), id, &rows).unwrap()
}

fn fields(resolution: &str, rate: Value, range: &str) -> Vec<Value> {
    vec![
        json!({"CNAME":"source_type","VALUE":"HDMI"}),
        json!({"CNAME":"resolution","VALUE":resolution}),
        json!({"CNAME":"vertical_frequency","VALUE":rate}),
        json!({"CNAME":"hdr","VALUE":range}),
        json!({"CNAME":"unrelated","VALUE":"ignored"}),
    ]
}

#[test]
fn recognized_phone_timings_round_trip() {
    let selected = snapshot("hdmi5");
    for (size, frequency, range, expected, hz, hdr) in [
        ("1080p", json!(120), "NO", "1080p", "120", "SDR"),
        (
            "1920x1080",
            json!("59.940 Hz"),
            "yes",
            "1920×1080",
            "59.94",
            "HDR",
        ),
        (
            "3840 × 2160",
            json!("60.00"),
            "HDR 10",
            "4K UHD",
            "60",
            "HDR10",
        ),
        ("4320p", json!(24), "HLG", "8K UHD", "24", "HLG"),
        (
            "4096x2160",
            json!(24),
            "DV",
            "4096×2160",
            "24",
            "Dolby Vision",
        ),
        ("1080i", json!(50), "HDR10+", "1080i", "50", "HDR10+"),
    ] {
        let input = fields(size, frequency, range);
        let video = Video::observe(&selected, &input, &selected).unwrap();
        assert_eq!(video.port(), port(5));
        assert_eq!(video.resolution(), expected);
        assert_eq!(video.hz(), Some(hz));
        assert_eq!(video.range(), Some(hdr));
        let reply = video.reply();
        let items = reply["ITEMS"].as_array().unwrap();
        assert_eq!(items.len(), 4);
        assert!(!reply.to_string().contains("ignored"));
        assert_eq!(Video::observe(&selected, items, &selected), Some(video));
    }
}

#[test]
fn no_signal_from_ambiguous_or_stale_information() {
    let a = snapshot("hdmi1");
    for value in [
        "",
        "No Signal",
        "unknown",
        "0x0",
        "1920x1080p",
        "2160p extra",
        "000x720",
    ] {
        assert!(Video::observe(&a, &fields(value, json!(120), "NO"), &a).is_none());
    }
    let mut v = fields("1080p", json!(120), "NO");
    let apps = snapshot("cast");
    assert!(Video::observe(&a, &v, &snapshot("hdmi5")).is_none());
    assert!(Video::observe(&apps, &v, &apps).is_none());
    v.push(v[1].clone());
    assert!(Video::observe(&a, &v, &a).is_none());
    v.pop();
    v[0]["VALUE"] = json!("cast");
    assert!(Video::observe(&a, &v, &a).is_none());
    assert!(Video::observe(&a, &v[1..], &a).is_none());
}

#[test]
fn optional_fields_never_supply_defaults() {
    let a = snapshot("hdmi1");
    for hz in [
        json!(0),
        json!("1."),
        json!("60.1234"),
        json!("120 Hz extra"),
        Value::Null,
    ] {
        let v = fields("720p", hz, "unknown");
        let video = Video::observe(&a, &v, &a).unwrap();
        assert_eq!(video.hz(), None);
        assert_eq!(video.range(), None);
        assert_eq!(video.reply()["ITEMS"].as_array().unwrap().len(), 2);
    }
    let mut v = fields("720p", json!(60), "NO");
    v.push(v[2].clone());
    v.push(v[3].clone());
    let video = Video::observe(&a, &v, &a).unwrap();
    assert_eq!(video.hz(), None);
    assert_eq!(video.range(), None);
}

fn timing(port: u8) -> Video {
    serde_json::from_value(json!({
        "port": port, "resolution": "9999x9999", "hz": "999.999", "range": "DV"
    }))
    .unwrap()
}

#[test]
fn wire_readback_returns_only_the_observed_input_and_video() {
    let first = snapshot("hdmi5").list();
    let mut info = timing(5).reply();
    info["ITEMS"].as_array_mut().unwrap().push(json!({
        "CNAME": "unrelated", "VALUE": "unrelated"
    }));
    let view = remote::observe_signal(&first, &info, &first).unwrap();
    assert_eq!(view, snapshot("hdmi5").view().with_video(timing(5)));
    assert!(!serde_json::to_string(&view).unwrap().contains("unrelated"));
    for invalid in [
        Value::Null,
        json!([]),
        json!({"STATUS":{"RESULT":"SUCCESS"}}),
        json!({"STATUS":{"RESULT":"FAILURE"}, "ITEMS":[]}),
    ] {
        assert!(remote::observe_signal(&first, &invalid, &first).is_none());
    }
    let empty = json!({"STATUS":{"RESULT":"SUCCESS"}, "ITEMS":[]});
    let unknown = remote::observe_signal(&first, &empty, &first).unwrap();
    assert_eq!(unknown, snapshot("hdmi5").view());
    assert_eq!(unknown.signal, Signal::Unknown);
    assert!(unknown.video.is_none());
    let apps = snapshot("cast");
    assert_eq!(
        remote::observe_signal(&apps.list(), &info, &apps.list()),
        Some(apps.view())
    );
}

#[test]
fn wire_readback_rejects_a_changed_list_even_on_the_same_port() {
    let first = snapshot("hdmi1").list();
    let info = timing(1).reply();
    for field in ["NAME", "CUSTOM_NAME", "CNAME"] {
        let mut other = first.clone();
        other["ITEMS"][0]["VALUE"][1][field] = json!("changed");
        assert!(remote::observe_signal(&first, &info, &other).is_none());
    }
    assert!(remote::observe_signal(&first, &info, &snapshot("hdmi5").list()).is_none());
    let mut wrong = first.clone();
    wrong["ITEMS"][0]["CNAME"] = json!("other");
    assert!(remote::observe_signal(&wrong, &info, &wrong).is_none());
}

#[test]
fn timing_round_trips_and_fits_the_signal_row() {
    let video = timing(1);
    assert_eq!(video.caption(), "9999x9999 / 999.999 Hz / Dolby Vision");
    let view = Observation::hdmi(1, Signal::Unknown).with_video(video);
    let wire = serde_json::to_value(view).unwrap();
    assert_eq!(wire["video"]["resolution"], "9999×9999");
    assert_eq!(serde_json::from_value::<Observation>(wire).unwrap(), view);
    let mut screen = Home::new(Duration::from_secs(2)).screen();
    screen.page = Page::Signal;
    screen.input = Some(view);
    let full = render::frame(screen, &[]);
    screen.input = Some(Observation::hdmi(1, Signal::Present));
    let generic = render::frame(screen, &[]);
    let changes = full
        .as_chunks::<4>()
        .0
        .iter()
        .zip(generic.as_chunks::<4>().0)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, _)| i);
    let mut count = 0;
    for i in changes {
        assert!((640..1790).contains(&(i % 1920)));
        assert!((481..579).contains(&(i / 1920)));
        count += 1;
    }
    assert!(count > 500);
}

#[test]
fn timing_never_survives_a_new_observation_without_matching_video() {
    let now = Instant::now();
    let mut home = Home::new(Duration::from_secs(2));
    let valid = Observation::hdmi(1, Signal::Unknown).with_video(timing(1));
    let wrong = valid.with_video(timing(5));
    assert!(wrong.video.is_none());
    let mut seq = 0;
    for next in [
        Observation::hdmi(1, Signal::Present),
        Observation {
            signal: Signal::Absent,
            ..valid
        },
        Observation {
            signal: Signal::Unknown,
            ..valid
        },
        Observation {
            video: Some(timing(5)),
            ..valid
        },
        Observation {
            source: lumo_manager::Source::Apps,
            ..valid
        },
    ] {
        for view in [valid, next] {
            seq += 1;
            home.handle(
                Message::Observe {
                    seq,
                    id: None,
                    view,
                },
                now,
            );
            assert_eq!(home.screen().input.unwrap().video.is_some(), view == valid);
        }
        let stale = Message::Observe {
            seq: seq - 1,
            id: None,
            view: valid,
        };
        assert_eq!(home.handle(stale, now), Reply::Ignored);
        assert!(home.screen().input.unwrap().video.is_none());
    }
    home.handle(Message::Lost, now);
    assert!(home.screen().input.is_none());
}

#[test]
fn only_recognized_values_can_reach_the_atlas_or_phone() {
    for invalid in [
        json!({"port":0,"resolution":"720p"}),
        json!({"port":6,"resolution":"720p"}),
        json!({"port":1,"resolution":"1080p\nname"}),
        json!({"port":1,"resolution":"720p","extra":"name"}),
        json!({"port":1,"resolution":"10000x1080"}),
    ] {
        assert!(serde_json::from_value::<Video>(invalid).is_err());
    }
    let partial: Video = serde_json::from_value(json!({
        "port":1,"resolution":"1080p","range":"unspecified","hz":"120\nHz extra"
    }))
    .unwrap();
    assert_eq!(partial.caption(), "1080p");
    assert_eq!(partial.reply()["ITEMS"].as_array().unwrap().len(), 2);
}
