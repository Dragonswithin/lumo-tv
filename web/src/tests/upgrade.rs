// SPDX-License-Identifier: GPL-2.0-or-later
//! Another Web Engine in place of the installed one. The apps and the accounts in them stay,
//! an interrupted change can be finished, and the way back leaves nothing behind.
//!
//! The engines here are short texts with the names of the real files. Nothing of them runs.
use super::{Trial, app, graphics_trial};
use crate::{
    Store,
    package::{FILMS, FONT_CACHE, FONTS, MONO, RETIRED, Receipt, Upgrade, hash},
};
use lumo_line::web::{self, APPS, ENGINE};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
};

const LIBRARIES: &str = "foreground/usr/lib/arm-linux-gnueabihf";

/// Two engines with films, before and after the three-face ARM cache.
fn font_trial(cached: bool) -> Trial {
    let mut trial = films_trial(b"with films", b"pictures");
    let mut m: serde_json::Value = serde_json::from_slice(&trial.manifest).unwrap();
    let mut files = vec![
        (format!("{FONTS}/DejaVuSans.ttf"), 1),
        (format!("{FONTS}/DejaVuSans-Bold.ttf"), 2),
    ];
    if cached {
        files.extend([(MONO.into(), 343_140), (FONT_CACHE.into(), 8_208)]);
    }
    for (name, length) in files {
        let bytes = vec![42; length];
        trial.body.extend_from_slice(&bytes);
        m["files"]
            .as_array_mut()
            .unwrap()
            .push(json!([name, length, false, hash(&bytes)]));
    }
    m["sha256"] = json!(hash(&trial.body));
    trial.manifest = serde_json::to_vec(&m).unwrap();
    trial.release = Receipt::read(&trial.manifest).unwrap();
    trial
}

#[test]
fn font_cache_needs_the_exact_pair_and_no_other_additions() {
    let old = font_trial(false);
    let new = font_trial(true);
    let m: serde_json::Value = serde_json::from_slice(&new.manifest).unwrap();
    for i in old.release.files.len()..new.release.files.len() {
        for (column, wrong) in [
            (0, json!("foreground/other")),
            (1, json!(1)),
            (2, json!(true)),
        ] {
            let mut bad = m.clone();
            bad["files"][i][column] = wrong;
            assert!(Receipt::read(&serde_json::to_vec(&bad).unwrap()).is_err());
        }
        let mut bad = m.clone();
        bad["files"].as_array_mut().unwrap().remove(i);
        assert!(Receipt::read(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
    let extra = with_libraries(new, Some(3), &[("another.so", b"unexpected")]);
    assert!(Upgrade::new(&old.release, &extra.release).is_err());
    assert!(Upgrade::new(&extra.release, &old.release).is_err());
}

#[test]
fn font_cache_checks_nanoseconds_and_survives_rename_retry_undo_and_refresh() {
    use std::time::{Duration, UNIX_EPOCH};
    let old = font_trial(false);
    let new = font_trial(true);
    let expected = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let fresh = new.store();
    fresh.install(new.body.as_slice()).unwrap();
    fresh.check().unwrap();
    let fonts = fs::File::open(new.dir.join(ENGINE).join(FONTS)).unwrap();
    assert_eq!(fonts.metadata().unwrap().modified().unwrap(), expected);
    fonts
        .set_modified(expected + Duration::from_nanos(1))
        .unwrap();
    assert!(new.store().check().is_err());

    let first = old.store();
    let second = Store::new(&old.dir, &new.release);
    first.install(old.body.as_slice()).unwrap();
    let root = old.dir.join(ENGINE);
    let delta = &new.body[old.body.len()..];
    let change = Upgrade::new(&old.release, &new.release).unwrap();
    assert_eq!(change.writes.len(), 2);
    // Interrupt after installing the extra face, before its cache or timestamp.
    let draft = old.dir.join(".web-upgrade");
    fs::create_dir(&draft).unwrap();
    change.prepare(&draft, delta).unwrap();
    fs::rename(draft.join("pending"), root.join("installed")).unwrap();
    fs::rename(draft.join(MONO), root.join(MONO)).unwrap();
    assert!(second.check().is_err());
    second.upgrade(&old.release, delta).unwrap();
    second.check().unwrap();
    first.upgrade(&new.release, &[][..]).unwrap();
    first.check().unwrap();
    assert!(!root.join(MONO).exists());
    assert!(!root.join(FONT_CACHE).parent().unwrap().exists());
    assert_eq!(
        root.join(FONTS).metadata().unwrap().modified().unwrap(),
        expected
    );
    let indexes = format!("{},{}", change.writes[0], change.writes[1]);
    second
        .refresh(&old.release.sha256, &indexes, delta)
        .unwrap();
    second.check().unwrap();
}

/// The engine of `trial` with more libraries.
fn with_libraries(mut trial: Trial, viewer: Option<u8>, more: &[(&str, &[u8])]) -> Trial {
    let mut m: serde_json::Value = serde_json::from_slice(&trial.manifest).unwrap();
    match viewer {
        Some(viewer) => m["viewer"] = json!(viewer),
        None => _ = m.as_object_mut().unwrap().remove("viewer"),
    }
    for (name, data) in more {
        trial.body.extend_from_slice(data);
        m["files"].as_array_mut().unwrap().push(json!([
            format!("{LIBRARIES}/{name}"),
            data.len(),
            false,
            hash(data)
        ]));
    }
    m["sha256"] = json!(hash(&trial.body));
    trial.manifest = serde_json::to_vec(&m).unwrap();
    trial.release = Receipt::read(&trial.manifest).unwrap();
    trial
}

/// An engine for the processor alone, the first one with a graphics renderer, and how many
/// bytes at the start of both are the same.
fn upgrade_pair(legacy: bool) -> (Trial, Trial, usize) {
    let old = Trial::new();
    let shared = old.body.len();
    let webkit = "libWPEWebKit-2.0.so.1";
    let mut libraries = vec![(webkit, b"cpu".as_slice())];
    libraries.extend(RETIRED.map(|name| (name, name.as_bytes())));
    (
        with_libraries(old, (!legacy).then_some(2), &libraries),
        with_libraries(graphics_trial(), Some(3), &[(webkit, b"neon")]),
        shared,
    )
}

/// An engine with films, with these texts in WebKit and in the part that sends the pictures.
fn films_trial(webkit: &[u8], pictures: &[u8]) -> Trial {
    let sink = FILMS
        .strip_prefix(LIBRARIES)
        .unwrap()
        .trim_start_matches('/');
    let films: [(&str, &[u8]); 3] = [
        ("libWPEWebKit-2.0.so.1", webkit),
        ("libavcodec.so.63", b"sound"),
        (sink, pictures),
    ];
    with_libraries(graphics_trial(), Some(3), &films)
}

/// An engine without films, one with them, and how many bytes at the start of both are the same.
fn films_pair() -> (Trial, Trial, usize) {
    let old = graphics_trial();
    let shared = old.body.len();
    (
        with_libraries(old, Some(3), &[("libWPEWebKit-2.0.so.1", b"silent")]),
        films_trial(b"with films", b"pictures"),
        shared,
    )
}

#[test]
fn a_fixed_engine_can_only_be_the_destination_of_a_direct_return() {
    let fixed = films_trial(b"first", b"original");
    let previous = films_trial(b"second", b"new");
    let current = films_trial(b"third", b"latest");
    let f = fixed.release.sha256.as_str();
    let p = previous.release.sha256.as_str();
    let c = current.release.sha256.as_str();
    let match_pair = |from, to| {
        crate::other_engine(
            &current.release,
            from,
            to,
            &previous.manifest,
            &fixed.manifest,
        )
    };
    assert_eq!(match_pair(p, c).unwrap().sha256, p);
    assert_eq!(match_pair(c, p).unwrap().sha256, p);
    assert_eq!(match_pair(c, f).unwrap().sha256, f);
    for (from, to) in [(f, c), (p, f), (f, p), (c, c), (c, "unknown")] {
        assert!(match_pair(from, to).is_err());
    }
    assert!(crate::other_engine(&current.release, c, f, &[], &fixed.manifest).is_ok());
    assert!(crate::other_engine(&current.release, c, f, &[], &[]).is_err());
}

fn remembered_app() -> Vec<u8> {
    let mut app = serde_json::to_vec(&json!({"format":1,"title":"Cinema","online":true,
        "id":"litefin","remember":"https://movies.example.test",
        "files":[["index.html",4,false,hash(b"demo")]]}))
    .unwrap();
    app.extend_from_slice(b"\ndemo");
    app
}

#[test]
fn legacy_undo_refuses_apps_requiring_saved_accounts_even_without_a_login() {
    let (old, new, shared) = upgrade_pair(true);
    let cpu = old.store();
    let gpu = Store::new(&old.dir, &new.release);
    cpu.install(old.body.as_slice()).unwrap();
    let basic = app("photos", true);
    cpu.add(basic.as_slice(), &hash(&basic)).unwrap();
    gpu.upgrade(&old.release, &new.body[shared..]).unwrap();
    cpu.upgrade(&new.release, &old.body[shared..]).unwrap();
    cpu.check().unwrap();
    gpu.upgrade(&old.release, &new.body[shared..]).unwrap();
    let saved = remembered_app();
    gpu.add(saved.as_slice(), &hash(&saved)).unwrap();
    let reject = || {
        let before = gpu.status().unwrap();
        assert!(cpu.upgrade_plan(&new.release).is_err());
        assert!(cpu.upgrade(&new.release, &old.body[shared..]).is_err());
        assert_eq!(gpu.status().unwrap(), before);
        assert!(!old.dir.join(".web-upgrade").exists());
        gpu.check().unwrap();
    };
    reject();
    gpu.toggle(Some("litefin"), false).unwrap();
    let login = old.dir.join(APPS).join(".off-litefin/login");
    fs::write(&login, b"test-account").unwrap();
    fs::set_permissions(&login, fs::Permissions::from_mode(0o600)).unwrap();
    reject();
    assert_eq!(fs::read(login).unwrap(), b"test-account");
}

#[test]
fn owner_upgrade_and_undo_leave_disabled_apps_and_accounts_in_place() {
    let (old, new, shared) = upgrade_pair(false);
    let cpu = old.store();
    let gpu = Store::new(&old.dir, &new.release);
    let _lock = cpu.lock().unwrap();
    cpu.install(old.body.as_slice()).unwrap();
    let app = remembered_app();
    cpu.add(app.as_slice(), &hash(&app)).unwrap();
    cpu.toggle(Some("litefin"), false).unwrap();
    cpu.toggle(None, false).unwrap();
    let login = old.dir.join(APPS).join(".off-litefin/login");
    fs::write(&login, b"test-account").unwrap();
    fs::set_permissions(&login, fs::Permissions::from_mode(0o600)).unwrap();
    let inode = login.metadata().unwrap().ino();
    let settings = old.dir.join("other-settings");
    fs::write(&settings, b"untouched").unwrap();
    let original = cpu.status().unwrap();
    let root = old.dir.join(web::HIDDEN);
    for (target, source, transfer) in [
        (&gpu, &old.release, &new.body[shared..]),
        (&cpu, &new.release, &old.body[shared..]),
    ] {
        let plan = target.upgrade_plan(source).unwrap();
        assert_eq!(plan["state"], "disabled");
        assert_eq!(plan["bytes"], transfer.len());
        // All four GPU files and the larger library grow forward. On
        // undo only the 18 older dependencies consume extra space.
        let growth = if target.release.viewer == 3 { 5 } else { 18 };
        let retry = (1 << 20) + growth * 4096;
        assert_eq!(plan["pending"], false);
        assert_eq!(plan["retry_reserve"], retry);
        assert_eq!(plan["required"], transfer.len() + (32 << 20) + retry);
        target.upgrade(source, transfer).unwrap();
        target.check().unwrap();
        assert!(source.check(&root).is_err());
        assert_eq!(target.status().unwrap()["apps"], original["apps"]);
        assert_eq!(target.state().unwrap(), "disabled");
        assert_eq!(login.metadata().unwrap().ino(), inode);
        assert_eq!(fs::read(&login).unwrap(), b"test-account");
        assert_eq!(fs::read(&settings).unwrap(), b"untouched");
        assert!(!old.dir.join(".web-upgrade").exists());
        assert_eq!(root.join("gpu").exists(), target.release.viewer == 3);
        for path in Upgrade::new(source, target.release).unwrap().removed {
            assert!(!root.join(path).exists());
        }
    }
}

#[test]
fn upgrade_rejects_incomplete_streams_mixed_sources_and_unapproved_removals() {
    let (old, new, shared) = upgrade_pair(true);
    let cpu = old.store();
    let gpu = Store::new(&old.dir, &new.release);
    cpu.install(old.body.as_slice()).unwrap();
    let root = old.dir.join(ENGINE);
    let delta = &new.body[shared..];
    let mut wrong = delta.to_vec();
    wrong[0] ^= 1;
    for bad in [
        &delta[..delta.len() - 1],
        &wrong,
        &[delta, b"extra"].concat(),
    ] {
        assert!(gpu.upgrade(&old.release, bad).is_err());
        cpu.check().unwrap();
        assert!(!old.dir.join(".web-upgrade").exists());
    }
    let mut other = Receipt::read(&old.manifest).unwrap();
    other.files.last_mut().unwrap().2 = true;
    assert!(Upgrade::new(&other, &new.release).is_err());
    other.files.last_mut().unwrap().2 = false;
    other.files.last_mut().unwrap().0 =
        "foreground/usr/lib/arm-linux-gnueabihf/libOther.so.1".into();
    assert!(Upgrade::new(&other, &new.release).is_err());
    let reject = || {
        assert!(gpu.upgrade_plan(&old.release).is_err());
        assert!(gpu.upgrade(&old.release, delta).is_err());
        assert_eq!(
            fs::read(root.join("installed")).unwrap(),
            old.release.sha256.as_bytes()
        );
    };
    let lib = root.join(&old.release.files.last().unwrap().0);
    fs::write(&lib, b"altered").unwrap();
    reject();
    fs::write(&lib, RETIRED.last().unwrap()).unwrap();
    let incoming = old.dir.join(".web-incoming");
    fs::create_dir(&incoming).unwrap();
    reject();
    fs::remove_dir(incoming).unwrap();
    let data = app("photos", true);
    cpu.add(data.as_slice(), &hash(&data)).unwrap();
    let asset = old.dir.join(APPS).join("photos/assets/index.html");
    fs::write(&asset, b"junk").unwrap();
    reject();
    fs::write(&asset, b"demo").unwrap();
    let extra = root.join("stale");
    fs::hard_link(&lib, &extra).unwrap();
    reject();
    fs::remove_file(&extra).unwrap();
    symlink(&old.dir, root.join("gpu")).unwrap();
    reject();
    fs::remove_file(root.join("gpu")).unwrap();
    let draft = old.dir.join(".web-upgrade");
    fs::create_dir(&draft).unwrap();
    symlink(&old.dir, draft.join("gpu")).unwrap();
    reject();
    assert!(draft.join("gpu").is_symlink());
    fs::remove_file(draft.join("gpu")).unwrap();
    fs::write(draft.join("other"), b"owner file").unwrap();
    reject();
    assert_eq!(fs::read(draft.join("other")).unwrap(), b"owner file");
    cpu.check().unwrap();
}

#[test]
fn interrupted_layout_change_requires_the_same_pair_and_can_finish_in_both_directions() {
    let (old, new, shared) = upgrade_pair(true);
    let cpu = old.store();
    let gpu = Store::new(&old.dir, &new.release);
    cpu.install(old.body.as_slice()).unwrap();
    let draft = old.dir.join(".web-upgrade");
    let root = old.dir.join(ENGINE);
    for (target, source, delta) in [
        (&gpu, &cpu, &new.body[shared..]),
        (&cpu, &gpu, &old.body[shared..]),
    ] {
        let change = Upgrade::new(source.release, target.release).unwrap();
        let start = target.upgrade_plan(source.release).unwrap();
        fs::create_dir(&draft).unwrap();
        change.prepare(&draft, delta).unwrap();
        fs::rename(draft.join("pending"), root.join("installed")).unwrap();
        assert!(!web::ready(&old.dir));
        let name = &target.release.files[change.writes[0]].0;
        fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        fs::rename(draft.join(name), root.join(name)).unwrap();
        fs::remove_file(root.join(change.removed[0])).unwrap();
        assert!(source.check().is_err());
        assert!(target.check().is_err());
        assert!(source.upgrade_plan(target.release).is_err());
        assert!(source.upgrade(target.release, delta).is_err());
        let saved = fs::read(root.join(name)).unwrap();
        fs::write(root.join(name), b"bad").unwrap();
        assert!(target.upgrade(source.release, delta).is_err());
        fs::write(root.join(name), saved).unwrap();
        let plan = target.upgrade_plan(source.release).unwrap();
        assert_eq!(plan["complete"], false);
        assert_eq!(plan["pending"], true);
        assert_eq!(plan["retry_reserve"], 0);
        assert_eq!(plan["bytes"], delta.len());
        assert_eq!(plan["required"], delta.len() + (32 << 20));
        let initial = start["required"].as_u64().unwrap();
        let replay = plan["required"].as_u64().unwrap();
        // No credit from smaller replacements or obsolete paths. Every
        // new file in this fixture fits in a single filesystem block.
        let additions = if target.release.viewer == 3 { 4 } else { 18 };
        assert!(initial >= replay + (1 << 20) + additions * 4096);
        target.upgrade(source.release, delta).unwrap();
        target.check().unwrap();
        assert!(web::ready(&old.dir));
        // The last rename committed, but cleanup or the SSH reply was lost.
        fs::create_dir(&draft).unwrap();
        let plan = target.upgrade_plan(source.release).unwrap();
        assert_eq!(plan["complete"], true);
        assert_eq!(plan["pending"], false);
        assert_eq!(plan["retry_reserve"], 0);
        assert_eq!(plan["required"], 0);
        target.upgrade(source.release, b"".as_slice()).unwrap();
        assert!(!draft.exists());
        target.check().unwrap();
    }
}

#[test]
fn films_come_with_their_libraries_and_go_without_a_trace() {
    let (old, new, shared) = films_pair();
    let silent = old.store();
    let films = Store::new(&old.dir, &new.release);
    silent.install(old.body.as_slice()).unwrap();
    let app = remembered_app();
    silent.add(app.as_slice(), &hash(&app)).unwrap();
    let login = old.dir.join(APPS).join("litefin/login");
    fs::write(&login, b"test-account").unwrap();
    fs::set_permissions(&login, fs::Permissions::from_mode(0o600)).unwrap();
    let root = old.dir.join(ENGINE);
    let sink = root.join(FILMS);

    films.upgrade(&old.release, &new.body[shared..]).unwrap();
    films.check().unwrap();
    assert!(silent.check().is_err());
    assert_eq!(fs::read(&sink).unwrap(), b"pictures");

    let back = Upgrade::new(&new.release, &old.release).unwrap();
    assert_eq!(back.removed.len(), 2);
    assert_eq!(back.folders, [format!("{LIBRARIES}/gstreamer-1.0/")]);
    silent.upgrade(&new.release, &old.body[shared..]).unwrap();
    silent.check().unwrap();
    assert!(!sink.parent().unwrap().exists());
    assert!(root.join("gpu/renderer").exists());
    assert_eq!(fs::read(&login).unwrap(), b"test-account");
}

#[test]
fn an_engine_with_films_can_be_repaired_and_go_back() {
    let old = films_trial(b"with films", b"pictures");
    let new = films_trial(b"repaired", b"new pictures");
    let (first, second) = (old.store(), Store::new(&old.dir, &new.release));
    first.install(old.body.as_slice()).unwrap();
    let there = Upgrade::new(&old.release, &new.release).unwrap();
    assert_eq!((there.writes.len(), there.removed.len()), (2, 0));
    assert!(there.folders.is_empty());

    // The library for sound stays as it is, so nobody sends it.
    second
        .upgrade(&old.release, b"repairednew pictures".as_slice())
        .unwrap();
    second.check().unwrap();
    assert!(first.check().is_err());
    let sink = old.dir.join(ENGINE).join(FILMS);
    assert_eq!(fs::read(&sink).unwrap(), b"new pictures");
    first
        .upgrade(&new.release, b"with filmspictures".as_slice())
        .unwrap();
    first.check().unwrap();
    assert_eq!(fs::read(&sink).unwrap(), b"pictures");
}

#[test]
fn films_can_still_go_after_an_interruption_between_file_and_folder() {
    let (old, new, shared) = films_pair();
    let silent = old.store();
    let films = Store::new(&old.dir, &new.release);
    films.install(new.body.as_slice()).unwrap();
    let root = old.dir.join(ENGINE);
    let draft = old.dir.join(".web-upgrade");
    let back = Upgrade::new(&new.release, &old.release).unwrap();
    fs::create_dir(&draft).unwrap();
    back.prepare(&draft, &old.body[shared..]).unwrap();
    fs::rename(draft.join("pending"), root.join("installed")).unwrap();
    for name in &back.removed {
        fs::remove_file(root.join(name)).unwrap();
    }
    assert!(!web::ready(&old.dir));
    assert!(films.check().is_err() && silent.check().is_err());
    let plan = silent.upgrade_plan(&new.release).unwrap();
    assert_eq!(plan["pending"], true);
    silent.upgrade(&new.release, &old.body[shared..]).unwrap();
    silent.check().unwrap();
    assert!(!root.join(FILMS).parent().unwrap().exists());
}

#[test]
fn an_engine_with_films_differs_from_the_other_one_by_libraries_only() {
    let (old, new, _) = films_pair();
    let changed = |change: &dyn Fn(&mut Receipt)| {
        let mut other = Receipt::read(&new.manifest).unwrap();
        change(&mut other);
        other
    };
    let fits = |other: &Receipt| {
        let there = Upgrade::new(&old.release, other).is_ok();
        assert_eq!(there, Upgrade::new(other, &old.release).is_ok());
        there
    };
    assert!(fits(&changed(&|_| ())));
    let last = new.release.files.len() - 1;
    // Another program, a library that is a program, a missing file, and no films at all.
    assert!(!fits(&changed(
        &|r| r.files[last - 1].0 = "foreground/other".into()
    )));
    assert!(!fits(&changed(&|r| r.files[last - 1].2 = true)));
    assert!(!fits(&changed(&|r| _ = r.files.remove(0))));
    assert!(!fits(&changed(&|r| r.files.truncate(last))));
    // One engine is no such pair with itself.
    assert!(Upgrade::new(&new.release, &new.release).is_err());
    assert!(Upgrade::new(&old.release, &old.release).is_err());
}
