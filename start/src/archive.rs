// SPDX-License-Identifier: GPL-2.0-or-later
//! The exact uncompressed ustar format written by tree.sh and the release builder.
//! Validate a complete bounded snapshot, including bytes past the version,
//! before writing a single member. The inventory has two exclusive layouts.
use ring::digest::{self, SHA256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::Path;

const BLOCK: usize = 512;
const RECORD: usize = BLOCK * 20;
pub(crate) const LIMIT: usize = 64 << 20;
const VERSION: &str = "etc/version";
const WITHDRAWN: &str = include_str!("../withdrawn.txt");
const LOGIN: &str = "bin/clean_debug_log.sh";
const ORIGINAL_LOGIN: &[u8] = b"#!/sbin/ash\n/system/bin/lumo-start login &\nexec /system/bin/lumo-start inside /system/bin/clean_debug_log.sh\n";
const OWNER_LOGIN: &[u8] = b"#!/sbin/ash\nexec /system/bin/lumo-start login\n";
const PRIVATE: [&str; 3] = [
    "bin/wifi/bcm43569a2-firmware.bin",
    "bin/wifi/bcm43569a2.nvm",
    "owner/authorized_keys",
];
const DIRECTORIES: [&str; 5] = ["", "bin", "etc", "etc/licenses", "original"];
const PROGRAMS: [&str; 7] = [
    "bin/lumo-base",
    "bin/lumo-net",
    "bin/lumo-phone",
    "bin/lumo-cast",
    "bin/lumo-start",
    "bin/lumo-fallback",
    "bin/lumo-hostkey",
];
const DATA: [&str; 3] = [
    "etc/licenses/Dropbear-LICENSE",
    "etc/licenses/musl-COPYRIGHT",
    VERSION,
];
const LINKS: [(&str, &str); 3] = [
    ("bin/run_plfapp.sh", "lumo-base"),
    ("bin/lumo-shell", "lumo-start"),
    ("etc/resolv.conf", "/tmp/lumo-net/resolv.conf"),
];
const LIBRARY: &str = "bin/libcast_lumo.so";
const NOTICE: &str = "etc/licenses/FFmpeg-LICENSE";
const ADDITIONS: &str = "etc/additions.sha256";
const PLAYER: &str = "bin/lumo-player";
const PLAYER_NOTICE: &str = "etc/licenses/Player-CA-COPYRIGHT";

// Check both programs against one another. A permanent USB reader
// must still be able to accept a later matched pair.
fn player_protocol(file: Option<&Member<'_>>) -> Result<[u8; 4]> {
    let Some(Member::File(_, bytes)) = file else {
        return Err(invalid());
    };
    const PREFIX: &[u8] = b"/tmp/lumo-base/player-";
    let mut value = None;
    for word in bytes.windows(PREFIX.len() + 4 + 5) {
        if word.starts_with(PREFIX) && word.ends_with(b".sock") {
            let digits = &word[PREFIX.len()..PREFIX.len() + 4];
            if digits.iter().all(u8::is_ascii_digit) {
                let number: [u8; 4] = digits.try_into().map_err(|_| invalid())?;
                require(number != *b"0000" && value.is_none_or(|old| old == number))?;
                value = Some(number);
            }
        }
    }
    value.ok_or_else(invalid)
}

// Player passes these literal names to openat. Old Players use only
// session.json. This check concerns compatibility, not authenticity.
fn contains(program: &[u8], name: &[u8]) -> bool {
    program.windows(name.len()).any(|part| part == name)
}

fn can_forget_player(file: Option<&Member<'_>>, player: &[u8]) -> bool {
    let names = if contains(player, b"access.json\0") {
        crate::releases::PLAYER_DATA
    } else if contains(player, b"music.json\0") || contains(player, b"photos.json\0") {
        crate::releases::PLAYER_LOGINS
    } else {
        return true;
    };
    matches!(file, Some(Member::File(_, starter)) if contains(starter, names.as_bytes()))
}

/// Keep this grammar stable for the life of a restore reader. A future
/// program or licence is admitted only under an existing directory, and
/// only if its exact bytes are also declared by the signed inventory.
/// Links, login, firmware, permissions and required files stay fixed.
fn addition(path: &str) -> Option<u32> {
    if let Some(name) = path.strip_prefix("bin/lumo-") {
        if PROGRAMS.contains(&path)
            || matches!(name, "first" | "shell" | "hub" | "web" | "update")
            || !(1..=40).contains(&name.len())
            || name.split('-').any(|word| {
                word.is_empty()
                    || !word
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        {
            return None;
        }
        return Some(0o755);
    }
    if path == NOTICE || DATA.contains(&path) {
        return None;
    }
    let file = path.strip_prefix("etc/licenses/")?;
    let name = file
        .strip_suffix("-LICENSE")
        .or_else(|| file.strip_suffix("-COPYRIGHT"))?;
    ((1..=48).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b)))
    .then_some(0o644)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Layout {
    /// The original stays underneath. Its radio files and owner's login stay there.
    Reversible,
    /// An existing Lumo-only installation has a private copy of the owner's files.
    Owner,
}

enum Member<'a> {
    Directory,
    File(u32, &'a [u8]),
    Link(&'a str),
}

/// Paths are in byte order, so parent directories always precede children.
pub struct Release<'a> {
    members: BTreeMap<&'a str, Member<'a>>,
    pub version: String,
}

fn invalid() -> Error {
    Error::new(
        ErrorKind::InvalidData,
        "incomplete or incompatible Lumo archive",
    )
}

fn require(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}

pub fn read(input: &mut impl Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    input.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
    require(data.len() <= LIMIT)?;
    Ok(data)
}

/// The parent of the new tree is private before we remove a previous draft.
pub(crate) fn check_folder(path: &Path) -> Result<()> {
    let info = path.symlink_metadata()?;
    // SAFETY: There are no arguments to geteuid.
    require(info.is_dir() && info.mode() & 0o022 == 0 && info.uid() == unsafe { libc::geteuid() })
}

fn field(bytes: &[u8]) -> Result<&str> {
    let end = bytes.iter().position(|&b| b == 0).ok_or_else(invalid)?;
    require(bytes[end..].iter().all(|&b| b == 0) && bytes[..end].is_ascii())?;
    str::from_utf8(&bytes[..end]).map_err(|_| invalid())
}

fn number(bytes: &[u8]) -> Result<usize> {
    let digits = bytes.strip_suffix(&[0]).ok_or_else(invalid)?;
    require(digits.iter().all(|b| matches!(b, b'0'..=b'7')))?;
    usize::from_str_radix(str::from_utf8(digits).map_err(|_| invalid())?, 8).map_err(|_| invalid())
}

/// A fixed-size header with no user names, extensions or device fields.
fn header(bytes: &[u8]) -> Result<(&str, u8, usize, usize, &str)> {
    let sum: usize = bytes[..148]
        .iter()
        .chain(&bytes[156..])
        .map(|&b| b as usize)
        .sum();
    require(
        &bytes[257..265] == b"ustar\x0000"
            && bytes[265..].iter().all(|&b| b == 0)
            && number(&bytes[108..116])? == 0
            && number(&bytes[116..124])? == 0
            && number(&bytes[136..148])? == 0
            && bytes[155] == b' '
            && number(&bytes[148..155])? == sum + 8 * usize::from(b' '),
    )?;
    let name = field(&bytes[..100])?
        .strip_prefix("tree/")
        .ok_or_else(invalid)?;
    require(name != "/")?;
    let path = if bytes[156] == b'5' && !name.is_empty() {
        name.strip_suffix('/').ok_or_else(invalid)?
    } else {
        name
    };
    require(path.is_empty() || !path.split('/').any(|s| matches!(s, "" | "." | "..")))?;
    Ok((
        path,
        bytes[156],
        number(&bytes[100..108])?,
        number(&bytes[124..136])?,
        field(&bytes[157..257])?,
    ))
}

fn app(path: &str) -> bool {
    path.strip_prefix("share/lumo-hub/")
        .and_then(|p| p.strip_suffix(".lumo"))
        .is_some_and(|id| {
            (1..=22).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn hex(data: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(2 * data.len());
    for &byte in data {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

impl<'a> Release<'a> {
    pub fn parse(raw: &'a [u8], layout: Layout) -> Result<Self> {
        require(raw.len() <= LIMIT && raw.len().is_multiple_of(RECORD))?;
        let owner = layout == Layout::Owner;
        let mut members = BTreeMap::new();
        let mut offset = 0;
        loop {
            let block = raw.get(offset..offset + BLOCK).ok_or_else(invalid)?;
            if block.iter().all(|&b| b == 0) {
                require(
                    raw.len() == (offset + 2 * BLOCK).next_multiple_of(RECORD)
                        && raw[offset..].iter().all(|&b| b == 0),
                )?;
                break;
            }
            let (path, kind, mode, size, target) = header(block)?;
            require(members.len() < 512 && !members.contains_key(path) && size <= LIMIT)?;
            if !path.is_empty() {
                let parent = path.rsplit_once('/').map_or("", |(p, _)| p);
                require(matches!(members.get(parent), Some(Member::Directory)))?;
            }
            let begin = offset + BLOCK;
            let end = begin + size;
            offset = end.next_multiple_of(BLOCK);
            let body = raw.get(begin..end).ok_or_else(invalid)?;
            require(
                raw.get(end..offset)
                    .is_some_and(|pad| pad.iter().all(|&b| b == 0)),
            )?;
            let member = match kind {
                b'5' if size == 0 && mode == 0o755 && target.is_empty() => {
                    require(
                        DIRECTORIES.contains(&path)
                            || matches!(path, "share" | "share/lumo-hub")
                            || owner && matches!(path, "bin/wifi" | "owner"),
                    )?;
                    Member::Directory
                }
                b'2' if size == 0 && mode == 0o777 => {
                    require(
                        LINKS.contains(&(path, target))
                            || !owner
                                && (path, target) == ("bin/wifi", "/system/original/bin/wifi"),
                    )?;
                    Member::Link(target)
                }
                b'0' if size > 0 && target.is_empty() => {
                    let program = PROGRAMS.contains(&path)
                        || matches!(path, LOGIN | "bin/lumo-hub" | "bin/lumo-web")
                        || owner && path == "bin/lumo-update";
                    let expected = if program {
                        0o755
                    } else if DATA.contains(&path)
                        || matches!(path, LIBRARY | NOTICE | ADDITIONS)
                        || app(path)
                        || owner && PRIVATE.contains(&path)
                    {
                        0o644
                    } else {
                        addition(path).ok_or_else(invalid)?
                    };
                    require(mode == expected as usize)?;
                    if path == LOGIN {
                        require(body == if owner { OWNER_LOGIN } else { ORIGINAL_LOGIN })?;
                    }
                    Member::File(mode as u32, body)
                }
                _ => return Err(invalid()),
            };
            members.insert(path, member);
        }
        let has = |name: &str| members.contains_key(name);
        require(
            DIRECTORIES.into_iter().chain(PROGRAMS).chain(DATA).all(has)
                && LINKS.iter().all(|(path, _)| has(path))
                && has(LOGIN)
                && has("bin/wifi")
                && (!owner || PRIVATE.into_iter().all(has))
                && has(LIBRARY) == has(NOTICE),
        )?;
        let hub = has("bin/lumo-hub");
        require(
            has("share") == hub
                && has("share/lumo-hub") == hub
                && members.keys().any(|path| app(path)) == hub
                && (hub || !has("bin/lumo-web")),
        )?;

        require(has(PLAYER) == has(PLAYER_NOTICE))?;
        if has(PLAYER) {
            require(
                hub && player_protocol(members.get("bin/lumo-base"))?
                    == player_protocol(members.get(PLAYER))?,
            )?;
            if let Some(Member::File(_, player)) = members.get(PLAYER) {
                require(can_forget_player(members.get("bin/lumo-start"), player))?;
            }
        }

        // Exactly tree.sh's file lines, then its link lines, each sorted in
        // the C locale. The twelve digits identify contents. Signatures are
        // verified separately against a key outside the archive.
        let mut manifest = String::new();
        let mut digest = digest::Context::new(&SHA256);
        for (&path, entry) in &members {
            if path != VERSION
                && let Member::File(_, data) = entry
            {
                let sum = hex(digest::digest(&SHA256, data).as_ref());
                // An old player must also be refused after repacking for another set.
                require(!WITHDRAWN.lines().any(|entry| entry == sum))?;
                if addition(path).is_some() {
                    manifest.push_str(&format!("{sum}  {path}\n"));
                }
                digest.update(format!("{sum}  ./{path}\n").as_bytes());
            }
        }
        for (path, entry) in &members {
            if let Member::Link(target) = entry {
                digest.update(format!("./{path} {target}\n").as_bytes());
            }
        }
        match members.get(ADDITIONS) {
            None => require(manifest.is_empty())?,
            Some(Member::File(_, text)) => require(*text == manifest.as_bytes())?,
            _ => return Err(invalid()),
        }
        let version = hex(&digest.finish().as_ref()[..6]);
        require(matches!(members.get(VERSION), Some(Member::File(_, text))
            if *text == format!("{version}\n").as_bytes()))?;
        require(!WITHDRAWN.lines().any(|id| id == version))?;
        Ok(Self { members, version })
    }

    /// The *incoming* starter executes a confirmed removal. Check the
    /// kept Player before writing the trial, without reading any sign-ins.
    pub(crate) fn check_removal_from(&self, kept: &Path) -> Result<()> {
        if self.members.contains_key(PLAYER)
            || !crate::releases::has_player(kept)?
            || matches!(self.members.get("bin/lumo-start"), Some(Member::File(_, starter))
                if contains(starter, crate::releases::PLAYER_DATA.as_bytes()))
        {
            return Ok(());
        }
        let mut player = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(kept.join(PLAYER))?;
        require(player.metadata()?.is_file())?;
        require(can_forget_player(
            self.members.get("bin/lumo-start"),
            &read(&mut player)?,
        ))
    }

    /// A trial that enters with the converter in reset must understand
    /// the matching start protocol. An older Base would show a picture.
    pub(crate) fn standby_ready(&self) -> bool {
        ["bin/lumo-base", "bin/lumo-start"].iter().all(|path| {
            matches!(self.members.get(path), Some(Member::File(_, bytes))
                if contains(bytes, crate::restart::UPDATE.as_bytes()))
        })
    }

    /// A public installer has to be authenticated separately. It must
    /// also be the exact one included in this release.
    pub(crate) fn same_starter(&self, starter: &[u8]) -> bool {
        matches!(self.members.get("bin/lumo-start"),
            Some(Member::File(_, bytes)) if *bytes == starter)
    }

    /// Updates on a running Lumo-only set must keep the radio and access
    /// files that belong to this installation. The owner's live keys are
    /// maintained separately by the login service.
    pub(crate) fn same_owner(&self, running: &Path) -> Result<()> {
        for name in PRIVATE {
            let Some(Member::File(_, body)) = self.members.get(name) else {
                return Err(invalid());
            };
            compare_file(&running.join(name), body)?;
        }
        Ok(())
    }

    /// The new root must not exist. Every parent was a directory in the
    /// checked inventory and was created here with owner-only write access.
    pub fn unpack(&self, to: &Path) -> Result<()> {
        check_folder(to.parent().ok_or_else(invalid)?)?;
        for (&name, entry) in &self.members {
            let path = if name.is_empty() {
                to.to_owned()
            } else {
                to.join(name)
            };
            match entry {
                Member::Directory => {
                    fs::create_dir(&path)?;
                    fs::set_permissions(path, Permissions::from_mode(0o755))?;
                }
                Member::Link(target) => symlink(target, path)?,
                Member::File(mode, data) => {
                    let mut file = File::create_new(path)?;
                    file.write_all(data)?;
                    file.set_permissions(Permissions::from_mode(*mode))?;
                }
            }
        }
        Ok(())
    }

    /// Only discard a partial first installation if every existing entry
    /// belongs to this signed release. A power loss can leave an empty
    /// directory or the beginning of a file without its final permissions.
    pub(crate) fn check_draft(&self, at: &Path) -> Result<()> {
        let device = at.symlink_metadata()?.dev();
        self.check_branch(at, at, device)
    }

    fn check_branch(&self, at: &Path, current: &Path, device: u64) -> Result<()> {
        check_folder(current)?;
        for entry in fs::read_dir(current)? {
            let path = entry?.path();
            let name = path
                .strip_prefix(at)
                .ok()
                .and_then(Path::to_str)
                .ok_or_else(invalid)?;
            let info = path.symlink_metadata()?;
            // SAFETY: geteuid takes no arguments.
            require(info.dev() == device && info.uid() == unsafe { libc::geteuid() })?;
            match self.members.get(name).ok_or_else(invalid)? {
                Member::Directory => self.check_branch(at, &path, device)?,
                Member::Link(target) => {
                    require(info.is_symlink() && fs::read_link(path)?.as_os_str() == *target)?;
                }
                Member::File(_, body) => {
                    require(info.is_file() && info.nlink() == 1 && info.mode() & 0o7022 == 0)?;
                    require(info.len() <= body.len() as u64)?;
                    compare_file(&path, &body[..info.len() as usize])?;
                }
            }
        }
        Ok(())
    }

    /// Check types, modes, file contents and exact directory membership
    /// before the new release gets a name from which it can start.
    pub fn compare(&self, at: &Path) -> Result<()> {
        let mut count = 1;
        for (&name, entry) in &self.members {
            let path = if name.is_empty() {
                at.to_owned()
            } else {
                at.join(name)
            };
            let info = path.symlink_metadata()?;
            // SAFETY: geteuid takes no arguments.
            require(info.uid() == unsafe { libc::geteuid() })?;
            match entry {
                Member::Directory => {
                    require(info.is_dir() && info.mode() & 0o7777 == 0o755)?;
                    for file in fs::read_dir(path)? {
                        file?;
                        count += 1;
                        require(count <= self.members.len())?;
                    }
                }
                Member::Link(target) => {
                    require(info.is_symlink() && fs::read_link(path)?.as_os_str() == *target)?
                }
                Member::File(mode, data) => {
                    require(info.is_file() && info.nlink() == 1 && info.mode() & 0o7777 == *mode)?;
                    compare_file(&path, data)?;
                }
            }
        }
        require(count == self.members.len())
    }
}

fn compare_file(path: &Path, expected: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let info = file.metadata()?;
    require(info.is_file() && info.len() == expected.len() as u64)?;
    let mut buffer = [0; 16384];
    for data in expected.chunks(buffer.len()) {
        let part = &mut buffer[..data.len()];
        file.read_exact(part)?;
        require(part == data)?;
    }
    require(file.read(&mut buffer[..1])? == 0)
}
