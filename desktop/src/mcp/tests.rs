// SPDX-License-Identifier: GPL-2.0-or-later
//! What an assistant gets to know, from a made-up folder and a made-up `/proc`.
use super::*;
use crate::store::tests::Folder;
use lumo_line::desktop::STAMP;
use std::fs;
use std::os::unix::fs::symlink;

const IMAGE: &[u8] = b"hsqs and the rest of an image";

fn stamp(interface: u32) -> Stamp {
    let sha256 = hash(IMAGE, IMAGE.len() as u64, |_| Ok(()), &mut |_| {}).unwrap();
    let bytes = IMAGE.len() as u64;
    Stamp {
        interface,
        bytes,
        sha256,
    }
}

fn install(folder: &Folder, interface: u32) -> PathBuf {
    let stamp = stamp(interface);
    fs::write(folder.0.join(STAMP), stamp.text()).unwrap();
    let image = folder.0.join(stamp.image());
    fs::write(&image, IMAGE).unwrap();
    image
}

/// The TV with this folder. Its `/proc` is beside it and goes away with it.
fn tv(folder: &Folder) -> Scope {
    let proc = folder.0.with_file_name("proc");
    fs::create_dir_all(&proc).unwrap();
    let tv = Some(Tv {
        proc,
        needed: 454 << 20,
    });
    Scope {
        folder: folder.0.clone(),
        tv,
    }
}

/// A `lumo-desktop` with the lock on the folder.
fn runs(scope: &Scope, word: &str) -> PathBuf {
    let process = scope.tv.as_ref().unwrap().proc.join("77");
    let _ = fs::remove_dir_all(&process);
    fs::create_dir_all(process.join("fd")).unwrap();
    let line = format!("/system/bin/lumo-desktop\0{word}\0us\0");
    fs::write(process.join("cmdline"), line).unwrap();
    symlink(&scope.folder, process.join("fd/3")).unwrap();
    process
}

fn ask(scope: &Scope, tool: &str) -> Value {
    let line =
        format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{tool}"}}}}"#);
    let (mut out, line) = (Vec::new(), line + "\n");
    serve(scope, line.as_bytes(), &mut out).unwrap();
    let answer: Value = serde_json::from_slice(&out).unwrap();
    let result = &answer["result"];
    assert_eq!(
        result["content"][0]["text"],
        result["structuredContent"].to_string()
    );
    // Neither the folder nor anything in it has a name in an answer.
    let folder = scope.folder.parent().unwrap().to_str().unwrap();
    assert!(!String::from_utf8(out).unwrap().contains(folder));
    let mut data = result["structuredContent"].clone();
    data["failed"] = result["isError"].clone();
    data
}

#[test]
fn a_person_can_open_the_desktop_while_an_assistant_looks() {
    let folder = Folder::new("mcp-lock");
    install(&folder, INTERFACE);
    let scope = tv(&folder);
    let store = Store::open(&folder.0).unwrap();
    let found = ask(&scope, "desktop_status");
    assert_eq!(
        (&found["installed"], &found["problem"]),
        (&json!(true), &json!(null))
    );
    drop(store);
    let (_, image) = Store::look(&folder.0).unwrap();
    assert!(Store::open(&folder.0).is_ok(), "a look keeps no lock");
    assert!(image.is_ok());
}

#[test]
fn the_status_has_the_version_and_no_names() {
    let folder = Folder::new("mcp-status");
    let scope = tv(&folder);
    let found = ask(&scope, "desktop_status");
    assert_eq!(found["installed"], false);
    assert_eq!(found["problem"], "not_installed");
    assert_eq!(
        (&found["image"], &found["state"]),
        (&json!(null), &json!("closed"))
    );
    assert!(found["free_bytes"].as_u64().unwrap() > 0);

    install(&folder, INTERFACE);
    fs::write(folder.0.join(HOME), "private").unwrap();
    let found = ask(&scope, "desktop_status");
    assert_eq!(found["scope"], "this TV");
    assert_eq!(found["image"]["version"], stamp(INTERFACE).sha256[..12]);
    assert_eq!(found["image"]["bytes"], IMAGE.len());
    assert_eq!(found["has_personal_files"], true);

    install(&folder, INTERFACE + 1);
    let found = ask(&scope, "desktop_status");
    assert_eq!(
        (&found["installed"], &found["problem"]),
        (&json!(true), &json!("other_version"))
    );
    assert_eq!(found["image"]["interface"], INTERFACE + 1);
}

#[test]
fn a_pause_and_the_memory_come_from_the_groups_of_the_session() {
    let folder = Folder::new("mcp-running");
    install(&folder, INTERFACE);
    let scope = tv(&folder);
    let process = runs(&scope, "open");
    assert_eq!(ask(&scope, "desktop_status")["state"], "changing");
    // The first is the root above the group. It has the numbers of the whole TV.
    let groups = folder.0.with_file_name("groups");
    fs::create_dir_all(groups.join("lumo-desktop")).unwrap();
    fs::write(groups.join("memory.usage_in_bytes"), "999\n").unwrap();
    symlink(&groups, process.join("fd/4")).unwrap();
    symlink(groups.join("lumo-desktop"), process.join("fd/5")).unwrap();
    let group =
        |name: &str, text: &str| fs::write(groups.join("lumo-desktop").join(name), text).unwrap();
    group("memory.usage_in_bytes", "123\n");
    group("memory.max_usage_in_bytes", "456\n");
    group("memory.memsw.usage_in_bytes", "223\n");
    for (word, state) in [
        ("THAWED\n", "open"),
        ("FREEZING\n", "paused"),
        ("FROZEN\n", "paused"),
    ] {
        group("freezer.state", word);
        assert_eq!(ask(&scope, "desktop_status")["state"], state);
    }
    let found = ask(&scope, "desktop_health");
    assert_eq!(found["state"], "paused");
    assert_eq!(found["memory"]["desktop_bytes"], 123);
    assert_eq!(found["memory"]["desktop_most_bytes"], 456);
    assert_eq!(found["memory"]["desktop_limit_bytes"], json!(null));
    assert_eq!(found["memory"]["desktop_on_storage_bytes"], 100);
    assert_eq!(found["memory"]["needed_to_open_bytes"], 454 << 20);
    assert_eq!(found["repair_has_failed"], false);
    assert_eq!(found["visits_with_this_image"]["count"], 0);
    let store = Store::open(&folder.0).unwrap();
    let start = Some(std::time::Duration::from_millis(8123));
    let note = crate::health::Note::of(&store, start, &Err(Trouble::Crashed));
    note.unwrap().write().unwrap();
    let visits = &ask(&scope, "desktop_health")["visits_with_this_image"];
    assert_eq!(
        (&visits["count"], &visits["crashes"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(visits["last_starts_ms"], json!([8123]));
    fs::write(folder.0.join(HOME_NOTE), "").unwrap();
    assert_eq!(ask(&scope, "desktop_health")["repair_has_failed"], true);

    runs(&scope, "install");
    let found = ask(&scope, "desktop_status");
    assert_eq!(
        (&found["state"], &found["job"]),
        (&json!("working"), &json!("install"))
    );
    // Without the lock it is another desktop, or this very program.
    let process = runs(&scope, "mcp");
    fs::remove_file(process.join("fd/3")).unwrap();
    assert_eq!(ask(&scope, "desktop_status")["state"], "closed");
}

#[test]
fn every_byte_of_the_image_counts() {
    let folder = Folder::new("mcp-verify");
    let scope = tv(&folder);
    let verify = |verified: bool, problem: Value| {
        let found = ask(&scope, "desktop_verify");
        assert_eq!(
            (&found["verified"], &found["problem"]),
            (&json!(verified), &problem)
        );
        assert_eq!(found["failed"], false, "a damaged image is an answer");
    };
    verify(false, json!("not_installed"));
    let image = install(&folder, INTERFACE);
    verify(true, json!(null));
    let mut other = IMAGE.to_vec();
    other[7] ^= 1;
    fs::write(&image, &other).unwrap();
    assert_eq!(
        ask(&scope, "desktop_status")["problem"],
        json!(null),
        "only the size is right"
    );
    verify(false, json!("damaged"));
    fs::write(&image, &IMAGE[1..]).unwrap();
    verify(false, json!("damaged"));
    install(&folder, INTERFACE + 1);
    verify(false, json!("other_version"));
}

#[test]
fn a_package_on_a_computer_is_checked_without_the_key() {
    let folder = Folder::new("mcp-review");
    let package = |interface, image: &[u8]| {
        let mut file = b"Lumo desktop 1\n\0".to_vec();
        file.resize(16 + 64, 7);
        file.extend(stamp(interface).text().bytes());
        file.resize(256, 0);
        fs::write(
            folder.0.join("lumo-desktop.bin"),
            [&file[..], image].concat(),
        )
        .unwrap();
        ask(&Scope::review(&folder.0).unwrap(), "desktop_verify")
    };
    let found = package(INTERFACE, IMAGE);
    assert_eq!(
        (&found["verified"], &found["scope"]),
        (&json!(true), &json!("review of a package"))
    );
    assert!(
        found["signature"]
            .as_str()
            .unwrap()
            .starts_with("not checked")
    );
    assert_eq!(package(INTERFACE, &IMAGE[1..])["problem"], "damaged");
    assert_eq!(package(INTERFACE + 1, IMAGE)["problem"], "other_version");
    let found = ask(&Scope::review(&folder.0).unwrap(), "desktop_status");
    // Nothing runs there, and it isn't installed anywhere.
    for unknown in ["installed", "state", "has_personal_files", "free_bytes"] {
        assert_eq!(found[unknown], json!(null), "{unknown}");
    }
    fs::write(folder.0.join("lumo-desktop.bin"), "short").unwrap();
    assert_eq!(
        ask(&Scope::review(&folder.0).unwrap(), "desktop_verify")["problem"],
        "damaged"
    );
    assert!(Scope::review(Path::new("relative")).is_err());
}

#[test]
fn a_client_finds_three_reading_tools() {
    let folder = Folder::new("mcp-client");
    let scope = tv(&folder);
    let lines = [
        r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"desktop_status","arguments":{"folder":"/"}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"desktop_apply","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"resources/list"}"#,
        "no JSON",
    ];
    let mut out = Vec::new();
    serve(&scope, (lines.join("\n") + "\n").as_bytes(), &mut out).unwrap();
    let answers: Vec<Value> = out
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    assert_eq!(answers.len(), 6, "nobody answers a notification");
    assert!(
        answers[0]["result"]["instructions"]
            .as_str()
            .unwrap()
            .starts_with("Use desktop_status first.")
    );
    let tools = answers[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["desktop_status", "desktop_verify", "desktop_health"]
    );
    assert!(
        tools
            .iter()
            .all(|tool| tool["annotations"]["readOnlyHint"] == true)
    );
    let codes: Vec<_> = answers[2..]
        .iter()
        .map(|answer| answer["error"]["code"].as_i64().unwrap())
        .collect();
    assert_eq!(codes, [-32602, -32602, -32601, -32700]);
    let long = vec![b' '; MAX as usize + 1];
    assert!(serve(&scope, &long[..], &mut Vec::new()).is_err());
}
