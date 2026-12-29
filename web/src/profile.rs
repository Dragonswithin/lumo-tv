// SPDX-License-Identifier: GPL-2.0-or-later
//! One bounded login for an explicitly configured app. The browser's
//! storage, cookies and HTTP cache are still private to the visit. Only
//! this controller can open the two files below, outside the web mount.
use crate::package::{read_small, require};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const FILE: &str = "login";
const NEW: &str = ".login-new";
const MAX: usize = lumo_line::web::LOGIN_LIMIT;
const TICK: Duration = Duration::from_millis(100);
static STOP: AtomicBool = AtomicBool::new(false);

pub(super) fn approved(app: &str, site: &str) -> bool {
    if !matches!(app, "litefin" | "immich-lite") || site.len() > 240 {
        return false;
    }
    let Some(rest) = site.strip_prefix("https://") else {
        return false;
    };
    let mut address = rest.split('/');
    let host = address.next().unwrap_or_default();
    let name = match host.split_once(':') {
        None => host,
        Some((n, p))
            if p.len() <= 5
                && p.bytes().all(|b| b.is_ascii_digit())
                && p.parse::<u16>().is_ok_and(|n| n > 0) =>
        {
            n
        }
        _ => return false,
    };
    name.split('.').all(|part| {
        (1..=63).contains(&part.len())
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    }) && address.all(|part| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._~-".contains(&c))
    })
}

pub(super) fn owned_file(name: &str, m: &fs::Metadata, dir: &Path) -> Result<bool> {
    if !matches!(name, FILE | NEW) {
        return Ok(false);
    }
    require(
        lumo_line::web::private_login(m, dir),
        "invalid login storage",
    )?;
    Ok(true)
}

fn remove(dir: &Path, name: &str) -> Result<()> {
    match fs::remove_file(dir.join(name)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub(super) fn clear(dir: &Path) -> Result<()> {
    // A problem with the staging file must not leave the active key
    // usable. Still report failures, including a missed directory sync.
    let active = remove(dir, FILE);
    let staging = remove(dir, NEW);
    active
        .and(staging)
        .and(File::open(dir).and_then(|folder| folder.sync_all()))
}

// Deliberately no Debug implementation. Never serialize a whole browser
// database, a form, a password, a Quick Connect code or an Immich API key.
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Session {
    token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<String>,
}

fn identifier(text: Option<&str>) -> bool {
    text.is_some_and(|s| match s.len() {
        32 => s.bytes().all(|c| c.is_ascii_hexdigit()),
        36 => s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        }),
        _ => false,
    })
}

fn decode(app: &str, bytes: &[u8]) -> Result<Option<Session>> {
    require(bytes.len() <= MAX, "login too large")?;
    let session: Option<Session> =
        serde_json::from_slice(bytes).map_err(|_| Error::other("invalid login"))?;
    if let Some(s) = &session {
        let fields = match app {
            "litefin" => identifier(s.user.as_deref()) && identifier(s.device.as_deref()),
            "immich-lite" => s.user.is_none() && s.device.is_none(),
            _ => false,
        };
        require(
            fields
                && (12..=2048).contains(&s.token.len())
                && s.token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=._~-".contains(&b)),
            "invalid session fields",
        )?;
    }
    Ok(session)
}

fn save(dir: &Path, next: &Option<Session>) -> Result<()> {
    let Some(session) = next else {
        return clear(dir);
    };
    let bytes = serde_json::to_vec(session)?;
    require(bytes.len() <= MAX, "login too large")?;
    remove(dir, NEW)?;
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(dir.join(NEW))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(dir.join(NEW), dir.join(FILE))?;
        File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = remove(dir, NEW);
    }
    result
}

/// A client can switch users, refresh a token and sign out in one
/// second. Withdraw an old grant at once. Coalesce new saves while
/// the flash rests, retaining only the latest choice in memory.
struct Login {
    selected: Option<Session>,
    pending: bool,
    earliest: Option<Instant>,
}

impl Login {
    fn loaded(selected: Option<Session>) -> Self {
        Self {
            selected,
            pending: false,
            earliest: None,
        }
    }

    fn select(&mut self, dir: &Path, next: Option<Session>) -> Result<()> {
        if self.selected == next {
            return Ok(());
        }
        // Clear before replacement. A power cut, a full disk or a new
        // selection during the wait must not restore the previous user.
        if self.selected.is_some() && !self.pending {
            clear(dir)?;
        }
        self.pending = next.is_some();
        self.selected = next;
        Ok(())
    }

    fn flush(&mut self, dir: &Path, now: Instant, leaving: bool) -> Result<()> {
        if self.pending && (leaving || self.earliest.is_none_or(|t| now >= t)) {
            if let Err(error) = save(dir, &self.selected) {
                // A failing sync can come after the rename.
                let _ = clear(dir);
                return Err(error);
            }
            self.pending = false;
            self.earliest = Some(now + Duration::from_secs(1));
        }
        Ok(())
    }
}

extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// This process only brokers a selected app's login. It inherits the
/// picture and key pipes without reading them. Exiting Hub must always
/// let the existing launcher tear down all three isolated workers.
pub(super) fn visit(
    mut launch: Command,
    id: &str,
    site: &str,
    dir: &Path,
    _guard: File,
) -> Result<()> {
    remove(dir, NEW)?;
    let session = if dir.join(FILE).try_exists()? {
        match decode(id, &read_small(&dir.join(FILE))?) {
            Ok(Some(saved)) => Some(saved),
            _ => {
                clear(dir)?;
                None
            }
        }
    } else {
        None
    };
    let (owner, ui) = UnixDatagram::pair()?;
    owner.set_read_timeout(Some(TICK))?;
    // The first datagram supplies the native content policy. Keep the
    // browser's isolated-world data separate and out of argv and environ.
    owner.send(site.as_bytes())?;
    owner.send(&serde_json::to_vec(
        &serde_json::json!({"app":id,"site":site,"session":session}),
    )?)?;
    let fd = ui.as_raw_fd();
    let parent = std::process::id();
    launch.env("LUMO_WEB_LOGIN", fd.to_string());
    // SAFETY: one owner command handles one visit. The handler sets only an atomic
    // flag. Before exec only the UI channel is marked inheritable. The controller
    // retains the install lock. Its own caller also uses a parent death signal.
    unsafe {
        if libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t) == libc::SIG_ERR {
            return Err(Error::last_os_error());
        }
        launch.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) < 0
                || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) < 0
            {
                return Err(Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(ErrorKind::BrokenPipe.into());
            }
            Ok(())
        });
    }
    let mut child = launch.spawn()?;
    drop(ui);
    let mut bytes = [0; MAX + 1];
    let mut stopping = None;
    let mut result = Ok(());
    let mut login = Login::loaded(session);
    loop {
        // Drain the final queued logout even if the UI already closed.
        let done = child.try_wait()?.is_some();
        if done {
            owner.set_nonblocking(true)?;
        } else if let Some(t) = stopping {
            if Instant::now() >= t {
                let _ = child.kill();
                child.wait()?;
                // A final sign-out may already be in the socket.
                continue;
            }
        } else if STOP.load(Ordering::Relaxed) || result.is_err() {
            // SAFETY: the process has not been reaped, so its PID cannot have been reused.
            unsafe {
                libc::kill(child.id() as i32, libc::SIGTERM);
            }
            stopping = Some(Instant::now() + Duration::from_secs(2));
        }
        match owner.recv(&mut bytes) {
            Ok(n) => {
                // An account that cannot be kept still replaces the previous one.
                // The person signs in again in the next visit.
                let next = decode(id, &bytes[..n]).unwrap_or(None);
                if result.is_ok() {
                    result = login.select(dir, next);
                } else if next.is_none() {
                    // If storage was temporarily unavailable, still try
                    // a final logout while preserving the first error.
                    let _ = clear(dir);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                if done && e.kind() != ErrorKind::Interrupted {
                    if result.is_ok() {
                        result = login.flush(dir, Instant::now(), true);
                    }
                    break;
                }
            }
            Err(e) => {
                result = Err(e);
                if done {
                    break;
                }
            }
        }
        if !done && result.is_ok() {
            result = login.flush(dir, Instant::now(), false);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    #[test]
    fn only_selected_apps_and_scoped_sites() {
        assert!(approved(
            "immich-lite",
            "https://photos.example.test:8443/tv"
        ));
        assert!(!approved("unrelated", "https://example.test"));
        for site in [
            "http://example.test",
            "https://a@b",
            "https://a:0",
            "https://b/%2e",
            "https://example.test/..",
            "https://a?key=secret",
            "https://example.test/#one",
        ] {
            assert!(!approved("litefin", site));
        }
    }
    #[test]
    fn sessions_reject_form_fields_keys_and_unexpected_values() {
        let largest = serde_json::json!({"token":"a".repeat(2048)});
        assert!(
            decode("immich-lite", largest.to_string().as_bytes())
                .unwrap()
                .is_some()
        );
        let valid = br#"{"token":"A0123456789_=-"}"#;
        assert!(decode("immich-lite", valid).unwrap().is_some());
        assert!(decode("litefin", valid).is_err());
        let video = br#"{"token":"0123456789ab","user":"0123456789abcdef0123456789abcdef","device":"00112233-4455-4677-8899-aabbccddeeff"}"#;
        assert!(decode("litefin", video).unwrap().is_some());
        assert!(decode("immich-lite", video).is_err());
        for extra in ["password", "apiKey", "email", "server", "code"] {
            let bad = serde_json::json!({"token":"abcdef012345",extra:"rejected"});
            assert!(decode("immich-lite", bad.to_string().as_bytes()).is_err());
        }
        assert!(decode("litefin", b"null").unwrap().is_none());
        for token in [
            "tiny".to_owned(),
            "A".repeat(2222),
            "unwanted whitespace".to_owned(),
        ] {
            let bad = serde_json::json!({"token":token});
            assert!(decode("immich-lite", bad.to_string().as_bytes()).is_err());
        }
    }
    fn sample(token: &str) -> Option<Session> {
        Some(Session {
            token: token.into(),
            user: None,
            device: None,
        })
    }

    #[test]
    fn a_burst_saves_only_the_last_login_or_an_immediate_logout() {
        let t = crate::tests::Trial::new();
        let dir = &t.dir;
        let file = dir.join(FILE);
        let now = Instant::now();
        let mut login = Login::loaded(None);
        login.select(dir, sample("first-session")).unwrap();
        login.flush(dir, now, false).unwrap();
        assert!(file.is_file());
        login.select(dir, sample("first-session")).unwrap();
        assert!(file.is_file() && !login.pending);
        for n in 1..1000 {
            login
                .select(dir, sample(&format!("temporary-choice-{n}")))
                .unwrap();
            login
                .flush(dir, now + Duration::from_millis(n), false)
                .unwrap();
            assert!(!file.exists());
        }
        login
            .flush(dir, now + Duration::from_secs(1), false)
            .unwrap();
        assert!(
            decode("immich-lite", &fs::read(&file).unwrap()).unwrap()
                == sample("temporary-choice-999")
        );
        login.select(dir, sample("last-selection")).unwrap();
        assert!(!file.exists());
        login.select(dir, None).unwrap();
        login
            .flush(dir, now + Duration::from_secs(1), true)
            .unwrap();
        assert!(!file.exists() && !dir.join(NEW).exists());
    }

    #[test]
    fn closing_a_visit_saves_a_pending_replacement_only_once() {
        let t = crate::tests::Trial::new();
        let dir = &t.dir;
        let mut login = Login::loaded(None);
        let now = Instant::now();
        login.select(dir, sample("earlier-choice")).unwrap();
        login.flush(dir, now, false).unwrap();
        login.select(dir, sample("latest-choice")).unwrap();
        login.flush(dir, now, false).unwrap();
        assert!(!dir.join(FILE).exists());
        login.flush(dir, now, true).unwrap();
        let kept = fs::metadata(dir.join(FILE)).unwrap().ino();
        login.flush(dir, now, true).unwrap();
        assert_eq!(kept, fs::metadata(dir.join(FILE)).unwrap().ino());
        assert!(
            decode("immich-lite", &fs::read(dir.join(FILE)).unwrap()).unwrap()
                == sample("latest-choice")
        );
    }

    #[test]
    fn a_staging_failure_does_not_keep_a_previous_account_active() {
        let t = crate::tests::Trial::new();
        let dir = &t.dir;
        let original = sample("previous-login");
        save(dir, &original).unwrap();
        let mut login = Login::loaded(original);
        fs::create_dir(dir.join(NEW)).unwrap();
        assert!(login.select(dir, sample("other-account")).is_err());
        assert!(!dir.join(FILE).exists());
        fs::remove_dir(dir.join(NEW)).unwrap();
        login.select(dir, sample("other-account")).unwrap();
        fs::create_dir(dir.join(NEW)).unwrap();
        assert!(login.flush(dir, Instant::now(), true).is_err());
        assert!(!dir.join(FILE).exists());
    }

    /// A viewer that reports these selections and closes. It plays no page.
    fn report(dir: &Path, reports: &[&str]) {
        let mut launch = Command::new("python3");
        let code = "import os, socket, sys\n\
                    ui = socket.socket(fileno=int(os.environ['LUMO_WEB_LOGIN']))\n\
                    for report in sys.argv[1:]: ui.send(report.encode())";
        launch.args(["-c", code]).args(reports);
        let guard = File::open(dir).unwrap();
        visit(
            launch,
            "immich-lite",
            "https://photos.example.test",
            dir,
            guard,
        )
        .unwrap();
    }

    #[test]
    fn an_account_that_cannot_be_kept_still_replaces_the_previous_one() {
        let t = crate::tests::Trial::new();
        let dir = &t.dir;
        let long = format!(r#"{{"token":"{}"}}"#, "A".repeat(2222));
        let oversized = format!(r#"{{"token":"{}"}}"#, "X".repeat(MAX + 1));
        // The viewer reports null for values it cannot forward. A
        // controller still treats an oversized datagram as a logout.
        for next in [
            r#"{"token":"unwanted whitespace"}"#,
            &long,
            &oversized,
            "null",
        ] {
            save(dir, &sample("previous-login")).unwrap();
            report(dir, &[]);
            assert!(dir.join(FILE).exists());
            report(dir, &[next]);
            assert!(!dir.join(FILE).exists() && !dir.join(NEW).exists());
            // One that is refused does not stay in the way of the next one.
            report(dir, &[next, r#"{"token":"latest-choice"}"#]);
            let kept = decode("immich-lite", &fs::read(dir.join(FILE)).unwrap()).unwrap();
            assert!(kept == sample("latest-choice"));
        }
    }

    #[test]
    fn login_is_private_replaceable_and_removable() {
        let t = crate::tests::Trial::new();
        let dir = &t.dir;
        let session = decode("immich-lite", br#"{"token":"0123456789abcdef"}"#).unwrap();
        save(dir, &session).unwrap();
        let name = dir.join(FILE);
        let m = fs::symlink_metadata(&name).unwrap();
        assert!(owned_file(FILE, &m, dir).unwrap());
        assert_eq!(m.mode() & 0o7777, 0o600);
        assert!(session == decode("immich-lite", &read_small(&name).unwrap()).unwrap());
        let target = dir.join("other");
        fs::hard_link(&name, &target).unwrap();
        assert!(owned_file(FILE, &fs::symlink_metadata(&name).unwrap(), dir).is_err());
        std::os::unix::fs::symlink(&target, dir.join(NEW)).unwrap();
        assert!(owned_file(NEW, &fs::symlink_metadata(dir.join(NEW)).unwrap(), dir).is_err());
        save(
            dir,
            &decode("immich-lite", br#"{"token":"another-test-token"}"#).unwrap(),
        )
        .unwrap();
        assert_ne!(fs::read(&name).unwrap(), fs::read(&target).unwrap());
        save(dir, &None).unwrap();
        assert!(!name.exists() && !dir.join(NEW).exists() && target.exists());
    }
}
