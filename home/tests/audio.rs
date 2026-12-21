// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::{
    audio::{DYNAMIC, Field, Query, STATIC},
    remote,
};
use serde_json::{Value, json};

fn read(field: Field) -> Option<Value> {
    Some(match field {
        Field::Volume => json!("80"),
        Field::Mute => json!("oN"),
        Field::Speakers => json!("AUTO"),
        Field::Indicator => json!("Off"),
    })
}

#[test]
fn static_audio_definition_does_no_device_io() {
    let reply = Query::get(STATIC)
        .unwrap()
        .reply(|_| panic!("static menu requested live state"))
        .unwrap();
    assert!(remote::success(&reply));
    let items = reply["ITEMS"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    for row in items {
        assert_eq!(row["READONLY"], true);
        assert!(row.get("VALUE").is_none());
        assert!(row.get("HASHVAL").is_none());
        let leaf = format!("{STATIC}/{}", row["CNAME"].as_str().unwrap());
        let one = Query::get(&leaf).unwrap().reply(|_| None).unwrap();
        assert_eq!(one["ITEMS"], json!([row]));
    }
}

#[test]
fn each_live_leaf_reads_only_its_own_field_and_agrees_with_the_menu() {
    let mut calls = Vec::new();
    let menu = Query::get(DYNAMIC)
        .unwrap()
        .reply(|f| {
            calls.push(f);
            read(f)
        })
        .unwrap();
    assert!(remote::success(&menu));
    assert_eq!(
        calls,
        [
            Field::Volume,
            Field::Mute,
            Field::Speakers,
            Field::Indicator
        ]
    );
    let values = [json!(80), json!("On"), json!("Auto"), json!("Off")];
    for (index, field) in calls.iter().enumerate() {
        let path = format!("{DYNAMIC}/{}", field.name());
        let mut reads = Vec::new();
        let one = Query::get(&path)
            .unwrap()
            .reply(|f| {
                reads.push(f);
                read(f)
            })
            .unwrap();
        assert_eq!(reads, [*field]);
        assert_eq!(one["ITEMS"], json!([menu["ITEMS"][index]]));
        let item = &one["ITEMS"][0];
        assert_eq!(item["VALUE"], values[index]);
        assert_eq!(item["CNAME"], field.name());
        assert_eq!(item["READONLY"], true);
        assert!(item.get("HASHVAL").is_none());
    }
}

#[test]
fn rejected_or_missing_value_does_not_leave_a_cached_result() {
    let request = Query::get(DYNAMIC).unwrap();
    assert!(request.reply(read).is_some());
    for absent in [
        Field::Mute,
        Field::Volume,
        Field::Speakers,
        Field::Indicator,
    ] {
        assert!(
            request
                .reply(|field| if field == absent { None } else { read(field) })
                .is_none()
        );
        assert!(
            request
                .reply(|field| if field == absent {
                    Some(json!({"VALUE":0}))
                } else {
                    read(field)
                })
                .is_none()
        );
    }
    assert!(request.reply(read).is_some());
}

#[test]
fn volume_is_a_whole_tv_level() {
    for level in 0..=100 {
        assert_eq!(Field::Volume.normalize(&json!(level)), Some(json!(level)));
        assert_eq!(
            Field::Volume.normalize(&json!(level.to_string())),
            Some(json!(level))
        );
    }
    for bad in [
        json!(-1),
        json!(101),
        json!(3.5),
        json!(true),
        Value::Null,
        json!(""),
        json!("0000"),
        json!("80 "),
        json!("+8"),
        json!("80.0"),
        json!("１２"),
        json!("101"),
        json!({"VALUE": 4}),
    ] {
        assert!(Field::Volume.normalize(&bad).is_none());
    }
}

#[test]
fn speaker_mode_is_distinct_from_mute_and_bar_visibility() {
    assert_eq!(
        Field::Speakers.normalize(&json!("auto")),
        Some(json!("Auto"))
    );
    for field in [Field::Indicator, Field::Mute] {
        assert!(field.normalize(&json!("Auto")).is_none());
    }
    for field in [Field::Indicator, Field::Mute, Field::Speakers] {
        for value in ["Off", "On"] {
            assert_eq!(field.normalize(&json!(value)), Some(json!(value)));
        }
        for bad in [
            json!(" On"),
            json!("Yes"),
            json!(false),
            json!(1),
            json!([]),
            Value::Null,
        ] {
            assert!(field.normalize(&bad).is_none());
        }
    }
}

#[test]
fn aliases_soundbars_and_unknown_fields_stay_with_the_platform() {
    for path in [
        format!("{DYNAMIC}/"),
        format!("{DYNAMIC}/volume/"),
        format!("{DYNAMIC}/../audio/mute"),
        format!("{STATIC}/Volume"),
        format!("{STATIC}/mute?param=true"),
        format!("{DYNAMIC}/bass"),
        "/menu_native/dynamic/audio_settings/volume".to_owned(),
        "/menu_grouped/dynamic/tv_settings/audio".to_owned(),
    ] {
        assert!(Query::get(&path).is_none());
    }
}
