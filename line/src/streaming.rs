// SPDX-License-Identifier: GPL-2.0-or-later
//! What Base and `lumo-streaming` agree on. That program shows one app at a time in a program that
//! the TV was made with, for films that need the TV's licensed path: the TV's browser, Cobalt for
//! YouTube, or Netflix's own. It is an optional extra. Without its program, its list or the files of the original that an
//! app needs, nothing of that app shows on the TV.
//!
//! The list is Lumo's own and comes with the extra: a file with one flat JSON object per line, such
//! as `{"id":"test","name":"Test","start":"https://a.example/tv","hosts":"a.example b.example"}`.
//! Base shows the name and `lumo-streaming` opens the address. An app can only start at one of its
//! hosts. What its pages load after that is free, because a service has its parts in many places. A
//! line that isn't valid counts as absent.
//!
//! Instead of `start` and `hosts` an app can have `"number":"9"`, the maker's number of it, which counts
//! apart for Cobalt. Then the address comes from the TV's own list, see `addresses`, and an app that is
//! not in there is absent. Every app that Lumo ships is named this way, so that none of the maker's
//! addresses is in Lumo.
//! More fields may be there:
//!
//! - `"browser":"cobalt"` for YouTube's pages, in the TV's own program for them.
//! - `"browser":"netflix"` for Netflix, in the TV's own program for it. That one finds its service
//!   itself, so its line has no address and no number.
//! - `"browser":"lumo"` for a service that needs no licensed path and opens in Lumo's own Web
//!   Engine, through `lumo-web open ID`, see `web/src/service.rs`. Its address follows the rules of
//!   `web::service_host`, and may have a `?` and a `#`. `"original"`, the TV's own browser, is the
//!   default.
//! - `"size":"1920x1080"` for a page that is made for this size. `"1280x720"` is the default.
//! - `"webgl":true` for a page that is drawn with WebGL and shows nothing without it. Only then may
//!   the process of the page in the Web Engine use the graphics chip. The TV's own browser always
//!   has WebGL, so there the word is an error.
//! - `"device":true` for one of the four services that ask for a number of this TV, see `device`.
//!   For any other app the word is an error.
//!
//! Base starts `lumo-streaming open ID` as root with an empty environment but `MEDIA` and
//! `PICTURES`, the numbers of two open files: the connection to the TV's player, in the form of
//! `cast::media`, and the memory that decoded pictures are shared in. `OPENER` names a third, over
//! which Base has the pictures of protected films opened, as `cast::seal` says. Standard input has a letter
//! for each press of a key, like `web::Input::Key`. On standard output comes `web::Message::Below`
//! once the first picture is on the screen. The end of the input or SIGTERM ends the app. If it
//! has closed itself, the exit status is 0.
mod addresses;
pub mod device;

use crate::json::Value;
use crate::web::{self, service_host, valid_id, valid_title};
use std::cell::OnceCell;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Result};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub const PROGRAM: &str = "/system/bin/lumo-streaming";
/// Everything of the extra on the TV's storage.
pub const FOLDER: &str = "/data/lumo-extras/streaming";
/// In `FOLDER`.
pub const LIST: &str = "apps";
/// The folders in `FOLDER` in which the services keep who is signed in: the TV's own browser, Cobalt,
/// Netflix's program and Lumo's engine, and the one with PlayReady's keys and licences. No update
/// touches them, and Lumo's reset removes them.
pub const HOMES: [&str; 5] = [
    "home",
    "home-cobalt",
    "home-netflix",
    LUMO_HOME,
    PLAYREADY_HOME,
];
/// See `streaming/src/prkept.rs`.
pub const PLAYREADY_HOME: &str = "home-playready";
/// The number under which `amazon/src/cast.rs` finds the launcher's messages. What Amazon's server
/// itself prints goes nowhere.
pub const AMAZON_LOG: i32 = 11;
/// It has a folder for each app that was open, see `web/src/kept.rs`.
pub const LUMO_HOME: &str = "home-lumo";
/// The first word for `PROGRAM`, before the name of an app.
pub const OPEN: &str = "open";
/// The first word for the server of the helper script, which both browsers need, and then the
/// version of the TV's first system. It serves until its parent ends, see `streaming/src/answers.rs`.
pub const ANSWERS: &str = "answers";
/// How `web/runtime/launch.c` hears the size of a page of this list and the words for the browser's
/// name. An engine without this word cannot open such a page.
pub const TV_PAGE: &str = "LUMO_WEB_TV";
/// Leads the page of an app with `webgl` to the graphics chip, in the folder of the engine, see
/// `web/runtime/graphics.h`. An engine that has it also has a launcher that knows the word for it.
pub const WEBGL: &str = "foreground/usr/lib/arm-linux-gnueabihf/webgl/libEGL.so.1";
pub const MEDIA: &str = "LUMO_STREAMING_MEDIA";
pub const PICTURES: &str = "LUMO_STREAMING_PICTURES";
/// The number of the file from `cast::seal::Opener::pair` for the process with the sealed part of
/// the chip. Without it no protected film plays.
pub const OPENER: &str = "LUMO_STREAMING_OPENER";
/// The TV's own browser, one image of the original, which the program mounts from `IMAGE_AT`
/// bytes on. It stays where the original has it: `clean` keeps it, `lumo-start parts` puts it back.
pub const IMAGE: &str = "/data/Demo/apps/conjure.sx7.img";
pub const IMAGE_AT: u64 = 4096;
/// The same for Cobalt, the TV's program for YouTube and YouTube TV. The long name is its version's.
pub const COBALT: &str = "/data/apps/cobalt/cobalt.63bebd137ba35cb6ee80fbae39fee9d4bc29e218.img";
/// Lumo's library for Cobalt, in `FOLDER`. The folder has it under each name that Cobalt asks for.
pub const COBALT_LIBRARY: &str = "programs/libprograms.so";
/// The libraries of the original that the browser needs too, its graphics and NSS, in `original()`'s
/// `lib`. Cobalt needs the graphics.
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
/// How many of `LIBRARIES`, from the first on, are the graphics.
pub const GRAPHICS: usize = 10;
/// The TV's program for Netflix, a folder in `original()`.
pub const NETFLIX: &str = "bin/netflix";
/// This TV's identity for Netflix, encrypted for its chip. Only the owner can put it there, and without it the
/// program ends at once.
pub const NETFLIX_IDENTITY: &str = "/data/lumo-extras/identity/netflix/native_netflix_esn.bin.enc";
/// Lumo's way to Netflix's signed program, in `FOLDER`, under the names that the program asks for.
pub const NETFLIX_LIBRARY: &str = "netflix/libarmorgate.so";
/// The open libraries that Netflix's program was built with, in the versions of the original's `lib`.
/// Newer ones have other names and other functions.
pub const OPEN_LIBRARIES: [&str; 17] = [
    "libcrypto.so.1.0.0",
    "libssl.so.1.0.0",
    "libcurl.so.4",
    "libcares.so.2",
    "libnghttp2.so.14",
    "libpng16.so.16",
    "libjpeg.so.9",
    "libwebp.so.5",
    "libmng.so.1",
    "libfreetype.so.6",
    "libexpat.so.1",
    "libz.so.1",
    "libogg.so.0",
    "libvorbisidec.so.1",
    "libicudata.so.54",
    "libicui18n.so.54",
    "libicuuc.so.54",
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
    pub browser: Browser,
    pub size: Size,
    /// Whether the page may use the graphics chip.
    pub webgl: bool,
    /// Whether the page may get the number of this TV.
    pub device: bool,
}

/// Which browser opens an app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Browser {
    /// The one that the TV was made with, through `PROGRAM`.
    #[default]
    Original,
    /// The TV's program for YouTube, through `PROGRAM` as well.
    Cobalt,
    /// The TV's program for Netflix, through `PROGRAM` too.
    Netflix,
    /// Lumo's Web Engine.
    Lumo,
}

/// How large a page takes its window to be, in pixels of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// Most pages for TVs are made for it, and the picture has less to draw.
    #[default]
    Hd,
    FullHd,
}

impl Size {
    pub fn pixels(self) -> (u32, u32) {
        match self {
            Self::Hd => (1280, 720),
            Self::FullHd => (1920, 1080),
        }
    }
}

/// Where the original system partition is: Lumo's folder lies over it, or nothing does.
pub fn original() -> &'static str {
    match Path::new("/system/original/lib").is_dir() {
        true => "/system/original",
        false => "/system",
    }
}

/// Whether the libraries of the original are on this TV.
fn has_libraries() -> bool {
    let library = |name: &&str| Path::new(original()).join("lib").join(name).is_file();
    LIBRARIES.iter().all(library)
}

/// Whether everything of the original that its browser needs is on this TV.
fn has_browser() -> bool {
    Path::new(IMAGE).is_file() && has_libraries()
}

/// The same for Cobalt, and Lumo's library for it.
fn has_cobalt() -> bool {
    let library = Path::new(FOLDER).join(COBALT_LIBRARY);
    Path::new(COBALT).is_file() && library.is_file() && has_libraries()
}

/// The same for Netflix's program, with the way to its signed program and this TV's identity. Nobody
/// opens that one here.
fn has_netflix() -> bool {
    let original = Path::new(original());
    let library = |name: &&str| original.join("lib").join(name).is_file();
    let ours = [COBALT_LIBRARY, NETFLIX_LIBRARY];
    original.join(NETFLIX).join("bin/netflix").is_file()
        && ours
            .iter()
            .all(|name| Path::new(FOLDER).join(name).is_file())
        && Path::new(NETFLIX_IDENTITY).is_file()
        && LIBRARIES[..GRAPHICS]
            .iter()
            .chain(&OPEN_LIBRARIES)
            .all(library)
}

/// Whether the Web Engine is on this TV and can open a page of this list.
fn has_engine() -> bool {
    let root = Path::new(web::EXTRAS);
    Path::new(web::PROGRAM).is_file()
        && web::ready(root)
        && web::knows(&root.join(web::ENGINE), TV_PAGE).unwrap_or(false)
}

/// The same for a page that is drawn with WebGL.
fn has_webgl() -> bool {
    let engine = Path::new(web::EXTRAS).join(web::ENGINE);
    engine.join(WEBGL).is_file()
}

/// The apps that this TV can open now. None of them can be turned off alone.
pub fn installed() -> Vec<App> {
    // The pages in the Web Engine need this program too, for the helper script.
    if !Path::new(PROGRAM).is_file() {
        return Vec::new();
    }
    let ways: [Way; 5] = [
        (|app| app.browser == Browser::Original, has_browser),
        (|app| app.browser == Browser::Cobalt, has_cobalt),
        (|app| app.browser == Browser::Netflix, has_netflix),
        (|app| app.browser == Browser::Lumo, has_engine),
        (|app| app.webgl, has_webgl),
    ];
    can_open(apps(Path::new(FOLDER)), &ways)
}

/// Which apps need something, and whether it is on this TV.
type Way = (fn(&App) -> bool, fn() -> bool);

/// Each thing is only looked for if an app needs it.
fn can_open(mut apps: Vec<App>, ways: &[Way]) -> Vec<App> {
    for (needs, is_there) in ways {
        if apps.iter().any(needs) && !is_there() {
            apps.retain(|app| !needs(app));
        }
    }
    apps
}

/// Whether an app of Lumo's engine has something of its own on the TV, such as who is signed in. Every
/// visit to one leaves it. Only root can look.
pub fn has_kept(app: &App) -> bool {
    let home = Path::new(FOLDER).join(LUMO_HOME);
    app.browser == Browser::Lumo && home.join(&app.id).is_dir()
}

/// The apps of the list in `folder`, or none.
pub fn apps(folder: &Path) -> Vec<App> {
    let text = read(&folder.join(LIST), LONGEST).unwrap_or_default();
    // Only a list with a number needs them.
    let known = OnceCell::new();
    let address = |browser, number: &str| {
        let known = known.get_or_init(|| addresses::read(folder));
        known.of(browser, number)
    };
    let mut apps: Vec<App> = Vec::new();
    for app in text.lines().filter_map(|line| App::read(line, address)) {
        if apps.len() < LIMIT && apps.iter().all(|other| other.id != app.id) {
            apps.push(app);
        }
    }
    apps
}

fn read(path: &Path, longest: u64) -> Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || about.len() > longest {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut text = String::new();
    file.take(longest).read_to_string(&mut text)?;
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

    /// `address` finds the page of a browser's number.
    fn read(line: &str, address: impl Fn(Browser, &str) -> Option<String>) -> Option<Self> {
        let mut fields = crate::json::read(line)?;
        let mut flag = |name: &str| {
            let Some(at) = fields.iter().position(|(field, _)| field == name) else {
                return Some(false);
            };
            match fields.swap_remove(at).1 {
                Value::Flag(flag) => Some(flag),
                _ => None,
            }
        };
        let (webgl, device) = (flag("webgl")?, flag("device")?);
        let mut take = |name: &str| {
            let at = fields.iter().position(|(field, _)| field == name)?;
            match fields.swap_remove(at).1 {
                Value::Text(text) => Some(text),
                _ => None,
            }
        };
        // Whoever writes the list hears of a wrong word: the app is missing.
        let browser = match take("browser").as_deref() {
            None | Some("original") => Browser::Original,
            Some("cobalt") => Browser::Cobalt,
            Some("netflix") => Browser::Netflix,
            Some("lumo") => Browser::Lumo,
            Some(_) => return None,
        };
        let size = match take("size").as_deref() {
            None | Some("1280x720") => Size::Hd,
            Some("1920x1080") => Size::FullHd,
            Some(_) => return None,
        };
        let number = take("number");
        if device && !device::may_ask(browser, number.as_deref()) {
            return None;
        }
        let (start, hosts) = match number {
            Some(number) => {
                let mut start = address(browser, &number)?;
                if browser == Browser::Lumo {
                    start = addresses::for_lumo(&start);
                }
                let host = start.split(['/', '?', '#', ':']).nth(3)?.to_owned();
                (start, vec![host])
            }
            None if browser == Browser::Netflix => (String::new(), Vec::new()),
            None => {
                let hosts = take("hosts")?;
                (
                    take("start")?,
                    hosts.split(' ').map(str::to_owned).collect(),
                )
            }
        };
        let app = Self {
            id: take("id")?,
            name: take("name")?,
            start,
            hosts,
            browser,
            size,
            webgl,
            device,
        };
        app.is_valid().then_some(app)
    }

    /// Whether a server of Amazon's on the TV plays the films of this app's page.
    pub fn has_amazon(&self) -> bool {
        self.id == "prime-video"
    }

    /// Whether the keys for its films are PlayReady's. All others have Widevine's.
    pub fn has_playready(&self) -> bool {
        self.browser == Browser::Netflix || self.has_amazon()
    }

    /// The first page has to be at one of the hosts, or it could not open. Netflix's program has none.
    fn is_valid(&self) -> bool {
        let start = &self.start;
        if self.webgl && self.browser != Browser::Lumo {
            return false;
        }
        if self.browser == Browser::Netflix {
            return valid_id(&self.id) && is_name(&self.name) && start.is_empty();
        }
        let rest = start.strip_prefix("https://");
        let Some(rest) = rest.or_else(|| start.strip_prefix("http://")) else {
            return false;
        };
        let place = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let (host, port) = place.split_once(':').unwrap_or((place, "443"));
        valid_id(&self.id)
            && is_name(&self.name)
            && start.bytes().all(|sign| sign.is_ascii_graphic())
            && port.parse().is_ok_and(|port: u16| port != 0)
            && self.hosts.iter().all(|host| is_host(host))
            && self.hosts.iter().any(|other| other == host)
            && (self.browser != Browser::Lumo || fits_lumo(start))
    }
}

/// Whether the Web Engine takes this address, see `web/runtime/service.h`.
fn fits_lumo(address: &str) -> bool {
    let page = address.split(['?', '#']).next().unwrap_or_default();
    let is_sign =
        |sign: u8| sign.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@%/?#".contains(&sign);
    address.len() <= 200 && address.bytes().all(is_sign) && service_host(page).is_some()
}

/// Like the title of a web app, and with the signs that names of services have.
pub fn is_name(name: &str) -> bool {
    valid_title(&name.replace(['&', '\'', '!', ':'], "-"))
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

    /// A line that has its address in it.
    fn read_plain(line: &str) -> Option<App> {
        App::read(line, |_, _| panic!("no number to look for"))
    }

    #[test]
    fn an_app_can_have_the_makers_number_instead_of_an_address() {
        let known = |browser, number: &str| match (browser, number) {
            (Browser::Cobalt, "9") => Some("https://c.example/tv?d=e".to_owned()),
            (_, "9") => Some("https://a.example".to_owned()),
            (_, "12") => Some("http://b.example:8080/tv".to_owned()),
            _ => None,
        };
        let read = |more: &str| {
            let line = format!(r#"{{"id":"test","name":"Test",{more}}}"#);
            App::read(&line, known).map(|app| (app.start, app.hosts.join(" ")))
        };
        let is = |start: &str, host: &str| Some((start.to_owned(), host.to_owned()));
        assert_eq!(
            read(r#""number":"9""#),
            is("https://a.example", "a.example")
        );
        let lumo = r#""number":"9","browser":"lumo""#;
        assert_eq!(read(lumo), is("https://a.example/", "a.example"));
        assert_eq!(
            read(r#""number":"12""#),
            is("http://b.example:8080/tv", "b.example")
        );
        let cobalt = r#""number":"9","browser":"cobalt""#;
        assert_eq!(read(cobalt), is("https://c.example/tv?d=e", "c.example"));
        assert_eq!(read(r#""number":"7""#), None);
        assert_eq!(read(r#""number":"12","browser":"lumo""#), None, "a port");
    }

    #[test]
    fn an_app_has_a_name_an_address_and_the_host_of_that_address() {
        let app = read_plain(TEST).unwrap();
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
            assert_eq!(read_plain(&TEST.replacen(good, bad, 1)), None, "{bad}");
        }
    }

    #[test]
    fn the_browser_and_the_size_are_optional() {
        let with = |more: &str| {
            let start = r#"{"id":"arts","name":"A&E: Arts!","start":"https://a.example/tv","hosts":"a.example""#;
            read_plain(&format!("{start}{more}}}"))
        };
        let app = with("").unwrap();
        assert_eq!(
            (app.browser, app.size.pixels()),
            (Browser::Original, (1280, 720))
        );
        let app = with(r#","browser":"lumo","size":"1920x1080""#).unwrap();
        assert_eq!(
            (app.browser, app.size.pixels()),
            (Browser::Lumo, (1920, 1080))
        );
        assert_eq!(
            with(r#","browser":"cobalt""#).unwrap().browser,
            Browser::Cobalt
        );
        assert!(!app.webgl && with(r#","browser":"lumo","webgl":true"#).unwrap().webgl);
        for wrong in [
            r#","browser":"chrome""#,
            r#","size":"1080p""#,
            r#","webgl":true"#,
            r#","browser":"lumo","webgl":"yes""#,
            r#","browser":"cobalt","webgl":true"#,
        ] {
            assert_eq!(with(wrong), None, "{wrong}");
        }
        // The Web Engine takes no port, no device at home and nothing that ends an argument.
        let lumo = TEST.replace('}', r#","browser":"lumo"}"#);
        assert_eq!(read_plain(&lumo), None);
        assert!(fits_lumo("https://a.example/tv?a=%2F%2Fb#home"));
        for wrong in [
            "http://a.example/",
            "https://a.example",
            "https://a.example/?a=\"b\"",
        ] {
            assert!(!fits_lumo(wrong), "{wrong}");
        }
        assert!(!fits_lumo(&format!(
            "https://a.example/?{}",
            "a".repeat(182)
        )));
    }

    #[test]
    fn an_app_shows_only_with_the_browser_that_it_needs() {
        let test = read_plain(TEST).unwrap();
        let lumo = App {
            id: "lumo".into(),
            browser: Browser::Lumo,
            ..test.clone()
        };
        let drawn = App {
            id: "drawn".into(),
            webgl: true,
            ..lumo.clone()
        };
        let open = |original, engine, webgl| -> Vec<String> {
            let ways: [Way; 3] = [
                (|app| app.browser == Browser::Original, original),
                (|app| app.browser == Browser::Lumo, engine),
                (|app| app.webgl, webgl),
            ];
            let apps = can_open(vec![test.clone(), lumo.clone(), drawn.clone()], &ways);
            apps.into_iter().map(|app| app.id).collect()
        };
        assert_eq!(open(|| true, || true, || true), ["test", "lumo", "drawn"]);
        assert_eq!(open(|| true, || true, || false), ["test", "lumo"]);
        assert_eq!(open(|| true, || false, || true), ["test"]);
        assert_eq!(open(|| false, || true, || true), ["lumo", "drawn"]);
        assert!(open(|| false, || false, || false).is_empty());
        // Nobody reads the files of a browser that no app needs.
        let ways: [Way; 3] = [
            (|app| app.browser == Browser::Original, || true),
            (
                |app| app.browser == Browser::Lumo,
                || panic!("no app needs it"),
            ),
            (|app| app.webgl, || panic!("no app needs it")),
        ];
        let alone = can_open(vec![test.clone()], &ways);
        assert_eq!(alone, [test]);
    }

    #[test]
    fn netflix_has_no_address_and_takes_none() {
        let line = r#"{"id":"netflix","name":"Netflix","browser":"netflix"}"#;
        let app = read_plain(line).unwrap();
        assert_eq!((app.browser, app.start.as_str()), (Browser::Netflix, ""));
        assert_eq!(app.at("https://a.example/"), None);
        assert_eq!(
            read_plain(&line.replace(r#","browser":"netflix""#, "")),
            None
        );
    }

    #[test]
    fn every_app_that_lumo_ships_is_valid() {
        let list = include_str!("../../streaming/apps");
        let apps: Vec<_> = list
            .lines()
            .map(|line| App::read(line, |_, _| Some("https://a.example/tv?b=1".into())))
            .collect();
        assert!(apps.len() >= 2 && apps.iter().all(Option::is_some));
        assert!(!list.contains("://"), "an address belongs on the TV");
    }

    #[test]
    fn another_start_page_has_to_be_at_one_of_the_hosts() {
        let app = read_plain(TEST).unwrap();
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
