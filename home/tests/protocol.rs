// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::{Key, Page, port, remote::*};
use lumo_manager::{Signal, Source};
use serde_json::{Value, json};

fn listing() -> Value {
    json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":[{"VALUE":[
        {"CNAME":"hdmi1","NAME":"HDMI-1","SELECTED":"TRUE","ENABLED":true},
        {"CNAME":"hdmi2","NAME":"HDMI-2","SELECTED":false,"ENABLED":"TRUE","VISIBLE":"FALSE"},
        {"CNAME":"hdmi3","NAME":"HDMI-3","ENABLED":false},
        {"CNAME":"hdmi5","NAME":"HDMI-5","CUSTOM_NAME":"Desk","ENABLED":"TRUE"},
        {"CNAME":"cast","NAME":"SmartCast","ENABLED":"TRUE"}
    ]}]})
}
fn leaf() -> Value {
    json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":[{"CNAME":"current_input","HASHVAL":42,"VALUE":"HDMI-1"}]})
}

#[test]
fn wire_identity_is_not_an_editable_label_or_signal() {
    let options = listing();
    let view = observe(&options).unwrap();
    assert_eq!(view.source, Source::Hdmi(port(1)));
    assert_eq!(view.signal, Signal::Unknown);
    assert_eq!(view.available, [true, false, false, false, true]);
    assert_eq!(
        switch_body(&options, &leaf(), &options, port(5)),
        Some(json!({
            "REQUEST":"MODIFY","HASHVAL":42,"VALUE":"HDMI-5"
        }))
    );
    for n in 1..5 {
        assert_eq!(switch_body(&options, &leaf(), &options, port(n)), None);
    }
}

#[test]
fn loss_ambiguity_and_permission_changes_fail_closed() {
    let list = listing();
    for (key, bad) in [
        ("READONLY", json!(true)),
        ("ENABLED", json!(false)),
        ("HASHVAL", Value::Null),
        ("VALUE", json!("HDMI-2")),
        ("CNAME", json!("unexpected")),
        ("HASHVAL", json!(false)),
    ] {
        let mut current = leaf();
        current["ITEMS"][0][key] = bad;
        assert!(switch_body(&list, &current, &list, port(5)).is_none());
    }
    for (key, value) in [
        ("CNAME", json!("hdmi1")),
        ("SELECTED", json!(true)),
        ("ENABLED", json!(1)),
        ("VISIBLE", json!("sometimes")),
    ] {
        let mut invalid = list.clone();
        invalid["ITEMS"][0]["VALUE"][3][key] = value;
        assert!(observe(&invalid).is_none());
    }
    let mut changed = list.clone();
    changed["ITEMS"][0]["VALUE"][0]["SELECTED"] = false.into();
    assert!(observe(&changed).is_none());
    changed["ITEMS"][0]["VALUE"][4]["SELECTED"] = true.into();
    assert!(switch_body(&list, &leaf(), &changed, port(5)).is_none());
    let mut duplicate = list.clone();
    duplicate["ITEMS"][0]["VALUE"][2]["NAME"] = "HDMI-5".into();
    assert!(switch_body(&duplicate, &leaf(), &duplicate, port(5)).is_none());
    changed["STATUS"]["RESULT"] = "FAILURE".into();
    assert!(observe(&changed).is_none());
}

#[test]
fn namespace_and_web_identity_are_checked_only_at_the_foreground_source() {
    let mut options = listing();
    let requested = json!({"APP_ID":"1","NAME_SPACE":5,"MESSAGE":null});
    let mut current = json!({"STATUS":{"RESULT":"SUCCESS"},"ITEM":{"VALUE":requested}});
    assert!(!reported_app(&options, &current, &requested));
    options["ITEMS"][0]["VALUE"][0]["SELECTED"] = false.into();
    options["ITEMS"][0]["VALUE"][4]["SELECTED"] = true.into();
    assert!(reported_app(&options, &current, &requested));
    current["ITEM"]["VALUE"]["NAME_SPACE"] = 3.into();
    assert!(!reported_app(&options, &current, &requested));
    current["ITEM"]["VALUE"]["NAME_SPACE"] = "2".into();
    assert!(reported_app(
        &options,
        &current,
        &json!({"NAME_SPACE":4,"APP_ID":"1"})
    ));
    let page = json!({"APP_ID":"17","NAME_SPACE":4,"MESSAGE":"local-example"});
    current["ITEM"]["VALUE"] = page.clone();
    assert!(reported_app(&options, &current, &page));
    current["ITEM"]["VALUE"]["MESSAGE"] = "different-example".into();
    assert!(!reported_app(&options, &current, &page));
    current["ITEM"]["VALUE"]["NAME_SPACE"] = 2.into();
    assert!(!reported_app(&options, &current, &page));
}

#[test]
fn only_single_supported_presses_are_taken_and_wake_is_separate() {
    let command = json!({"ACTION":"KEYPRESS","CODESET":4,"CODE":3});
    let mut press = json!({"KEYLIST":[command]});
    assert_eq!(navigation(Page::Home, "PUT", KEYS, &press), Some(Key::Exit));
    assert_eq!(navigation(Page::Closed, "PUT", KEYS, &press), None);
    assert_eq!(navigation(Page::Home, "GET", KEYS, &press), None);
    assert_eq!(navigation(Page::Home, "PUT", INPUT, &press), None);
    assert_eq!(navigation(Page::Home, "PUT", "/key_command", &press), None);
    assert_eq!(
        navigation(
            Page::Home,
            "PUT",
            KEYS,
            &json!({"KEYLIST":[command,command]})
        ),
        None
    );
    for (key, bad) in [
        ("ACTION", json!("KEYDOWN")),
        ("CODE", json!(6)),
        ("CODE", json!("3")),
        ("CODESET", json!(-1)),
        ("extra", json!(1)),
    ] {
        press["KEYLIST"][0] = command.clone();
        press["KEYLIST"][0][key] = bad;
        assert_eq!(navigation(Page::Home, "PUT", KEYS, &press), None);
    }
}
