// SPDX-License-Identifier: GPL-2.0-or-later
//! Owner-approved changes between two variants of a pinned TV trial. One may save the
//! sign-in and the other not, or both save it for the same server.
//! A retry uses the same ID, two fingerprints and original input stream.
//! Keep both renames on one filesystem. Linux 3.10 cannot exchange two
//! populated directories in one operation. In the gap neither can launch.
use crate::package::{App, MAX_APP, MAX_HEADER, digest, hash, paths, read_small, require, walk};
use crate::store::{Store, check_folder, check_space, sync, sync_tree};
use lumo_line::web::{APPS, LIMIT, valid_id};
use std::collections::BTreeSet;
use std::fs::{self, DirBuilder};
use std::io::{BufRead, Cursor, Error, ErrorKind, Read, Result};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

// The two hidden siblings bind a retry to the precise transition, including
// the enabled state. The app scanner ignores both. No common staging area
// is repurposed or swept by this operation.
struct Transfer {
    live: PathBuf,
    incoming: PathBuf,
    retired: PathBuf,
}

fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// What an update of this app has left that did not come to its end, for the removal of the app.
pub(crate) fn unfinished(apps: &Path, id: &str) -> Result<Vec<PathBuf>> {
    let mut parts = Vec::new();
    for entry in fs::read_dir(apps)? {
        let entry = entry?;
        let name = entry.file_name();
        let mark = name.to_str().and_then(|n| n.strip_prefix(".web-update-"));
        let rest = mark
            .map(|mark| mark.strip_prefix(".off-").unwrap_or(mark))
            .and_then(|mark| mark.strip_prefix(id)?.strip_prefix('-'));
        // Another ID can begin with this one.
        if let Some([old, new, "new" | "old"]) = rest
            .map(|rest| rest.split('-').collect::<Vec<_>>())
            .as_deref()
            && digest(old)
            && digest(new)
        {
            parts.push(entry.path());
        }
    }
    Ok(parts)
}

fn private(path: &Path) -> Result<()> {
    check_folder(path)?;
    let m = path.symlink_metadata()?;
    require(
        m.mode() & 0o7777 == 0o700 && m.dev() == path.parent().unwrap().metadata()?.dev(),
        "expected private app directory",
    )
}

fn installed(dir: &Path, id: &str, sha: &str) -> Result<App> {
    private(dir)?;
    // Refuse even a pending write or a dangling link. Never read a session.
    require(
        !present(&dir.join("login"))? && !present(&dir.join(".login-new"))?,
        "leave apps with saved sign-in data unchanged",
    )?;
    require(
        read_small(&dir.join("digest"))? == sha.as_bytes(),
        "unexpected app fingerprint",
    )?;
    let app = App::check(dir, id)?;
    require(
        app.online
            && dir.join("online").symlink_metadata()?.len() == 0
            && matches!(
                (id, app.title.as_str()),
                ("litefin", "Litefin") | ("immich-lite", "Immich Lite")
            ),
        "unexpected online trial",
    )?;
    Ok(app)
}

// Litefin 2.12.0, js/details.js followed by js/player.js. Both
// request paths must agree on which video the server can send.
// These public module hashes exclude the owner-specific index page.
const PUBLISHED: [&str; 2] = [
    "b71ebff07b60b4a5699e9bed8ef75f10383ba7b34cf6b136e9f6925f07e4d85b",
    "dcac11f563aa2b0ae3253c1e7b4613685b49a66a2d0cda8888eabd0aa5e2de82",
];
const PLAYBACK: [&str; 2] = [
    "ce0f68d924a46f5e1ba9b4fd1f0f94b50e97835d4133053bf4f9d54e0e085740",
    "1db9c11b778dd9d8406281a606ce40fab9523aea84738c38d90215be95ae2338",
];

fn playback_modules(app: &App) -> Option<[&str; 2]> {
    let digest = |name| {
        app.files
            .iter()
            .find(|f| f.0 == name && !f.2)
            .map(|f| f.3.as_str())
    };
    Some([digest("js/details.js")?, digest("js/player.js")?])
}

// The layout and sign-in adapters in trials.py only edit existing files.
// Approval of the exact package (including the server preset) stays with
// the owner. The same rules apply when restoring the earlier variant.
fn compatible(from: &App, to: &App) -> Result<()> {
    let playback = matches!(
        (playback_modules(from), playback_modules(to)),
        (Some(PUBLISHED), Some(PLAYBACK)) | (Some(PLAYBACK), Some(PUBLISHED))
    );
    let allowed = |name: &str| {
        name == "index.html"
            || from.id == "litefin"
                && (matches!(
                    name,
                    "js/main-d91a9049.js" | "js/main-84781932.js" | "js/main-e96e9bea.js"
                ) || playback && matches!(name, "js/details.js" | "js/player.js"))
    };
    let same_server = match (&from.remember, &to.remember) {
        (Some(before), Some(after)) => before == after,
        _ => true,
    };
    require(
        from.id == to.id
            && from.title == to.title
            && from.online
            && to.online
            && same_server
            && from.opens == to.opens
            && from.files.len() == to.files.len()
            && from
                .files
                .iter()
                .zip(&to.files)
                .all(|(a, b)| a.0 == b.0 && (a == b || allowed(&a.0)))
            && from
                .files
                .iter()
                .zip(&to.files)
                .any(|(a, b)| a.0 == "index.html" && a.3 != b.3),
        "expected matching trial variants",
    )
}

// An interrupted receive or retirement can leave only a subset of this
// exact app's known files. Check the entire tree before removing anything.
fn complete(dir: &Path, known: &App, sha: &str) -> Result<bool> {
    private(dir)?;
    let mut names = paths(known.files.iter())
        .into_iter()
        .map(|name| format!("assets/{name}"))
        .collect::<BTreeSet<_>>();
    names.extend(["assets/", "receipt", "digest", "title", "online"].map(String::from));
    walk(dir, dir, &mut names)?;
    for (name, expected) in [("digest", sha), ("title", &known.title)] {
        if !names.contains(name) {
            require(
                expected
                    .as_bytes()
                    .starts_with(&read_small(&dir.join(name))?),
                "unexpected update draft",
            )?;
        }
    }
    if !names.contains("online") {
        let marker = dir.join("online").symlink_metadata()?;
        require(
            marker.len() == 0 && matches!(marker.mode() & 0o7777, 0o600 | 0o644),
            "unexpected online marker",
        )?;
        // The last file is created privately before new_file sets its final mode.
        if marker.mode() & 0o7777 == 0o600 {
            return Ok(false);
        }
    }
    if names.is_empty() {
        compatible(known, &installed(dir, &known.id, sha)?)?;
    }
    Ok(names.is_empty())
}

fn confirm(input: impl BufRead, sha: &str) -> Result<()> {
    let mut bytes = Vec::new();
    let limit = MAX_APP + MAX_HEADER as u64 + 1;
    input.take(limit + 1).read_to_end(&mut bytes)?;
    require(
        bytes.len() as u64 <= limit && hash(&bytes) == sha,
        "unexpected retry package",
    )
}

impl Transfer {
    fn locate(apps: &Path, id: &str, old: &str, new: &str) -> Result<Self> {
        check_folder(apps)?;
        let mut found = None;
        for name in [id.to_owned(), format!(".off-{id}")] {
            let mark = format!(".web-update-{name}-{old}-{new}");
            let t = Self {
                live: apps.join(name),
                incoming: apps.join(format!("{mark}-new")),
                retired: apps.join(format!("{mark}-old")),
            };
            if present(&t.live)? || present(&t.incoming)? || present(&t.retired)? {
                require(found.is_none(), "conflicting app states")?;
                found = Some(t);
            }
        }
        let t = found.ok_or(Error::other("app not installed"))?;
        let mut seen = BTreeSet::from([id.to_string()]);
        for entry in fs::read_dir(apps)? {
            let entry = entry?;
            if entry.path() == t.incoming || entry.path() == t.retired || entry.path() == t.live {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_str().ok_or(Error::other("invalid app folder"))?;
            let other = name.strip_prefix(".off-").unwrap_or(name);
            require(
                valid_id(other) && seen.insert(other.to_owned()) && seen.len() <= LIMIT,
                "unexpected app inventory or pending update",
            )?;
            check_folder(&entry.path())?;
        }
        Ok(t)
    }

    fn stage(&self, apps: &Path, source: &App, new: &str, mut input: impl BufRead) -> Result<()> {
        let pending = present(&self.incoming)?;
        if pending && complete(&self.incoming, source, new)? {
            confirm(input, new)?;
            sync_tree(&self.incoming)?;
            return sync(apps);
        }
        require(present(&self.live)?, "missing staged app")?;
        // Restrict the file inventory before the receiver can create even
        // the first asset. Replay the original header for whole-stream verification.
        let mut header = Vec::new();
        input
            .by_ref()
            .take(MAX_HEADER as u64 + 2)
            .read_until(b'\n', &mut header)?;
        let json = header
            .strip_suffix(b"\n")
            .ok_or(Error::other("missing app header"))?;
        require(json.len() <= MAX_HEADER, "app header too large")?;
        let target = App::read(json)?;
        compatible(source, &target)?;
        if pending {
            fs::remove_dir_all(&self.incoming)?;
            sync(apps)?;
        }
        let bytes = target.files.iter().map(|file| file.1).sum::<u64>() + header.len() as u64;
        let blocks = paths(target.files.iter()).len() as u64 + 6;
        check_space(apps, bytes + blocks * 4096)?;
        DirBuilder::new().mode(0o700).create(&self.incoming)?;
        let result = (|| {
            App::receive(&self.incoming, Cursor::new(header).chain(input), new)?;
            sync_tree(&self.incoming)?;
            sync(apps)
        })();
        if result.is_err() {
            // This invocation created this precise private tree.
            fs::remove_dir_all(&self.incoming)?;
            sync(apps)?;
        }
        result
    }
}

impl Store<'_> {
    /// Caller holds the same exclusive Store::lock as add, remove and forget.
    pub(crate) fn update_app(
        &self,
        id: &str,
        old: &str,
        new: &str,
        input: impl BufRead,
    ) -> Result<()> {
        require(
            matches!(id, "litefin" | "immich-lite") && digest(old) && digest(new) && old != new,
            "expected reviewed app and two distinct fingerprints",
        )?;
        require(
            self.release.viewer >= 2 && matches!(self.state()?, "enabled" | "disabled"),
            "upgrade the Web Engine before changing app variants",
        )?;
        let apps = self.root.join(APPS);
        let t = Transfer::locate(&apps, id, old, new)?;
        let (live, incoming, retired) = (
            present(&t.live)?,
            present(&t.incoming)?,
            present(&t.retired)?,
        );
        if live {
            private(&t.live)?;
            if read_small(&t.live.join("digest"))? == new.as_bytes() {
                // A lost response after publication is safe to repeat.
                require(!incoming, "unexpected second app draft")?;
                let active = installed(&t.live, id, new)?;
                confirm(input, new)?;
                if retired {
                    complete(&t.retired, &active, old)?;
                    sync(&apps)?;
                    fs::remove_dir_all(&t.retired)?;
                }
                return sync(&apps);
            }
            require(!retired, "unexpected retired app")?;
        } else {
            require(incoming && retired, "incomplete app update")?;
        }
        let source = installed(if live { &t.live } else { &t.retired }, id, old)?;
        t.stage(&apps, &source, new, input)?;
        if live {
            fs::rename(&t.live, &t.retired)?;
            sync(&apps)?;
        }
        fs::rename(&t.incoming, &t.live)?;
        sync(&apps)?;
        fs::remove_dir_all(&t.retired)?;
        sync(&apps)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        package::{Receipt, VERSION},
        tests::Trial,
    };
    use serde_json::json;
    use std::os::unix::fs::{PermissionsExt, symlink};

    // These tiny local packages contain only fixture bytes. No publisher
    // assets, real origin, login or browser are needed for a transfer.
    pub(crate) fn package(id: &str, remember: bool, fixed: &[u8]) -> Vec<u8> {
        if remember {
            variant(id, Some("https://fixture.invalid"), b"adapted", fixed)
        } else {
            variant(id, None, b"original", fixed)
        }
    }

    fn variant(id: &str, server: Option<&str>, content: &[u8], fixed: &[u8]) -> Vec<u8> {
        let title = if id == "litefin" {
            "Litefin"
        } else {
            "Immich Lite"
        };
        let mut files = vec![("css/app.css", fixed), ("index.html", content)];
        if id == "litefin" {
            for name in [
                "js/main-84781932.js",
                "js/main-d91a9049.js",
                "js/main-e96e9bea.js",
            ] {
                files.push((name, content));
            }
        }
        let entries: Vec<_> = files
            .iter()
            .map(|(name, b)| json!([name, b.len(), false, hash(b)]))
            .collect();
        let mut app = json!({"format":1, "id":id, "online":true, "title":title, "files":entries});
        if let Some(server) = server {
            app["remember"] = json!(server);
        }
        let mut packet = serde_json::to_vec(&app).unwrap();
        packet.push(b'\n');
        for (_, data) in files {
            packet.extend_from_slice(data);
        }
        packet
    }

    fn fixture(id: &str, disabled: bool, test: impl FnOnce(&Store<'_>, &Transfer, &[u8], &[u8])) {
        let tmp = Trial::new();
        let runtime = Receipt {
            format: 1,
            engine: VERSION.into(),
            viewer: 2,
            sha256: hash(b"x"),
            files: vec![("launch".into(), 1, true, hash(b"x"))],
        };
        let s = Store::new(&tmp.dir, &runtime);
        let _lock = s.lock().unwrap();
        s.install(b"x".as_slice()).unwrap();
        let old = package(id, false, b"css");
        let new = package(id, true, b"css");
        s.add(old.as_slice(), &hash(&old)).unwrap();
        if disabled {
            s.toggle(Some(id), false).unwrap();
            s.toggle(None, false).unwrap();
        }
        let t = Transfer::locate(&tmp.dir.join(APPS), id, &hash(&old), &hash(&new)).unwrap();
        test(&s, &t, &old, &new);
    }

    #[test]
    fn only_the_complete_litefin_playback_pair_can_change() {
        fn app(index: &[u8], modules: [&str; 2]) -> App {
            App {
                format: 1,
                id: "litefin".into(),
                title: "Litefin".into(),
                online: true,
                remember: Some("https://fixture.invalid".into()),
                opens: None,
                publisher: None,
                version: None,
                experimental: false,
                license: None,
                source: None,
                files: vec![
                    ("index.html".into(), index.len() as u64, false, hash(index)),
                    ("js/details.js".into(), 1, false, modules[0].into()),
                    ("js/player.js".into(), 1, false, modules[1].into()),
                ],
            }
        }
        let original = app(b"before", PUBLISHED);
        let adapted = app(b"after", PLAYBACK);
        compatible(&original, &adapted).unwrap();
        compatible(&adapted, &original).unwrap();
        assert!(compatible(&original, &app(b"before", PLAYBACK)).is_err());
        for i in 0..2 {
            let mut mixed = PLAYBACK;
            mixed[i] = PUBLISHED[i];
            let partial = app(b"after", mixed);
            assert!(compatible(&original, &partial).is_err());
            assert!(compatible(&partial, &original).is_err());
            let mut wrong = app(b"after", PLAYBACK);
            wrong.files[i + 1].3 = hash(b"other");
            assert!(compatible(&original, &wrong).is_err());
        }
        let mut other = app(b"after", PLAYBACK);
        other.remember = Some("https://other.invalid".into());
        assert!(compatible(&original, &other).is_err());
        let mut other = app(b"before", PUBLISHED);
        let mut target = app(b"after", PLAYBACK);
        for edition in [&mut other, &mut target] {
            edition.id = "immich-lite".into();
            edition.title = "Immich Lite".into();
        }
        assert!(compatible(&other, &target).is_err());
    }

    #[test]
    fn both_variants_preserve_enablement_and_repeat_without_replacement() {
        for id in ["litefin", "immich-lite"] {
            for disabled in [false, true] {
                fixture(id, disabled, |s, t, old, new| {
                    for (source, target) in [(old, new), (new, old)] {
                        let apply = || s.update_app(id, &hash(source), &hash(target), target);
                        apply().unwrap();
                        let inode = t.live.metadata().unwrap().ino();
                        apply().unwrap();
                        assert_eq!(t.live.metadata().unwrap().ino(), inode);
                        installed(&t.live, id, &hash(target)).unwrap();
                        assert_eq!(s.state().unwrap() == "disabled", disabled);
                        assert_eq!(fs::read_dir(s.root.join(APPS)).unwrap().count(), 1);
                        s.check().unwrap();
                    }
                });
            }
        }
    }

    #[test]
    fn another_page_for_the_same_server_comes_and_goes_but_not_one_for_another_server() {
        fixture("litefin", false, |s, t, old, new| {
            let update = |a: &[u8], b: &[u8]| s.update_app("litefin", &hash(a), &hash(b), b);
            update(old, new).unwrap();
            let next = variant("litefin", Some("https://fixture.invalid"), b"newer", b"css");
            update(new, &next).unwrap();
            installed(&t.live, "litefin", &hash(&next)).unwrap();
            update(&next, new).unwrap();
            let other = variant("litefin", Some("https://other.invalid"), b"newer", b"css");
            assert!(update(new, &other).is_err());
            installed(&t.live, "litefin", &hash(new)).unwrap();
            s.check().unwrap();
        });
    }

    #[test]
    fn exact_retry_finishes_interrupted_receive_switch_and_removal() {
        for phase in [
            "receiving",
            "chmod",
            "staged",
            "gap",
            "published",
            "removing",
        ] {
            fixture("litefin", phase == "gap", |s, t, old, new| {
                let apps = s.root.join(APPS);
                let app = installed(&t.live, "litefin", &hash(old)).unwrap();
                t.stage(&apps, &app, &hash(new), new).unwrap();
                if phase == "receiving" {
                    fs::remove_file(t.incoming.join("online")).unwrap();
                }
                if phase == "chmod" {
                    fs::set_permissions(
                        t.incoming.join("online"),
                        fs::Permissions::from_mode(0o600),
                    )
                    .unwrap();
                }
                if matches!(phase, "gap" | "published" | "removing") {
                    fs::rename(&t.live, &t.retired).unwrap();
                }
                if matches!(phase, "published" | "removing") {
                    fs::rename(&t.incoming, &t.live).unwrap();
                }
                if phase == "removing" {
                    fs::remove_file(t.retired.join("assets/index.html")).unwrap();
                }
                assert!(s.check().is_err());
                let apply = |packet: &[u8]| s.update_app("litefin", &hash(old), &hash(new), packet);
                assert!(apply(old).is_err());
                assert_eq!(t.live.exists(), phase != "gap");
                if !matches!(phase, "published" | "removing") {
                    installed(
                        if phase == "gap" { &t.retired } else { &t.live },
                        "litefin",
                        &hash(old),
                    )
                    .unwrap();
                }
                apply(new).unwrap();
                installed(&t.live, "litefin", &hash(new)).unwrap();
                assert_eq!(fs::read_dir(apps).unwrap().count(), 1);
                s.check().unwrap();
            });
        }
    }

    #[test]
    fn a_mismatched_viewer_or_modified_source_cannot_authorize_the_target() {
        fixture("litefin", false, |s, t, old, new| {
            let other = package("immich-lite", false, b"css");
            s.add(other.as_slice(), &hash(&other)).unwrap();
            let adjacent = s.root.join(APPS).join("immich-lite");
            let inode = adjacent.metadata().unwrap().ino();
            let apply =
                |store: &Store<'_>| store.update_app("litefin", &hash(old), &hash(new), new);
            let viewer0 = Receipt {
                format: 1,
                engine: VERSION.into(),
                viewer: 0,
                sha256: s.release.sha256.clone(),
                files: s.release.files.clone(),
            };
            assert!(apply(&Store::new(s.root, &viewer0)).is_err());
            let asset = t.live.join("assets/index.html");
            fs::write(&asset, b"modified").unwrap();
            assert!(apply(s).is_err());
            assert_eq!(fs::read(&asset).unwrap(), b"modified");
            fs::write(asset, b"original").unwrap();
            apply(s).unwrap();
            assert_eq!(adjacent.metadata().unwrap().ino(), inode);
            installed(&adjacent, "immich-lite", &hash(&other)).unwrap();
            s.check().unwrap();
        });
    }

    #[test]
    fn saved_or_pending_login_blocks_reversal_and_even_a_replay() {
        fixture("immich-lite", false, |s, t, old, new| {
            let update = |a: &[u8], b: &[u8]| s.update_app("immich-lite", &hash(a), &hash(b), b);
            update(old, new).unwrap();
            for key in ["login", ".login-new"] {
                let file = t.live.join(key);
                fs::write(&file, b"fixture").unwrap();
                fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
                let inode = file.metadata().unwrap().ino();
                assert!(update(new, old).is_err());
                assert!(update(old, new).is_err());
                assert_eq!(file.metadata().unwrap().ino(), inode);
                assert_eq!(fs::read(&file).unwrap(), b"fixture");
                fs::remove_file(&file).unwrap();
                symlink("absent", &file).unwrap();
                assert!(update(new, old).is_err());
                assert!(file.is_symlink());
                fs::remove_file(file).unwrap();
            }
            s.check().unwrap();
        });
    }

    #[test]
    fn reject_an_unreviewed_change_and_leave_the_old_app_runnable() {
        fixture("litefin", false, |s, t, old, new| {
            let apply = |id: &str, a: &str, b: &str, packet: &[u8]| s.update_app(id, a, b, packet);
            let (a, b) = (hash(old), hash(new));
            for (id, from, to) in [
                ("other", &a, &b),
                ("litefin", &b, &a),
                ("litefin", &a, &a),
                ("litefin", &a, &a.to_uppercase()),
            ] {
                assert!(apply(id, from, to, new).is_err());
            }
            assert!(apply("litefin", &a, &b, &new[..new.len() - 1]).is_err());
            for bad in [
                package("immich-lite", true, b"css"),
                package("litefin", true, b"changed"),
                package("litefin", false, b"changed"),
            ] {
                assert!(apply("litefin", &a, &hash(&bad), &bad).is_err());
            }
            installed(&t.live, "litefin", &a).unwrap();
            assert_eq!(fs::read_dir(s.root.join(APPS)).unwrap().count(), 1);
            s.check().unwrap();
        });
    }

    #[test]
    fn foreign_drafts_links_and_unexpected_files_are_never_swept() {
        fixture("litefin", false, |s, t, old, new| {
            let apply = || s.update_app("litefin", &hash(old), &hash(new), new);
            let stale = t.incoming.with_file_name(".web-update-stale");
            fs::create_dir(&stale).unwrap();
            assert!(apply().is_err());
            fs::remove_dir(stale).unwrap();
            symlink(&t.live, &t.incoming).unwrap();
            assert!(apply().is_err());
            fs::remove_file(&t.incoming).unwrap();
            DirBuilder::new().mode(0o700).create(&t.incoming).unwrap();
            for name in ["extra", ".login-new", "login", "digest", "title", "online"] {
                let path = t.incoming.join(name);
                fs::write(&path, b"unrelated").unwrap();
                assert!(apply().is_err());
                assert_eq!(fs::read(&path).unwrap(), b"unrelated");
                fs::remove_file(path).unwrap();
            }
            let title = t.incoming.join("title");
            fs::hard_link(t.live.join("title"), &title).unwrap();
            assert!(apply().is_err());
            fs::remove_file(title).unwrap();
            fs::remove_dir(&t.incoming).unwrap();
            installed(&t.live, "litefin", &hash(old)).unwrap();
            s.check().unwrap();
        });
    }
}
