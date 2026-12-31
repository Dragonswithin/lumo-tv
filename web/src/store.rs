// SPDX-License-Identifier: GPL-2.0-or-later
//! The engine and its apps live beside other extras. The base never mounts
//! an image or runs code from an unverified install.
use crate::app_update::unfinished;
use crate::kept::{self, Kept};
use crate::package::{App, Progress, Receipt, Upgrade, read_small, require};
use crate::seen::Seen;
use crate::service;
use lumo_line::streaming::{TV_PAGE, WEBGL};
use lumo_line::web::{self, APPS, CHECK, ENGINE, HIDDEN, LIMIT, knows};
use std::fs::{self, DirBuilder, File};
use std::io::{self, BufRead, Error, ErrorKind, Read, Result};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Store<'a> {
    pub(crate) root: &'a Path,
    pub(crate) release: &'a Receipt,
    pub(crate) marks: Option<&'a Path>,
}

fn display() -> Option<serde_json::Value> {
    if !cfg!(target_arch = "arm") || crate::package::RELEASE.is_empty() {
        return None;
    }
    let mut tv = lumo_line::client::Client::open(
        Path::new("/tmp/lumo-base"),
        std::time::Duration::from_secs(1),
    )
    .ok()?;
    let lines = tv.ask(r#"{"order":"web"}"#).ok()?;
    let response: serde_json::Value = serde_json::from_str(lines.first()?).ok()?;
    let value = response.get("web")?;
    Some(serde_json::json!({
        "hub":value["hub"].as_bool()?, "selected":value["selected"].as_bool()?,
        "page":value["page"].as_str(), "focus":value["focus"].as_str(), "app":value["app"].as_str(),
        "frames":value["frames"].as_u64()?, "keyboard":value["keyboard"].as_bool()?,
        "ready":value["ready"].as_bool()?,
        "graphics":value["graphics"].as_str(),
        "motion_flips":value["motion_flips"].as_u64(),
        "video_flips":value["video_flips"].as_u64(),
        "video_redraws":value["video_redraws"].as_u64(),
        "cancelled":value["cancelled"].as_u64()
    }))
}

pub(crate) fn check_folder(path: &Path) -> Result<()> {
    let m = path.symlink_metadata()?;
    // SAFETY: this only reads the calling identity.
    require(
        m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0,
        "insecure extras folder",
    )
}

// Both connections must originate in the owner process that invoked
// the verified controller. No peer can supply a device node or pathname.
fn graphics_peer(fd: BorrowedFd<'_>, parent: libc::pid_t) -> Result<u64> {
    let channel = UnixStream::from(fd.try_clone_to_owned()?);
    require(
        channel.local_addr()?.is_unnamed() && channel.peer_addr()?.is_unnamed(),
        "expected private graphics socket",
    )?;
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut kind = 0i32;
    let mut size = size_of_val(&cred) as libc::socklen_t;
    let mut bytes = size_of_val(&kind) as libc::socklen_t;
    // SAFETY: these descriptors and output buffers remain valid for
    // both calls. The kernel writes no more than their specified sizes.
    unsafe {
        require(
            libc::getsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_TYPE,
                (&raw mut kind).cast(),
                &mut bytes,
            ) == 0
                && kind == libc::SOCK_STREAM
                && libc::getsockopt(
                    fd.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    (&raw mut cred).cast(),
                    &mut size,
                ) == 0
                && size as usize == size_of_val(&cred)
                && cred.uid == libc::geteuid()
                && parent > 1
                && cred.pid == parent,
            "unexpected graphics peer",
        )?;
    }
    Ok(File::from(fd.try_clone_to_owned()?).metadata()?.ino())
}

fn prepare(path: &Path) -> Result<()> {
    if let Err(e) = DirBuilder::new().mode(0o700).create(path)
        && e.kind() != ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    check_folder(path)
}

pub(crate) fn sync(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()
}

fn lease(path: &Path, exclusive: bool) -> Result<File> {
    check_folder(path)?;
    let guard = File::open(path)?;
    let mode = if exclusive {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH
    };
    // SAFETY: the file belongs to this call. Never wait for a busy TV.
    if unsafe { libc::flock(guard.as_raw_fd(), mode | libc::LOCK_NB) } != 0 {
        return Err(Error::other("web engine in use"));
    }
    Ok(guard)
}

fn inherit(guard: &File) -> Result<()> {
    // SAFETY: the open file stays alive through exec. Only the owner
    // supervisor retains it, with no inherited handles in the sandbox.
    if unsafe { libc::fcntl(guard.as_raw_fd(), libc::F_SETFD, 0) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) const RESERVE: u64 = 32 << 20;

pub(crate) fn available(dir: &Path) -> Result<u64> {
    let folder = File::open(dir)?;
    let mut info = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the directory is open and the system call writes one statvfs
    // on success. Use the space available without the root reservation.
    let info = unsafe {
        if libc::fstatvfs(folder.as_raw_fd(), info.as_mut_ptr()) < 0 {
            return Err(io::Error::last_os_error());
        }
        info.assume_init()
    };
    let bytes = u128::from(info.f_bavail) * u128::from(info.f_frsize);
    Ok(bytes.min(u128::from(u64::MAX)) as u64)
}

pub(crate) fn check_space(dir: &Path, bytes: u64) -> Result<()> {
    // Room for directory blocks and small files plus TV settings and logs.
    require(
        available(dir)? >= bytes + RESERVE,
        "not enough space for this package",
    )
}

pub(crate) fn sync_tree(path: &Path) -> Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            sync_tree(&entry.path())?;
        }
    }
    sync(path)
}

pub(crate) fn discard(path: &Path) -> Result<()> {
    if path.try_exists()? {
        check_folder(path)?;
        fs::remove_dir_all(path)?;
    }
    Ok(())
}

// The final name remains absent on a short read, bad digest or power loss.
// No existing install is overwritten. An interrupted draft is never runnable.
pub(crate) fn stage<T>(dir: &Path, work: impl FnOnce(&Path) -> Result<(T, PathBuf)>) -> Result<T> {
    let draft = dir.join(".web-incoming");
    discard(&draft)?;
    prepare(&draft)?;
    let result = (|| {
        let (value, dest) = work(&draft)?;
        require(!dest.try_exists()?, "already installed")?;
        sync_tree(&draft)?;
        fs::rename(&draft, dest)?;
        sync(dir)?;
        Ok(value)
    })();
    if result.is_err() {
        discard(&draft)?;
    }
    result
}

impl<'a> Store<'a> {
    pub fn new(root: &'a Path, release: &'a Receipt) -> Self {
        Self {
            root,
            release,
            marks: None,
        }
    }
    /// Let `open` and `ready` skip reading files that passed the complete check since the
    /// TV started and have not changed. The marks are kept in this folder.
    pub fn remembering(mut self, marks: &'a Path) -> Self {
        self.marks = Some(marks);
        self
    }
    pub fn status(&self) -> Result<serde_json::Value> {
        let state = self.state()?;
        let apps = web::apps(self.root)?
            .iter()
            .map(|a| {
                let folder = if a.enabled {
                    a.id.clone()
                } else {
                    format!(".off-{}", a.id)
                };
                let receipt = read_small(&self.root.join(APPS).join(folder).join("receipt"));
                let about = receipt.and_then(|bytes| App::read(&bytes)).ok();
                serde_json::json!({
                    "id":a.id,"title":a.name,"enabled":a.enabled,"online":a.online,
                    "saved_login":a.saved_login,
                    "publisher":about.as_ref().and_then(|a| a.publisher.as_deref()),
                    "version":about.as_ref().and_then(|a| a.version.as_deref()),
                    "opens":about.as_ref().and_then(|a| a.opens.as_deref()),
                    "experimental":about.as_ref().map(|a| a.experimental)
                })
            })
            .collect::<Vec<_>>();
        Ok(
            serde_json::json!({"scope":"this TV","state":state,"apps":apps,"webkit":self.release.engine,
            "display":display(),"payload_bytes":self.release.bytes(),"payload_sha256":self.release.sha256}),
        )
    }
    pub fn lock(&self) -> Result<File> {
        prepare(self.root)?;
        let busy = match lease(self.root, true) {
            Ok(lock) => return Ok(lock),
            Err(e) => e,
        };
        // An idle Settings renderer can yield its shared lease. Signal
        // it on an existing regular file, without touching the payload.
        // Never ask a running Web page to leave, or bypass the real
        // directory lock held until the last GPU process is reaped.
        let Ok(_visit) = self.single_visit() else {
            return Err(busy);
        };
        let Some(signal) = web::graphics_intent(self.root) else {
            return Err(busy);
        };
        if signal.try_lock().is_err() {
            // A shared probe lasts just one unlock. Give it a chance
            // to finish if these two calls landed together.
            std::thread::sleep(std::time::Duration::from_millis(1));
            if signal.try_lock().is_err() {
                return Err(busy);
            }
        }
        // One 250 ms idle check and one 250 ms exit grace, with margin.
        for _ in 0..65 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            if let Ok(lock) = lease(self.root, true) {
                return Ok(lock);
            }
        }
        Err(busy)
    }

    pub(crate) fn reader(&self) -> Result<File> {
        lease(self.root, false)
    }

    pub(crate) fn single_visit(&self) -> Result<File> {
        lease(&self.root.join(ENGINE), true)
    }

    fn location(&self) -> Result<(&'static str, PathBuf)> {
        check_folder(self.root)?;
        let active = self.root.join(ENGINE);
        let disabled = self.root.join(HIDDEN);
        match (active.try_exists()?, disabled.try_exists()?) {
            (true, false) => Ok(("enabled", active)),
            (false, true) => Ok(("disabled", disabled)),
            (false, false) => Err(Error::new(ErrorKind::NotFound, "web engine absent")),
            (true, true) => Err(Error::other("conflicting engine directories")),
        }
    }

    pub fn state(&self) -> Result<&'static str> {
        if !self.root.try_exists()? {
            return Ok("absent");
        }
        match self.location() {
            Ok((text, path)) => {
                check_folder(&path)?;
                if read_small(&path.join("installed"))? != self.release.sha256.as_bytes() {
                    return Ok("incompatible");
                }
                Ok(text)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok("absent"),
            Err(e) => Err(e),
        }
    }

    pub fn check(&self) -> Result<()> {
        let (_, dir) = self.location()?;
        check_folder(&dir)?;
        self.release.check(&dir)?;
        self.check_apps()
    }

    fn check_apps(&self) -> Result<()> {
        let apps = self.root.join(APPS);
        require(!apps.is_symlink(), "invalid web app directory")?;
        let listed = web::apps(self.root)?;
        if apps.try_exists()? {
            check_folder(&apps)?;
            let mut seen = std::collections::BTreeSet::new();
            for entry in fs::read_dir(&apps)? {
                let entry = entry?;
                let name = entry.file_name();
                let name = name.to_str().ok_or(Error::other("invalid app folder"))?;
                let id = name.strip_prefix(".off-").unwrap_or(name);
                require(
                    web::valid_id(id) && seen.insert(id.to_string()),
                    "invalid app inventory",
                )?;
                check_folder(&entry.path())?;
            }
            require(listed.len() == seen.len(), "incomplete app inventory")?;
        }
        for app in listed {
            let name = if app.enabled {
                app.id.clone()
            } else {
                format!(".off-{}", app.id)
            };
            let verified = App::check(&self.root.join(APPS).join(name), &app.id)?;
            require(
                verified.remember.is_none() || self.release.viewer >= 2,
                "target viewer does not support an installed app's saved accounts",
            )?;
        }
        Ok(())
    }

    pub fn install(&self, bytes: impl Read) -> Result<()> {
        require(self.state()? == "absent", "web engine already installed")?;
        stage(self.root, |dir| {
            check_space(dir, self.release.bytes())?;
            self.release.install(dir, bytes)?;
            Ok(((), self.root.join(ENGINE)))
        })
    }

    // The new controller refuses the previous receipt. An interrupted
    // refresh stays unlaunchable until this same transfer completes. Keep
    // the user's disabled state, apps and unrelated extras untouched.
    pub fn refresh(&self, previous: &str, indexes: &str, input: impl Read) -> Result<()> {
        let (_, dir) = self.location()?;
        check_folder(&dir)?;
        require(
            crate::package::digest(previous)
                && previous != self.release.sha256
                && read_small(&dir.join("installed"))? == previous.as_bytes(),
            "expected the previous engine receipt",
        )?;
        let ids = self.release.changes(indexes)?;
        check_space(&dir, ids.iter().map(|&i| self.release.files[i].1).sum())?;
        let draft = self.root.join(".web-incoming");
        discard(&draft)?;
        prepare(&draft)?;
        let result = (|| {
            self.release.prepare_changes(&dir, &draft, &ids, input)?;
            sync_tree(&draft)?;
            for i in ids {
                let name = &self.release.files[i].0;
                fs::create_dir_all(dir.join(name).parent().unwrap())?;
                fs::rename(draft.join(name), dir.join(name))?;
            }
            self.release.stamp_fonts(&dir, None)?;
            sync_tree(&dir)?;
            fs::rename(draft.join("installed"), dir.join("installed"))?;
            sync(&dir)?;
            self.release.check(&dir)
        })();
        discard(&draft)?;
        sync(self.root)?;
        result
    }

    fn upgrade_state(&self, change: &Upgrade<'_>) -> Result<(&'static str, PathBuf, Progress)> {
        let (state, dir) = self.location()?;
        check_folder(&dir)?;
        let other_transfer = self.root.join(".web-incoming");
        require(
            !self.root.join(ENGINE).is_symlink()
                && !self.root.join(HIDDEN).is_symlink()
                && !other_transfer.is_symlink()
                && !other_transfer.try_exists()?
                && self.root.metadata()?.dev() == dir.metadata()?.dev(),
            "invalid engine location",
        )?;
        self.check_apps()?;
        let progress = change.progress(&dir)?;
        Ok((state, dir, progress))
    }

    // Read-only headroom check before SSH sends the first file. On a
    // retry, only the verified draft can contribute reclaimable blocks.
    pub fn upgrade_plan(&self, from: &Receipt) -> Result<serde_json::Value> {
        let change = Upgrade::new(from, self.release)?;
        let (state, _, progress) = self.upgrade_state(&change)?;
        let complete = progress == Progress::Complete;
        let draft = self.root.join(".web-upgrade");
        let mut reclaimable = 0;
        if draft.try_exists()? || draft.is_symlink() {
            change.check_draft(&draft)?;
            for &i in &change.writes {
                let path = draft.join(&self.release.files[i].0);
                if path.try_exists()? {
                    reclaimable += path.symlink_metadata()?.blocks() * 512;
                }
            }
        }
        let free = available(self.root)?;
        let bytes = if complete { 0 } else { change.bytes() };
        let retry = change.retry_reserve(progress);
        let required = if complete { 0 } else { bytes + RESERVE + retry };
        Ok(
            serde_json::json!({"from": from.sha256, "to": self.release.sha256,
            "state": state, "bytes": bytes, "available": free, "reclaimable": reclaimable,
            "required": required, "complete": complete,
            "pending": progress == Progress::Pending, "retry_reserve": retry}),
        )
    }

    // The owner holds the exclusive extras lease. The engine never moves,
    // so its enabled state and every app and account are left in place.
    pub fn upgrade(&self, from: &Receipt, mut input: impl Read) -> Result<()> {
        let change = Upgrade::new(from, self.release)?;
        let (_, dir, progress) = self.upgrade_state(&change)?;
        let draft = self.root.join(".web-upgrade");
        if draft.try_exists()? || draft.is_symlink() {
            change.check_draft(&draft)?;
            discard(&draft)?;
        }
        if progress == Progress::Complete {
            require(input.read(&mut [0])? == 0, "upgrade already complete")?;
            return sync(self.root);
        }
        check_space(self.root, change.bytes() + change.retry_reserve(progress))?;
        prepare(&draft)?;
        let result = (|| {
            change.prepare(&draft, input)?;
            sync_tree(&draft)?;
            fs::rename(draft.join("pending"), dir.join("installed"))?;
            sync(&dir)?;
            for &i in &change.writes {
                let name = &self.release.files[i].0;
                fs::create_dir_all(dir.join(name).parent().unwrap())?;
                fs::rename(draft.join(name), dir.join(name))?;
            }
            for name in &change.removed {
                let path = dir.join(name);
                if path.try_exists()? {
                    fs::remove_file(path)?;
                }
            }
            for name in &change.folders {
                let path = dir.join(name);
                if path.try_exists()? {
                    fs::remove_dir(path)?;
                }
            }
            self.release.stamp_fonts(&dir, Some(from))?;
            sync_tree(&dir)?;
            self.release.verify_contents(&dir)?;
            fs::rename(draft.join("installed"), dir.join("installed"))?;
            sync(&dir)
        })();
        discard(&draft)?;
        sync(self.root)?;
        result
    }

    pub fn add(&self, input: impl BufRead, sha: &str) -> Result<()> {
        require(self.state()? == "enabled", "enable the Web Engine first")?;
        let apps = self.root.join(APPS);
        prepare(&apps)?;
        let list = web::apps(self.root)?;
        require(list.len() < LIMIT, "web app limit reached")?;
        let result = stage(&apps, |dir| {
            check_space(dir, crate::package::MAX_APP)?;
            let app = App::receive(dir, input, sha)?;
            require(
                app.remember.is_none() || self.release.viewer >= 2,
                "this viewer does not support saved accounts",
            )?;
            require(
                !list.iter().any(|a| a.id == app.id),
                "app already installed",
            )?;
            Ok(((), apps.join(app.id)))
        });
        if result.is_err() {
            let _ = fs::remove_dir(&apps);
        }
        result
    }

    pub fn toggle(&self, id: Option<&str>, enable: bool) -> Result<()> {
        let (base, on, off) = match id {
            Some(name) if web::valid_id(name) => (
                self.root.join(APPS),
                name.to_string(),
                format!(".off-{name}"),
            ),
            Some(_) => return Err(Error::other("invalid app ID")),
            None => (self.root.into(), ENGINE.to_string(), HIDDEN.to_string()),
        };
        check_folder(&base)?;
        let (src, dst) = if enable { (off, on) } else { (on, off) };
        require(!base.join(&dst).try_exists()?, "already in requested state")?;
        let dir = base.join(src);
        check_folder(&dir)?;
        if enable {
            match id {
                Some(id) => {
                    App::check(&dir, id)?;
                }
                None => self.release.check(&dir)?,
            }
        }
        fs::rename(dir, base.join(dst))?;
        sync(&base)
    }

    pub fn remove(&self, id: Option<&str>) -> Result<()> {
        let apps = self.root.join(APPS);
        let dir = match id {
            Some(name) if web::valid_id(name) => {
                check_folder(&apps)?;
                let (on, off) = (apps.join(name), apps.join(format!(".off-{name}")));
                let draft = apps.join(".web-incoming");
                // An interrupted update has parts of the app under other names, or all of it. They
                // go first, so that a removal that is interrupted here can be repeated.
                let parts = unfinished(&apps, name)?;
                for part in &parts {
                    discard(part)?;
                }
                if on.try_exists()? {
                    on
                } else if !off.try_exists()? && (draft.try_exists()? || !parts.is_empty()) {
                    // An earlier removal was interrupted after its rename, or the update between its
                    // two. Nothing else is left.
                    discard(&draft)?;
                    let _ = fs::remove_dir(&apps);
                    return sync(self.root);
                } else {
                    off
                }
            }
            Some(_) => return Err(Error::other("invalid app ID")),
            None => {
                require(
                    web::apps(self.root)?.is_empty(),
                    "remove installed web apps first",
                )?;
                discard(&self.root.join(".web-incoming"))?;
                if apps.try_exists()? {
                    check_folder(&apps)?;
                    discard(&apps.join(".web-incoming"))?;
                    fs::remove_dir(&apps)?;
                }
                if self.state()? == "absent" {
                    return sync(self.root);
                }
                self.location()?.1
            }
        };
        check_folder(&dir)?;
        let draft = dir.parent().unwrap().join(".web-incoming");
        discard(&draft)?;
        fs::rename(&dir, &draft)?;
        sync(dir.parent().unwrap())?;
        discard(&draft)?;
        if id.is_some() {
            let _ = fs::remove_dir(&apps);
        }
        sync(self.root)
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        require(web::valid_id(id), "invalid app ID")?;
        let apps = self.root.join(APPS);
        let dir = if apps.join(id).try_exists()? {
            apps.join(id)
        } else {
            apps.join(format!(".off-{id}"))
        };
        // A streaming service has no package. It may even be gone from the list.
        if !dir.try_exists()? {
            return Kept::new(kept::home(), id).forget();
        }
        check_folder(&apps)?;
        check_folder(&dir)?;
        require(
            App::check(&dir, id)?.remember.is_some(),
            "this app has no saved login policy",
        )?;
        crate::profile::clear(&dir)
    }

    pub fn render(&self) -> Result<()> {
        // SAFETY: read only the current parent process ID.
        let parent = unsafe { libc::getppid() };
        require(
            graphics_peer(io::stdin().as_fd(), parent)?
                != graphics_peer(io::stdout().as_fd(), parent)?,
            "separate graphics sockets required",
        )?;
        require(
            lumo_line::graphics::board_matches(),
            "incompatible graphics memory",
        )?;
        let guard = self.reader()?;
        require(self.state()? == "enabled", "web engine unavailable")?;
        let root = self.root.join(ENGINE);
        self.release.check_graphics(&root)?;
        inherit(&guard)?;
        Err(Command::new(root.join(web::GRAPHICS))
            .arg(guard.as_raw_fd().to_string())
            .current_dir(root.join("gpu"))
            .env_clear()
            .exec())
    }

    pub fn open(&self, id: &str) -> Result<()> {
        let lock = self.reader()?;
        require(self.state()? == "enabled", "web engine unavailable")?;
        let visit = self.single_visit()?;
        let dir = self.root.join(ENGINE);
        let seen = self.marks.map(Seen::new);
        self.release.check_once(&dir, seen.as_ref())?;
        let mut launch = Command::new(dir.join("launch"));
        launch
            .env_clear()
            .env("LUMO_WEB_SESSION", "1")
            .current_dir("/");
        if std::env::var_os("LUMO_WEB_REGIONS").is_some_and(|v| v == "1") {
            launch.env("LUMO_WEB_REGIONS", "1");
            if self.release.viewer == 3
                && std::env::var_os("LUMO_WEB_MOTION").is_some_and(|v| v == "1")
            {
                launch.env("LUMO_WEB_MOTION", "1");
            }
        }
        // The base's socket for films, and what its player learned after the first ones. An engine
        // that knows none ignores both. TZ is the TV's time zone, for the pages.
        for name in ["LUMO_WEB_MOVIE", "LUMO_WEB_MOVIE_ALSO", "TZ"] {
            if let Some(value) = std::env::var_os(name) {
                launch.env(name, value);
            }
        }
        if id != CHECK {
            require(web::valid_id(id), "invalid app ID")?;
            let folder = self.root.join(APPS).join(id);
            // An app with a package comes first, as in the Hub.
            if !folder.try_exists()?
                && let Some(app) = service::find(id)
            {
                require(knows(&dir, TV_PAGE)?, "this app needs a newer Web Engine")?;
                require(
                    !app.webgl || dir.join(WEBGL).is_file(),
                    "this app needs a Web Engine with WebGL",
                )?;
                return service::open(launch, &app);
            }
            check_folder(folder.parent().unwrap())?;
            check_folder(&folder)?;
            let app = App::check_once(&folder, id, seen.as_ref())?;
            if app.online {
                launch.env("LUMO_WEB_ONLINE", "1");
            }
            launch.env("LUMO_WEB_APP", id);
            if let Some(site) = &app.opens {
                // Before that, an engine would show the app's own page, which says that the
                // service can't be reached.
                require(
                    knows(&dir, WEBSITE)?,
                    "this app needs a newer Web Engine to open its website",
                )?;
                launch.env(WEBSITE, site);
            }
            if let Some(site) = app.remember {
                // Keep the owner lock here for the whole visit. No browser
                // process gets a path or file handle for the saved session.
                return crate::profile::visit(launch, id, &site, &folder, lock);
            }
        }
        // The privileged supervisor alone keeps this lock. Bubblewrap and
        // the unprivileged children start with a fixed descriptor list.
        inherit(&lock)?;
        inherit(&visit)?;
        Err(launch.exec())
    }
}

/// How `web/runtime/launch.c` hears the address that an app `opens`.
pub(crate) const WEBSITE: &str = "LUMO_WEB_OPENS";

#[cfg(test)]
mod website_tests {
    use super::*;
    use crate::tests::Trial;

    #[test]
    fn only_an_engine_that_knows_websites_opens_one() {
        let t = Trial::new();
        let launcher = t.dir.join("launch");
        assert!(knows(&t.dir, WEBSITE).is_err());
        fs::write(&launcher, "LUMO_WEB_APP\0LUMO_WEB_ONLINE\0").unwrap();
        assert!(!knows(&t.dir, WEBSITE).unwrap());
        fs::write(&launcher, "LUMO_WEB_APP\0LUMO_WEB_OPENS\0").unwrap();
        assert!(knows(&t.dir, WEBSITE).unwrap());
        // The source that this name comes from.
        let source = include_str!("../runtime/launch.c");
        assert!(source.contains(&format!("getenv(\"{WEBSITE}\")")));
    }
}

#[cfg(test)]
mod graphics_peer_tests {
    use super::*;
    use crate::tests::Trial;
    use std::os::unix::net::{UnixDatagram, UnixListener};

    #[test]
    fn only_unnamed_streams_from_the_expected_owner_process_qualify() {
        let parent = std::process::id() as libc::pid_t;
        let check = |stream: &UnixStream| graphics_peer(stream.as_fd(), parent);
        let (commands, _other) = UnixStream::pair().unwrap();
        let (flips, _receiver) = UnixStream::pair().unwrap();
        let id = check(&commands).unwrap();
        assert_eq!(id, check(&commands.try_clone().unwrap()).unwrap());
        assert_ne!(id, check(&flips).unwrap());
        for wrong in [0, 1, parent + 1] {
            assert!(graphics_peer(commands.as_fd(), wrong).is_err());
        }
        let (datagram, _peer) = UnixDatagram::pair().unwrap();
        assert!(graphics_peer(datagram.as_fd(), parent).is_err());

        let t = Trial::new();
        let dir = File::open(&t.dir).unwrap();
        assert!(graphics_peer(dir.as_fd(), parent).is_err());
        let path = t.dir.join("named");
        let listener = UnixListener::bind(&path).unwrap();
        let sender = UnixStream::connect(path).unwrap();
        let (receiver, _) = listener.accept().unwrap();
        assert!(check(&sender).is_err());
        assert!(check(&receiver).is_err());
    }
}
