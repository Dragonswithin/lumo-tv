// SPDX-License-Identifier: GPL-2.0-or-later
//! The programs of the original that `lumo-streaming` runs, each unchanged from its own files, and
//! everything in which they differ: where the files go, what stands in for the maker's libraries,
//! what is kept from one visit to the next, the words that they start with and how they end.
//!
//! - `Browser` is `conjure`, the TV's browser for the pages of streaming services.
//! - `Cobalt` is the TV's program for YouTube and YouTube TV. Both are one page each of YouTube's, and
//!   the program knows by its own name which of the two apps it is. After its first page it only follows
//!   YouTube's addresses. `libprograms.so` of `streaming/programs` stands in for the maker's libraries.
//!
//! - `Netflix` is the TV's program for that service. It needs a few things more, see `netflix`, and shares
//!   the library with Cobalt.
//!
//! All run in the same cage (`cage`) and with the same open files (`lumo-streaming.rs`). Each has a
//! user of its own, so neither sees what the other keeps, and each has its own rules in the packet
//! filter.
use crate::cage::{HERE, STOCK};
use crate::netflix;
use lumo_line::streaming::{self, COBALT, GRAPHICS, IMAGE, LIBRARIES, NETFLIX, OPEN_LIBRARIES};
use std::os::unix::process::CommandExt;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Browser,
    Cobalt,
    Netflix,
}

/// Where a program's files are in the original.
#[derive(Clone, Copy)]
pub enum Files {
    /// An image, which begins `IMAGE_AT` bytes into this file.
    Image(&'static str),
    /// A folder of the system partition, in `streaming::original()`.
    Folder(&'static str),
}

const ALL: [Program; 3] = [Program::Browser, Program::Cobalt, Program::Netflix];

/// The maker's libraries in the browser's image that Lumo's own stand in for. The browser looks
/// beside itself first (its RPATH is `$ORIGIN`), so Lumo's are laid over these names.
const REPLACED: [&str; 6] = [
    "libchromium_avsettings_1.0.so",
    "libchromium_graphics_1.0.so",
    "libchromium_media_1.0.so",
    "libchromium_platform_1.0.so",
    "libchromium_sys_info_1.0.so",
    "libfairplay_cdm_base.so",
];
/// Without the first, the browser drops every key. The second keeps the server for developer tools shut,
/// which would answer the whole network: only root may open port 1, and the browser is not root. (0 does
/// not mean none, but any free port.) The third keeps reports of crashes on the TV.
const CLOSED: [&str; 5] = [
    "--enable-input=true",
    "--remote-debugging-port=1",
    "--disable-crash-reporter",
    // The packet filter lets no other traffic of this kind out than a name search.
    "--disable-quic",
    // What it keeps of the pages has a place on the TV, so it gets a limit.
    "--disk-cache-size=33554432",
];
/// Draw with the graphics chip, in the size of the frames in `frames`.
const PICTURE: [&str; 6] = [
    "--in-process-gpu",
    "--ozone-platform=cast",
    "--cast-graphics-width=1920",
    "--cast-graphics-height=1080",
    "--cast-initial-screen-width=1920",
    "--cast-initial-screen-height=1080",
];
/// Where the page of YouTube TV begins, as Cobalt gets it from the list.
const LIVE: &str = "https://www.youtube.com/tv/upg";

/// What the TV is called where a program asks for its name.
const MODEL: &str = "M60-D1";

impl Program {
    /// The word for a trial at the login and between the processes of `lumo-streaming`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Cobalt => "cobalt",
            Self::Netflix => "netflix",
        }
    }

    pub fn named(word: &str) -> Option<Self> {
        ALL.into_iter().find(|program| program.word() == word)
    }

    /// Which program opens an app of the list. Lumo's own Web Engine is none of them.
    pub fn of(app: &streaming::App) -> Option<Self> {
        match app.browser {
            streaming::Browser::Original => Some(Self::Browser),
            streaming::Browser::Cobalt => Some(Self::Cobalt),
            streaming::Browser::Netflix => Some(Self::Netflix),
            streaming::Browser::Lumo => None,
        }
    }

    /// Its user, which `net/src/going.rs` has the rules for. Cobalt and Netflix's
    /// program reach only the ports that they need.
    pub fn user(self) -> u32 {
        match self {
            Self::Browser => 26203,
            Self::Cobalt => 26208,
            Self::Netflix => 26210,
        }
    }

    pub fn files(self) -> Files {
        match self {
            Self::Browser => Files::Image(IMAGE),
            Self::Cobalt => Files::Image(COBALT),
            Self::Netflix => Files::Folder(NETFLIX),
        }
    }

    /// The libraries of the original that it finds in `STOCK`.
    pub fn libraries(self) -> Vec<&'static str> {
        let graphics = LIBRARIES[..GRAPHICS].iter();
        match self {
            Self::Browser | Self::Cobalt => LIBRARIES.to_vec(),
            Self::Netflix => graphics.chain(&OPEN_LIBRARIES).copied().collect(),
        }
    }

    /// Where it looks for its own files, and so where they appear.
    pub fn place(self) -> &'static str {
        match self {
            Self::Browser => "/system/bin/chromium",
            Self::Cobalt => "/system/bin/cobalt",
            Self::Netflix => netflix::PLACE,
        }
    }

    /// Files of its image that Lumo's of the same name in `oem` cover.
    pub fn replaced(self) -> &'static [&'static str] {
        match self {
            Self::Browser => &REPLACED,
            Self::Cobalt | Self::Netflix => &[],
        }
    }

    /// The folder of the extra that stays between the visits, such as who is signed in.
    pub fn kept(self) -> &'static str {
        match self {
            Self::Browser => "home",
            Self::Cobalt => "home-cobalt",
            Self::Netflix => "home-netflix",
        }
    }

    /// Where the program finds that folder.
    pub fn home(self) -> &'static str {
        match self {
            Self::Browser => "/data/chromium",
            Self::Cobalt => "/data/cobalt",
            Self::Netflix => netflix::HOME,
        }
    }

    /// Whether a letter `X` among the keys asks it to end, see `keys` in `streaming/programs`. The
    /// browser ends by SIGTERM.
    pub fn ends_by_key(self) -> bool {
        self != Self::Browser
    }

    /// Folders of the root that it sees besides those of every program. The cage has made them new.
    pub fn sees(self) -> &'static [&'static str] {
        match self {
            Self::Browser | Self::Cobalt => &[],
            Self::Netflix => &["/protected"],
        }
    }

    /// Whether what it writes may name this TV. Then it goes nowhere without a look at each line.
    pub fn may_name_the_tv(self) -> bool {
        self == Self::Netflix
    }

    /// The program on `address`, with its environment. `firmware` is the version of the TV's
    /// first system.
    pub fn command(self, address: &str, firmware: &str, options: &[String]) -> Command {
        let home = self.home();
        match self {
            Self::Browser => {
                let mut command = Command::new(format!("{}/conjure", self.place()));
                command
                    .args(["--no-sandbox", "--no-zygote"])
                    .args(["--enable-logging=stderr", "--v=-1"])
                    .args(PICTURE)
                    .args(CLOSED)
                    .args(options)
                    .arg(address)
                    .env_clear()
                    .env("HOME", home)
                    // Lumo's library comes before the maker's ones of the same name in the browser's folder.
                    .env(
                        "LD_LIBRARY_PATH",
                        format!("{HERE}/oem:{}:{STOCK}:/lib", self.place()),
                    )
                    .env("FONTCONFIG_FILE", format!("{HERE}/etc/fonts.conf"))
                    // The browser ends on a page's request for PlayReady when no folder is named for
                    // it. It gets none (`refuse.rs`), so nothing is kept in this one.
                    .env("PLAYREADY_HOME", "/tmp");
                command
            }
            Self::Cobalt => {
                let mut command = Command::new(format!("{}/cobalt", self.place()));
                command
                    .arg0(own_name(address))
                    .args(options)
                    .arg(format!("--url={address}"))
                    .env_clear()
                    .env("HOME", home)
                    .env("COBALT_HOME_PATH", home)
                    // The program tells YouTube the maker of the TV, as the original had it do.
                    .env("COBALT_SYSTEM_BRAND", "VIZIO")
                    .env("LUMO_FIRMWARE", firmware)
                    // The name of the TV, which its page can show to a phone. No service hears of Lumo.
                    .env("LUMO_NAME", MODEL)
                    // The original's start script names two folders for PlayReady. Nothing is there.
                    .env("COBALT_PLAYREADY_KEY_PATH", "/tmp/")
                    .env("COBALT_PLAYREADY_DRM_PATH", "/tmp/")
                    .env("LD_LIBRARY_PATH", format!("{HERE}/programs:{STOCK}:/lib"));
                command
            }
            // It has no address: its first message goes to the service, which names its pages.
            Self::Netflix => {
                let place = self.place();
                // The way to its signed program comes before the library that refuses such calls.
                let libraries = format!("{HERE}/netflix:{HERE}/programs:{place}/lib:{STOCK}:/lib");
                let mut command = Command::new(format!("{place}/bin/netflix"));
                command
                    .args(options)
                    .env_clear()
                    .env("HOME", home)
                    .env("LUMO_FIRMWARE", firmware)
                    .env("LUMO_NAME", MODEL)
                    .env("LD_LIBRARY_PATH", libraries)
                    .envs(netflix::settings());
                command
            }
        }
    }
}

/// What Cobalt is called, which is how it and its libraries know the app.
fn own_name(address: &str) -> &'static str {
    match address.strip_prefix(LIVE) {
        Some(rest) if rest.is_empty() || rest.starts_with(['?', '/', '#']) => "/tmp/youtubetvlive",
        _ => "/tmp/youtubetv",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cobalt_knows_by_its_name_which_app_it_is() {
        let live = "/tmp/youtubetvlive";
        assert_eq!(own_name("https://www.youtube.com/tv/upg?launch=menu"), live);
        assert_eq!(own_name(LIVE), live);
        for other in [
            "https://www.youtube.com/tv?launch=menu",
            "https://www.youtube.com/tv/upgrade",
        ] {
            assert_eq!(own_name(other), "/tmp/youtubetv", "{other}");
        }
    }

    #[test]
    fn the_list_and_the_words_name_the_same_programs() {
        for program in ALL {
            assert_eq!(Program::named(program.word()), Some(program));
            // What Lumo's reset removes.
            assert!(streaming::HOMES.contains(&program.kept()));
        }
        assert_eq!(Program::named("conjure"), None);
        let apps = include_str!("../apps");
        let folder = std::env::temp_dir().join(format!("lumo-program-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join(streaming::LIST), apps).unwrap();
        // The addresses are on the TV and not in Lumo. Made-up ones do here.
        let numbers = (1..=99).map(|number| format!(r#""{number}":"https://a.example/tv""#));
        let table = numbers.collect::<Vec<_>>().join(",");
        let tables =
            format!(r#"{{"ChromiumHtmlAppUris":{{{table}}},"CobaltAppUris":{{{table}}}}}"#);
        std::fs::write(folder.join("addresses"), tables).unwrap();
        let listed = streaming::apps(&folder);
        std::fs::remove_dir_all(folder).unwrap();
        let names = |program| -> Vec<&str> {
            let of = listed
                .iter()
                .filter(|app| Program::of(app) == Some(program));
            of.map(|app| app.name.as_str()).collect()
        };
        assert_eq!(names(Program::Cobalt), ["YouTube", "YouTube TV"]);
        assert_eq!(names(Program::Netflix), ["Netflix"]);
        assert!(names(Program::Browser).contains(&"Prime Video"));
    }
}
