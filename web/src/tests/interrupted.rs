// SPDX-License-Identifier: GPL-2.0-or-later
//! The install, the update and the removal of a Web app end after every single step.
//!
//! `cut_after` ends the real work of `Store` in a child after each call that changes a file, as a lost
//! SSH connection or a crash does. Each time the tests look with the eyes of the base (`web::apps`) and
//! of `verify`, and then do what an owner does next: the same command again, or the removal. Another
//! app with a saved login is there all the time, and nothing of it may change. One more test leaves
//! too little room.
//!
//! Each test runs again in a process of its own, where its files are in memory. The child of
//! `cut_after` would keep the locks that other tests of the same process hold.
//!
//! This proves the order of the steps. What the kernel has not yet written when the power goes is not
//! in it.
use super::{Trial, app};
use crate::app_update::tests::package;
use crate::package::{App, hash};
use crate::store::Store;
use cut::cut_after;
use lumo_line::web::{self, APPS};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Result;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../start/tests/support/cut.rs"]
mod cut;

const ID: &str = "litefin";
const OTHER: &str = "immich-lite";

const WORLD: &str = "LUMO_TEST_WORLD";
const STEPS: &str = r#"umask 022; mount -t tmpfs world "$TMPDIR"; exec "$@""#;

/// Whether this is the process for this test. Otherwise the test has run there by now.
fn is_alone(test: &str) -> bool {
    if std::env::var_os(WORLD).is_some() {
        return true;
    }
    let around = std::env::temp_dir().join(format!("{test}-{}", std::process::id()));
    fs::create_dir(&around).unwrap();
    let done = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount"])
        .args(["sh", "-euc", STEPS, "world"])
        .arg(std::env::current_exe().unwrap())
        .arg(format!("tests::interrupted::{test}"))
        .args(["--exact", "--nocapture"])
        .envs([(WORLD, "yes".as_ref()), ("TMPDIR", around.as_os_str())])
        .output()
        .unwrap();
    fs::remove_dir(&around).unwrap();
    let text = [done.stdout, done.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    assert!(done.status.success() && text.contains("1 passed"), "{text}");
    false
}

/// All files and folders below this one, with their rights and what is in them.
type Tree = BTreeMap<PathBuf, (u32, Vec<u8>)>;

fn tree(dir: &Path) -> Tree {
    let mut all = Tree::new();
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            let bytes = if meta.is_dir() {
                folders.push(path.clone());
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            all.insert(path, (meta.permissions().mode(), bytes));
        }
    }
    all
}

fn sign_in(s: &Store<'_>, id: &str) {
    let file = s.root.join(APPS).join(id).join("login");
    fs::write(&file, br#"{"token":"disposable-value"}"#).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o600)).unwrap();
}

/// A command of the controller, with the lock that it holds.
fn command(s: &Store<'_>, act: impl FnOnce(&Store<'_>) -> Result<()>) -> Result<()> {
    let _lock = s.lock()?;
    act(s)
}

fn add(s: &Store<'_>, app: &[u8]) -> Result<()> {
    command(s, |s| s.add(app, &hash(app)))
}

fn update(s: &Store<'_>, from: &[u8], to: &[u8]) -> Result<()> {
    command(s, |s| s.update_app(ID, &hash(from), &hash(to), to))
}

fn remove(s: &Store<'_>) -> Result<()> {
    command(s, |s| s.remove(Some(ID)))
}

/// What the base offers of the app: nothing, or the fingerprint of one that is whole.
fn offered(s: &Store<'_>) -> Option<String> {
    let app = web::apps(s.root)
        .unwrap()
        .into_iter()
        .find(|a| a.id == ID)?;
    let name = if app.enabled { ID } else { ".off-litefin" };
    let dir = s.root.join(APPS).join(name);
    App::check(&dir, ID).unwrap();
    Some(fs::read_to_string(dir.join("digest")).unwrap())
}

/// The folders of the apps, with those of work that has not ended.
fn names(s: &Store<'_>) -> Vec<String> {
    let Ok(all) = fs::read_dir(s.root.join(APPS)) else {
        return Vec::new();
    };
    let mut names: Vec<_> = all
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Run this with an engine alone, and with another app that somebody has signed in to.
fn beside(others: usize, test: impl FnOnce(&Store<'_>)) {
    let t = Trial::new();
    let s = t.store();
    s.install(t.body.as_slice()).unwrap();
    let dir = s.root.join(APPS).join(OTHER);
    if others > 0 {
        let other = package(OTHER, true, b"css");
        add(&s, &other).unwrap();
        sign_in(&s, OTHER);
    }
    let before = (others > 0).then(|| tree(&dir));
    test(&s);
    s.check().unwrap();
    assert_eq!((others > 0).then(|| tree(&dir)), before);
}

#[test]
fn an_install_can_end_after_every_step() {
    if !is_alone("an_install_can_end_after_every_step") {
        return;
    }
    for others in [0, 1] {
        beside(others, |s| {
            let app = app(ID, true);
            let (mut steps, mut seen) = (0, [0; 2]);
            while !cut_after(steps, || add(s, &app)) {
                let is_there = offered(s).inspect(|it| assert_eq!(*it, hash(&app)));
                seen[usize::from(is_there.is_some())] += 1;
                assert_eq!(add(s, &app).is_err(), is_there.is_some(), "after {steps}");
                assert_eq!(offered(s), Some(hash(&app)), "after {steps}");
                assert_eq!(names(s).len(), others + 1, "after {steps}");
                s.check().unwrap();
                remove(s).unwrap();
                steps += 1;
            }
            assert!(steps > 20 && seen[0] > 20 && seen[1] > 0, "{seen:?}");
        });
    }
}

#[test]
fn an_update_can_end_after_every_step() {
    if !is_alone("an_update_can_end_after_every_step") {
        return;
    }
    for enabled in [true, false] {
        beside(1, |s| {
            let (old, new) = (package(ID, false, b"css"), package(ID, true, b"css"));
            add(s, &old).unwrap();
            if !enabled {
                s.toggle(Some(ID), false).unwrap();
            }
            let (mut steps, mut seen) = (0, [0; 3]);
            while !cut_after(steps, || update(s, &old, &new)) {
                // Linux 3.10 cannot exchange two folders. Between its two renames there is none.
                let which = match offered(s) {
                    Some(it) if it == hash(&old) => 0,
                    None => 1,
                    Some(it) => {
                        assert_eq!(it, hash(&new), "after {steps}");
                        2
                    }
                };
                seen[which] += 1;
                update(s, &old, &new).unwrap();
                assert_eq!(offered(s), Some(hash(&new)), "after {steps}");
                assert_eq!(names(s).len(), 2, "after {steps}");
                s.check().unwrap();
                update(s, &new, &old).unwrap();
                assert_eq!(offered(s), Some(hash(&old)), "after {steps}");
                steps += 1;
            }
            assert!(seen[0] > 20 && seen[2] > 5, "{seen:?}");
            assert!((1..=2).contains(&seen[1]), "the gap: {seen:?}");
        });
    }
}

#[test]
fn an_app_can_be_removed_after_every_step_of_its_update() {
    if !is_alone("an_app_can_be_removed_after_every_step_of_its_update") {
        return;
    }
    beside(1, |s| {
        let (old, new) = (package(ID, false, b"css"), package(ID, true, b"css"));
        add(s, &old).unwrap();
        let (mut steps, mut seen) = (0, BTreeSet::new());
        while !cut_after(steps, || update(s, &old, &new)) {
            // For each set of folders that the update leaves, the removal ends too early as well.
            let mut more = 0;
            while seen.insert(names(s)) || more > 0 {
                if cut_after(more, || remove(s)) {
                    add(s, &old).unwrap();
                    break;
                }
                offered(s);
                let left = names(s).len() > 1;
                assert_eq!(remove(s).is_ok(), left, "after {steps} and {more}");
                assert_eq!(names(s), [OTHER], "after {steps} and {more}");
                s.check().unwrap();
                add(s, &old).unwrap();
                assert!(!cut_after(steps, || update(s, &old, &new)));
                more += 1;
            }
            remove(s).unwrap();
            assert_eq!(names(s), [OTHER], "after {steps}");
            s.check().unwrap();
            add(s, &old).unwrap();
            steps += 1;
        }
        // The new one beside the app, both beside its place, and the old one beside the new one.
        assert!(steps > 20 && seen.len() == 4, "{steps}: {seen:?}");
    });
}

#[test]
fn a_removal_can_end_after_every_step() {
    if !is_alone("a_removal_can_end_after_every_step") {
        return;
    }
    for others in [0, 1] {
        beside(others, |s| {
            let app = package(ID, true, b"css");
            let dir = s.root.join(APPS).join(ID);
            let (mut steps, mut seen) = (0, [0; 2]);
            loop {
                add(s, &app).unwrap();
                sign_in(s, ID);
                let before = tree(&dir);
                if cut_after(steps, || remove(s)) {
                    break;
                }
                let is_there = offered(s).is_some();
                if is_there {
                    assert_eq!(tree(&dir), before, "after {steps}");
                }
                seen[usize::from(is_there)] += 1;
                // It is an error only if the first one did all of it.
                let left = names(s).len() - others;
                assert_eq!(remove(s).is_ok(), left > 0, "after {steps}");
                assert_eq!(
                    (offered(s), names(s).len()),
                    (None, others),
                    "after {steps}"
                );
                s.check().unwrap();
                steps += 1;
            }
            assert_eq!((offered(s), names(s).len()), (None, others));
            assert!(seen[0] > 10 && seen[1] > 0, "{seen:?}");
        });
    }
}

/// Make the file system of this test so large.
fn limit(size: &str) {
    let limit = format!("remount,size={size}");
    let mut mount = Command::new("mount");
    mount.args(["--options-source", "disable", "-o", &limit]);
    mount.arg(std::env::temp_dir());
    assert!(mount.status().unwrap().success());
}

/// Do this with more and more room until it works. The answer is how many MiB that took.
fn needs_room(s: &Store<'_>, act: impl Fn() -> Result<()>) -> u32 {
    let before = tree(s.root);
    let mut size = 1;
    limit("1m");
    while act().is_err() {
        assert!(tree(s.root) == before, "it left something in {size} MiB");
        size += 1;
        limit(&format!("{size}m"));
    }
    limit("50%");
    size
}

#[test]
fn too_little_room_changes_nothing() {
    if !is_alone("too_little_room_changes_nothing") {
        return;
    }
    for others in [0, 1] {
        beside(others, |s| {
            let (old, new) = (package(ID, false, b"css"), package(ID, true, b"css"));
            assert!(needs_room(s, || add(s, &old)) > 32);
            assert!(needs_room(s, || update(s, &old, &new)) > 32);
            assert_eq!(offered(s), Some(hash(&new)));
        });
    }
}
