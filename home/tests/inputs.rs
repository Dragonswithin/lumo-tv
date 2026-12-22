// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks the input service on invented lists of inputs: which one counts as selected,
//! which change may go to the TV, and that each version of the selection is good for
//! one change only, also after a restart.
use lumo_home::{
    PORTS,
    inputs::{Input, PendingSwitch, Selection, Snapshot, Sources},
    port, remote,
};
use lumo_manager::Source;
use serde_json::{Value, json};

fn rows(selected: u8) -> Vec<Input> {
    PORTS
        .into_iter()
        .map(|n| Input {
            cname: format!("hdmi{n}"),
            name: format!("HDMI-{n}"),
            custom_name: if n == 5 { "Desk" } else { "" }.into(),
            enabled: n != 3,
            visible: n != 2,
            selected: n == selected,
        })
        .collect()
}

fn snapshot(selected: u8) -> Snapshot {
    Snapshot::reconcile(rows(selected), &format!("hdmi{selected}"), &rows(selected)).unwrap()
}

fn command(leaf: &Value, name: &str) -> Value {
    json!({"REQUEST":"MODIFY","HASHVAL":leaf["ITEMS"][0]["HASHVAL"],"VALUE":name})
}

fn to_five() -> PendingSwitch {
    let mut service = Sources::new(14);
    let before = snapshot(1);
    let body = command(&service.current(&before).unwrap(), "HDMI-5");
    let attempt = service.begin(&before, &body).unwrap();
    assert_eq!(attempt.target(), port(5));
    assert!(service.begin(&before, &body).is_none());
    assert_eq!(service.request(&before, &body), None);
    attempt
}

#[test]
fn ambiguous_dispatch_needs_new_evidence_and_never_repeats() {
    assert_eq!(to_five().resolve(Some(&snapshot(5))), Selection::Target);
    assert_eq!(to_five().resolve(Some(&snapshot(1))), Selection::Unchanged);
    assert_eq!(to_five().resolve(Some(&snapshot(4))), Selection::Overridden);
    assert_eq!(to_five().resolve(None), Selection::Unknown);
}

#[test]
fn every_selectable_hdmi_pair_consumes_one_request() {
    fn available(selected: u8) -> Snapshot {
        let mut list = rows(selected);
        for item in &mut list {
            item.enabled = true;
            item.visible = true;
        }
        Snapshot::reconcile(list.clone(), &format!("hdmi{selected}"), &list).unwrap()
    }
    let mut service = Sources::new(17);
    for from in PORTS {
        let before = available(from);
        for to in PORTS {
            let list = before.list();
            let current = service.current(&before).unwrap();
            let body = remote::switch_body(&list, &current, &list, port(to));
            if to == from {
                assert!(body.is_none());
                continue;
            }
            let body = body.unwrap();
            let attempt = service.begin(&before, &body).unwrap();
            assert_eq!(attempt.target(), port(to));
            assert!(service.begin(&before, &body).is_none());
            let after = available(to);
            assert_eq!(attempt.resolve(Some(&after)), Selection::Target);
            service.observe(Some(&after));
            assert!(service.begin(&after, &body).is_none());
            assert_eq!(
                remote::observe(&after.list()).unwrap().source,
                Source::Hdmi(port(to))
            );
        }
    }
}

#[test]
fn changed_catalog_cannot_confirm_a_switch_even_on_the_right_port() {
    for change in 0..6 {
        let mut changed = rows(5);
        match change {
            0 => changed[4].custom_name = "new".into(),
            1 => changed[4].enabled = false,
            2 => changed[4].visible = false,
            3 => changed.swap(0, 4),
            4 => changed[0].name = "other".into(),
            _ => changed.push(Input {
                cname: "cast".into(),
                name: "Apps".into(),
                selected: false,
                ..changed[4].clone()
            }),
        }
        let after = Snapshot::reconcile(changed.clone(), "hdmi5", &changed).unwrap();
        assert_eq!(to_five().resolve(Some(&after)), Selection::Unknown);
    }
}

#[test]
fn list_matches_current_and_keeps_hidden_source_visible_to_status() {
    let mut service = Sources::new(37);
    let data = snapshot(2);
    let list = data.list();
    assert_eq!(data.view().source, Source::Hdmi(port(2)));
    assert_eq!(data.view().available, [true, false, false, true, true]);
    assert_eq!(list["ITEMS"][0]["VALUE"][4]["CUSTOM_NAME"], "Desk");
    let current = service.current(&data).unwrap();
    assert_eq!(current["ITEMS"][0]["VALUE"], "HDMI-2");
    assert_eq!(service.current(&data), Some(current.clone()));
    let write = remote::switch_body(&list, &current, &list, port(5)).unwrap();
    assert_eq!(write, command(&current, "HDMI-5"));
    assert_eq!(service.request(&data, &write), Some(port(5)));
    // A request is not evidence that the source changed.
    assert_eq!(
        service.current(&data).unwrap()["ITEMS"][0]["VALUE"],
        "HDMI-2"
    );
}

#[test]
fn inactive_hidden_renamed_and_unknown_commands_do_not_switch() {
    let mut service = Sources::new(19);
    let data = snapshot(1);
    let leaf = service.current(&data).unwrap();
    for name in ["HDMI-1", "hdmi1", "HDMI-2", "hdmi3", "Desk", "HDMI-6"] {
        assert_eq!(service.request(&data, &command(&leaf, name)), None);
    }
    let mut body = command(&leaf, "HDMI-5");
    body["OTHER"] = true.into();
    assert_eq!(service.request(&data, &body), None);
    body = command(&leaf, "HDMI-5");
    body["HASHVAL"] = "20".into();
    assert_eq!(service.request(&data, &body), None);
    // Home Assistant sends the short ID instead of the name.
    for name in ["HDMI-5", "hdmi5"] {
        let leaf = service.current(&data).unwrap();
        assert_eq!(service.request(&data, &command(&leaf, name)), Some(port(5)));
    }
}

#[test]
fn no_tokens_survive_dispatch_loss_or_a_round_trip_to_another_source() {
    let data = snapshot(1);
    let mut service = Sources::new(10);
    let old = command(&service.current(&data).unwrap(), "HDMI-4");
    assert_eq!(service.request(&data, &old), Some(port(4)));
    assert_eq!(service.request(&data, &old), None);
    let new = command(&service.current(&data).unwrap(), "HDMI-4");
    assert_ne!(old, new);
    assert_eq!(service.request(&data, &old), None);
    service.observe(None);
    assert_eq!(service.request(&data, &new), None);
    let latest = command(&service.current(&data).unwrap(), "HDMI-4");
    service.observe(Some(&snapshot(3)));
    service.observe(Some(&data));
    assert_eq!(service.request(&data, &latest), None);
    assert!(Sources::new(u64::MAX).current(&data).is_none());
}

#[test]
fn a_restart_rejects_old_versions_on_the_same_input() {
    assert!(Sources::for_start(0).is_none());
    assert!(Sources::for_start(32768).is_none());
    let first = snapshot(1);
    let previous = Sources::for_start(1).unwrap().current(&first).unwrap();
    let mut restarted = Sources::for_start(2).unwrap();
    let current = restarted.current(&first).unwrap();
    assert_ne!(current, previous);
    assert!(
        restarted
            .request(&first, &command(&previous, "HDMI-5"))
            .is_none()
    );
    assert_eq!(
        restarted.request(&first, &command(&current, "HDMI-5")),
        Some(port(5))
    );
    let last = Sources::for_start(32767).unwrap().current(&first).unwrap();
    assert!(
        last["ITEMS"][0]["HASHVAL"]
            .as_u64()
            .is_some_and(|v| v <= i32::MAX as u64)
    );
}

#[test]
fn two_matching_lists_and_a_unique_selected_id_are_required() {
    let original = rows(1);
    assert_eq!(
        Snapshot::reconcile(original.clone(), "hdmi5", &original),
        None
    );
    for modify in 0..8 {
        let mut bad = original.clone();
        match modify {
            0 => bad[0].selected = false,
            1 => bad[1].selected = true,
            2 => bad[3].cname = "hdmi2".into(),
            3 => bad[1].name.clear(),
            4 => bad[1].cname = "HDMI_2".into(),
            5 => bad[2].custom_name = "a\nb".into(),
            6 => bad[0].name = "x".repeat(129),
            _ => bad.clear(),
        }
        assert_eq!(Snapshot::reconcile(bad.clone(), "hdmi1", &bad), None);
        assert_eq!(Snapshot::reconcile(bad.clone(), "unknown", &bad), None);
    }
    let mut revised = original.clone();
    revised[3].custom_name = "Changed".into();
    for current in ["hdmi1", "unknown"] {
        let read = original.clone();
        assert_eq!(Snapshot::reconcile(read, current, &revised), None);
    }
    // After sleep the TV has no name for its current input. Two lists that agree are enough.
    let awake = Snapshot::reconcile(original.clone(), "unknown", &original);
    assert_eq!(awake, Some(snapshot(1)));
    let other = Snapshot::reconcile(revised.clone(), "hdmi1", &revised).unwrap();
    let mut service = Sources::new(1);
    let body = command(&service.current(&snapshot(1)).unwrap(), "HDMI-5");
    assert_eq!(service.request(&other, &body), None);
    assert_eq!(service.request(&snapshot(1), &body), None);
}
