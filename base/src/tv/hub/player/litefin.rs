// SPDX-License-Identifier: GPL-2.0-or-later
//! Jellyfin behind an HTTPS proxy can answer a browser but never hear a local
//! broadcast. Offer the address of the TV's enabled Litefin package for review.
//! The Web app's account and the Player login stay entirely separate.
use super::{Editor, Keyboard, Page, Row, Tv, Value};
use lumo_line::web;
use std::fs::{Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

pub(super) const ROW: &str = "tv.litefin";
const ADDRESS: &str = "address";
const LIMIT: usize = 128;
const RECEIPT: u64 = 192 * 1024;
const HELP: &str = "Review the HTTPS address set up in Litefin. You can edit it before connecting. Sign in to Player separately.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Offer {
    None,
    Check,
    Shown,
    Review,
}

impl Offer {
    pub(super) fn for_page(name: &str, page: &Page) -> Self {
        if name == "servers"
            && let [servers @ .., again, entry] = page.rows.as_slice()
            && servers.iter().all(|r| r.id.starts_with("server."))
            && again.id == "discover"
            && again.value == Value::Action
            && entry.id == ADDRESS
            && entry.obstacle.is_empty()
            && matches!(&entry.value, Value::Text(q)
                if !q.secret && q.shortest == 1 && q.longest == LIMIT)
        {
            return Self::Check;
        }
        Self::None
    }
}

impl Tv {
    /// Called with the ordinary Player visit. Only a completed search or a new
    /// press on the local row needs a lookup. A change to Litefin between the
    /// two must take effect before showing anything in the editor.
    pub fn check_player_server(&mut self) {
        self.litefin_offer(|| {
            Path::new(web::PROGRAM).is_file().then_some(())?;
            configured(Path::new(web::EXTRAS))
        });
    }

    fn litefin_offer(&mut self, read: impl FnOnce() -> Option<String>) {
        let Some(offer) = self
            .hub
            .as_ref()
            .and_then(|v| v.player.as_ref())
            .map(|p| p.litefin)
        else {
            return;
        };
        if !matches!(offer, Offer::Check | Offer::Review) {
            return;
        }
        let allowed = !self.hub_locked() && !self.settings.app_locked("web.litefin");
        let visit = self.hub.as_mut().unwrap();
        let p = visit.player.as_mut().unwrap();
        p.litefin = Offer::None;
        if p.name != "servers" || visit.pending.is_some() || p.typing.is_some() {
            return;
        }
        let page = &mut visit.page;
        if offer == Offer::Check {
            if Offer::for_page(&p.name, page) != Offer::Check || !allowed || read().is_none() {
                return;
            }
            // Keep all actual replies first. Nothing private goes into the page.
            let at = page.rows.len() - 2;
            if at == 0 {
                page.title = "Choose a Server".into();
                page.about = "No local servers found".into();
                visit.focus = Some(0);
            } else if let Some(i) = &mut visit.focus
                && *i >= at
            {
                *i += 1;
            }
            let row = Row::new(ROW, "Use Litefin Address", Value::Action).with_help(HELP);
            page.rows.insert(at, row);
        } else {
            let Some(i) = visit
                .focus
                .filter(|&i| page.rows.get(i).is_some_and(|r| r.id == ROW))
            else {
                // A following arrow in the same input batch moved off the row.
                // Keep it usable when the viewer comes back.
                p.litefin = Offer::Shown;
                return;
            };
            let Some(site) = allowed.then(read).flatten() else {
                page.rows.remove(i);
                visit.focus = page.rows.iter().position(|r| r.id == ADDRESS);
                visit.presented = false;
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
                return;
            };
            let mut keyboard = Keyboard::new("Check Server Address", false, 1..=LIMIT).with(&site);
            keyboard.review_address();
            // Only Done on the visible editor sends anything to Player, using
            // its existing manual address entry.
            p.typing = Some(Editor {
                row: ADDRESS.into(),
                keyboard,
                shown: false,
            });
        }
        p.litefin = Offer::Shown;
        visit.presented = false;
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
    }
}

/// Read only installation metadata. Share the Web installer's directory lock.
/// A missing, disabled, changing or malformed installation leaves manual entry.
fn configured(root: &Path) -> Option<String> {
    // SAFETY: reads only the current process identity.
    let uid = unsafe { libc::geteuid() };
    let trusted = |m: &Metadata| m.uid() == uid && m.mode() & 0o022 == 0;
    let guard = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)
        .ok()?;
    if !trusted(&guard.metadata().ok()?) {
        return None;
    }
    // SAFETY: the descriptor is open here. Never wait for an update.
    if unsafe { libc::flock(guard.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } != 0 {
        return None;
    }
    let apps = root.join(web::APPS);
    let folder = apps.join("litefin");
    for dir in [
        root.join(web::ENGINE).as_path(),
        &apps,
        &folder,
        &folder.join("assets"),
    ] {
        let meta = dir.symlink_metadata().ok()?;
        if !meta.is_dir() || !trusted(&meta) {
            return None;
        }
    }
    let absent = |path: &Path| {
        path.symlink_metadata()
            .is_err_and(|e| e.kind() == ErrorKind::NotFound)
    };
    if !absent(&root.join(web::HIDDEN)) || !absent(&apps.join(".off-litefin")) {
        return None;
    }
    let read = |path: &Path, limit: u64| -> Option<Vec<u8>> {
        let f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let m = f.metadata().ok()?;
        if !m.is_file() || !trusted(&m) || m.nlink() != 1 || m.len() > limit {
            return None;
        }
        let mut bytes = Vec::with_capacity(m.len() as usize);
        f.take(limit + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 == m.len()).then_some(bytes)
    };
    for marker in [
        root.join(web::ENGINE).join("installed"),
        folder.join("digest"),
    ] {
        let id = read(&marker, 64)?;
        if id.len() != 64 || !id.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
    }
    read(&folder.join("online"), 0)?;
    let bytes = read(&folder.join("receipt"), RECEIPT)?;
    let header: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let title = header["title"].as_str()?;
    let site = header["remember"].as_str()?;
    if header["format"] != 1
        || header["id"] != "litefin"
        || header["online"] != true
        || !web::valid_title(title)
        || read(&folder.join("title"), 128)? != title.as_bytes()
        || header["files"].as_array()?.is_empty()
        || site.len() > LIMIT
        || !web::approved_site("litefin", site)
    {
        return None;
    }
    Some(site.to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{answer, open, press};
    use super::*;
    use crate::keys::Key;
    use crate::screen::scene;
    use lumo_line::page::{Choice, Order, Question};
    use lumo_line::player::ROOT;
    use std::fs::{self, File};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;
    use std::time::Instant;

    const SITE: &str = "https://movies.example.org:8443/jellyfin";

    fn buttons() -> Vec<Row> {
        vec![
            Row::new("discover", "Search Again", Value::Action),
            Row::new(
                ADDRESS,
                "Server Address",
                Value::Text(Question {
                    title: "Server Address".into(),
                    text: String::new(),
                    shortest: 1,
                    longest: LIMIT,
                    secret: false,
                }),
            ),
        ]
    }

    fn selection(tv: &Tv) -> &str {
        &tv.hub.as_ref().unwrap().row().unwrap().id
    }

    fn found(now: Instant, rows: Vec<Row>) -> Tv {
        let mut tv = open(now);
        answer(&mut tv, ROOT, buttons(), now);
        tv.litefin_offer(|| panic!("The initial page does not ask for an address"));
        press(&mut tv, Key::Ok, now);
        answer(&mut tv, "servers", rows, now);
        tv
    }

    #[test]
    fn only_confirming_the_visible_address_sends_it_to_player() {
        let now = Instant::now();
        let mut tv = found(now, buttons());
        tv.litefin_offer(|| Some("https://earlier.example.org".into()));
        assert_eq!(selection(&tv), ROW);
        assert!(!format!("{:?}", tv.hub.as_ref().unwrap().page).contains("earlier"));
        tv.litefin_offer(|| panic!("No repeated reads on idle turns"));
        tv.presented(&scene(&tv, false));
        assert!(tv.focus().to_string().contains("review-address"));
        press(&mut tv, Key::Ok, now);
        tv.litefin_offer(|| Some(SITE.into()));
        assert_eq!(
            tv.keyboard().unwrap().text().iter().collect::<String>(),
            SITE
        );
        assert!(tv.keyboard().unwrap().reviews_address());
        assert!(
            !tv.answer(r#"{"order":"screen"}"#, now)
                .0
                .concat()
                .contains("movies.example")
        );
        assert!(!tv.focus().to_string().contains("movies.example"));
        tv.press(Key::Ok, now);
        tv.release();
        assert!(tv.ask_hub().is_none());
        let keyboard = tv.keyboard().unwrap().clone();
        tv.player_editor_shown(&scene(&tv, false), &keyboard);
        assert!(tv.player_typing_key(Key::Ok, Some(std::time::Duration::from_millis(100)), now));
        assert!(tv.ask_hub().is_none());
        tv.press(Key::Ok, now);
        tv.release();
        assert!(matches!(tv.ask_hub().map(|ask| ask.order),
            Some(Order::Choose { row, choice: Choice::Text(site), .. }) if row == ADDRESS && site == SITE));
    }

    #[test]
    fn local_answers_and_a_blank_manual_entry_remain_available() {
        let now = Instant::now();
        let mut rows = buttons();
        rows.insert(0, Row::new("server.0", "Library", Value::Action));
        let mut tv = found(now, rows);
        tv.litefin_offer(|| Some(SITE.into()));
        assert_eq!(selection(&tv), "server.0");
        press(&mut tv, Key::Down, now);
        assert_eq!(selection(&tv), ROW);
        press(&mut tv, Key::Down, now);
        assert_eq!(selection(&tv), "discover");
        press(&mut tv, Key::Down, now);
        assert_eq!(selection(&tv), ADDRESS);
        press(&mut tv, Key::Ok, now);
        assert!(tv.keyboard().unwrap().text().is_empty());
        assert!(tv.ask_hub().is_none());
    }

    #[test]
    fn moving_away_before_the_review_keeps_the_offer_usable() {
        let now = Instant::now();
        let mut tv = found(now, buttons());
        tv.litefin_offer(|| Some(SITE.into()));
        press(&mut tv, Key::Ok, now);
        tv.press(Key::Down, now);
        tv.release();
        tv.litefin_offer(|| panic!("No lookup after leaving the row"));
        assert!(tv.keyboard().is_none() && tv.ask_hub().is_none());
        assert_eq!(selection(&tv), "discover");
        press(&mut tv, Key::Up, now);
        press(&mut tv, Key::Ok, now);
        tv.litefin_offer(|| Some(SITE.into()));
        assert!(tv.keyboard().unwrap().reviews_address());
    }

    #[test]
    fn a_lock_or_an_uninstall_prevents_review() {
        let now = Instant::now();
        for lock in ["web.litefin", "hub"] {
            let mut tv = found(now, buttons());
            tv.set_pin(Some("1837")).unwrap();
            tv.settings.lock_app(lock, true);
            tv.litefin_offer(|| panic!("No package read behind a lock"));
            assert_eq!(selection(&tv), "discover");
        }
        for locked in [true, false] {
            let mut tv = found(now, buttons());
            tv.litefin_offer(|| Some(SITE.into()));
            if locked {
                tv.set_pin(Some("1837")).unwrap();
                tv.settings.lock_app("web.litefin", true);
            }
            press(&mut tv, Key::Ok, now);
            tv.litefin_offer(|| {
                assert!(!locked);
                None
            });
            assert_eq!(selection(&tv), ADDRESS);
            assert!(tv.keyboard().is_none() && tv.ask_hub().is_none());
        }
    }

    #[test]
    fn a_row_from_player_never_grants_access_to_a_web_address() {
        let now = Instant::now();
        let mut rows = buttons();
        rows.insert(0, Row::new(ROW, "Spoofed", Value::Action));
        let mut tv = found(now, rows);
        tv.litefin_offer(|| panic!());
        press(&mut tv, Key::Ok, now);
        tv.litefin_offer(|| panic!());
        assert!(tv.keyboard().is_none() && tv.ask_hub().is_none());
    }

    struct Room(PathBuf);
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_a_trusted_enabled_package_can_supply_a_short_https_address() {
        let root = std::env::temp_dir().join(format!("lumo-address-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let _room = Room(root.clone());
        let engine = root.join(web::ENGINE);
        fs::create_dir(&engine).unwrap();
        fs::write(engine.join("installed"), "1".repeat(64)).unwrap();
        let apps = root.join(web::APPS);
        let dir = apps.join("litefin");
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("title"), "Litefin").unwrap();
        fs::write(dir.join("digest"), "2".repeat(64)).unwrap();
        fs::write(dir.join("online"), "").unwrap();
        let receipt = dir.join("receipt");
        let header = |site: &str| {
            serde_json::json!({"format":1,"id":"litefin","online":true,"title":"Litefin","files":[["index.html", 1,false,"3".repeat(64)]],"remember":site}).to_string()
        };
        fs::write(&receipt, header(SITE)).unwrap();
        assert_eq!(configured(&root).as_deref(), Some(SITE));
        fs::write(dir.join("digest"), "z".repeat(64)).unwrap();
        assert_eq!(configured(&root), None);
        fs::write(dir.join("digest"), "2".repeat(64)).unwrap();
        fs::write(dir.join("title"), "Another app").unwrap();
        assert_eq!(configured(&root), None);
        fs::write(dir.join("title"), "Litefin").unwrap();
        let disabled = apps.join(".off-litefin");
        fs::rename(&dir, &disabled).unwrap();
        assert_eq!(configured(&root), None);
        fs::rename(&disabled, &dir).unwrap();
        let lock = File::open(&root).unwrap();
        // SAFETY: a live directory descriptor, as for the installer.
        assert_eq!(
            unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0
        );
        assert_eq!(configured(&root), None);
        drop(lock);
        for invalid in [
            "http://media.example",
            "https://example.org/path?value=1",
            "https://a@b",
            "https://a/#bad",
            &format!("{SITE}/{}", "a".repeat(110)),
        ] {
            fs::write(&receipt, header(invalid)).unwrap();
            assert_eq!(configured(&root), None);
        }
        fs::write(&receipt, vec![b' '; RECEIPT as usize + 1]).unwrap();
        assert_eq!(configured(&root), None);
        fs::write(&receipt, header(SITE)).unwrap();
        fs::set_permissions(&receipt, fs::Permissions::from_mode(0o666)).unwrap();
        assert_eq!(configured(&root), None);
        fs::set_permissions(&receipt, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(configured(&root).as_deref(), Some(SITE));
        let other = root.join("other");
        fs::rename(&receipt, &other).unwrap();
        symlink(other, &receipt).unwrap();
        assert_eq!(configured(&root), None);
    }
}
