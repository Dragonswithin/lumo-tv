// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    Store,
    mcp::Scope,
    package::{Receipt, VERSION, hash},
};
use lumo_line::web::{self, APPS, ENGINE};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

mod interrupted;
mod upgrade;

pub(crate) struct Trial {
    pub(crate) dir: PathBuf,
    manifest: Vec<u8>,
    release: Receipt,
    pub(crate) body: Vec<u8>,
}
impl Drop for Trial {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}
impl Trial {
    pub(crate) fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let num = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("lumo-web-{}-{num}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let mut body = Vec::new();
        let mut entries = Vec::new();
        for path in [
            "launch",
            "child-bin/WPEWebProcess",
            "child-bin/WPENetworkProcess",
            "foreground/view",
            "foreground/usr/bin/bwrap",
            "foreground/app/index.html",
        ] {
            body.extend_from_slice(path.as_bytes());
            entries.push(json!([
                path,
                path.len(),
                !path.ends_with("html"),
                hash(path.as_bytes())
            ]));
        }
        let manifest = serde_json::to_vec(
            &json!({"format":1, "engine":VERSION, "viewer":2, "files":entries, "sha256":hash(&body)}),
        )
        .unwrap();
        let release = Receipt::read(&manifest).unwrap();
        Self {
            dir,
            manifest,
            release,
            body,
        }
    }
    pub(crate) fn store(&self) -> Store<'_> {
        Store::new(&self.dir, &self.release)
    }
}

fn app(id: &str, online: bool) -> Vec<u8> {
    let mut data = serde_json::to_vec(
        &json!({"format":1,"title":"Pictures","online":online,"id":id,
        "files":[["index.html",4,false,hash(b"demo")],["js/page.js",3,false,hash(b"123")]]}),
    )
    .unwrap();
    data.extend_from_slice(b"\ndemo123");
    data
}

#[test]
fn install_and_remove_preserve_unrelated_extras() {
    let t = Trial::new();
    let s = t.store();
    let _guard = s.lock().unwrap();
    assert!(s.lock().is_err());
    fs::write(t.dir.join("other"), b"other").unwrap();
    assert_eq!(s.state().unwrap(), "absent");
    s.install(t.body.as_slice()).unwrap();
    assert!(web::ready(&t.dir));
    s.check().unwrap();
    assert!(s.install(t.body.as_slice()).is_err());
    s.toggle(None, false).unwrap();
    assert_eq!(s.state().unwrap(), "disabled");
    assert!(!web::ready(&t.dir));
    s.check().unwrap();
    s.toggle(None, true).unwrap();
    s.remove(None).unwrap();
    assert_eq!(s.state().unwrap(), "absent");
    assert_eq!(fs::read(t.dir.join("other")).unwrap(), b"other");
    assert_eq!(fs::read_dir(&t.dir).unwrap().count(), 1);
}
#[test]
fn parallel_verification_checks_large_and_small_files_on_every_visit() {
    let mut t = Trial::new();
    let block = vec![42; 1024 * 1024];
    for id in 0..4 {
        t.body.extend_from_slice(&block);
        t.release.files.push((
            format!("foreground/module{id}"),
            block.len() as u64,
            false,
            hash(&block),
        ));
    }
    t.release.sha256 = hash(&t.body);
    let store = t.store();
    store.install(t.body.as_slice()).unwrap();
    store.check().unwrap();
    for file in [
        "foreground/module2",
        "foreground/module0",
        "foreground/view",
    ] {
        let path = t.dir.join(ENGINE).join(file);
        let mut changed = fs::read(&path).unwrap();
        changed[0] ^= 1;
        fs::write(&path, &changed).unwrap();
        assert!(store.check().is_err());
        changed[0] ^= 1;
        fs::write(&path, &changed).unwrap();
        store.check().unwrap();
    }
}

#[test]
fn refresh_can_add_a_verified_module_but_never_discard_or_reuse_a_link() {
    let t = Trial::new();
    let old = t.store();
    old.install(t.body.as_slice()).unwrap();
    let mut next = Receipt::read(&t.manifest).unwrap();
    next.files.push((
        "foreground/plugins/reader.so".into(),
        3,
        false,
        hash(b"new"),
    ));
    next.sha256 = hash(&[t.body.as_slice(), b"new"].concat());
    let s = Store::new(&t.dir, &next);
    let prior = &t.release.sha256;
    let dir = t.dir.join(ENGINE).join("foreground/plugins");
    symlink(&t.dir, &dir).unwrap();
    assert!(s.refresh(prior, "6", b"new".as_slice()).is_err());
    assert!(!t.dir.join("reader.so").exists());
    fs::remove_file(&dir).unwrap();
    assert!(s.refresh(prior, "6", b"bad".as_slice()).is_err());
    assert!(s.refresh(prior, "0", b"launch".as_slice()).is_err());
    old.check().unwrap();
    s.refresh(prior, "6", b"new".as_slice()).unwrap();
    s.check().unwrap();
    assert_eq!(fs::read(dir.join("reader.so")).unwrap(), b"new");
}

#[test]
fn refresh_checks_every_file_and_preserves_disabled_apps_and_engine() {
    let t = Trial::new();
    let old = t.store();
    let _lock = old.lock().unwrap();
    old.install(t.body.as_slice()).unwrap();
    let data = app("photos", true);
    old.add(data.as_slice(), &hash(&data)).unwrap();
    old.toggle(Some("photos"), false).unwrap();
    old.toggle(None, false).unwrap();
    let mut next = Receipt::read(&t.manifest).unwrap();
    let mut body = Vec::new();
    for (n, f) in next.files.iter_mut().enumerate() {
        let bytes = match n {
            0 => b"launcher".as_slice(),
            3 => b"changed-view".as_slice(),
            _ => f.0.as_bytes(),
        };
        f.1 = bytes.len() as u64;
        f.3 = hash(bytes);
        body.extend_from_slice(bytes);
    }
    next.sha256 = hash(&body);
    let folder = t.dir.join(web::HIDDEN);
    let s = Store::new(&t.dir, &next);
    let prior = &t.release.sha256;
    let update = b"launcherchanged-view".as_slice();
    assert_eq!(s.state().unwrap(), "incompatible");
    for ids in ["", "0", "3", "0,0", "3,0", "3,4,99", "0,../x"] {
        assert!(s.refresh(prior, ids, update).is_err());
    }
    assert!(s.refresh(&hash(b"wrong"), "0,3", update).is_err());
    assert!(
        s.refresh(prior, "0,3", &update[..update.len() - 1])
            .is_err()
    );
    assert!(
        s.refresh(prior, "0,3", b"launcherchanged-view!".as_slice())
            .is_err()
    );
    assert!(
        s.refresh(prior, "0,3", b"launcherchanged_View".as_slice())
            .is_err()
    );
    assert!(!t.dir.join(".web-incoming").exists());
    old.check().unwrap();
    // An unchanged member must still match the new receipt before any
    // changed member can replace its old file.
    let page = folder.join("foreground/app/index.html");
    fs::write(&page, b"bad").unwrap();
    assert!(s.refresh(prior, "0,3", update).is_err());
    assert_eq!(fs::read(folder.join("launch")).unwrap(), b"launch");
    fs::write(&page, b"foreground/app/index.html").unwrap();
    // A power loss between member renames leaves the old marker. Neither
    // controller should accept the mixed tree. Replaying the update works.
    fs::write(folder.join("launch"), b"launcher").unwrap();
    assert!(old.check().is_err());
    assert!(s.check().is_err());
    s.refresh(prior, "0,3", update).unwrap();
    s.check().unwrap();
    assert_eq!(s.state().unwrap(), "disabled");
    assert!(!t.dir.join(".web-incoming").exists());
    let apps = web::apps(&t.dir).unwrap();
    assert_eq!(apps.len(), 1);
    assert!(apps[0].online && !apps[0].enabled);
    assert!(s.refresh(prior, "0,3", update).is_err());
    s.toggle(None, true).unwrap();
    s.check().unwrap();
}

#[test]
fn interrupted_and_wrong_payloads_never_run() {
    let t = Trial::new();
    let s = t.store();
    let draft = t.dir.join(".web-incoming");
    fs::create_dir(&draft).unwrap();
    fs::write(draft.join("launch"), b"partial").unwrap();
    for end in [0, 1, 7, t.body.len() - 1] {
        assert!(s.install(&t.body[..end]).is_err());
        assert!(!draft.exists() && !web::ready(&t.dir));
    }
    let mut more = t.body.clone();
    more.push(1);
    assert!(s.install(more.as_slice()).is_err());
    more.pop();
    more[1] ^= 1;
    assert!(s.install(more.as_slice()).is_err());
    s.install(t.body.as_slice()).unwrap();
    s.check().unwrap();
}
#[test]
fn changes_and_links_are_detected() {
    let t = Trial::new();
    let s = t.store();
    s.install(t.body.as_slice()).unwrap();
    let root = t.dir.join(ENGINE);
    let file = root.join("launch");
    let extra = root.join("extra");
    fs::create_dir(&extra).unwrap();
    assert!(s.check().is_err());
    fs::remove_dir(&extra).unwrap();
    fs::hard_link(&file, &extra).unwrap();
    assert!(s.check().is_err());
    fs::remove_file(&extra).unwrap();
    symlink("launch", &extra).unwrap();
    assert!(s.check().is_err());
    fs::remove_file(&extra).unwrap();
    s.check().unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(s.check().is_err());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(&file, "Launch").unwrap();
    assert!(s.check().is_err());
    s.toggle(None, false).unwrap();
    assert!(s.toggle(None, true).is_err());
    s.remove(None).unwrap();
}
#[test]
fn saved_sign_in_is_private_and_forget_works_even_when_disabled() {
    let t = Trial::new();
    let store = t.store();
    store.install(t.body.as_slice()).unwrap();
    let id = "litefin";
    let mut data = serde_json::to_vec(&json!({"format":1,"title":"Cinema","online":true,"id":id,
        "remember":"https://movies.example.test","files":[["index.html",4,false,hash(b"demo")]]}))
    .unwrap();
    data.extend_from_slice(b"\ndemo");
    store.add(data.as_slice(), &hash(&data)).unwrap();
    let name = t.dir.join(APPS).join(id).join("login");
    let save = || {
        fs::write(&name, b"sample-private-account").unwrap();
        fs::set_permissions(&name, fs::Permissions::from_mode(0o600)).unwrap();
    };
    save();
    store.check().unwrap();
    let status = store.status().unwrap();
    assert_eq!(status["apps"][0]["saved_login"], true);
    assert!(!status.to_string().contains("movies.example.test"));
    assert!(!status.to_string().contains("private-account"));
    fs::set_permissions(&name, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(store.check().is_err());
    fs::set_permissions(&name, fs::Permissions::from_mode(0o600)).unwrap();
    store.toggle(Some(id), false).unwrap();
    store.forget(id).unwrap();
    assert_eq!(store.status().unwrap()["apps"][0]["saved_login"], false);
    store.toggle(Some(id), true).unwrap();
    save();
    store.remove(Some(id)).unwrap();
    assert!(!name.parent().unwrap().exists());
    store.check().unwrap();
}

#[test]
fn web_apps_follow_their_own_permissions() {
    let t = Trial::new();
    let s = t.store();
    let id = "pictures";
    let data = app(id, true);
    let sha = hash(&data);
    assert!(s.add(data.as_slice(), &sha).is_err());
    s.install(t.body.as_slice()).unwrap();
    assert!(s.add(data.as_slice(), &hash(b"unrelated")).is_err());
    s.add(data.as_slice(), &sha).unwrap();
    s.check().unwrap();
    let show = || s.status().unwrap()["apps"][0].clone();
    assert_eq!(show()["online"], true);
    assert_eq!(show()["title"], "Pictures");
    assert!(s.remove(None).is_err());
    s.toggle(Some(id), false).unwrap();
    assert_eq!(show()["enabled"], false);
    assert!(s.add(data.as_slice(), &sha).is_err());
    s.toggle(Some(id), true).unwrap();
    s.toggle(None, false).unwrap();
    s.check().unwrap();
    s.toggle(None, true).unwrap();
    s.remove(Some(id)).unwrap();
    let data = app(id, false);
    s.add(data.as_slice(), &hash(&data)).unwrap();
    assert_eq!(show()["online"], false);
    let dir = t.dir.join(APPS).join(id);
    fs::write(dir.join("online"), b"").unwrap();
    assert!(s.check().is_err());
    fs::remove_file(dir.join("online")).unwrap();
    fs::rename(dir.join("title"), dir.join("old-title")).unwrap();
    assert!(s.check().is_err());
    fs::rename(dir.join("old-title"), dir.join("title")).unwrap();
    fs::write(dir.join("digest"), sha).unwrap();
    assert!(s.check().is_err());
    s.remove(Some(id)).unwrap();
    s.remove(None).unwrap();
    assert_eq!(fs::read_dir(&t.dir).unwrap().count(), 0);
}
// A power cut or a lost SSH connection after the rename leaves part of the app behind.
#[test]
fn an_interrupted_app_removal_can_be_repeated() {
    let t = Trial::new();
    let s = t.store();
    s.install(t.body.as_slice()).unwrap();
    let apps = t.dir.join(APPS);
    for name in ["pictures", ".off-pictures"] {
        for id in ["pictures", "films"] {
            let data = app(id, true);
            s.add(data.as_slice(), &hash(&data)).unwrap();
        }
        if name != "pictures" {
            s.toggle(Some("pictures"), false).unwrap();
        }
        fs::rename(apps.join(name), apps.join(".web-incoming")).unwrap();
        fs::remove_file(apps.join(".web-incoming/title")).unwrap();
        assert!(s.check().is_err());
        s.remove(Some("pictures")).unwrap();
        s.check().unwrap();
        assert!(apps.join("films").exists());
        // Nothing is left to finish now, so this name is a mistake.
        assert!(s.remove(Some("pictures")).is_err());
        s.remove(Some("films")).unwrap();
        assert!(!apps.exists());
    }
}
#[test]
fn bad_app_metadata_and_bytes_leave_no_draft() {
    let t = Trial::new();
    let s = t.store();
    s.install(t.body.as_slice()).unwrap();
    let data = String::from_utf8(app("pictures", false)).unwrap();
    for bad in [
        data.replace("pictures", "screen"),
        data.replace("pictures", "../bad"),
        data.replace("page.js", "../../override"),
        data.replace("js/page.js", "index.html"),
        data.replace("index.html", "home.html"),
        data.replace("false", "true"),
        data.replace("Pictures", "<bad>"),
        data.replace("demo123", "demo"),
        data + "x",
    ] {
        assert!(s.add(bad.as_bytes(), &hash(bad.as_bytes())).is_err());
        assert!(!t.dir.join(APPS).exists());
    }
}
#[test]
fn bounded_library_and_conflicting_directories() {
    let t = Trial::new();
    let s = t.store();
    s.install(t.body.as_slice()).unwrap();
    for n in 0..web::LIMIT {
        let data = app(&format!("gallery{n}"), false);
        s.add(data.as_slice(), &hash(&data)).unwrap();
    }
    let data = app("extra", true);
    assert!(s.add(data.as_slice(), &hash(&data)).is_err());
    assert!(s.toggle(Some("../a"), true).is_err());
    assert!(s.remove(Some("../a")).is_err());
    fs::create_dir(t.dir.join(web::HIDDEN)).unwrap();
    assert!(s.status().is_err());
}
#[test]
fn directory_links_cannot_replace_the_store_or_its_apps() {
    let t = Trial::new();
    let s = t.store();
    let path = t.dir.join("other");
    symlink(&t.dir, &path).unwrap();
    assert!(Store::new(&path, &t.release).lock().is_err());
    s.install(t.body.as_slice()).unwrap();
    symlink(&t.dir, t.dir.join(APPS)).unwrap();
    assert!(s.status().is_err());
    assert!(s.remove(None).is_err());
    assert!(web::ready(&t.dir));
}
#[test]
fn inspector_verifies_payload_without_reading_owner_files() {
    let t = Trial::new();
    let req = |method: &str, params: serde_json::Value| json!({"jsonrpc":"2.0","id":23,"method":method,"params":params});
    let scope = Scope::Review(&t.dir, &t.release);
    let call = |name: &str| {
        scope
            .reply(&req("tools/call", json!({"name":name})))
            .unwrap()["result"]
            .clone()
    };
    let list = scope.reply(&req("tools/list", json!({}))).unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 3);
    assert!(
        tools
            .iter()
            .all(|v| v["annotations"]["readOnlyHint"] == true)
    );
    let capabilities = call("web_capabilities");
    let caps = &capabilities["structuredContent"];
    assert_eq!(caps["apk"], false);
    assert_eq!(caps["back_inside_app"], true);
    assert_eq!(caps["rendering"], "direct software drawing");
    assert_eq!(caps["partial_frames"], true);
    assert_eq!(caps["media_playback"], false);
    assert_eq!(caps["persistent_storage"], false);
    assert_ne!(caps["saved_login"], "unavailable");
    assert_eq!(
        call("web_status")["structuredContent"]["state"],
        "package only"
    );
    assert_eq!(call("web_verify")["isError"], true);
    fs::write(t.dir.join("engine.json"), &t.manifest).unwrap();
    let payload = t.dir.join("engine.bin");
    fs::write(&payload, &t.body).unwrap();
    assert_eq!(call("web_verify")["structuredContent"]["verified"], true);
    fs::write(&payload, &t.body[..3]).unwrap();
    assert_eq!(call("web_verify")["isError"], true);
    for params in [
        json!({"name":"remove"}),
        json!({"name":"web_verify","arguments":{"path":"/"}}),
    ] {
        assert_eq!(
            scope.reply(&req("tools/call", params)).unwrap()["error"]["code"],
            -32602
        );
    }
}

// The four files are ordinary short fixture bytes. No test executes an
// owner program, starts WebKit, loads a driver or opens a device.
fn graphics_trial() -> Trial {
    let mut t = Trial::new();
    let mut m: serde_json::Value = serde_json::from_slice(&t.manifest).unwrap();
    m["viewer"] = json!(3);
    let files = m["files"].as_array_mut().unwrap();
    for name in [
        "gpu/boot",
        "gpu/renderer",
        "gpu/libMali.so",
        "gpu/liblumo_window.so",
    ] {
        t.body.extend_from_slice(name.as_bytes());
        files.push(json!([
            name,
            name.len(),
            !name.ends_with(".so"),
            hash(name.as_bytes())
        ]));
    }
    m["sha256"] = json!(hash(&t.body));
    t.manifest = serde_json::to_vec(&m).unwrap();
    t.release = Receipt::read(&t.manifest).unwrap();
    t
}

#[test]
fn only_the_graphics_viewer_accepts_the_exact_renderer_inventory() {
    let trial = graphics_trial();
    let good: serde_json::Value = serde_json::from_slice(&trial.manifest).unwrap();
    let rejects = |m: serde_json::Value| {
        assert!(Receipt::read(&serde_json::to_vec(&m).unwrap()).is_err());
    };
    for viewer in [0, 1, 2, 4] {
        let mut m = good.clone();
        m["viewer"] = json!(viewer);
        rejects(m);
    }
    for (index, (path, _, executable, _)) in trial.release.files.iter().enumerate() {
        if !path.starts_with("gpu/") {
            continue;
        }
        let mut missing = good.clone();
        missing["files"].as_array_mut().unwrap().remove(index);
        rejects(missing);
        let mut empty = good.clone();
        empty["files"][index][1] = json!(0);
        rejects(empty);
        let mut permissions = good.clone();
        permissions["files"][index][2] = json!(!executable);
        rejects(permissions);
    }
    let mut extra = good;
    extra["files"]
        .as_array_mut()
        .unwrap()
        .push(json!(["gpu/test", 1, true, hash(b"x")]));
    rejects(extra);
}

#[test]
fn reviewing_a_renderer_never_claims_decoding_or_playback() {
    let legacy = Trial::new();
    let current = graphics_trial();
    let capabilities = |release: &Receipt| {
        let scope = Scope::Review(&legacy.dir, release);
        let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"web_capabilities"}});
        scope.reply(&req).unwrap()["result"]["structuredContent"].clone()
    };
    let mut m: serde_json::Value = serde_json::from_slice(&legacy.manifest).unwrap();
    m.as_object_mut().unwrap().remove("viewer");
    let original = Receipt::read(&serde_json::to_vec(&m).unwrap()).unwrap();
    assert_eq!(original.viewer, 0);
    assert_eq!(legacy.release.viewer, 2);
    for release in [&original, &legacy.release, &current.release] {
        let caps = capabilities(release);
        assert_eq!(caps["gpu_compositor_in_package"], release.viewer == 3);
        assert_eq!(caps["partial_frames"], release.viewer >= 2);
        assert_eq!(caps["hardware_decode"], false);
        assert_eq!(caps["media_playback"], false);
    }
    m["viewer"] = json!(3);
    assert!(Receipt::read(&serde_json::to_vec(&m).unwrap()).is_err());
    current.store().install(current.body.as_slice()).unwrap();
    for old in [&original, &legacy.release] {
        assert!(old.check_graphics(&current.dir.join(ENGINE)).is_err());
    }
}

#[test]
fn each_graphics_program_is_checked_before_loading() {
    let t = graphics_trial();
    let s = t.store();
    s.install(t.body.as_slice()).unwrap();
    let root = t.dir.join(ENGINE);
    let check = || t.release.check_graphics(&root);
    check().unwrap();
    for (name, _, executable, _) in &t.release.files {
        if !name.starts_with("gpu/") {
            continue;
        }
        let path = root.join(name);
        let mut data = fs::read(&path).unwrap();
        data[0] ^= 1;
        fs::write(&path, &data).unwrap();
        assert!(check().is_err());
        fs::write(&path, name).unwrap();
        let mode = if *executable { 0o755 } else { 0o644 };
        fs::set_permissions(&path, fs::Permissions::from_mode(mode ^ 0o111)).unwrap();
        assert!(check().is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        let other = t.dir.join("other");
        fs::hard_link(&path, &other).unwrap();
        assert!(check().is_err());
        fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert!(check().is_err());
        fs::remove_file(&path).unwrap();
        fs::rename(&other, &path).unwrap();
        check().unwrap();
    }
    let folder = root.join("gpu");
    let alias = t.dir.join("alias");
    symlink(&root, &alias).unwrap();
    assert!(t.release.check_graphics(&alias).is_err());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o707)).unwrap();
    assert!(check().is_err());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(folder.join("unlisted"), b"foreign").unwrap();
    assert!(check().is_err());
    fs::remove_file(folder.join("unlisted")).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o770)).unwrap();
    assert!(check().is_err());
    assert!(s.check().is_err());
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    s.check().unwrap();
    let outside = t.dir.join("other");
    fs::rename(&folder, &outside).unwrap();
    symlink(&outside, &folder).unwrap();
    assert!(check().is_err());
    assert!(s.check().is_err());
}

#[test]
fn a_graphics_refresh_requires_all_four_artifacts_and_keeps_the_viewer_disabled() {
    let old = Trial::new();
    let next = graphics_trial();
    let initial = old.store();
    initial.install(old.body.as_slice()).unwrap();
    let app = app("gallery", false);
    initial.add(app.as_slice(), &hash(&app)).unwrap();
    initial.toggle(None, false).unwrap();
    let updated = Store::new(&old.dir, &next.release);
    let root = old.dir.join(web::HIDDEN);
    let extra = &next.body[old.body.len()..];
    let indexes = (old.release.files.len()..next.release.files.len())
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let previous = &old.release.sha256;
    assert!(
        updated
            .refresh(previous, &indexes, &extra[..extra.len() - 1])
            .is_err()
    );
    assert!(!root.join("gpu").exists());
    initial.check().unwrap();
    updated.refresh(previous, &indexes, extra).unwrap();
    assert_eq!(updated.state().unwrap(), "disabled");
    assert!(!web::ready(&old.dir));
    next.release.check_graphics(&root).unwrap();
    updated.check().unwrap();
    assert_eq!(web::apps(&old.dir).unwrap()[0].id, "gallery");
}

#[test]
fn an_idle_renderer_can_yield_without_weakening_the_update_lease() {
    let trial = graphics_trial();
    let store = trial.store();
    store.install(trial.body.as_slice()).unwrap();
    let reader = store.reader().unwrap();
    let intent = web::graphics_intent(&trial.dir).unwrap();
    std::thread::scope(|threads| {
        let writer = threads.spawn(|| store.lock());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        // The pending writer excludes the next page before requesting
        // an idle renderer's exit. It still needs the real root lease.
        while intent.try_lock_shared().is_ok() {
            intent.unlock().unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(store.single_visit().is_err() && !writer.is_finished());
        drop(reader);
        let guard = writer.join().unwrap().unwrap();
        assert!(store.reader().is_err());
        drop(guard);
        store.check().unwrap();
    });
}

#[test]
fn graphics_signals_do_not_follow_a_changed_install() {
    let trial = graphics_trial();
    let store = trial.store();
    store.install(trial.body.as_slice()).unwrap();
    let engine = trial.dir.join(ENGINE);
    let boot = engine.join(web::GRAPHICS);
    assert!(web::graphics_intent(&trial.dir).is_some());
    let other = trial.dir.join("other");
    fs::hard_link(&boot, &other).unwrap();
    assert!(web::graphics_intent(&trial.dir).is_none());
    fs::remove_file(&other).unwrap();
    fs::rename(&boot, &other).unwrap();
    symlink(&other, &boot).unwrap();
    assert!(web::graphics_intent(&trial.dir).is_none());
    fs::remove_file(&boot).unwrap();
    fs::rename(&other, &boot).unwrap();
    fs::rename(engine.join("gpu"), &other).unwrap();
    symlink(&other, engine.join("gpu")).unwrap();
    assert!(web::graphics_intent(&trial.dir).is_none());
}

#[test]
fn writers_wait_for_both_the_web_page_and_the_last_graphics_reader() {
    let trial = graphics_trial();
    let store = trial.store();
    assert!(store.single_visit().is_err());
    store.install(trial.body.as_slice()).unwrap();
    for page_ends_first in [true, false] {
        let page = store.reader().unwrap();
        let visit = store.single_visit().unwrap();
        let renderer = store.reader().unwrap();
        // The graphics supervisor keeps its inherited descriptor after
        // the controller lets go of its own copy.
        let supervisor = renderer.try_clone().unwrap();
        drop(renderer);
        assert!(store.single_visit().is_err());
        assert!(store.lock().is_err());

        if page_ends_first {
            drop((visit, page));
            assert!(store.single_visit().is_ok());
            assert!(store.lock().is_err());
            drop(supervisor);
        } else {
            drop(supervisor);
            assert!(store.single_visit().is_err());
            assert!(store.lock().is_err());
            drop((visit, page));
        }

        let writer = store.lock().unwrap();
        assert!(store.reader().is_err());
        assert!(store.lock().is_err());
        drop(writer);
        assert!(store.reader().is_ok());
    }
}
