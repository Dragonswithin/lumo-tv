// SPDX-License-Identifier: GPL-2.0-or-later
//! The release of Lumo on a system partition that has nothing else, and how another one takes its
//! place.
//!
//! | In `FOLDER` | What it is |
//! |---|---|
//! | `r-NAME` | a whole release, a folder as `tree.sh` makes it |
//! | `current` | a link to the one that the TV starts |
//! | `next` | a link to one that the TV starts a single time, instead |
//! | `access` | the owner's keys and the key of the TV, see `login` |
//!
//! `offer` writes a new release beside the running one. It can make space first by reclaiming
//! known releases outside the current, running and pending selections. `begin` removes the trial
//! link before running that release once, so the start
//! after that has the old one again. Only `settle`, by hand or after a healthy trial,
//! makes it the one that starts. It deletes other recognized releases. `replace` is for
//! first installation and restore, when no standalone release is running.
//!
//! A release is written under a name that nobody starts, read back from the card and compared
//! before it gets its own. All links change in one step. So the TV has a whole release after a
//! power cut at any moment.
use crate::{archive, cover, install, restart};
use std::fs::{self, File, Permissions};
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};

/// On the system partition.
pub const FOLDER: &str = "lumo";
const CURRENT: &str = "current";
const NEXT: &str = "next";
const BEGIN: &str = "r-";
/// A release until it is complete, and a link until it is in its place.
const DRAFT: &str = "new.part";
const LINK: &str = "link.part";
/// In a release: its name, see `tree.sh`.
const NAME: &str = "etc/version";
/// Allow the same version beside two selected copies. Never reuse an occupied slot.
const AGAIN: [&str; 3] = ["", "-2", "-3"];

fn bad(what: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidData, what.into())
}

/// The release that starts now. It is whole, and nobody but root can have changed it. `system`
/// is the system partition here and below.
pub fn begin(system: &Path) -> Result<PathBuf> {
    let folder = system.join(FOLDER);
    if let Ok(next) = named(&folder, NEXT) {
        let gone = install::writable(system, || {
            fs::remove_file(folder.join(NEXT))?;
            keep(&folder)
        });
        // If the link cannot go, the TV would start this release again and again.
        if gone.is_ok() && cover::check(&next).is_ok() {
            return Ok(next);
        }
    }
    let release = named(&folder, CURRENT)?;
    cover::check(&release).map(|()| release)
}

/// The release that a link names.
fn named(folder: &Path, link: &str) -> Result<PathBuf> {
    let target = fs::read_link(folder.join(link))?;
    match is_name(&target) {
        true => Ok(folder.join(target)),
        false => Err(bad(format!("{} is no release", target.display()))),
    }
}

fn is_name(path: &Path) -> bool {
    let mut parts = path.components();
    let first = matches!(parts.next(), Some(Component::Normal(name))
        if name.to_str().is_some_and(|name| name.starts_with(BEGIN)));
    first && parts.next().is_none()
}

/// Whether the TV starts a release from here at all.
pub fn is_there(system: &Path) -> bool {
    named(&system.join(FOLDER), CURRENT).is_ok_and(|release| release.is_dir())
}

/// Whether the TV runs a release from here, so Lumo is its only system. `seen` is where the system
/// partition usually is.
pub fn is_alone(seen: &Path) -> bool {
    cover::is_laid(seen) && running(&seen.join(cover::ORIGINAL), seen).is_ok()
}

/// The name of the version in a folder, as far as it has one.
pub fn version(tree: &Path) -> Option<String> {
    good_name(&fs::read_to_string(tree.join(NAME)).ok()?)
}

/// The name of the version in an archive.
pub fn version_in(archive: &[u8]) -> Result<String> {
    Ok(archive::Release::parse(archive, archive::Layout::Owner)?.version)
}

fn good_name(text: &str) -> Option<String> {
    let name = text.trim();
    let is_good = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric());
    is_good.then(|| name.into())
}

/// The release that `tree` shows, for example the one over `/system`. A mount shows the same
/// folder of the card.
pub fn running(system: &Path, tree: &Path) -> Result<PathBuf> {
    let same = |path: &Path| {
        fs::metadata(path)
            .map(|about| (about.dev(), about.ino()))
            .ok()
    };
    let wanted = same(tree);
    releases(&system.join(FOLDER))?
        .into_iter()
        .find(|release| wanted.is_some() && same(release) == wanted)
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "no release from here runs"))
}

/// The release that only the next start has, if there is one.
pub fn next(system: &Path) -> Option<PathBuf> {
    named(&system.join(FOLDER), NEXT).ok()
}

/// Whether the next start has another release than the ones after it.
pub fn has_next(system: &Path) -> bool {
    next(system).is_some()
}

/// Whether `release` is the one that starts each time.
pub fn is_kept(system: &Path, release: &Path) -> bool {
    named(&system.join(FOLDER), CURRENT).is_ok_and(|kept| kept == release)
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Trial {
    End,
    Waiting,
    Count,
}

/// Both ends of a live trial must be known. A waiting release can be
/// withdrawn, so the same login must still be able to resume watching.
pub(crate) fn trial(system: &Path, running: &Path) -> Result<Trial> {
    let folder = system.join(FOLDER);
    let kept = named(&folder, CURRENT)?;
    if running == kept {
        return Ok(Trial::End);
    }
    if pending(&folder)?.is_some() {
        return Ok(Trial::Waiting);
    }
    archive::check_folder(&kept)?;
    archive::check_folder(running)?;
    Ok(if removes_player(system, running)? {
        Trial::End
    } else {
        Trial::Count
    })
}

/// The settler checks again under the release lock. Only an eligible
/// trial with no waiting release may replace the return path.
pub fn unattended_trial(system: &Path, running: &Path) -> Result<bool> {
    Ok(trial(system, running)? == Trial::Count)
}

fn releases(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for file in fs::read_dir(folder)? {
        let file = file?;
        if is_name(Path::new(&file.file_name())) && file.file_type()?.is_dir() {
            found.push(file.path());
        }
    }
    Ok(found)
}

/// The first program accepts older names too. Automatic cleanup is narrower.
/// An archive writes its 12 digit name and a trailing newline to etc/version.
/// Check the name, the private directories and ordinary files before moving
/// anything. A partial or unfamiliar tree is left to its owner.
fn installed_slot(path: &Path) -> bool {
    let Some(name) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(BEGIN))
    else {
        return false;
    };
    let id = name
        .strip_suffix("-2")
        .or_else(|| name.strip_suffix("-3"))
        .unwrap_or(name);
    let receipt = path.join(NAME);
    id.len() == 12
        && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && [path, &path.join("etc"), &path.join("bin")]
            .into_iter()
            .all(|dir| archive::check_folder(dir).is_ok())
        && path
            .join("bin/lumo-base")
            .symlink_metadata()
            .is_ok_and(|file| file.is_file())
        && receipt
            .symlink_metadata()
            .is_ok_and(|file| file.is_file() && file.len() == 13)
        && fs::read_to_string(receipt).is_ok_and(|text| text == format!("{id}\n"))
}

/// Only an absent link means no trial. A malformed or unreadable one is
/// never permission to clear space for a live update.
fn pending(folder: &Path) -> Result<Option<PathBuf>> {
    match named(folder, NEXT) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

/// Only the releases outside this list may go. If the list cannot
/// be established, a live update must stop before touching any tree.
fn selected(folder: &Path, running: Option<&Path>) -> Result<Vec<PathBuf>> {
    let mut keep = vec![named(folder, CURRENT)?];
    keep.extend(pending(folder)?);
    keep.extend(running.map(Path::to_path_buf));
    for path in &keep {
        archive::check_folder(path)?;
    }
    Ok(keep)
}

/// Move a known stale release to the reserved draft name before removing
/// its first file. A cut during deletion then leaves an identifiable draft.
fn reclaim(folder: &Path, protected: &[PathBuf]) -> Result<()> {
    let draft = folder.join(DRAFT);
    remove(&draft)?;
    for other in releases(folder)? {
        if !protected.contains(&other) && installed_slot(&other) {
            fs::rename(&other, &draft)?;
            remove(&draft)?;
        }
    }
    Ok(())
}

/// Write the release of an archive beside the one that runs, and start it a single time. The
/// answer is its folder.
pub fn offer(system: &Path, archive: &[u8], running: &Path) -> Result<PathBuf> {
    let _lock = update_lock(system)?;
    bring(system, archive, NEXT, Some(running))
}

/// The menu, an owner deployment and a manual decision share the
/// same next link. Keep the lock until any refusal has been withdrawn.
fn update_lock(system: &Path) -> Result<File> {
    let file = File::open(system.join(FOLDER))?;
    file.try_lock()
        .map_err(|_| bad("another update is in progress"))?;
    Ok(file)
}

/// The running and kept releases must be the same, with no pending
/// trial. A broken link is not permission to overwrite it.
pub fn can_update(system: &Path, running: &Path) -> Result<()> {
    if !is_kept(system, running) || pending(&system.join(FOLDER))?.is_some() {
        return Err(bad("keep or discard the previous trial first"));
    }
    Ok(())
}

/// Recheck immediately before the first write and again when asking
/// for the restart. Never discard any other version's pending trial.
pub fn deploy(system: &Path, bytes: &[u8], running: &Path, base: &Path, mode: &str) -> Result<()> {
    let archive = archive::Release::parse(bytes, archive::Layout::Owner)?;
    if mode == restart::STANDBY && !archive.standby_ready() {
        return Err(bad("this release needs the TV switched on"));
    }
    archive.same_owner(running)?;
    archive.check_removal_from(running)?;
    let folder = system.join(FOLDER);
    let _lock = update_lock(system)?;
    can_update(system, running)?;
    if restart::before_update(base)? != mode {
        return Err(bad("power changed before writing the release"));
    }
    let mut release = PathBuf::new();
    install::writable(system, || {
        release = write(&folder, &archive, Some(running))?;
        can_update(system, running)?;
        point(&folder, NEXT, &release)
    })?;
    match restart::after_update(base, mode) {
        Ok(()) => Ok(()),
        Err(error) => {
            withdraw(system, running, &release)?;
            Err(error)
        }
    }
}

fn withdraw(system: &Path, running: &Path, trial: &Path) -> Result<()> {
    let folder = system.join(FOLDER);
    install::writable(system, || {
        if !is_kept(system, running)
            || pending(&folder)?.as_deref() != Some(trial)
            || running == trial
        {
            return Err(bad("the pending release changed"));
        }
        fs::remove_file(folder.join(NEXT))?;
        keep(&folder)?;
        remove(trial)?;
        keep(&folder)
    })
}

/// Put the release of an archive into the place of the present one, which goes at once. No
/// release may run.
pub fn replace(system: &Path, archive: &[u8]) -> Result<PathBuf> {
    let release = bring(system, archive, CURRENT, None)?;
    settle(system, &release)?;
    Ok(release)
}

fn bring(system: &Path, archive: &[u8], link: &str, running: Option<&Path>) -> Result<PathBuf> {
    let archive = archive::Release::parse(archive, archive::Layout::Owner)?;
    let folder = system.join(FOLDER);
    if let Some(current) = running {
        archive.same_owner(current)?;
        // The kept release decides whether confirmation removes Player.
        // A trial may be running in its place.
        archive.check_removal_from(&named(&folder, CURRENT)?)?;
    }
    let mut release = PathBuf::new();
    install::writable(system, || {
        release = write(&folder, &archive, running)?;
        point(&folder, link, &release)
    })?;
    Ok(release)
}

fn write(folder: &Path, archive: &archive::Release<'_>, running: Option<&Path>) -> Result<PathBuf> {
    match fs::create_dir(folder) {
        // The login that this runs in can have any `umask`.
        Ok(()) => fs::set_permissions(folder, Permissions::from_mode(0o755))?,
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        Err(_) => {}
    }
    archive::check_folder(folder)?;
    let draft = folder.join(DRAFT);
    match selected(folder, running) {
        Ok(keep) => reclaim(folder, &keep)?,
        Err(error) if running.is_some() => return Err(error),
        // First install and restore can lack a usable current selection.
        // Keep all existing releases until the replacement is complete.
        Err(_) => remove(&draft)?,
    }
    let release = AGAIN
        .map(|end| folder.join(format!("{BEGIN}{}{end}", archive.version)))
        .into_iter()
        .find(|place| {
            place
                .symlink_metadata()
                .is_err_and(|e| e.kind() == ErrorKind::NotFound)
        })
        .ok_or_else(|| bad("no name is free"))?;
    let whole = archive
        .unpack(&draft)
        .and_then(|()| cover::check(&draft))
        .and_then(|()| {
            // SAFETY: The call takes nothing and gives nothing.
            unsafe { libc::sync() };
            // Without this the comparison is still one with the kernel's memory.
            install::forget();
            archive.compare(&draft)
        });
    if let Err(error) = whole {
        remove(&draft)?;
        return Err(error);
    }
    fs::rename(&draft, &release)?;
    keep(folder)?;
    Ok(release)
}

/// Let a link name this release.
fn point(folder: &Path, link: &str, release: &Path) -> Result<()> {
    let name = release.file_name().ok_or_else(|| bad("no release"))?;
    let draft = folder.join(LINK);
    let _ = fs::remove_file(&draft);
    symlink(name, &draft)?;
    fs::rename(&draft, folder.join(link))?;
    keep(folder)
}

/// Only compare complete releases. A missing mount or unreadable bin
/// directory must never count as a request to remove a sign-in.
pub fn has_player(release: &Path) -> Result<bool> {
    let bin = release.join("bin");
    if !bin.symlink_metadata()?.is_dir() || !bin.join("lumo-base").symlink_metadata()?.is_file() {
        return Err(bad("Cannot check the installed apps."));
    }
    match bin.join("lumo-player").symlink_metadata() {
        Ok(file) if file.is_file() => Ok(true),
        Ok(_) => Err(bad("Cannot check Lumo Player.")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Opening an update page or trying a release never changes the login.
pub fn removes_player(system: &Path, release: &Path) -> Result<bool> {
    let current = named(&system.join(FOLDER), CURRENT)?;
    Ok(current != release && has_player(&current)? && !has_player(release)?)
}

/// Keep the six earlier names together for readers already installed.
/// A Player that saves Assistant Access needs the full list.
pub(crate) const PLAYER_LOGINS: &str =
    "session.json session.new music.json music.new photos.json photos.new";
pub(crate) const PLAYER_DATA: &str =
    "session.json session.new music.json music.new photos.json photos.new access.json access.new";

/// The previous Player has stopped. Remove just its known files
/// and the empty folder. Reject unexpected contents before deleting
/// anything. Parental controls belong to the TV and survive removal.
fn forget_player(data: &Path, user: u32) -> Result<()> {
    let folder = data.join("lumo-player");
    let dir = match File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(&folder)
    {
        Ok(dir) => dir,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let meta = dir.metadata()?;
    if meta.uid() != user || meta.mode() & 0o7777 != 0o700 {
        return Err(bad("Check the private Lumo Player folder."));
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(&folder)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        let name = entry.file_name();
        if !PLAYER_DATA
            .split_ascii_whitespace()
            .any(|file| name == file)
            || !meta.is_file()
            || meta.uid() != user
            || meta.nlink() != 1
        {
            return Err(bad("Unexpected data in the Lumo Player folder."));
        }
        names.push(entry.path());
    }
    for path in names {
        fs::remove_file(path)?;
    }
    dir.sync_all()?;
    fs::remove_dir(folder)?;
    keep(data)
}

fn approval(system: &Path, release: &Path, remove_player: bool) -> Result<()> {
    if removes_player(system, release)? != remove_player {
        return Err(bad(
            "Confirm removal only for a version that removes Lumo Player.",
        ));
    }
    Ok(())
}

/// Start this release from now on and clear other recognized releases.
/// Restore uses this after it has already installed a current release.
/// There is no implicit permission to erase an account.
pub fn settle(system: &Path, release: &Path) -> Result<()> {
    settle_update(system, release, None)
}

/// A folder is supplied only for a separately confirmed removal. The
/// caller has already verified the running release, uptime and Base.
/// Finish erasing before making the new selection durable. A power
/// cut after consent can leave the former app signed out.
pub fn settle_update(system: &Path, release: &Path, erase: Option<&Path>) -> Result<()> {
    guarded_settle(system, release, erase, || Ok(()))
}

/// The automatic decision needs one final live check under the same
/// lock as Keep, Discard and installation, before any writable mount.
pub fn guarded_settle(
    system: &Path,
    release: &Path,
    erase: Option<&Path>,
    verify: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let _lock = update_lock(system)?;
    verify()?;
    let folder = system.join(FOLDER);
    install::writable(system, || {
        archive::check_folder(&folder)?;
        approval(system, release, erase.is_some())?;
        if let Some(data) = erase {
            forget_player(data, lumo_line::player::USER)?;
        }
        if !is_kept(system, release) {
            point(&folder, CURRENT, release)?;
        }
        // Keeping a release or discarding a trial deliberately clears next.
        // Never reclaim its target if removing that link failed.
        match fs::remove_file(folder.join(NEXT)) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let _ = fs::remove_file(folder.join(LINK));
        reclaim(&folder, &[release.to_path_buf()])?;
        keep(&folder)
    })
}

/// Delete a folder that may be missing.
fn remove(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The new names are on the card when this returns.
fn keep(folder: &Path) -> Result<()> {
    File::open(folder)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staged_release_or_another_writer_stops_an_update() {
        let system = std::env::temp_dir().join(format!("lumo-update-lock-{}", std::process::id()));
        let folder = system.join(FOLDER);
        let running = folder.join("r-current");
        fs::create_dir_all(&running).unwrap();
        symlink("r-current", folder.join(CURRENT)).unwrap();
        assert!(can_update(&system, &running).is_ok());
        assert!(can_update(&system, &folder.join("r-trial")).is_err());
        let lock = update_lock(&system).unwrap();
        assert!(update_lock(&system).is_err());
        drop(lock);
        assert!(update_lock(&system).is_ok());
        for target in ["r-missing", "../other"] {
            symlink(target, folder.join(NEXT)).unwrap();
            assert!(can_update(&system, &running).is_err());
            assert_eq!(fs::read_link(folder.join(NEXT)).unwrap(), Path::new(target));
            fs::remove_file(folder.join(NEXT)).unwrap();
        }
        fs::remove_dir_all(system).unwrap();
    }

    #[test]
    fn player_removal_needs_a_real_change_and_the_right_decision() {
        let root = std::env::temp_dir().join(format!("lumo-player-removal-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let old = root.join("lumo/r-first");
        let new = root.join("lumo/r-trial");
        for release in [&old, &new] {
            fs::create_dir_all(release.join("bin")).unwrap();
            fs::write(release.join("bin/lumo-base"), "test").unwrap();
        }
        symlink("r-first", root.join("lumo/current")).unwrap();
        let check = |target: &Path, wanted: bool| {
            assert!(approval(&root, target, wanted).is_ok());
            assert!(approval(&root, target, !wanted).is_err());
        };
        check(&new, false);
        assert!(unattended_trial(&root, &new).unwrap());
        assert!(!unattended_trial(&root, &old).unwrap());
        assert_eq!(trial(&root, &old).unwrap(), Trial::End);
        for link in ["r-future", "../broken"] {
            symlink(link, root.join("lumo/next")).unwrap();
            assert!(!unattended_trial(&root, &new).unwrap_or(false));
            if link == "r-future" {
                assert_eq!(trial(&root, &new).unwrap(), Trial::Waiting);
            } else {
                assert!(trial(&root, &new).is_err());
            }
            fs::remove_file(root.join("lumo/next")).unwrap();
            assert_eq!(trial(&root, &new).unwrap(), Trial::Count);
        }
        // A failed live proof returns before the writable mount or any deletion.
        let failed = guarded_settle(&root, &new, None, || {
            assert!(update_lock(&root).is_err());
            Err(bad("no picture"))
        });
        assert_eq!(failed.unwrap_err().to_string(), "no picture");
        assert!(is_kept(&root, &old));
        fs::write(old.join("bin/lumo-player"), "installed").unwrap();
        check(&new, true);
        assert!(!unattended_trial(&root, &new).unwrap());
        assert_eq!(trial(&root, &new).unwrap(), Trial::End);
        check(&old, false);
        let file = new.join("bin/lumo-player");
        fs::write(&file, "updated").unwrap();
        check(&new, false);
        fs::remove_file(&file).unwrap();
        symlink("missing", &file).unwrap();
        for consent in [true, false] {
            assert!(approval(&root, &new, consent).is_err());
            assert!(approval(&root, &root.join("lumo/r-absent"), consent).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn player_removal_clears_only_its_private_leaf_files() {
        let data = std::env::temp_dir().join(format!("lumo-player-data-{}", std::process::id()));
        fs::create_dir(&data).unwrap();
        let user = data.metadata().unwrap().uid();
        let app = data.join("lumo-player");
        let own = data.join("lumo-player-owner");
        fs::create_dir(&own).unwrap();
        fs::write(own.join("session.json"), "protected").unwrap();
        symlink(&own, &app).unwrap();
        assert!(forget_player(&data, user).is_err());
        fs::remove_file(&app).unwrap();
        fs::create_dir(&app).unwrap();
        let file = app.join("session.json");
        let pending = app.join("session.new");
        fs::write(&file, "sample").unwrap();
        fs::set_permissions(&app, Permissions::from_mode(0o750)).unwrap();
        assert!(forget_player(&data, user).is_err());
        fs::set_permissions(&app, Permissions::from_mode(0o700)).unwrap();
        assert!(forget_player(&data, user.wrapping_add(1)).is_err());
        let extras = [
            "music.json",
            "music.new",
            "photos.json",
            "photos.new",
            "access.json",
            "access.new",
        ];
        for name in extras {
            fs::write(app.join(name), "saved").unwrap();
        }
        let other = app.join("unknown");
        fs::write(&other, "keep").unwrap();
        assert!(forget_player(&data, user).is_err());
        for name in extras {
            assert_eq!(fs::read(app.join(name)).unwrap(), b"saved");
        }
        fs::remove_file(&other).unwrap();
        symlink(own.join("session.json"), &pending).unwrap();
        assert!(forget_player(&data, user).is_err());
        fs::remove_file(&pending).unwrap();
        fs::hard_link(&file, &pending).unwrap();
        assert!(forget_player(&data, user).is_err());
        fs::remove_file(&pending).unwrap();
        fs::write(&pending, "interrupted").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"sample");
        forget_player(&data, user).unwrap();
        forget_player(&data, user).unwrap();
        assert!(!app.exists());
        assert_eq!(fs::read(own.join("session.json")).unwrap(), b"protected");
        fs::remove_dir_all(data).unwrap();
    }
}
