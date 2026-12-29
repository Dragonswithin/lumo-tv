// SPDX-License-Identifier: GPL-2.0-or-later
//! Puts the question at the start onto the system partition, and takes it away again.
//!
//! It is one new file and one new line in a script, see `hook`. Beside the file come the keys of
//! Lumo's own login, see `login`. The rest of the partition is never written, whatever happens to
//! Lumo later. Each step replaces a file as a whole, so the
//! TV starts with the old or the new one after a power cut, and both are good: the program is
//! there before the line that asks for it, and it goes after the line.
//!
//! The partition is only writable meanwhile. While Lumo runs, the calling program has to see
//! the original first (`cover::lift`). It must not be the installed file itself when that one
//! goes: the kernel closes a partition only when no deleted file on it is still in use.
use crate::cover::mount;
use crate::{archive, hook};
use std::fs::{self, File, FileTimes, Metadata, Permissions};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

const DRAFT: &str = "new";
const FOLDER_RIGHTS: u32 = 0o755;

/// Whether the TV asks at its start.
pub fn is_there(system: &Path) -> bool {
    let script = fs::read(system.join(hook::SCRIPT)).unwrap_or_default();
    hook::remove(&script).is_some() && system.join(hook::PROGRAM).is_file()
}

/// An error if this TV has a script that `install` does not know. This only reads.
pub fn check(system: &Path) -> Result<()> {
    let script = system.join(hook::SCRIPT);
    let about = script.symlink_metadata()?;
    if !about.is_file() || about.nlink() != 1 {
        return Err(unknown(&script));
    }
    let folder = system.join(hook::FOLDER);
    match folder.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => (),
        Err(error) => return Err(error),
        Ok(_) => archive::check_folder(&folder)?,
    }
    let now = fs::read(&script)?;
    match hook::remove(&now).or_else(|| hook::add(&now)) {
        Some(_) => Ok(()),
        None => Err(unknown(&script)),
    }
}

/// An interrupted first installation may have placed its own starter
/// before adding the line, or the line before adding the login. Never
/// adopt another installation or replace the owner's files.
pub fn first_check(system: &Path, program: &[u8]) -> Result<()> {
    let folder = system.join(hook::FOLDER);
    match folder.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(_) => archive::check_folder(&folder)?,
    }
    let installed = is_there(system);
    for item in fs::read_dir(&folder)? {
        let path = item?.path();
        let info = path.symlink_metadata()?;
        let matches = match path.file_name().and_then(|s| s.to_str()) {
            Some("access") if installed => {
                archive::check_folder(&path)?;
                true
            }
            _ if !info.is_file() || info.nlink() != 1 || info.mode() & 0o022 != 0 => false,
            Some("lumo-start") => info.len() == program.len() as u64 && fs::read(&path)? == program,
            Some("lumo-start.new") => {
                info.len() <= program.len() as u64 && program.starts_with(&fs::read(&path)?)
            }
            Some("startup.part") => {
                let script = fs::read(system.join(hook::SCRIPT))?;
                let content = hook::add(&script).ok_or_else(|| unknown(&path))?;
                info.len() <= content.len() as u64 && content.starts_with(&fs::read(&path)?)
            }
            _ => false,
        };
        if !matches {
            return Err(Error::other(
                "an existing system folder needs the owner's attention",
            ));
        }
    }
    Ok(())
}

/// Let the TV ask `program` at its start. A second time only writes what is different.
pub fn install(system: &Path, program: &[u8]) -> Result<()> {
    check(system)?;
    let script = system.join(hook::SCRIPT);
    let before = fs::read(&script)?;
    let about = fs::metadata(&script)?;
    let changed = match hook::remove(&before) {
        Some(_) => None,
        None => Some(hook::add(&before).ok_or_else(|| unknown(&script))?),
    };
    let place = system.join(hook::PROGRAM);
    let is_same = fs::read(&place).is_ok_and(|installed| installed == program);
    if is_same && changed.is_none() {
        return Ok(());
    }
    writable(system, || {
        let folder = system.join(hook::FOLDER);
        if !folder.is_dir() {
            fs::create_dir(&folder)?;
        }
        fs::set_permissions(&folder, Permissions::from_mode(FOLDER_RIGHTS))?;
        File::open(system)?.sync_all()?;
        if !is_same {
            replace(&place, program, FOLDER_RIGHTS, None)?;
        }
        match changed {
            Some(changed) => replace(&script, &changed, about.mode(), Some(&about)),
            None => Ok(()),
        }
    })
}

/// Take the line and the program away. The script is as it was before `install`.
pub fn remove(system: &Path) -> Result<()> {
    check(system)?;
    let script = system.join(hook::SCRIPT);
    let now = fs::read(&script)?;
    let about = fs::metadata(&script)?;
    let before = match hook::remove(&now) {
        Some(before) => Some(before),
        // It has been removed already, or somebody has changed the script.
        None if hook::add(&now).is_some() => None,
        None => return Err(unknown(&script)),
    };
    writable(system, || {
        if let Some(before) = before {
            replace(&script, &before, about.mode(), Some(&about))?;
        }
        let folder = system.join(hook::FOLDER);
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        File::open(system)?.sync_all()
    })
}

fn unknown(script: &Path) -> Error {
    let text = format!("{} is not the expected script", script.display());
    Error::new(ErrorKind::InvalidData, text)
}

/// Do something while the system partition can be written.
pub fn writable(system: &Path, change: impl FnOnce() -> Result<()>) -> Result<()> {
    mount(None, system, libc::MS_REMOUNT | libc::MS_RELATIME)?;
    let done = change();
    // SAFETY: This call has no conditions.
    unsafe { libc::sync() };
    let closed = mount(
        None,
        system,
        libc::MS_REMOUNT | libc::MS_RELATIME | libc::MS_RDONLY,
    );
    done.and(closed)
}

/// Have the kernel forget what it has read, so that the next reading comes from the card. Only root
/// can do that. In a test the reading comes from the memory.
pub(crate) fn forget() {
    let _ = fs::write("/proc/sys/vm/drop_caches", "3");
}

/// Put `bytes` into the place of a file. The new one is on the card, and has been read from there,
/// before the old one goes.
/// With `like` it also gets the owner and the time of the old one.
pub(crate) fn replace(
    path: &Path,
    bytes: &[u8],
    rights: u32,
    like: Option<&Metadata>,
) -> Result<()> {
    // Never borrow an adjacent name in the owner's bin directory.
    // The script and Lumo's private draft are on the same file system.
    let draft = if path.ends_with(hook::SCRIPT) {
        let system = path
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| unknown(path))?;
        system.join(hook::FOLDER).join("startup.part")
    } else {
        path.with_extension(DRAFT)
    };
    // A previous interrupted write must never cause us to truncate the
    // target of a link, or expose the new key before setting its mode.
    match fs::remove_file(&draft) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => (),
    }
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft)?;
    file.write_all(bytes)?;
    if let Some(like) = like {
        std::os::unix::fs::fchown(&file, Some(like.uid()), Some(like.gid()))?;
        file.set_times(FileTimes::new().set_modified(like.modified()?))?;
    }
    file.set_permissions(Permissions::from_mode(rights & 0o777))?;
    file.sync_all()?;
    forget();
    if fs::read(&draft)? != bytes {
        let text = format!("the card has changed {}", draft.display());
        return Err(Error::new(ErrorKind::InvalidData, text));
    }
    fs::rename(&draft, path)?;
    path.parent()
        .map_or(Ok(()), |folder| File::open(folder)?.sync_all())
}
