// SPDX-License-Identifier: GPL-2.0-or-later
//! Runs `lumo-web` for the menu's pages about web apps, such as `lumo-web usb-install`, and
//! reads the inventory of what is installed. `tv/hub/packages.rs` says what there is to do.
//!
//! A thread waits for the program, whose exit status is the answer, and then reads the
//! inventory. The program doesn't end with Base, so a job always comes to its end.
//!
//! While Hub is open it also runs `lumo-web ready`, which does ahead what the start of an app
//! would wait for. See `web/src/ready.rs`.
use super::{Event, Player};
use lumo_base::note;
use lumo_base::tv::{Package, PackageEnd, Tv};
use lumo_line::desktop::Outcome;
use lumo_line::web::{self, APPS, EXTRAS, PROGRAM};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Result};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// The longest description of a package, see `web/src/package.rs`.
const LONGEST: u64 = 192 << 10;

/// Getting ready takes this long only when it had to read much. Then the log says so.
const WORTH_A_LINE: Duration = Duration::from_millis(500);

/// Which apps the TV has, or None without Web Engine.
pub(super) fn listed() -> Option<Vec<web::App>> {
    let root = Path::new(EXTRAS);
    let is_ready = Path::new(PROGRAM).is_file() && web::ready(root);
    is_ready.then(|| web::apps(root).unwrap_or_default())
}

/// The same with all that their packages say.
pub(super) fn installed(root: &Path, listed: &[web::App]) -> Vec<Package> {
    let package = |app: &web::App| {
        let name = match app.enabled {
            true => app.id.clone(),
            false => format!(".off-{}", app.id),
        };
        let folder = root.join(APPS).join(name);
        let read = |file: &str| small(&folder.join(file)).unwrap_or_default();
        let digest = String::from_utf8(read("digest")).unwrap_or_default();
        // Somebody has to be able to remove a damaged one too.
        let package = Package::read(&digest, &read("receipt")).unwrap_or_default();
        Package {
            id: app.id.clone(),
            title: app.name.clone(),
            is_on: app.enabled,
            ..package
        }
    };
    listed.iter().map(package).collect()
}

/// The apps in the list from the Internet that `lumo-web` has kept. It has checked the list, and
/// it does so again before it installs anything from it.
pub(super) fn online(root: &Path) -> Vec<Package> {
    let file = small(&root.join(web::LIST)).unwrap_or_default();
    let list = file.get(web::LIST_HEAD..).unwrap_or_default();
    let list: serde_json::Value = serde_json::from_slice(list).unwrap_or_default();
    let apps = list["apps"].as_array().into_iter().flatten();
    let app = |app: &serde_json::Value| {
        let about = app.to_string();
        Package::read(app["sha256"].as_str()?, about.as_bytes())
    };
    apps.filter_map(app).collect()
}

fn small(path: &Path) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let mut bytes = Vec::new();
    match file.metadata()?.is_file() {
        true => file.take(LONGEST).read_to_end(&mut bytes)?,
        false => return Err(ErrorKind::InvalidData.into()),
    };
    Ok(bytes)
}

impl Player {
    /// Somebody may choose a web app soon. One at a time, and not beside an app that runs.
    pub(super) fn get_ready(&mut self) {
        if self.getting_ready.strong_count() != 0 || self.running.strong_count() != 0 {
            return;
        }
        let alive = Arc::new(());
        self.getting_ready = Arc::downgrade(&alive);
        let work = move || {
            let begun = Instant::now();
            let is_ready = matches!(run(&["ready".into()]), PackageEnd::Good(_));
            let time = begun.elapsed();
            if !is_ready {
                note!("Web apps could not get ready ahead");
            } else if time >= WORTH_A_LINE {
                note!("Web apps got ready ahead in {} ms", time.as_millis());
            }
            drop(alive);
        };
        // Without the thread, an app only takes longer to open.
        let _ = thread::Builder::new().name("web ready".into()).spawn(work);
    }

    pub(super) fn work(&self, tv: &mut Tv) {
        let Some((ticket, words)) = tv.package_job() else {
            return;
        };
        let events = self.events.clone();
        let work = move || {
            let end = run(&words);
            let is_good = !matches!(end, PackageEnd::Failed);
            note!(
                "Web apps, {}: {}",
                words[0],
                if is_good { "done" } else { "failed" }
            );
            let installed = listed().map(|listed| installed(Path::new(EXTRAS), &listed));
            let done = Event::Worked(ticket, end, installed);
            let _ = events.send(crate::Event::Web(done));
        };
        if thread::Builder::new()
            .name("web apps".into())
            .spawn(work)
            .is_err()
        {
            tv.package_done(ticket, &PackageEnd::Failed, Instant::now());
        }
    }
}

fn run(words: &[String]) -> PackageEnd {
    let output = Command::new(PROGRAM)
        .args(words)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else {
        return PackageEnd::Failed;
    };
    let outcome = output.status.code().and_then(Outcome::from_status);
    match (output.status.success(), outcome) {
        (true, _) => PackageEnd::Good(String::from_utf8_lossy(&output.stdout).into()),
        (_, Some(outcome)) => PackageEnd::Because(outcome),
        _ => PackageEnd::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_damaged_app_is_still_listed_so_that_it_can_go() {
        let root = std::env::temp_dir().join(format!("lumo-web-packages-{}", std::process::id()));
        let app = |id: &str, enabled| web::App {
            id: id.into(),
            name: "Weather".into(),
            enabled,
            online: false,
            saved_login: false,
        };
        let folder = root.join(APPS).join(".off-weather");
        fs::create_dir_all(&folder).unwrap();
        let about = r#"{"id":"weather","title":"Weather","version":"1.2","files":[["index.html",9,false,""]]}"#;
        fs::write(folder.join("receipt"), about).unwrap();
        fs::write(folder.join("digest"), "abc").unwrap();
        let found = installed(&root, &[app("broken", true), app("weather", false)]);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!((found[0].id.as_str(), found[0].is_on), ("broken", true));
        assert_eq!(found[1].version.as_deref(), Some("1.2"));
        assert_eq!((found[1].digest.as_str(), found[1].bytes), ("abc", 9));
        assert!(!found[1].is_on);
    }

    #[test]
    fn the_kept_list_is_known_after_a_restart() {
        let root = std::env::temp_dir().join(format!("lumo-web-list-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        assert_eq!(online(&root), []);
        let app = r#"{"sha256":"abc","id":"weather","title":"Weather","bytes":9}"#;
        let list = format!(r#"{{"format":1,"number":1,"apps":[{app},{{"id":"later"}}]}}"#);
        let file = [&[7; web::LIST_HEAD], list.as_bytes()].concat();
        fs::write(root.join(web::LIST), file).unwrap();
        let found = online(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].digest.as_str(), found[0].bytes), ("abc", 9));
    }
}
