// SPDX-License-Identifier: GPL-2.0-or-later
//! What Base and `lumo-streaming` agree on. That program shows one app at a time in the browser
//! that the TV was made with, for films that need the TV's licensed path. It is an optional extra.
//! Without its program, its list or the browser's files of the original, nothing of it shows on the TV.
//!
//! The list is Lumo's own and comes with the extra: a file with one flat JSON object per line, such
//! as `{"id":"test","name":"Test","start":"https://a.example/tv","hosts":"a.example b.example"}`.
//! Base shows the name and `lumo-streaming` opens the address. An app can only start at one of its
//! hosts. What its pages load after that is free, because a service has its parts in many places. A
//! line that isn't valid counts as absent.
//!
//! Base starts `lumo-streaming open ID` as root with an empty environment but `MEDIA` and
//! `PICTURES`, the numbers of two open files: the connection to the TV's player, in the form of
//! `cast::media`, and the memory that decoded pictures are shared in. `OPENER` names a third, over
//! which Base has the pictures of protected films opened, as `cast::seal` says. Standard input has a letter
//! for each press of a key, like `web::Input::Key`. On standard output comes `web::Message::Below`
//! once the first picture is on the screen. The end of the input or SIGTERM ends the app. If it
//! has closed itself, the exit status is 0.
use crate::json::Value;
use crate::web::{valid_id, valid_title};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Result};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub const PROGRAM: &str = "/system/bin/lumo-streaming";
/// Everything of the extra on the TV's storage.
pub const FOLDER: &str = "/data/lumo-extras/streaming";
/// In `FOLDER`.
pub const LIST: &str = "apps";
/// The first word for `PROGRAM`, before the name of an app.
pub const OPEN: &str = "open";
pub const MEDIA: &str = "LUMO_STREAMING_MEDIA";
pub const PICTURES: &str = "LUMO_STREAMING_PICTURES";
/// The number of the file from `cast::seal::Opener::pair` for the process with the sealed part of
/// the chip. Without it no protected film plays.
pub const OPENER: &str = "LUMO_STREAMING_OPENER";
/// The TV's own browser, one image of the original, which the program mounts from `IMAGE_AT`
/// bytes on. It stays where the original has it: `clean` keeps it, `lumo-start parts` puts it back.
pub const IMAGE: &str = "/data/Demo/apps/conjure.sx7.img";
pub const IMAGE_AT: u64 = 4096;
/// The libraries of the original that the browser needs too, its graphics and NSS, in `original()`'s
/// `lib`.
pub const LIBRARIES: [&str; 20] = [
    "libMali.so",
    "libEGL.so",
    "libEGL.so.1",
    "libEGL.so.1.4",
    "libGLESv1_CM.so",
    "libGLESv1_CM.so.1",
    "libGLESv1_CM.so.1.1",
    "libGLESv2.so",
    "libGLESv2.so.2",
    "libGLESv2.so.2.0",
    "libfreebl3.so",
    "libfreeblpriv3.so",
    "libnspr4.so",
    "libnss3.so",
    "libnssckbi.so",
    "libnssutil3.so",
    "libplc4.so",
    "libplds4.so",
    "libsoftokn3.so",
    "libsqlite3.so",
];
/// The most apps that the TV offers.
pub const LIMIT: usize = 200;
/// A longer file is no list of ours.
const LONGEST: u64 = 128 << 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub start: String,
    pub hosts: Vec<String>,
}

/// Where the original system partition is: Lumo's folder lies over it, or nothing does.
pub fn original() -> &'static str {
    match Path::new("/system/original/lib").is_dir() {
        true => "/system/original",
        false => "/system",
    }
}

/// Whether everything of the original that the browser needs is on this TV.
fn is_complete() -> bool {
    let library = |name: &&str| Path::new(original()).join("lib").join(name).is_file();
    Path::new(IMAGE).is_file() && LIBRARIES.iter().all(library)
}

/// The apps that this TV has now, as the Hub knows them. None of them can be turned off alone.
pub fn installed() -> Vec<crate::web::App> {
    let is_there = Path::new(PROGRAM).is_file() && is_complete();
    let list = if is_there {
        apps(Path::new(FOLDER))
    } else {
        Vec::new()
    };
    let app = |app: App| crate::web::App {
        id: app.id,
        name: app.name,
        enabled: true,
        online: true,
        saved_login: false,
    };
    list.into_iter().map(app).collect()
}

/// The apps of the list in `folder`, or none.
pub fn apps(folder: &Path) -> Vec<App> {
    let text = read(&folder.join(LIST)).unwrap_or_default();
    let mut apps: Vec<App> = Vec::new();
    for app in text.lines().filter_map(App::read) {
        if apps.len() < LIMIT && apps.iter().all(|other| other.id != app.id) {
            apps.push(app);
        }
    }
    apps
}

fn read(path: &Path) -> Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || about.len() > LONGEST {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut text = String::new();
    file.take(LONGEST).read_to_string(&mut text)?;
    Ok(text)
}

impl App {
    /// This app with `address` as its start page, if one of its hosts has it.
    pub fn at(&self, address: &str) -> Option<Self> {
        let app = Self {
            start: address.into(),
            ..self.clone()
        };
        app.is_valid().then_some(app)
    }

    fn read(line: &str) -> Option<Self> {
        let mut fields = crate::json::read(line)?;
        let mut take = |name: &str| {
            let at = fields.iter().position(|(field, _)| field == name)?;
            match fields.swap_remove(at).1 {
                Value::Text(text) => Some(text),
                _ => None,
            }
        };
        let app = Self {
            id: take("id")?,
            name: take("name")?,
            start: take("start")?,
            hosts: take("hosts")?.split(' ').map(str::to_owned).collect(),
        };
        app.is_valid().then_some(app)
    }

    /// The first page has to be at one of the hosts, or it could not open.
    fn is_valid(&self) -> bool {
        let start = &self.start;
        let rest = start.strip_prefix("https://");
        let Some(rest) = rest.or_else(|| start.strip_prefix("http://")) else {
            return false;
        };
        let place = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let (host, port) = place.split_once(':').unwrap_or((place, "443"));
        valid_id(&self.id)
            && valid_title(&self.name)
            && start.bytes().all(|sign| sign.is_ascii_graphic())
            && port.parse().is_ok_and(|port: u16| port != 0)
            && self.hosts.iter().all(|host| is_host(host))
            && self.hosts.iter().any(|other| other == host)
    }
}

/// A name or an IPv4 address in small letters, never a pattern for several.
fn is_host(host: &str) -> bool {
    let is_part = |part: &str| {
        (1..=63).contains(&part.len())
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part
                .bytes()
                .all(|sign| sign.is_ascii_lowercase() || sign.is_ascii_digit() || sign == b'-')
    };
    host.len() <= 253 && host.split('.').all(is_part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const TEST: &str = r#"{"id":"test","name":"Streaming Test","start":"http://10.0.2.2:8080/tv?a=1","hosts":"10.0.2.2 a.example"}"#;

    #[test]
    fn an_app_has_a_name_an_address_and_the_host_of_that_address() {
        let app = App::read(TEST).unwrap();
        assert_eq!((&*app.id, &*app.name), ("test", "Streaming Test"));
        assert_eq!(app.start, "http://10.0.2.2:8080/tv?a=1");
        assert_eq!(app.hosts, ["10.0.2.2", "a.example"]);
        for (good, bad) in [
            ("\"test\"", "\"screen\""),
            ("\"test\"", "\"../test\""),
            ("Streaming Test", "Streaming\\nTest"),
            ("http://", "file://"),
            ("http://", "http://a@"),
            (":8080", ":0"),
            ("/tv?a=1", "/tv --option"),
            ("\"10.0.2.2 ", "\"10.0.2.3 "),
            ("a.example", "*.example"),
            ("a.example", "a.example,b.example"),
            ("a.example\"", "a.example \""),
            ("\"hosts\"", "\"places\""),
        ] {
            assert!(TEST.contains(good), "{good}");
            assert_eq!(App::read(&TEST.replacen(good, bad, 1)), None, "{bad}");
        }
    }

    #[test]
    fn every_app_that_lumo_ships_is_valid() {
        let list = include_str!("../../streaming/apps");
        let apps: Vec<_> = list.lines().map(App::read).collect();
        assert!(apps.len() >= 2 && apps.iter().all(Option::is_some));
    }

    #[test]
    fn another_start_page_has_to_be_at_one_of_the_hosts() {
        let app = App::read(TEST).unwrap();
        let other = app.at("https://a.example/film/7").unwrap();
        assert_eq!(other.start, "https://a.example/film/7");
        assert_eq!(app.at("https://b.example/"), None);
        assert_eq!(app.at("https://a.example.b/"), None);
    }

    #[test]
    fn a_damaged_line_or_file_only_hides_what_is_in_it() {
        let folder = std::env::temp_dir().join(format!("lumo-streaming-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let names = || -> Vec<String> { apps(&folder).into_iter().map(|app| app.name).collect() };
        assert!(names().is_empty(), "no list");
        let list = folder.join(LIST);
        let again = TEST.replace("Streaming Test", "Again");
        let other = again.replace("\"test\"", "\"other\"");
        fs::write(&list, format!("{TEST}\nno app\n\n{again}\n{other}\n")).unwrap();
        assert_eq!(names(), ["Streaming Test", "Again"]);
        fs::write(&list, format!("{TEST}\n{}", " ".repeat(LONGEST as usize))).unwrap();
        assert!(names().is_empty(), "too long");
        fs::rename(&list, folder.join("real")).unwrap();
        fs::write(folder.join("real"), TEST).unwrap();
        std::os::unix::fs::symlink("real", &list).unwrap();
        assert!(names().is_empty(), "a link");
        fs::remove_dir_all(folder).unwrap();
    }
}
