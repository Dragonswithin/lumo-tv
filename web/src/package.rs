// SPDX-License-Identifier: GPL-2.0-or-later
//! A release pins every runtime file, its mode, size and digest. The incoming
//! stream has no instructions, paths, links, archive extensions or compression.
use crate::seen::Seen;
use lumo_line::web::{service_host, valid_id, valid_title, valid_version};
use ring::digest::{Context, SHA256};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, Error, Read, Result, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

const RECORD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/receipt.json"));
pub const RELEASE: &[u8] = RECORD.split_at(b"Lumo Web current 1\0".len() + 4).1;
pub const PREVIOUS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/previous.json"));
const RETURN_RECORD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/return.json"));
pub const FIXED: &[u8] = RETURN_RECORD.split_at(b"Lumo Web return 1\0".len() + 4).1;
pub const VERSION: &str = "2.54.6";
pub(crate) const MAX_HEADER: usize = 192 * 1024;
pub const MAX_APP: u64 = 12 << 20;
const CHUNK: usize = 64 << 10;
type Entry = (String, u64, bool, String);
const GRAPHICS_FILES: [(&str, bool); 4] = [
    (lumo_line::web::GRAPHICS, true),
    ("gpu/renderer", true),
    ("gpu/liblumo_window.so", false),
    ("gpu/libMali.so", false),
];
const LIBRARIES: &str = "foreground/usr/lib/arm-linux-gnueabihf/";
/// Hands the films of apps to the TV's own player. Only an engine that plays films has it.
pub(crate) const FILMS: &str =
    "foreground/usr/lib/arm-linux-gnueabihf/gstreamer-1.0/libgstlumomovie.so";
pub(crate) const FONTS: &str = "foreground/usr/share/fonts/truetype/dejavu";
pub(crate) const MONO: &str = "foreground/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf";
pub(crate) const FONT_CACHE: &str =
    "foreground/usr/share/fontconfig-cache/d589a48862398ed80a3d6066f4f56f4c-le32d8.cache-9";
// ARM Fontconfig checks both fields of the directory mtime saved when staging.
const FONT_TIME: Duration = Duration::from_secs(1_700_000_000);
// The headless NEON build no longer links these Debian ARM libraries.
// Only the intersection with the embedded earlier receipt can be retired.
pub(crate) const RETIRED: [&str; 18] = [
    "libXRes.so.1",
    "libXext.so.6",
    "libXi.so.6",
    "libatk-1.0.so.0",
    "libatk-bridge-2.0.so.0",
    "libatspi.so.0",
    "libbrotlienc.so.1",
    "libdbus-1.so.3",
    "libenchant-2.so.2",
    "libevdev.so.2",
    "libhyphen.so.0",
    "libinput.so.10",
    "libjxl.so.0.13",
    "libjxl_cms.so.0.13",
    "libmtdev.so.1",
    "libwacom.so.9",
    "libwayland-server.so.0",
    "libxslt.so.1",
];

pub(crate) struct Upgrade<'a> {
    from: &'a Receipt,
    to: &'a Receipt,
    pub writes: Vec<usize>,
    pub removed: Vec<&'a str>,
    /// The folders that are empty without `removed`, the innermost first.
    pub folders: Vec<String>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(crate) enum Progress {
    Source,
    Pending,
    Complete,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub format: u8,
    pub engine: String,
    #[serde(default)]
    pub viewer: u8,
    pub sha256: String,
    pub files: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub format: u8,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub remember: Option<String>,
    /// The website of a service that the app shows instead of its own page. `index.html` is then
    /// for a service that can't be reached. Nothing of such an app is kept between visits.
    #[serde(default)]
    pub opens: Option<String>,
    /// What the owner of the TV reads before an installation, see `usb`. Packages from before
    /// have none of these.
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub experimental: bool,
    /// Apps from the Internet have both: the license by its short name, and where its source is.
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    pub files: Vec<Entry>,
}

pub fn require(ok: bool, reason: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::other(reason))
    }
}

pub fn hash(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&SHA256, bytes))
}
pub(crate) fn hex(hash: ring::digest::Digest) -> String {
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}
pub(crate) fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn valid_path(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 220
        && !name.contains("..")
        && name.split('/').count() <= 32
        && name.split('/').all(|s| !s.is_empty() && s != ".")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@/+.-".contains(&b))
}

fn validate(files: &[Entry], app: bool) -> Result<()> {
    require((1..=768).contains(&files.len()), "invalid number of files")?;
    let mut names = BTreeSet::new();
    let mut total = 0;
    for (name, len, executable, sha) in files {
        require(
            valid_path(name) && names.insert(name.as_str()) && digest(sha),
            "invalid receipt entry",
        )?;
        require(
            if app {
                !executable && *len <= 8 << 20
            } else {
                *len <= 96 << 20
            },
            "unsupported file",
        )?;
        total += len;
    }
    require(
        total <= if app { MAX_APP } else { 224 << 20 },
        "package too large",
    )?;
    if app {
        require(
            files.iter().any(|(n, l, ..)| n == "index.html" && *l > 0),
            "missing index.html",
        )?;
    } else {
        for path in [
            "launch",
            "foreground/view",
            "foreground/usr/bin/bwrap",
            "child-bin/WPEWebProcess",
            "child-bin/WPENetworkProcess",
        ] {
            require(
                files.iter().any(|(n, l, x, _)| n == path && *l > 0 && *x),
                "missing runtime program",
            )?;
        }
        require(
            names.contains("foreground/app/index.html"),
            "missing screen check",
        )?;
    }
    Ok(())
}

impl Receipt {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let item: Self = serde_json::from_slice(bytes)?;
        require(
            item.format == 1
                && item.engine == VERSION
                && matches!(item.viewer, 0 | 2 | 3)
                && digest(&item.sha256),
            "unsupported engine",
        )?;
        validate(&item.files, false)?;
        item.check_fonts()?;
        let graphics = item
            .files
            .iter()
            .filter(|(name, ..)| name.starts_with("gpu/"));
        require(
            if item.viewer == 3 {
                graphics.clone().count() == GRAPHICS_FILES.len()
                    && GRAPHICS_FILES.iter().all(|(name, run)| {
                        graphics
                            .clone()
                            .any(|(n, len, x, _)| n == name && *len > 0 && x == run)
                    })
            } else {
                graphics.count() == 0
            },
            "wrong graphics program set",
        )?;
        Ok(item)
    }

    fn has_cache(&self) -> bool {
        self.files.iter().any(|(name, ..)| name == FONT_CACHE)
    }

    // The cache describes exactly three faces. Both additions travel together.
    // As with the other members, the compiled receipt pins each digest.
    fn check_fonts(&self) -> Result<()> {
        let mut pair = 0;
        let mut faces = 0;
        for (name, length, runs, _) in &self.files {
            match name.as_str() {
                MONO if !runs && *length == 343_140 => pair += 1,
                FONT_CACHE if !runs && *length == 8_208 => pair += 1,
                "foreground/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
                | "foreground/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
                    if !runs && *length > 0 =>
                {
                    faces += 1
                }
                p if p.starts_with("foreground/usr/share/fontconfig-cache/")
                    || p.starts_with("foreground/usr/share/fonts/") =>
                {
                    return Err(Error::other("unexpected font or cache"));
                }
                _ => {}
            }
        }
        require(
            pair == 0 || (pair == 2 && faces == 2 && self.viewer == 3),
            "wrong font set",
        )
    }

    // Called on a checked tree under the extras lock, after the last rename
    // or unlink (including removal of Mono on undo), before the durable marker.
    pub(crate) fn stamp_fonts(&self, dir: &Path, previous: Option<&Self>) -> Result<()> {
        if !self.has_cache() && !previous.is_some_and(Self::has_cache) {
            return Ok(());
        }
        let fonts = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(dir.join(FONTS))?;
        fonts.set_modified(UNIX_EPOCH + FONT_TIME)?;
        require(
            fonts.metadata()?.modified()? == UNIX_EPOCH + FONT_TIME,
            "could not set font directory time",
        )
    }

    /// Check only the closed set of inputs to the isolated EGL process.
    /// The concurrent page visit verifies the complete runtime itself.
    pub(crate) fn check_graphics(&self, root: &Path) -> Result<()> {
        require(self.viewer == 3, "no graphics renderer")?;
        crate::store::check_folder(root)?;
        let owner = root.symlink_metadata()?.uid();
        let folder = root.join("gpu");
        crate::store::check_folder(&folder)?;
        require(
            fs::read_dir(&folder)?.count() == GRAPHICS_FILES.len(),
            "unexpected graphics file",
        )?;
        let mut buf = vec![0; CHUNK];
        for item in self
            .files
            .iter()
            .filter(|(name, ..)| name.starts_with("gpu/"))
        {
            let stat = root.join(&item.0).symlink_metadata()?;
            require(
                stat.is_file() && stat.uid() == owner && stat.nlink() == 1,
                "invalid graphics file",
            )?;
            verify_entry(item, root, None, &mut buf, None)?;
        }
        Ok(())
    }

    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|x| x.1).sum()
    }

    pub fn install(&self, dir: &Path, input: impl Read) -> Result<()> {
        receive(&self.files, dir, input, &self.sha256)?;
        verify(&self.files, dir, None, None)?;
        self.stamp_fonts(dir, None)?;
        write_new(&dir.join("installed"), self.sha256.as_bytes(), false)
    }

    pub fn verify_contents(&self, dir: &Path) -> Result<()> {
        verify(&self.files, dir, None, None)?;
        require(
            !self.has_cache()
                || dir.join(FONTS).symlink_metadata()?.modified()? == UNIX_EPOCH + FONT_TIME,
            "wrong font directory time",
        )
    }

    // A refresh can replace or add files from the new immutable receipt.
    // The caller selects indexes, never paths or permissions.
    // Verify the combined tree before the first rename, including on retry.
    pub fn changes(&self, indexes: &str) -> Result<Vec<usize>> {
        let mut ids = Vec::new();
        for part in indexes.split(',') {
            let i = part
                .parse::<usize>()
                .map_err(|_| Error::other("invalid file number"))?;
            require(
                i < self.files.len() && ids.last().is_none_or(|last| *last < i),
                "expected file numbers in order",
            )?;
            ids.push(i);
        }
        Ok(ids)
    }

    pub fn prepare_changes(
        &self,
        dir: &Path,
        draft: &Path,
        ids: &[usize],
        input: impl Read,
    ) -> Result<()> {
        self.receive_changes(draft, ids, input)?;
        verify(&self.files, dir, None, Some(draft))?;
        write_new(&draft.join("installed"), self.sha256.as_bytes(), false)
    }

    fn receive_changes(&self, draft: &Path, ids: &[usize], mut input: impl Read) -> Result<()> {
        for &i in ids {
            let entry = &self.files[i];
            receive(
                std::slice::from_ref(entry),
                draft,
                (&mut input).take(entry.1),
                &entry.3,
            )?;
        }
        require(input.read(&mut [0; 1])? == 0, "extra bytes after last file")
    }

    pub fn check(&self, dir: &Path) -> Result<()> {
        self.check_once(dir, None)
    }

    /// As [`Self::check`]. Files that `seen` has a mark for are not read again.
    pub(crate) fn check_once(&self, dir: &Path, seen: Option<&Seen<'_>>) -> Result<()> {
        let marker = read_small(&dir.join("installed"))?;
        require(
            marker == self.sha256.as_bytes(),
            "engine needs its matching release",
        )?;
        once(seen, "engine", dir, &marker, || self.verify_contents(dir))
    }
}

fn names(list: &Receipt) -> BTreeSet<&str> {
    list.files.iter().map(|f| f.0.as_str()).collect()
}

/// The engine that draws with the processor alone, and the first one with a graphics renderer.
fn adds_graphics(cpu: &Receipt, gpu: &Receipt) -> bool {
    let (old, new) = (names(cpu), names(gpu));
    old.difference(&new).count() == RETIRED.len()
        && old.difference(&new).all(|p| {
            p.strip_prefix(LIBRARIES)
                .is_some_and(|n| RETIRED.contains(&n))
        })
        && cpu.files.iter().all(|f| new.contains(f.0.as_str()) || !f.2)
        && new.difference(&old).all(|p| p.starts_with("gpu/"))
        && new.contains(format!("{LIBRARIES}libWPEWebKit-2.0.so.1").as_str())
}

/// An engine with films may add libraries or the two checked font members.
/// The font change leaves all other paths in place in both directions.
fn plays_films(before: &Receipt, films: &Receipt) -> bool {
    let (old, new) = (names(before), names(films));
    new.contains(FILMS)
        && old.is_subset(&new)
        && (films.files.iter().all(|(name, _, runs, _)| {
            old.contains(name.as_str()) || (name.starts_with(LIBRARIES) && !runs)
        }) || (new.len() == old.len() + 2
            && [MONO, FONT_CACHE]
                .iter()
                .all(|p| new.contains(p) && !old.contains(p))))
}

impl<'a> Upgrade<'a> {
    // Both receipts come from this controller. Neither paths nor file
    // indexes are accepted from the network for a layout change.
    pub fn new(from: &'a Receipt, to: &'a Receipt) -> Result<Self> {
        let known = match (from.viewer, to.viewer) {
            (0 | 2, 3) => adds_graphics(from, to),
            (3, 0 | 2) => adds_graphics(to, from),
            (3, 3) => plays_films(from, to) || plays_films(to, from),
            _ => false,
        };
        require(
            known && from.sha256 != to.sha256,
            "unexpected Web Engine upgrade layout",
        )?;
        let writes = to
            .files
            .iter()
            .enumerate()
            .filter_map(|(i, item)| (!from.files.contains(item)).then_some(i))
            .collect();
        let removed = names(from).difference(&names(to)).copied().collect();
        let kept = paths(to.files.iter());
        let folders = paths(from.files.iter())
            .into_iter()
            .rev()
            .filter(|path| path.ends_with('/') && !kept.contains(path))
            .collect();
        Ok(Self {
            from,
            to,
            writes,
            removed,
            folders,
        })
    }

    pub fn bytes(&self) -> u64 {
        self.writes.iter().map(|&i| self.to.files[i].1).sum()
    }

    // A retry stages the full delta again. Count the worst growth of
    // any subset of committed writes, without credit for smaller files
    // or removals. Round increases up to TV filesystem blocks and allow
    // 1 MiB for directory entries and receipts. Only a verified pending
    // transition may draw on this initial reserve.
    pub fn retry_reserve(&self, progress: Progress) -> u64 {
        if progress != Progress::Source {
            return 0;
        }
        let mut extra = 1 << 20;
        for &i in &self.writes {
            let item = &self.to.files[i];
            let old = self
                .from
                .files
                .iter()
                .find(|f| f.0 == item.0)
                .map_or(0, |f| f.1);
            extra += item.1.saturating_sub(old).div_ceil(4096) * 4096;
        }
        extra
    }

    fn pending(&self) -> String {
        // A non-64-byte marker keeps Hub and both controllers out until
        // the entire replacement is verified and durable.
        format!("{}:{}", self.from.sha256, self.to.sha256)
    }

    pub fn progress(&self, root: &Path) -> Result<Progress> {
        let marker = root.join("installed");
        let meta = marker.symlink_metadata()?;
        require(
            meta.is_file()
                && meta.nlink() == 1
                && meta.mode() & 0o7777 == 0o644
                && meta.uid() == root.symlink_metadata()?.uid(),
            "invalid installation marker",
        )?;
        let value = read_small(&marker)?;
        if value == self.to.sha256.as_bytes() {
            self.to.check(root)?;
            return Ok(Progress::Complete);
        }
        if value == self.from.sha256.as_bytes() {
            self.from.check(root)?;
            return Ok(Progress::Source);
        }
        require(
            value == self.pending().as_bytes(),
            "unexpected previous engine",
        )?;
        // Resume only this exact transition. Every existing member must
        // still match one of the two approved versions at its own path.
        let entries = self.from.files.iter().chain(&self.to.files);
        let mut missing = paths(entries.clone());
        missing.insert("installed".into());
        walk(root, root, &mut missing)?;
        let mut buf = vec![0; CHUNK];
        for item in &self.from.files {
            let next = self.to.files.iter().find(|f| f.0 == item.0);
            if missing.contains(&item.0) {
                require(next.is_none(), "missing retained file")?;
            } else if let Err(e) = verify_entry(item, root, None, &mut buf, None) {
                verify_entry(next.ok_or(e)?, root, None, &mut buf, None)?;
            }
        }
        for item in &self.to.files {
            if !missing.contains(&item.0) && !self.from.files.iter().any(|f| f.0 == item.0) {
                verify_entry(item, root, None, &mut buf, None)?;
            }
        }
        Ok(Progress::Pending)
    }

    pub fn check_draft(&self, draft: &Path) -> Result<()> {
        crate::store::check_folder(draft)?;
        let mut allowed = paths(self.writes.iter().map(|&i| &self.to.files[i]));
        allowed.extend(["pending".to_string(), "installed".to_string()]);
        walk(draft, draft, &mut allowed)
    }

    pub fn prepare(&self, draft: &Path, input: impl Read) -> Result<()> {
        self.to.receive_changes(draft, &self.writes, input)?;
        let files = self
            .writes
            .iter()
            .map(|&i| self.to.files[i].clone())
            .collect::<Vec<_>>();
        verify(&files, draft, None, None)?;
        write_new(&draft.join("pending"), self.pending().as_bytes(), false)?;
        write_new(&draft.join("installed"), self.to.sha256.as_bytes(), false)
    }
}

pub fn read_small(path: &Path) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    require(
        file.metadata()?.is_file() && file.metadata()?.len() <= MAX_HEADER as u64,
        "invalid receipt",
    )?;
    let mut data = Vec::new();
    file.take(MAX_HEADER as u64 + 1).read_to_end(&mut data)?;
    require(data.len() <= MAX_HEADER, "receipt too large")?;
    Ok(data)
}

impl App {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self> {
        let app: Self = serde_json::from_slice(bytes)?;
        require(
            app.format == 1 && valid_id(&app.id) && valid_title(&app.title),
            "invalid web app",
        )?;
        validate(&app.files, true)?;
        require(
            app.publisher.as_deref().is_none_or(valid_title)
                && app.version.as_deref().is_none_or(valid_version),
            "invalid publisher or version",
        )?;
        let source = app.source.as_deref();
        require(
            app.license.as_deref().is_none_or(valid_title)
                && source.is_none_or(|source| service_host(source).is_some()),
            "invalid license or source",
        )?;
        if let Some(site) = &app.remember {
            require(
                app.online && crate::profile::approved(&app.id, site),
                "invalid session policy",
            )?;
        }
        if let Some(site) = &app.opens {
            require(
                app.online && app.remember.is_none() && service_host(site).is_some(),
                "invalid address of a service",
            )?;
        }
        Ok(app)
    }

    pub fn receive(dir: &Path, input: impl BufRead, expected: &str) -> Result<Self> {
        require(digest(expected), "expected owner fingerprint")?;
        let mut body = Vec::new();
        input
            .take(MAX_APP + MAX_HEADER as u64 + 2)
            .read_to_end(&mut body)?;
        require(
            body.len() <= MAX_APP as usize + MAX_HEADER + 1,
            "app too large",
        )?;
        require(hash(&body) == expected, "app fingerprint mismatch")?;
        let cut = body
            .iter()
            .position(|b| *b == b'\n')
            .ok_or(Error::other("missing app header"))?;
        require(cut <= MAX_HEADER, "app header too large")?;
        let app = Self::read(&body[..cut])?;
        let payload = &body[cut + 1..];
        let assets = dir.join("assets");
        fs::create_dir(&assets)?;
        fs::set_permissions(&assets, fs::Permissions::from_mode(0o755))?;
        receive(&app.files, &assets, payload, &hash(payload))?;
        write_new(&dir.join("receipt"), &body[..cut], false)?;
        write_new(&dir.join("title"), app.title.as_bytes(), false)?;
        write_new(&dir.join("digest"), expected.as_bytes(), false)?;
        if app.online {
            write_new(&dir.join("online"), b"", false)?;
        }
        Self::check(dir, &app.id)?;
        Ok(app)
    }
    pub fn check(dir: &Path, id: &str) -> Result<Self> {
        Self::check_once(dir, id, None)
    }

    /// As [`Self::check`]. Everything but the content of files that `seen`
    /// has a mark for is looked at each time.
    pub(crate) fn check_once(dir: &Path, id: &str, seen: Option<&Seen<'_>>) -> Result<Self> {
        let bytes = read_small(&dir.join("receipt"))?;
        let app = Self::read(&bytes)?;
        let mut names = BTreeSet::from(["assets", "title", "receipt", "digest"]);
        if app.online {
            names.insert("online");
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Error::other("invalid app entry"))?;
            let meta = entry.path().symlink_metadata()?;
            if app.remember.is_some() && crate::profile::owned_file(name, &meta, dir)? {
                continue;
            }
            require(
                names.remove(name)
                    && meta.uid() == fs::symlink_metadata(dir)?.uid()
                    && if name == "assets" {
                        meta.is_dir()
                    } else {
                        meta.is_file() && meta.nlink() == 1 && meta.mode() & 0o7777 == 0o644
                    },
                "unexpected app entry",
            )?;
        }
        require(names.is_empty(), "incomplete web app")?;
        require(
            app.id == id && read_small(&dir.join("title"))? == app.title.as_bytes(),
            "unexpected app",
        )?;
        let digest = read_small(&dir.join("digest"))?;
        let assets = dir.join("assets");
        let approved = [bytes.as_slice(), &digest].concat();
        once(seen, &format!("app-{id}"), &assets, &approved, || {
            verify(&app.files, &assets, Some((&bytes, &digest)), None)
        })?;
        Ok(app)
    }
}

fn once(
    seen: Option<&Seen<'_>>,
    name: &str,
    tree: &Path,
    approved: &[u8],
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    match seen {
        Some(seen) => seen.once(name, tree, approved, check),
        None => check(),
    }
}

fn new_file(path: &Path, executable: bool) -> Result<File> {
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(if executable {
        0o755
    } else {
        0o644
    }))?;
    Ok(file)
}
pub(crate) fn write_new(path: &Path, data: &[u8], executable: bool) -> Result<()> {
    let mut file = new_file(path, executable)?;
    file.write_all(data)?;
    file.sync_all()
}

fn receive(files: &[Entry], root: &Path, mut input: impl Read, expected: &str) -> Result<()> {
    let mut packet = Context::new(&SHA256);
    let mut buf = vec![0; CHUNK];
    for (name, size, executable, sha) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut output = new_file(&path, *executable)?;
        let mut file = Context::new(&SHA256);
        let mut left = *size;
        while left != 0 {
            let bytes = &mut buf[..(left as usize).min(CHUNK)];
            input.read_exact(bytes)?;
            file.update(bytes);
            packet.update(bytes);
            output.write_all(bytes)?;
            left -= bytes.len() as u64;
        }
        require(hex(file.finish()) == *sha, "file fingerprint mismatch")?;
        output.sync_all()?;
    }
    require(
        input.read(&mut [0; 1])? == 0 && hex(packet.finish()) == expected,
        "invalid end of payload",
    )
}

// Everything below a mount must be accounted for, even libraries discovered
// by a plugin loader. An extra file or a symlink invalidates the whole view.
pub(crate) fn walk(root: &Path, here: &Path, names: &mut BTreeSet<String>) -> Result<()> {
    let uid = root.symlink_metadata()?.uid();
    for item in fs::read_dir(here)? {
        let item = item?;
        let path = item.path();
        let meta = path.symlink_metadata()?;
        require(
            !meta.is_symlink() && meta.mode() & 0o022 == 0 && meta.uid() == uid,
            "insecure runtime entry",
        )?;
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .ok_or(Error::other("unknown file"))?;
        if meta.is_dir() {
            require(names.remove(&format!("{name}/")), "unexpected directory")?;
            walk(root, &path, names)?;
            continue;
        }
        require(
            meta.is_file() && meta.nlink() == 1 && names.remove(name),
            "unexpected file in package",
        )?;
    }
    Ok(())
}

pub(crate) fn paths<'a>(files: impl Iterator<Item = &'a Entry>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (name, ..) in files {
        names.insert(name.clone());
        for (i, _) in name.match_indices('/') {
            names.insert(name[..=i].to_string());
        }
    }
    names
}

fn verify(
    files: &[Entry],
    root: &Path,
    app: Option<(&[u8], &[u8])>,
    draft: Option<&Path>,
) -> Result<()> {
    let meta = root.symlink_metadata()?;
    // SAFETY: read the effective owner. No credentials are changed.
    require(
        meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0,
        "expected a package directory",
    )?;
    let mut names = paths(files.iter());
    let mut whole = Context::new(&SHA256);
    if let Some((receipt, _)) = app {
        whole.update(receipt);
        whole.update(b"\n");
    } else if root.join("installed").try_exists()? {
        names.insert("installed".into());
    }
    walk(root, root, &mut names)?;
    if let Some(folder) = draft {
        // Every new directory and missing file must already be in the
        // verified, owner-created staging tree. Extras still fail walk().
        names.retain(|name| !folder.join(name).exists());
    }
    require(names.is_empty(), "missing package file")?;
    if let Some((_, expected)) = app {
        // The approved app digest covers the original ordered stream.
        let mut buf = vec![0; CHUNK];
        for item in files {
            verify_entry(item, root, draft, &mut buf, Some(&mut whole))?;
        }
        require(
            hex(whole.finish()).as_bytes() == expected,
            "app fingerprint changed",
        )?;
        return Ok(());
    }
    // The controller pins each engine file independently. Start the large
    // libraries first. Two helpers plus this thread leave the fourth core
    // for normal TV control. The first launch after a restart or a change
    // reads every byte. See `seen` for what may skip this until then.
    let mut jobs = files.iter().collect::<Vec<_>>();
    jobs.sort_unstable_by_key(|e| std::cmp::Reverse(e.1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let check = || -> Result<()> {
        let mut buf = vec![0; CHUNK];
        while let Some(item) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            verify_entry(item, root, draft, &mut buf, None)?;
        }
        Ok(())
    };
    if jobs.first().is_none_or(|e| e.1 < 1024 * 1024) {
        return check();
    }
    std::thread::scope(|s| {
        let mut helpers = Vec::new();
        for _ in 0..2 {
            // Starting a thread can fail under memory pressure. The same
            // queue remains available to the calling thread in that case.
            if let Ok(h) = std::thread::Builder::new()
                .stack_size(128 * 1024)
                .spawn_scoped(s, check)
            {
                helpers.push(h);
            }
        }
        let result = check();
        for h in helpers {
            h.join()
                .map_err(|_| Error::other("verification interrupted"))??;
        }
        result
    })
}

fn verify_entry(
    (name, size, x, expected): &Entry,
    root: &Path,
    draft: Option<&Path>,
    buf: &mut [u8],
    mut whole: Option<&mut Context>,
) -> Result<()> {
    let path = match draft {
        Some(folder) if folder.join(name).try_exists()? => folder.join(name),
        _ => root.join(name),
    };
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let stat = file.metadata()?;
    require(
        stat.len() == *size && stat.mode() & 0o7777 == if *x { 0o755 } else { 0o644 },
        "changed file attributes",
    )?;
    let mut sha = Context::new(&SHA256);
    loop {
        let n = file.read(buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        if let Some(whole) = &mut whole {
            whole.update(&buf[..n]);
        }
    }
    require(hex(sha.finish()) == *expected, "installed bytes changed")
}
