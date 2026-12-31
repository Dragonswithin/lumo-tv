// SPDX-License-Identifier: GPL-2.0-or-later
//! Web Engine's small, local inventory. Only the owner installer writes it.
//! Reading a title or a ready marker must never load web content into the TV process.
use std::fs;
use std::io::{Read, Result};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::{Arc, Weak};

mod motion;
pub use motion::{AppControls, Motion, PictureFormat, PlainFrame, Video};

/// What people call all of them together.
pub const NAME: &str = "Web Apps";
pub const PROGRAM: &str = "/system/bin/lumo-web";
pub const EXTRAS: &str = "/data/lumo-extras";
/// The last good list of apps from the Internet, in that folder. A signed head is before its text.
pub const LIST: &str = "web-list";
pub const LIST_HEAD: usize = 256;
pub const ENGINE: &str = "web";
pub const GRAPHICS: &str = "gpu/boot";
pub const HIDDEN: &str = "web-off";
pub const APPS: &str = "web-apps";
pub const CHECK: &str = "screen";
pub const LIMIT: usize = 8;
pub const WIDTH: usize = 1920;
pub const HEIGHT: usize = 1080;
pub const MAGIC: &[u8; 4] = b"LWE1";
pub const MAX_TEXT: usize = 256;
pub const LOGIN_LIMIT: usize = 4096;

/// Only trusted TV keys and an explicitly completed entry travel to the
/// view. The text is data, never source code or a command-line argument.
#[derive(Clone, PartialEq, Eq)]
pub enum Input {
    Key(u8),
    Text(String),
    Cancel,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Key(_) => "Remote key",
            Self::Text(_) => "Completed web entry",
            Self::Cancel => "Cancelled web entry",
        })
    }
}

impl Input {
    pub fn send(&self, mut out: impl std::io::Write) -> Result<()> {
        match self {
            Self::Key(k) if b"UDLROB".contains(k) => out.write_all(&[*k]),
            Self::Cancel => out.write_all(b"C"),
            Self::Text(s) if s.chars().count() <= MAX_TEXT && !s.chars().any(char::is_control) => {
                let mut bytes = Vec::with_capacity(s.len() + 2);
                bytes.push(b'T');
                bytes.extend_from_slice(s.as_bytes());
                bytes.push(b'\n');
                out.write_all(&bytes)
            }
            _ => Err(std::io::Error::other("invalid web input")),
        }
    }
}

pub enum Message {
    Picture(Frame),
    Keyboard {
        secret: bool,
    },
    BackInside(bool),
    /// The app draws on a layer of its own below the menu, and its first picture is there. Only a
    /// streaming app says so, see `streaming`.
    Below,
}
impl Message {
    pub fn read(stream: impl Read) -> Result<Self> {
        Self::following(stream, None)
    }

    pub fn following(mut stream: impl Read, previous: Option<&Frame>) -> Result<Self> {
        let mut tag = [0; 4];
        stream.read_exact(&mut tag)?;
        // A transition and its endpoint are one message. Never leave an
        // unconsumed hint around for a later key, page or login screen.
        if matches!(&tag, b"LWM1" | b"LWF1") {
            let before = previous
                .filter(|f| f.video().is_none())
                .ok_or_else(|| std::io::Error::other("missing previous web picture"))?;
            // LWF1 marks one later paint of the same full-screen fade.
            // Only the first picture carries motion. No page history is
            // retained and a new transition always gets its own identity.
            let (motion, fade) = if &tag == b"LWM1" {
                let motion = Motion::read(&mut stream)?;
                (Some(motion), motion.full_fade().then(|| Arc::new(())))
            } else {
                let fade = before
                    .0
                    .fade
                    .clone()
                    .ok_or_else(|| std::io::Error::other("missing web fade"))?;
                (None, Some(fade))
            };
            stream.read_exact(&mut tag)?;
            let mut next = match &tag {
                MAGIC => Frame::read_pixels(stream)?,
                b"LWR1" => before.updated(stream)?,
                _ => return Err(std::io::Error::other("missing motion endpoint")),
            };
            let damage = next.damage_since(before);
            let frame = Arc::get_mut(&mut next.0).unwrap();
            frame.changed = Some((Arc::downgrade(&before.0), damage));
            frame.motion = motion;
            frame.fade = fade;
            return Ok(Self::Picture(next));
        }
        match &tag {
            b"LWV1" => {
                let page = previous.ok_or_else(|| std::io::Error::other("missing video page"))?;
                let last = page.0.video.as_ref().filter(|v| v.plain.is_none());
                let video = Playback {
                    clip: last.map(|v| v.clip.clone()).unwrap_or_default(),
                    sample: Arc::new(Video::read(stream)?),
                    plain: None,
                    controls: last.and_then(|v| v.controls.clone()),
                };
                Ok(Self::Picture(page.with_video(Some(video))))
            }
            b"LWO1" | b"LWO2" => {
                let page = previous.ok_or_else(|| std::io::Error::other("missing video page"))?;
                let mut video = page
                    .0
                    .video
                    .clone()
                    .ok_or_else(|| std::io::Error::other("no video for app controls"))?;
                video.controls = AppControls::read(stream, &tag == b"LWO2")?.map(Arc::new);
                Ok(Self::Picture(page.with_video(Some(video))))
            }
            b"LWX1" => previous
                .filter(|f| f.video().is_some())
                .map(|p| Self::Picture(p.with_video(None)))
                .ok_or_else(|| std::io::Error::other("no video to close")),
            b"LWK1" => Ok(Self::Keyboard { secret: false }),
            b"LWP1" => Ok(Self::Keyboard { secret: true }),
            b"LWB1" => Ok(Self::BackInside(true)),
            b"LWB0" => Ok(Self::BackInside(false)),
            b"LWS1" => Ok(Self::Below),
            MAGIC => Frame::read_pixels(stream).map(Self::Picture),
            b"LWR1" => previous
                .ok_or_else(|| std::io::Error::other("missing first web frame"))?
                .updated(stream)
                .map(Self::Picture),
            _ => Err(std::io::Error::other("invalid web message")),
        }
    }
}

/// Complete pictures with copy-on-write bands. Updating a focus outline
/// should neither copy nor repaint all the rows above and below it.
/// A weak reference lets the display recognize a skipped frame and
/// repaint the complete result without keeping a history of pictures.
#[derive(Clone)]
pub struct Frame(Arc<Picture>, u32);

const BAND: usize = 16;
const BLACK: u32 = 0xff00_0000;
pub type Bounds = (usize, usize, usize, usize);

/// Some rows of a page, always opaque: black is where the page has a hole.
#[derive(Clone)]
struct Band {
    pixels: Vec<u32>,
    /// The same rows with their holes, if there are any. The colors are multiplied by their alpha,
    /// as WebKit paints them.
    open: Option<Vec<u32>>,
}

struct Picture {
    bands: Vec<Arc<Band>>,
    changed: Option<(Weak<Picture>, Bounds)>,
    motion: Option<Motion>,
    fade: Option<Arc<()>>,
    video: Option<Playback>,
}

// A paused player can replace its controls without copying or advancing
// the source picture. A stop, page change or fresh segment ends the clip.
#[derive(Clone)]
struct Playback {
    clip: Arc<()>,
    sample: Arc<Video>,
    plain: Option<(Bounds, u16)>,
    controls: Option<Arc<AppControls>>,
}

impl Band {
    fn new(mut pixels: Vec<u32>) -> Self {
        let has_holes = pixels.iter().fold(u32::MAX, |all, pixel| all & pixel) < BLACK;
        let open = has_holes.then(|| pixels.clone());
        if has_holes {
            pixels.iter_mut().for_each(|pixel| *pixel |= BLACK);
        }
        Self { pixels, open }
    }

    fn with_holes(&self) -> &[u32] {
        self.open.as_ref().unwrap_or(&self.pixels)
    }

    /// Put rows of this width into it.
    fn update(&mut self, patch: &Self, width: usize, (x, y): (usize, usize)) {
        let copy = |to: &mut [u32], from: &[u32]| {
            for (i, row) in from.chunks_exact(width).enumerate() {
                let left = (y + i) * WIDTH + x;
                to[left..left + width].copy_from_slice(row);
            }
        };
        if self.open.is_none() && patch.open.is_none() {
            return copy(&mut self.pixels, &patch.pixels);
        }
        // An opaque patch can close the last hole.
        let mut rows = self.open.take().unwrap_or_else(|| self.pixels.clone());
        copy(&mut rows, patch.with_holes());
        *self = Self::new(rows);
    }
}

fn pixels(input: &mut impl Read, count: usize) -> Result<Band> {
    let mut data = vec![0u32; count];
    // SAFETY: a u32 accepts every bit pattern. This borrow is exclusive
    // and covers exactly the initialized pixels in this vector.
    let bytes =
        unsafe { std::slice::from_raw_parts_mut(data.as_mut_ptr().cast::<u8>(), count * 4) };
    input.read_exact(bytes)?;
    for p in &mut data {
        *p = u32::from_le(*p);
    }
    Ok(Band::new(data))
}

impl Frame {
    fn unnumbered(picture: Picture) -> Self {
        Self(Arc::new(picture), 0)
    }

    /// The TV numbers its own copy on receipt. New wire pictures never
    /// inherit a number, even when they share a page or a paused sample.
    pub fn numbered(self, serial: u32) -> Self {
        Self(self.0, serial)
    }

    pub fn serial(&self) -> u32 {
        self.1
    }

    pub fn read(mut stream: impl Read) -> Result<Self> {
        let mut marker = [0; 4];
        stream.read_exact(&mut marker)?;
        if &marker != MAGIC {
            return Err(std::io::Error::other("invalid web frame"));
        }
        Self::read_pixels(stream)
    }

    fn read_pixels(mut stream: impl Read) -> Result<Self> {
        let mut bands = Vec::with_capacity(HEIGHT.div_ceil(BAND));
        for y in (0..HEIGHT).step_by(BAND) {
            bands.push(Arc::new(pixels(&mut stream, WIDTH * BAND.min(HEIGHT - y))?));
        }
        Ok(Self::unnumbered(Picture {
            bands,
            changed: None,
            motion: None,
            fade: None,
            video: None,
        }))
    }

    fn updated(&self, mut stream: impl Read) -> Result<Self> {
        let mut words = [[0u8; 2]; 4];
        for word in &mut words {
            stream.read_exact(word)?;
        }
        let [x, y, w, h] = words.map(|n| usize::from(u16::from_le_bytes(n)));
        if w == 0 || h == 0 || x + w > WIDTH || y + h > HEIGHT {
            return Err(std::io::Error::other("invalid web frame bounds"));
        }
        let mut bands = self.0.bands.clone();
        // Read a complete band of the changed rectangle at a time. A
        // truncated update never changes the picture the TV can see.
        let mut top = y;
        while top < y + h {
            let count = (BAND - top % BAND).min(y + h - top);
            let patch = pixels(&mut stream, count * w)?;
            // A full-width update may replace the entire band, including
            // the shorter final band. Keep the received pixels directly.
            let band = &mut bands[top / BAND];
            if patch.pixels.len() == band.pixels.len() {
                *band = Arc::new(patch);
            } else {
                Arc::make_mut(band).update(&patch, w, (x, top % BAND));
            }
            top += count;
        }
        Ok(Self::unnumbered(Picture {
            bands,
            changed: self
                .video()
                .is_none()
                .then(|| (Arc::downgrade(&self.0), (x, y, w, h))),
            motion: None,
            fade: None,
            video: None,
        }))
    }

    fn with_video(&self, video: Option<Playback>) -> Self {
        // Preserve the page underneath, without keeping any older video
        // frame alive. Back can restore it immediately, even on decoder EOF.
        Self::unnumbered(Picture {
            bands: self.0.bands.clone(),
            changed: None,
            motion: None,
            fade: None,
            video,
        })
    }

    pub fn video(&self) -> Option<&Arc<Video>> {
        self.0.video.as_ref().map(|v| &v.sample)
    }

    pub fn app_controls(&self) -> Option<&Arc<AppControls>> {
        self.0.video.as_ref()?.controls.as_ref()
    }

    /// A completed older frame can still be useful during playback, but
    /// can never cross a stop, page change or second play.
    pub fn same_clip(&self, other: &Self) -> bool {
        matches!((&self.0.video, &other.0.video),
            (Some(a), Some(b)) if Arc::ptr_eq(&a.clip, &b.clip))
    }

    /// Only artwork marked for this exact fade can wait for it to finish.
    /// A continuation cannot itself start or restart a transition.
    pub fn continues_fade(&self, first: &Self) -> bool {
        self.0.motion.is_none()
            && first.0.motion.is_some()
            && matches!((&self.0.fade, &first.0.fade),
                (Some(a), Some(b)) if Arc::ptr_eq(a, b))
    }

    /// The movie can start or finish without changing a single page
    /// pixel. Check the shared bands, never scan a whole canvas.
    pub fn same_page(&self, other: &Self) -> bool {
        self.0.bands.len() == other.0.bands.len()
            && self
                .0
                .bands
                .iter()
                .zip(&other.0.bands)
                .all(|(a, b)| Arc::ptr_eq(a, b))
    }

    pub fn movement_from(&self, previous: &Self) -> Option<Motion> {
        self.0
            .changed
            .as_ref()
            .filter(|(parent, _)| parent.as_ptr() == Arc::as_ptr(&previous.0))
            .and(self.0.motion)
    }

    pub fn damage_since(&self, previous: &Self) -> Bounds {
        if let Some((parent, area)) = &self.0.changed
            && parent.as_ptr() == Arc::as_ptr(&previous.0)
        {
            *area
        } else {
            (0, 0, WIDTH, HEIGHT)
        }
    }

    pub fn row(&self, x: usize, y: usize, count: usize) -> &[u32] {
        let left = (y % BAND) * WIDTH + x;
        &self.0.bands[y / BAND].pixels[left..left + count]
    }

    /// The same for somebody who shows a film below the page, if the page has holes near this row.
    /// The colors are multiplied by their alpha.
    pub fn open_row(&self, x: usize, y: usize, count: usize) -> Option<&[u32]> {
        let left = (y % BAND) * WIDTH + x;
        let rows = self.0.bands[y / BAND].open.as_ref()?;
        Some(&rows[left..left + count])
    }
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Web frame")
    }
}
impl PartialEq for Frame {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The screen check and the desktop have names of their own.
pub fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id != CHECK
        && Some(id) != crate::desktop::CARD.strip_prefix("web.")
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == b'-')
}

pub fn valid_title(name: &str) -> bool {
    (1..=32).contains(&name.chars().count())
        && name == name.trim()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._+-()".contains(c))
}

/// The version of an app as its publisher writes it.
pub fn valid_version(version: &str) -> bool {
    (1..=24).contains(&version.len())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

/// The configured HTTPS address a Web package may offer for review or use for its own login.
pub fn approved_site(app: &str, site: &str) -> bool {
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

/// The host of the address that a package `opens`, or nothing if a package may not have this
/// address. It is a website of somebody else, so it has a public name and always https, and
/// nothing that a reader could take for another host. `web/pack.py` has the same rule.
pub fn service_host(site: &str) -> Option<&str> {
    let (host, path) = site.strip_prefix("https://")?.split_once('/')?;
    let label = |part: &str| {
        (1..=63).contains(&part.len())
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let (_, last) = host.rsplit_once('.')?;
    let is_good = site.len() <= 200
        && host.split('.').all(label)
        // Otherwise it is the number of a device.
        && last.starts_with(|c: char| c.is_ascii_lowercase())
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@%/".contains(&b));
    is_good.then_some(host)
}

/// Only an atomic, complete installation has this marker at its final name.
pub fn ready(root: &Path) -> bool {
    root.join(ENGINE)
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir())
        && root
            .join(ENGINE)
            .join("installed")
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == 64)
}

/// Whether the launcher in the folder `engine` has this word in it. An engine from before ignores a
/// word that it does not know, so somebody has to ask first.
pub fn knows(engine: &Path, word: &str) -> Result<bool> {
    let launcher = fs::read(engine.join("launch"))?;
    Ok(launcher
        .windows(word.len())
        .any(|part| part == word.as_bytes()))
}

/// Existing file used only for an advisory lock. A manager signals an
/// idle native menu renderer here before trying the actual tree lease
/// again. No writer can change the installation without that lease.
pub fn graphics_intent(root: &Path) -> Option<fs::File> {
    // SAFETY: only read the current effective user.
    let owner = unsafe { libc::geteuid() };
    let trusted = |m: &fs::Metadata| m.uid() == owner && m.mode() & 0o022 == 0;
    let engine = root.join(ENGINE);
    let path = engine.join(GRAPHICS);
    for dir in [root, &engine, path.parent()?] {
        let m = dir.symlink_metadata().ok()?;
        if !m.is_dir() || !trusted(&m) {
            return None;
        }
    }
    let m = path.symlink_metadata().ok()?;
    if !m.is_file() || m.nlink() != 1 || !trusted(&m) {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let held = file.metadata().ok()?;
    (held.ino() == m.ino() && held.dev() == m.dev() && held.nlink() == 1 && trusted(&held))
        .then_some(file)
}

fn title(path: &Path) -> Option<String> {
    if !path.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.join("title"))
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut name = String::new();
    file.take(130).read_to_string(&mut name).ok()?;
    valid_title(&name).then_some(name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub online: bool,
    /// The TV can offer to forget a session without reading its contents.
    pub saved_login: bool,
}

pub fn private_login(m: &fs::Metadata, dir: &Path) -> bool {
    m.is_file()
        && m.nlink() == 1
        && dir
            .symlink_metadata()
            .is_ok_and(|d| d.is_dir() && d.uid() == m.uid())
        && m.len() <= LOGIN_LIMIT as u64
        && m.mode() & 0o7777 == 0o600
}

pub fn apps(root: &Path) -> Result<Vec<App>> {
    Ok(inventory(root)?.apps)
}

/// A best-effort menu can show what it finds. A paired remote also
/// needs to know whether an absent shortcut really was removed.
pub struct Inventory {
    pub apps: Vec<App>,
    pub complete: bool,
}

pub fn inventory(root: &Path) -> Result<Inventory> {
    let mut rows = Vec::new();
    let mut complete = true;
    let path = root.join(APPS);
    let metadata = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Inventory {
                apps: rows,
                complete,
            });
        }
        Err(e) => return Err(e),
    };
    if !metadata.is_dir() {
        return Err(std::io::Error::other("invalid web app directory"));
    }
    // One look ahead detects a truncated directory without opening
    // any additional app. Keep the existing limit on metadata reads.
    for (index, dir) in fs::read_dir(path)?.enumerate() {
        if index == 2 * LIMIT + 4 {
            complete = false;
            break;
        }
        let dir = dir?;
        let Some(file) = dir.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let id = file.strip_prefix(".off-").unwrap_or(&file);
        if !valid_id(id) {
            continue;
        }
        if let Some(name) = title(&dir.path()) {
            rows.push(App {
                id: id.into(),
                name,
                enabled: file == id,
                saved_login: dir
                    .path()
                    .join("login")
                    .symlink_metadata()
                    .is_ok_and(|m| private_login(&m, &dir.path())),
                online: dir
                    .path()
                    .join("online")
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file()),
            });
        } else {
            complete = false;
        }
    }
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    complete &= rows.len() <= LIMIT;
    rows.truncate(LIMIT);
    Ok(Inventory {
        apps: rows,
        complete,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_service_has_a_public_name_and_a_plain_https_address() {
        for (site, host) in [
            ("https://tv.example.test/live", "tv.example.test"),
            ("https://example.test/", "example.test"),
            ("https://a-1.example.test/a/b%20c;d=1", "a-1.example.test"),
        ] {
            assert_eq!(service_host(site), Some(host));
        }
        let long = format!("https://example.test/{}", "a".repeat(180));
        for site in [
            "http://example.test/",
            "https://example.test",
            "https://localhost/",
            "https://Example.test/",
            "https://example.test:8443/",
            "https://example.test@other.test/",
            "https://example.test/live?a=1",
            "https://example.test/live#a",
            "https://example.test/\\other.test",
            "https://example.test/a b",
            "https://ex\u{e4}mple.test/",
            "https://.example.test/",
            "https://-a.example.test/",
            "https://192.168.1.1/",
            "https://0x7f.0x1/",
            &long,
        ] {
            assert_eq!(service_host(site), None, "{site}");
        }
    }

    #[test]
    fn text_never_becomes_another_key_or_a_log_line() {
        let mut out = Vec::new();
        let input = Input::Text("é'test".into());
        assert!(!format!("{input:?}").contains("test"));
        input.send(&mut out).unwrap();
        Input::Key(b'U').send(&mut out).unwrap();
        assert_eq!(&out, "Té'test\nU".as_bytes());
        assert!(Input::Text("x\nO".into()).send(&mut out).is_err());
        assert!(
            Input::Text("x".repeat(MAX_TEXT + 1))
                .send(&mut out)
                .is_err()
        );
        assert!(Input::Key(b'T').send(&mut out).is_err());
        assert!(matches!(
            Message::read(&b"LWP1"[..]),
            Ok(Message::Keyboard { secret: true })
        ));
        assert!(Message::read(&b"cmd!"[..]).is_err());
        for (message, enabled) in [(b"LWB0", false), (b"LWB1", true)] {
            assert!(
                matches!(Message::read(&message[..]), Ok(Message::BackInside(value)) if value == enabled)
            );
        }
        assert!(Message::read(&b"LWB2"[..]).is_err());
    }
    #[test]
    fn frame_is_complete_little_endian_and_opaque() {
        assert!(Frame::read(b"XXXX".as_slice()).is_err());
        assert!(Frame::read(b"LWE1partial".as_slice()).is_err());
        let mut frame = vec![0; 4 + WIDTH * HEIGHT * 4];
        frame[..4].copy_from_slice(MAGIC);
        frame[4..8].copy_from_slice(&[1, 2, 3, 4]);
        *frame.last_mut().unwrap() = 127;
        let got = Frame::read(frame.as_slice()).unwrap();
        assert_eq!(got.row(0, 0, 2), [0xff03_0201, 0xff00_0000]);
        assert_eq!(got.row(WIDTH - 1, HEIGHT - 1, 1), [0xff00_0000]);
        assert_eq!(got, got.clone());
    }
    #[test]
    fn updates_are_bounded_complete_and_relative_to_one_picture() {
        fn update(bounds: [u16; 4], bytes: &[u8], old: Option<&Frame>) -> Result<Frame> {
            let mut data = b"LWR1".to_vec();
            for word in bounds {
                data.extend_from_slice(&word.to_le_bytes());
            }
            data.extend_from_slice(bytes);
            let Message::Picture(next) = Message::following(&data[..], old)? else {
                panic!("expected picture")
            };
            Ok(next)
        }
        let input = std::io::repeat(0).take((WIDTH * HEIGHT * 4) as u64);
        let start = Frame::read_pixels(input).unwrap();
        for bounds in [
            [0, 0, 0, 1],
            [0, 0, 1, 0],
            [1920, 0, 1, 1],
            [0, 1080, 1, 1],
            [1919, 1079, 2, 1],
            [65535; 4],
        ] {
            assert!(update(bounds, &[1; 16], Some(&start)).is_err());
        }
        assert!(update([0, 0, 1, 1], &[2; 4], None).is_err());
        assert!(update([4, 15, 2, 2], &[1; 15], Some(&start)).is_err());
        let next = update([4, 15, 2, 2], &[2; 16], Some(&start)).unwrap();
        assert_eq!(next.damage_since(&start), (4, 15, 2, 2));
        for row in [15, 16] {
            assert_eq!(start.row(3, row, 4), [0xff000000; 4]);
            assert_eq!(
                next.row(3, row, 4),
                [0xff000000, 0xff020202, 0xff020202, 0xff000000]
            );
        }
        assert!(Arc::ptr_eq(&start.0.bands[2], &next.0.bands[2]));
        let end = update([1919, 1079, 1, 1], &[7, 6, 5, 0], Some(&next)).unwrap();
        assert_eq!(end.row(1919, 1079, 1), [0xff050607]);
        assert_eq!(end.row(4, 15, 1), [0xff020202]);
        assert_eq!(end.damage_since(&next), (1919, 1079, 1, 1));
        assert_eq!(end.damage_since(&start), (0, 0, WIDTH, HEIGHT));
    }
    #[test]
    fn holes_are_black_until_somebody_asks_for_them() {
        let whole = std::io::repeat(0xff).take((WIDTH * HEIGHT * 4) as u64);
        let page = Frame::read_pixels(whole).unwrap();
        let update = |old: &Frame, [x, y, w, h]: [u16; 4], pixel: u32| {
            let mut data = b"LWR1".to_vec();
            for n in [x, y, w, h] {
                data.extend_from_slice(&n.to_le_bytes());
            }
            data.extend_from_slice(&pixel.to_le_bytes().repeat(usize::from(w * h)));
            let Message::Picture(next) = Message::following(&data[..], Some(old)).unwrap() else {
                panic!("expected picture")
            };
            next
        };
        assert!(page.open_row(0, 20, 4).is_none());
        // A dim white patch over a corner of four bands, two of them only by a part.
        let dim = 0x8080_8080;
        let open = update(&page, [2, 20, 2, 40], dim);
        for (y, is_open) in [
            (15, None),
            (19, Some(false)),
            (20, Some(true)),
            (59, Some(true)),
        ] {
            let expected = is_open.map(|is_open| match is_open {
                true => [u32::MAX, dim, dim, u32::MAX],
                false => [u32::MAX; 4],
            });
            assert_eq!(
                open.open_row(1, y, 4),
                expected.as_ref().map(|row| &row[..]),
                "{y}"
            );
        }
        assert_eq!(open.row(1, 30, 3), [u32::MAX, 0xff80_8080, 0xff80_8080]);
        assert!(open.open_row(0, 64, 1).is_none() && page.open_row(0, 30, 1).is_none());
        // What closes only a part of the hole leaves the rest open, and the last part ends that.
        let half = update(&open, [2, 20, 1, 40], 0xff00_0001);
        assert_eq!(
            half.open_row(1, 30, 3),
            Some(&[u32::MAX, 0xff00_0001, dim][..])
        );
        let closed = update(&half, [3, 16, 1, 48], 0xff00_0002);
        assert!((0..HEIGHT).all(|y| closed.open_row(0, y, 1).is_none()));
        assert_eq!(closed.row(1, 30, 3), [u32::MAX, 0xff00_0001, 0xff00_0002]);
        // A whole band can come with holes, too.
        let band = update(&closed, [0, 32, WIDTH as u16, 16], 0);
        assert_eq!(band.open_row(0, 40, 2), Some(&[0; 2][..]));
        assert_eq!(band.row(0, 40, 2), [BLACK; 2]);
    }
    #[test]
    fn full_width_updates_preserve_partial_bands_and_the_previous_frame() {
        let old = Frame::read_pixels(std::io::repeat(0)).unwrap();
        let last = (HEIGHT - 1) / BAND * BAND;
        for (top, height) in [(BAND, BAND), (BAND - 1, BAND + 2), (last, HEIGHT - last)] {
            let mut data = b"LWR1".to_vec();
            for n in [0, top, WIDTH, height] {
                data.extend_from_slice(&(n as u16).to_le_bytes());
            }
            for y in top..top + height {
                data.extend_from_slice(&(y as u32).to_le_bytes().repeat(WIDTH));
            }
            assert!(Message::following(&data[..data.len() - 1], Some(&old)).is_err());
            let Message::Picture(next) = Message::following(&data[..], Some(&old)).unwrap() else {
                panic!("expected picture")
            };
            assert_eq!(next.damage_since(&old), (0, top, WIDTH, height));
            for y in top - 1..(top + height + 1).min(HEIGHT) {
                let expected = if (top..top + height).contains(&y) {
                    0xff00_0000 | y as u32
                } else {
                    0xff00_0000
                };
                assert!(next.row(0, y, WIDTH).iter().all(|&p| p == expected));
                assert!(old.row(0, y, WIDTH).iter().all(|&p| p == 0xff00_0000));
            }
        }
    }
    #[test]
    fn no_paths_or_markup() {
        for bad in [
            "", ".", "screen", "Lumo", "a/b", ".off-web", "hello\n", "a..b",
        ] {
            assert!(!valid_id(bad));
        }
        assert!(valid_id("gallery-2"));
        assert!(valid_title("Photo viewer (beta)"));
        assert!(!valid_title("Closed\nOK"));
        assert!(!valid_title("<title>"));
    }
}
