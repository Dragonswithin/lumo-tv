// SPDX-License-Identifier: GPL-2.0-or-later
//! Who the receiver is for the phones at home, from one start to the next.
//!
//! The receiver makes up numbers and a key for itself at its first start and writes them into its
//! settings, which are only in memory. Without them each start would be a new device, and a phone
//! would forget the one that it knows. So this keeps these three, in Lumo's folder for this program.
//!
//! It also keeps where Google has the page for a receiver that nobody uses, with its pictures and
//! the TV's name. Google sends that some seconds after a start, but the receiver only looks at it
//! while it starts. Without it the screen stays black until somebody casts. So the receiver has to
//! start once more when the first one arrives, see `follow`.
//!
//! Nothing else in the receiver's settings stays. `pages` keeps what its pages have stored. Making the
//! TV as new deletes the folder.
use crate::choices;
use serde_json::{Map, Value};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

/// The receiver's names for them: its number at home, the one for Google's servers, and the key for
/// its encrypted connections.
const FIELDS: [&str; 3] = [NUMBER, "cloud-device-id", "pkcs8-rsa-private-key"];
const NUMBER: &str = "ssdp-udn";
/// The receiver's name for Google's page while nobody casts. Its value is a text with JSON in it.
const IDLE: &str = "last-idle-screen-config";
/// How the address of such a page begins: the receiver's own page, which shows another one.
const SHOWS: &str = "chrome://home?remote_url=https%3A%2F%2F";
const GOOGLE: &str = ".google.com";
const FILE: &str = "identity";
/// The receiver talks to the whole network, so its file is not to be trusted. The key has about 1600
/// letters, and what Google sends about the page 1000.
const LONGEST: usize = 8192;
const LARGEST_FILE: u64 = 256 * 1024;
/// The receiver polls five times per second. A full or read-only
/// store should get a chance to recover without hammering flash.
const RETRY: Duration = Duration::from_secs(5);

/// A replacement can have the same modification time as the file it replaces.
#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    written: SystemTime,
    changed: (i64, i64),
}

impl Stamp {
    fn of(file: &Metadata) -> Result<Self> {
        Ok(Self {
            device: file.dev(),
            inode: file.ino(),
            length: file.len(),
            written: file.modified()?,
            changed: (file.ctime(), file.ctime_nsec()),
        })
    }
}

/// Open once. The receiver can replace its settings while we look at them, or keep
/// writing after the size check. Never wait for a pipe or follow the receiver's links.
fn settings(path: &Path, seen: Option<Stamp>) -> Result<Option<(Stamp, Map<String, Value>)>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(libc::ENOENT | libc::ELOOP | libc::ENXIO)
            ) =>
        {
            return Ok(None);
        }
        file => file?,
    };
    let about = file.metadata()?;
    if !about.is_file() || !(1..=LARGEST_FILE).contains(&about.len()) {
        return Ok(None);
    }
    let stamp = Stamp::of(&about)?;
    if seen == Some(stamp) {
        return Ok(None);
    }
    let mut bytes = vec![0; stamp.length as usize];
    match (&file).read_exact(&mut bytes) {
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        read => read?,
    }
    if Stamp::of(&file.metadata()?)? != stamp {
        return Ok(None);
    }
    let fields = understand(&bytes);
    Ok(FIELDS
        .iter()
        .all(|name| fields.contains_key(*name))
        .then_some((stamp, fields)))
}

pub struct Identity {
    /// The way to Lumo's folder, which the receiver's space covers. Without it nothing stays.
    folder: Option<File>,
    fields: Map<String, Value>,
    /// When the receiver had last written its settings.
    seen: Option<Stamp>,
    retry_at: Option<Instant>,
}

impl Identity {
    pub fn load(folder: &Path) -> Self {
        let mut this = Self {
            folder: File::open(folder).ok(),
            fields: Map::new(),
            seen: None,
            retry_at: None,
        };
        match this
            .place(FILE)
            .map(|path| settings(Path::new(&path), None))
        {
            Some(Ok(Some((_, fields)))) => this.fields = fields,
            // It may be readable at the next start, so nothing takes its place until then.
            Some(Err(error)) => {
                this.folder = None;
                eprintln!("lumo-cast: phones will see a new device this time: {error}");
            }
            _ => {}
        }
        this
    }

    pub fn fields(&self) -> Map<String, Value> {
        self.fields.clone()
    }

    /// The number at home as the receiver announces it in the network: 32 hexadecimal digits
    /// without the lines between them. `None` until it has made one up.
    pub fn number(&self) -> Option<String> {
        let text = self.fields.get(NUMBER)?.as_str()?;
        let digits = text.replace('-', "").to_ascii_lowercase();
        let is_one = digits.len() == 32 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        is_one.then_some(digits)
    }

    /// Keep what the receiver has written, once it has everything. `home` is its home folder. True
    /// means that it has to start again to show Google's page, because it did not know one so far.
    pub fn follow(&mut self, home: &Path) -> Result<bool> {
        self.follow_at(home, Instant::now())
    }

    fn follow_at(&mut self, home: &Path, now: Instant) -> Result<bool> {
        if self.retry_at.is_some_and(|next| now < next) {
            return Ok(false);
        }
        let result = self.save_changes(home);
        self.retry_at = result.is_err().then(|| now.max(Instant::now()) + RETRY);
        result
    }

    fn save_changes(&mut self, home: &Path) -> Result<bool> {
        let Some((stamp, now)) = settings(&home.join(choices::FILE), self.seen)? else {
            return Ok(false);
        };
        if now == self.fields {
            self.seen = Some(stamp);
            return Ok(false);
        }
        let (Some(new), Some(place)) = (self.place("identity.new"), self.place(FILE)) else {
            return Ok(false);
        };
        // A previous start may have stopped before rename. Discard that name without
        // opening its target. The new file must be private from the first byte.
        match fs::remove_file(&new) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        let save = || -> Result<()> {
            output.write_all(&serde_json::to_vec(&now)?)?;
            output.sync_all()?;
            fs::rename(&new, place)?;
            Ok(())
        };
        save().inspect_err(|_| {
            let _ = fs::remove_file(&new);
        })?;
        if let Some(folder) = &self.folder {
            folder.sync_all()?;
        }
        let is_first = now.contains_key(IDLE) && !self.fields.contains_key(IDLE);
        self.fields = now;
        self.seen = Some(stamp);
        Ok(is_first)
    }

    fn place(&self, name: &str) -> Option<String> {
        let folder = self.folder.as_ref()?.as_raw_fd();
        Some(format!("/proc/self/fd/{folder}/{name}"))
    }
}

/// The fields to keep, as far as they are there and look like what they are.
fn understand(text: &[u8]) -> Map<String, Value> {
    let Ok(Value::Object(mut all)) = serde_json::from_slice(text) else {
        return Map::new();
    };
    let is_good = |name: &str, value: &Value| {
        let text = value.as_str().unwrap_or_default();
        let fits = (1..=LONGEST).contains(&text.len());
        fits && match name {
            IDLE => is_from_google(text),
            _ => text.bytes().all(|letter| letter.is_ascii_graphic()),
        }
    };
    FIELDS
        .into_iter()
        .chain([IDLE])
        .filter_map(|name| all.remove_entry(name))
        .filter(|(name, value)| is_good(name, value))
        .collect()
}

/// Whether the page is one of Google's. Somebody who gets into the receiver could write another
/// address there, and that page would come back with every start.
fn is_from_google(page: &str) -> bool {
    let Ok(page) = serde_json::from_str::<Value>(page) else {
        return false;
    };
    let address = page["launch_info"]["source"].as_str().unwrap_or_default();
    let Some((computer, _)) = address
        .strip_prefix(SHOWS)
        .and_then(|rest| rest.split_once("%2F"))
    else {
        return false;
    };
    let is_name = |letter: u8| letter.is_ascii_alphanumeric() || matches!(letter, b'.' | b'-');
    computer.ends_with(GOOGLE) && computer.bytes().all(is_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn an_untrusted_file_cannot_replace_the_last_good_identity() {
        let root = std::env::temp_dir().join(format!("lumo-settings-{}", std::process::id()));
        let home = root.join("home");
        fs::create_dir_all(&home).unwrap();
        let path = home.join(choices::FILE);
        let good =
            json!({"ssdp-udn": "one", "cloud-device-id": "CD", "pkcs8-rsa-private-key": "a+/="});
        let mut next = good.clone();
        next[NUMBER] = "two".into();
        let mut current = Identity::load(&root);
        fs::write(&path, good.to_string()).unwrap();
        let written = path.metadata().unwrap().modified().unwrap();
        current.follow(&home).unwrap();
        fs::remove_file(&path).unwrap();
        let other = root.join("other");
        fs::write(&other, next.to_string()).unwrap();
        symlink(&other, &path).unwrap();
        assert!(!current.follow(&home).unwrap());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(!current.follow(&home).unwrap());
        fs::remove_dir(&path).unwrap();
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: The path is a valid C string for the duration of the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(!current.follow(&home).unwrap());
        fs::remove_file(&path).unwrap();
        let mut large = next.to_string().into_bytes();
        large.resize(LARGEST_FILE as usize + 1, b' ');
        fs::write(&path, &large).unwrap();
        assert!(!current.follow(&home).unwrap());
        fs::write(&path, b"{").unwrap();
        assert!(!current.follow(&home).unwrap());
        assert_eq!(Value::Object(current.fields()), good);
        assert_eq!(Value::Object(Identity::load(&root).fields()), good);

        // A failed write must be retried even if the receiver never writes again.
        let temporary = root.join("identity.new");
        fs::create_dir(&temporary).unwrap();
        fs::write(&path, &large[..LARGEST_FILE as usize]).unwrap();
        File::open(&path).unwrap().set_modified(written).unwrap();
        assert!(current.follow(&home).is_err());
        assert_eq!(Value::Object(current.fields()), good);
        assert_eq!(Value::Object(Identity::load(&root).fields()), good);
        fs::remove_dir(&temporary).unwrap();
        let next_try = current.retry_at.unwrap();
        assert!(
            !current
                .follow_at(&home, next_try - Duration::from_millis(1))
                .unwrap()
        );
        assert_eq!(Value::Object(current.fields()), good);
        symlink(&other, &temporary).unwrap();
        current.follow_at(&home, next_try).unwrap();
        assert!(current.retry_at.is_none());
        assert_eq!(Value::Object(Identity::load(&root).fields()), next);
        assert_eq!(fs::read_to_string(other).unwrap(), next.to_string());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_start_is_the_same_device_and_nothing_else_stays() {
        let root = std::env::temp_dir().join(format!("lumo-identity-{}", std::process::id()));
        let (folder, home) = (root.join("lumo-cast"), root.join("home"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&home).unwrap();
        let mut one = Identity::load(&folder);
        assert!(one.fields().is_empty());
        assert!(!one.follow(&home).unwrap());
        let who =
            json!({"ssdp-udn": "12-ab", "cloud-device-id": "CD", "pkcs8-rsa-private-key": "a+/="});
        let mut all = who.clone();
        all["tos-accepted"] = true.into();
        all["eureka-name"] = "Somebody".into();
        fs::write(home.join(choices::FILE), all.to_string()).unwrap();
        assert!(!one.follow(&home).unwrap());
        let next = Identity::load(&folder);
        assert_eq!(Value::Object(next.fields()), who);
        let about = fs::metadata(folder.join(FILE)).unwrap();
        assert_eq!(about.permissions().mode() & 0o777, 0o600);
        // Half of it is no identity, and neither is something that is no text.
        for wrong in [json!({"ssdp-udn": "9"}), json!({"ssdp-udn": 9}), json!([])] {
            let mut next = Identity::load(&folder);
            fs::write(home.join(choices::FILE), wrong.to_string()).unwrap();
            next.follow(&home).unwrap();
            assert_eq!(Value::Object(Identity::load(&folder).fields()), who);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_identity_that_cannot_be_read_now_is_not_replaced() {
        let root = std::env::temp_dir().join(format!("lumo-unread-{}", std::process::id()));
        let (folder, home) = (root.join("lumo-cast"), root.join("home"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&home).unwrap();
        let who = |id: &str| json!({"ssdp-udn": id, "cloud-device-id": "CD", "pkcs8-rsa-private-key": "a"});
        let (file, old) = (folder.join(FILE), who("old"));
        fs::write(&file, old.to_string()).unwrap();
        let allow = |mode| fs::set_permissions(&file, PermissionsExt::from_mode(mode)).unwrap();
        allow(0);
        let mut one = Identity::load(&folder);
        allow(0o600);
        assert!(one.fields().is_empty());
        // The receiver has made up another one for itself.
        fs::write(home.join(choices::FILE), who("new").to_string()).unwrap();
        assert!(!one.follow(&home).unwrap());
        assert_eq!(Value::Object(Identity::load(&folder).fields()), old);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn phones_can_compare_its_number_with_the_announcement() {
        let of = |number: Value| Identity {
            folder: None,
            fields: Map::from_iter([(NUMBER.into(), number)]),
            seen: None,
            retry_at: None,
        };
        let announced = Some("0123456789abcdef0123456789abcdef".into());
        for number in [
            "01234567-89ab-cdef-0123-456789abcdef",
            "0123456789ABCDEF0123456789ABCDEF",
        ] {
            assert_eq!(of(number.into()).number(), announced);
        }
        let wrong = ["", "12-ab", "0123456789abcdef0123456789abcdeg"].map(Value::from);
        for number in wrong.into_iter().chain([json!(12), Value::Null]) {
            assert_eq!(of(number.clone()).number(), None, "{number}");
        }
    }

    #[test]
    fn the_first_page_of_google_needs_a_new_start() {
        let root = std::env::temp_dir().join(format!("lumo-idle-{}", std::process::id()));
        let (folder, home) = (root.join("lumo-cast"), root.join("home"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&home).unwrap();
        let page = |computer: &str| {
            let source = format!("{SHOWS}{computer}%2Fcast%2Fhome");
            json!({"app_id": "12", "launch_info": {"source": source}}).to_string()
        };
        let mut one = Identity::load(&folder);
        let write = |one: &mut Identity, page: Option<String>| {
            let mut all =
                json!({"ssdp-udn": "1", "cloud-device-id": "2", "pkcs8-rsa-private-key": "3"});
            if let Some(page) = page {
                all[IDLE] = page.into();
            }
            fs::write(home.join(choices::FILE), all.to_string()).unwrap();
            // Two writes can come within one step of the clock.
            one.seen = None;
            one.follow(&home).unwrap()
        };
        assert!(!write(&mut one, None));
        for wrong in ["example.com", "google.com.example.com", "a%40x.google.com"] {
            assert!(!write(&mut one, Some(page(wrong))));
            assert!(!Identity::load(&folder).fields().contains_key(IDLE));
        }
        assert!(!write(&mut one, Some("no JSON".into())));
        let first = page("clients3.google.com");
        assert!(write(&mut one, Some(first.clone())));
        assert_eq!(Identity::load(&folder).fields()[IDLE], first);
        // Another one is for the next start, whenever that is.
        assert!(!write(&mut one, Some(page("www.google.com"))));
        fs::remove_dir_all(root).unwrap();
    }
}
