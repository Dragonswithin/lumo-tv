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
//! Nothing else that the receiver writes there stays. Making the TV as new deletes the folder.
use crate::choices;
use serde_json::{Map, Value};
use std::fs::{self, File, Permissions};
use std::io::{ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::SystemTime;

/// The receiver's names for them: its number at home, the one for Google's servers, and the key for
/// its encrypted connections.
const FIELDS: [&str; 3] = ["ssdp-udn", "cloud-device-id", "pkcs8-rsa-private-key"];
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

pub struct Identity {
    /// The way to Lumo's folder, which the receiver's space covers.
    folder: Option<File>,
    fields: Map<String, Value>,
    /// When the receiver had last written its settings.
    seen: Option<SystemTime>,
}

impl Identity {
    pub fn load(folder: &Path) -> Self {
        let mut this = Self {
            folder: File::open(folder).ok(),
            fields: Map::new(),
            seen: None,
        };
        match this.place(FILE).map(fs::read) {
            Some(Ok(text)) => this.fields = understand(&text),
            Some(Err(error)) if error.kind() != ErrorKind::NotFound => {
                eprintln!("lumo-cast: phones will see a new device: {error}");
            }
            _ => {}
        }
        this
    }

    pub fn fields(&self) -> Map<String, Value> {
        self.fields.clone()
    }

    /// Keep what the receiver has written, once it has everything. `home` is its home folder. True
    /// means that it has to start again to show Google's page, because it did not know one so far.
    pub fn follow(&mut self, home: &Path) -> Result<bool> {
        let file = home.join(choices::FILE);
        let Ok(about) = fs::symlink_metadata(&file) else {
            return Ok(false);
        };
        let written = about.modified().ok();
        if written == self.seen || !about.is_file() || about.len() > LARGEST_FILE {
            return Ok(false);
        }
        self.seen = written;
        let now = understand(&fs::read(&file)?);
        let is_whole = FIELDS.iter().all(|name| now.contains_key(*name));
        if !is_whole || now == self.fields {
            return Ok(false);
        }
        let (Some(new), Some(place)) = (self.place("identity.new"), self.place(FILE)) else {
            return Ok(false);
        };
        fs::write(&new, "")?;
        fs::set_permissions(&new, Permissions::from_mode(0o600))?;
        fs::write(&new, Value::Object(now.clone()).to_string())?;
        File::open(&new)?.sync_all()?;
        fs::rename(new, place)?;
        let is_first = now.contains_key(IDLE) && !self.fields.contains_key(IDLE);
        self.fields = now;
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
