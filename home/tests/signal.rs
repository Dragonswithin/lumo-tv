// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::{
    inputs::{Input, Snapshot},
    port,
    signal::Video,
};
use serde_json::{Value, json};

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
