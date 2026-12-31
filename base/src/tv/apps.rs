// SPDX-License-Identifier: GPL-2.0-or-later
//! Local app inventory for paired phones. The socket thread reads
//! committed manifests on demand. No Hub visit, launch or write.
//! Only public app identities reach the TV loop, never pins, screen
//! contents, session data, paths or catalog offers.
use super::Tv;
use crate::parts::HUB_FOLDER;
use crate::settings::general::{HUB, PLAYER};
use lumo_line::{hub, json::Value, player, streaming, web};
use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

struct App {
    id: String,
    name: String,
    enabled: bool,
}

#[derive(Default)]
pub(crate) struct Inventory {
    apps: Vec<App>,
    incomplete: bool,
}

// Bound the read to Hub's twelve installed packages and their metadata.
// Hub alone may touch its staging file, even during a concurrent install.
const LIMIT: usize = 12 * 16 * 1024 + 4096;

fn packages(folder: &Path, owner: u32) -> io::Result<Vec<App>> {
    let dir = folder.symlink_metadata()?;
    if !dir.is_dir() || dir.uid() != owner || dir.mode() & 0o077 != 0 {
        return Err(ErrorKind::InvalidData.into());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(folder.join("library.json"))?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != owner
        || meta.nlink() != 1
        || meta.mode() & 0o077 != 0
        || meta.len() > LIMIT as u64
    {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut data = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
    if data.len() > LIMIT {
        return Err(ErrorKind::FileTooLarge.into());
    }
    let library: serde_json::Value = serde_json::from_slice(&data)?;
    let items = library["apps"]
        .as_array()
        .filter(|v| v.len() <= 12)
        .ok_or(ErrorKind::InvalidData)?;
    let mut seen = BTreeSet::new();
    let mut apps = Vec::new();
    for item in items {
        let package = &item["app"];
        let id = package["id"]
            .as_str()
            .filter(|s| hub::valid_package(s))
            .ok_or(ErrorKind::InvalidData)?;
        let title = package["title"].as_str().ok_or(ErrorKind::InvalidData)?;
        if !seen.insert(id)
            || package["format"] != 1
            || title.trim().is_empty()
            || title.len() > 24
            || !title.bytes().all(|b| (32..=126).contains(&b))
        {
            return Err(ErrorKind::InvalidData.into());
        }
        apps.push(App {
            id: format!("app.{id}"),
            name: title.trim().into(),
            enabled: item["enabled"].as_bool().ok_or(ErrorKind::InvalidData)?,
        });
    }
    Ok(apps)
}

impl Inventory {
    pub(crate) fn read() -> Self {
        let found = Self::at(
            Path::new(HUB_FOLDER),
            7346,
            Path::new(web::EXTRAS),
            Path::new(web::PROGRAM).is_file(),
        );
        found.with_streaming(streaming::installed())
    }

    /// They come beside the web apps. A web app of the same name stays, as in the Hub.
    fn with_streaming(mut self, apps: Vec<streaming::App>) -> Self {
        for app in apps {
            let id = format!("web.{}", app.id);
            if self.apps.iter().all(|other| other.id != id) {
                self.apps.push(App {
                    id,
                    name: app.name,
                    enabled: true,
                });
            }
        }
        self
    }

    pub(crate) fn at(folder: &Path, owner: u32, extras: &Path, browser: bool) -> Self {
        let mut found = Self::default();
        match packages(folder, owner) {
            Ok(apps) => found.apps = apps,
            Err(e) => found.incomplete = e.kind() != ErrorKind::NotFound,
        }
        let ready = browser && web::ready(extras);
        match web::inventory(extras) {
            Ok(list) => {
                found.incomplete |= !list.complete;
                let mut seen = BTreeSet::new();
                for item in list.apps {
                    if !seen.insert(item.id.clone()) {
                        found.incomplete = true;
                        found.apps.retain(|a| a.id != format!("web.{}", item.id));
                        continue;
                    }
                    found.apps.push(App {
                        id: format!("web.{}", item.id),
                        name: item.name,
                        enabled: ready && item.enabled,
                    });
                }
            }
            Err(_) => found.incomplete = true,
        }
        found
    }
}

impl Tv {
    pub(super) fn app_list(&self, inventory: &Inventory) -> Value {
        let mut apps = Vec::new();
        let mut add = |id: &str, name: &str, enabled: bool, lock: &str| {
            apps.push(Value::Object(vec![
                ("id", id.into()),
                ("name", name.into()),
                ("enabled", (enabled && self.has_hub()).into()),
                (
                    "locked",
                    (self.hub_locked() || self.settings.app_locked(lock)).into(),
                ),
            ]));
        };
        if self.parts.contains(&&PLAYER) {
            add(player::ID, player::NAME, self.player_enabled(), "player");
        }
        for app in &inventory.apps {
            if app.id.starts_with("web.") || self.parts.contains(&&HUB) {
                add(&app.id, &app.name, app.enabled, &app.id);
            }
        }
        Value::Object(vec![
            ("items", apps.into()),
            ("complete", (!inventory.incomplete).into()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, general::NETWORK};
    use serde_json::{Value as Json, json};
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
    use std::{fs, path::PathBuf, time::Instant};

    struct Room(PathBuf);
    impl Drop for Room {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn read(tv: &mut Tv, source: &Inventory) -> Json {
        let query = r#"{"order":"apps"}"#;
        assert!(crate::tv::only_asks(query));
        let (lines, order) = tv.answer_with(query, Instant::now(), Some(source));
        assert!(order.is_none());
        assert_eq!(lines[1], r#"{"done":"apps"}"#);
        let reply: Json = serde_json::from_str(&lines[0]).unwrap();
        reply["apps"].clone()
    }

    #[test]
    fn inventory_includes_unopened_disabled_and_locked_apps_without_visiting() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.found(vec![&HUB, &NETWORK, &PLAYER]);
        tv.set_pin(Some("1919")).unwrap();
        tv.settings.lock_app("web.photos", true);
        let source = Inventory {
            apps: vec![
                App {
                    id: "web.photos".into(),
                    name: "Photos".into(),
                    enabled: true,
                },
                App {
                    id: "app.score".into(),
                    name: "Score".into(),
                    enabled: false,
                },
            ],
            incomplete: false,
        };
        let before = tv.input;
        assert_eq!(
            read(&mut tv, &source),
            json!({"complete":true,"items":[
                {"id":"lumoplayer","name":"Lumo Player","enabled":true,"locked":false},
                {"id":"web.photos","name":"Photos","enabled":true,"locked":true},
                {"id":"app.score","name":"Score","enabled":false,"locked":false},
            ]})
        );
        tv.settings.lock_app("player", true);
        assert_eq!(read(&mut tv, &source)["items"][0]["locked"], true);
        tv.lock_hub(true);
        assert_eq!(read(&mut tv, &source)["items"][2]["locked"], true);
        assert!(tv.hub.is_none() && tv.player_visit().is_none() && tv.input == before);
        tv.found(vec![&HUB]);
        assert_eq!(read(&mut tv, &source)["items"].as_array().unwrap().len(), 2);
        let mut off = Tv::new(Settings::read("player = Off"), now);
        off.found(vec![&HUB, &NETWORK, &PLAYER]);
        assert_eq!(read(&mut off, &source)["items"][0]["enabled"], false);
    }

    #[test]
    fn web_inventory_reports_both_scan_limits() {
        let path = std::env::temp_dir().join(format!("lumo-web-bounds-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let room = Room(path);
        let folder = room.0.join(web::APPS);
        fs::create_dir(&folder).unwrap();
        for i in 0..web::LIMIT {
            let app = folder.join(format!("sample{i}"));
            fs::create_dir(&app).unwrap();
            fs::write(app.join("title"), b"App").unwrap();
        }
        let list = web::inventory(&room.0).unwrap();
        assert!(list.complete);
        assert_eq!(list.apps.len(), web::LIMIT);
        let extra = folder.join("extra");
        fs::create_dir(&extra).unwrap();
        fs::write(extra.join("title"), b"Extra").unwrap();
        let list = web::inventory(&room.0).unwrap();
        assert!(!list.complete);
        assert_eq!(list.apps.len(), web::LIMIT);
        assert_eq!(web::apps(&room.0).unwrap(), list.apps);
        fs::remove_dir_all(extra).unwrap();
        // Ignore unrelated names up to the scan bound. If we stop
        // earlier than the directory ends, do not claim completeness.
        for n in 0..web::LIMIT + 4 {
            fs::write(folder.join(format!(".draft-{n}")), b"").unwrap();
        }
        assert!(web::inventory(&room.0).unwrap().complete);
        fs::write(folder.join(".extra"), b"").unwrap();
        assert!(!web::inventory(&room.0).unwrap().complete);
    }

    #[test]
    fn unreadable_web_titles_never_confirm_a_removal() {
        let path = std::env::temp_dir().join(format!("lumo-web-list-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let room = Room(path);
        let root = &room.0;
        let owner = root.metadata().unwrap().uid();
        let load = || Inventory::at(root, owner, root, false);
        let folder = root.join(web::APPS);
        let good = folder.join("weather");
        let other = folder.join(".off-films");
        fs::create_dir_all(&good).unwrap();
        fs::write(good.join("title"), b"Weather").unwrap();
        fs::create_dir(&other).unwrap();
        let mut tv = Tv::new(Settings::default(), Instant::now());
        tv.found(vec![&HUB, &PLAYER, &NETWORK]);
        for damaged in [None, Some(""), Some("bad/name")] {
            if let Some(text) = damaged {
                fs::write(other.join("title"), text).unwrap();
            }
            let list = read(&mut tv, &load());
            assert_eq!(list["items"].as_array().unwrap().len(), 2);
            assert_eq!(list["items"][0]["id"], player::ID);
            assert_eq!(list["items"][1]["id"], "web.weather");
            assert_eq!(list["complete"], false);
        }
        fs::write(other.join("title"), "Films").unwrap();
        let list = read(&mut tv, &load());
        assert_eq!(list["complete"], true);
        assert_eq!(list["items"][1]["id"], "web.films");
        assert_eq!(list["items"][1]["enabled"], false);
        fs::remove_dir_all(other).unwrap();
        let list = read(&mut tv, &load());
        assert_eq!(list["items"].as_array().unwrap().len(), 2);
        assert_eq!(list["complete"], true);
    }

    #[test]
    fn streaming_apps_are_web_apps_for_a_phone() {
        let app = |id: &str, name: &str| streaming::App {
            id: id.into(),
            name: name.into(),
            start: String::new(),
            hosts: Vec::new(),
            browser: streaming::Browser::Lumo,
            size: streaming::Size::Hd,
            webgl: false,
            device: false,
        };
        let mut found = Inventory::default();
        found.apps.push(App {
            id: "web.photos".into(),
            name: "Photos".into(),
            enabled: false,
        });
        let found = found.with_streaming(vec![app("photos", "Other"), app("films", "Films")]);
        let mut tv = Tv::new(Settings::default(), Instant::now());
        tv.found(vec![&HUB, &NETWORK]);
        let list = read(&mut tv, &found);
        assert_eq!(
            list["items"],
            json!([
                {"id":"web.photos","name":"Photos","enabled":false,"locked":false},
                {"id":"web.films","name":"Films","enabled":true,"locked":false},
            ])
        );
    }

    #[test]
    fn inventory_reads_the_committed_list_only_and_refuses_bad_metadata() {
        let path = std::env::temp_dir().join(format!("lumo-installed-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let room = Room(path);
        let dir = &room.0;
        let owner = dir.metadata().unwrap().uid();
        let installed = dir.join("library.json");
        let write = |file: &Path, data: &[u8]| {
            fs::write(file, data).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o600)).unwrap();
        };
        let load = || Inventory::at(dir, owner, dir, true);
        assert!(load().apps.is_empty() && !load().incomplete);
        write(&dir.join("library.new"), b"pending");
        let data = json!({"apps":[{"enabled":true,"app":{"id":"score","title":"Score","format":1,
            "screens":[{"body":"private content"}]}}],"pins":["private pin"],"assistant":true});
        write(&installed, data.to_string().as_bytes());
        fs::create_dir(dir.join(web::ENGINE)).unwrap();
        write(&dir.join(web::ENGINE).join("installed"), &[1; 64]);
        for id in ["photos", ".off-books", "screen"] {
            let d = dir.join(web::APPS).join(id);
            fs::create_dir_all(&d).unwrap();
            write(&d.join("title"), b"Web app");
            write(&d.join("login"), b"private session");
        }
        let mut tv = Tv::new(Settings::default(), Instant::now());
        tv.found(vec![&HUB, &NETWORK]);
        let view = read(&mut tv, &load());
        assert_eq!(view["items"].as_array().unwrap().len(), 3);
        assert_eq!(view["items"][0]["id"], "app.score");
        assert_eq!(view["items"][1]["id"], "web.books");
        assert_eq!(view["items"][1]["enabled"], false);
        assert_eq!(view["items"][2]["id"], "web.photos");
        assert_eq!(view["items"][2]["enabled"], true);
        assert!(!view.to_string().contains("private"));
        assert_eq!(fs::read(dir.join("library.new")).unwrap(), b"pending");
        fs::remove_dir_all(dir.join(web::APPS).join("photos")).unwrap();
        assert_eq!(load().apps.len(), 2);
        write(&installed, b"{");
        assert!(load().incomplete && load().apps.len() == 1);
        write(&installed, &vec![0; LIMIT + 1]);
        assert!(load().incomplete);
        fs::remove_file(&installed).unwrap();
        symlink(dir.join("library.new"), &installed).unwrap();
        assert!(load().incomplete);
        fs::remove_file(&installed).unwrap();
        assert!(!load().incomplete && load().apps.len() == 1);
    }
}
