// SPDX-License-Identifier: GPL-2.0-or-later
//! What only the TV's Netflix program needs of its cage, besides what it shares with Cobalt.
//!
//! - `Held` takes hold of two files in the TV's own view and shows them inside: this TV's identity for
//!   Netflix, and the signed program for the sealed part of the chip. The program reads both itself. The
//!   identity stays encrypted, only the chip can open it. It lies where only root can read it, so the
//!   cage gets its bytes in memory, for this one user, and they are gone with the cage. Nothing here looks
//!   at them or writes them anywhere else.
//! - `settings` are the words that the program is started with, `NF_...`.
//! - `shell` is all that is behind `/bin/sh`. The program starts its splash picture with that and then waits
//!   until somebody has opened and closed a pipe. This does so and starts nothing, so a program that has
//!   been taken over finds no shell.
//!
//! The way to the signed program is `nfseal`. The number of the identity is never written to a log:
//! the program's own words only go through `look::keep_messages`, which cuts such numbers.
use crate::cage::{mount, read_only};
use lumo_line::streaming::{NETFLIX_IDENTITY, original};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, chown};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Where the program finds itself.
pub const PLACE: &str = "/system/bin/netflix";
/// Where it keeps what stays.
pub const HOME: &str = "/data/tv/netflix";
/// Where it looks for the identity. It gets the path as a setting, so the name is ours to choose, but
/// it is the one that people know from the original.
const IDENTITY: &str = "/protected/netflix/native_netflix_esn.bin.enc";
/// An identity has some hundred bytes. More is a wrong file.
const LONGEST: u64 = 4096;
pub const SEALED: &str = "misc/xtask/xtask_webcrypto_NativeNf.aload";
/// Identities that came with the program's files. Lumo brings none of them to a TV and shows none.
const COVERED: &str = "data/credentials";
/// The pipe on which the program waits for its splash picture, and the name of the program for it.
const SPLASH_PIPE: &str = "/tmp/deviceSplashScreen2Netflix";
const SPLASH: &str = "deviceSplashScreen";
/// The word for this program that answers the pipe.
pub const ANSWER_SPLASH: &str = "splash";
const PATIENCE: Duration = Duration::from_secs(10);

pub struct Held {
    identity: Vec<u8>,
    sealed: File,
}

impl Held {
    /// In the TV's own view of its files, as root.
    pub fn take() -> Result<Self> {
        let open = |path: &Path| {
            File::open(path).map_err(|error| {
                // The path says enough, and it has nothing private in it.
                Error::new(error.kind(), format!("{}: {error}", path.display()))
            })
        };
        let mut identity = Vec::new();
        let file = open(Path::new(NETFLIX_IDENTITY))?;
        file.take(LONGEST + 1).read_to_end(&mut identity)?;
        if identity.is_empty() || identity.len() as u64 > LONGEST {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "this is no identity of a TV",
            ));
        }
        let sealed = open(&Path::new(original()).join(SEALED))?;
        Ok(Self { identity, sealed })
    }

    /// Inside, when `/system`, `/data` and the program's folder are the cage's own. `user` is that of
    /// the program, and `myself` leads to this program.
    pub fn show(self, user: u32, myself: &str) -> Result<()> {
        let at = Path::new("/system").join(SEALED);
        fs::create_dir_all(at.parent().ok_or(ErrorKind::InvalidInput)?)?;
        File::create(&at)?;
        let sealed = format!("/proc/self/fd/{}", self.sealed.as_raw_fd());
        read_only(&sealed, at.to_str().ok_or(ErrorKind::InvalidInput)?)?;

        // `/bin` leads there.
        File::create("/system/bin/sh")?;
        read_only(myself, "/system/bin/sh")?;

        let closed = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
        let covered = format!("{PLACE}/{COVERED}");
        if Path::new(&covered).is_dir() {
            let flags = closed | libc::MS_RDONLY;
            mount("tmpfs", &covered, "tmpfs", flags, "size=4k,mode=755")?;
        }
        mount("tmpfs", "/protected", "tmpfs", closed, "size=16k,mode=755")?;
        let folder = Path::new(IDENTITY)
            .parent()
            .ok_or(ErrorKind::InvalidInput)?;
        fs::create_dir(folder)?;
        let mut file = OpenOptions::new();
        let mut file = file
            .write(true)
            .create_new(true)
            .mode(0o400)
            .open(IDENTITY)?;
        file.write_all(&self.identity)?;
        drop(file);
        chown(IDENTITY, Some(user), Some(user))?;
        mount(
            "",
            "/protected",
            "",
            libc::MS_REMOUNT | libc::MS_RDONLY | closed,
            "",
        )?;

        for name in ["var", "playready", "playready/nvram"] {
            let at = Path::new(HOME).join(name);
            if !at.is_dir() {
                DirBuilder::new().mode(0o700).create(&at)?;
                chown(&at, Some(user), Some(user))?;
            }
        }
        Ok(())
    }
}

/// The program's settings, each for what it is here for.
pub fn settings() -> Vec<(&'static str, String)> {
    let data = format!("{PLACE}/data");
    let about = fs::read_to_string(format!("{data}/etc/conf/platform.xml")).unwrap_or_default();
    let of_itself = |name| within(&about, name).unwrap_or_default().to_owned();
    let mut settings = vec![
        // The program does not find out its own version and tells it to the service.
        ("NF_SDK_VERSION", of_itself("platformVersion")),
        ("NF_SDK_BUILDNUM", of_itself("platformBuildNum")),
        ("NF_APPBOOT_KEY", format!("{data}/etc/keys/appboot.key")),
        ("NF_DATA_DIR", data),
        ("NF_WRITE_DATA_PATH", format!("{HOME}/var")),
        ("NF_IDFILE", IDENTITY.into()),
        ("NF_WEBCRYPTO_XTASK_PATH", format!("/system/{SEALED}")),
        ("NF_PLAYREADY_DRM_PATH", format!("{HOME}/playready/nvram/")),
    ];
    let fixed = [
        // The identity is one of a group of models that share a key for the first message.
        ("NF_DPI_MGK", "true"),
        // The screen helper shows frames of this size and no others. The pages have the same one: the
        // program can enlarge pages of 720p, but leaves some of their pictures as small as they are.
        // The round corners of a button were then apart from its middle.
        ("NF_SCREEN_WIDTH", "1920"),
        ("NF_SCREEN_HEIGHT", "1080"),
        ("NF_UI_WIDTH", "1920"),
        ("NF_UI_HEIGHT", "1080"),
        // The panel's size, for the choice of a film's pictures.
        ("NF_DPI_VIDEOSCREENWIDTH", "3840"),
        ("NF_DPI_VIDEOSCREENHEIGHT", "2160"),
        // Lumo Remote has neither, and the pages then keep the light on one tile.
        ("NF_DPI_HAS_POINTER", "false"),
        ("NF_DPI_HAS_KEYBOARD", "false"),
        // It is ended instead of being put aside, see `manager` in `streaming/programs`.
        ("NF_DPI_HAS_SUSPEND", "false"),
        // The name of the TV is the person's, and the sign-in page does not need it.
        ("NF_SUPPORT_FRIENDLYNAME", "no"),
        // Bounds for the pictures of the pages and for what it keeps on the storage.
        ("NF_SURFACE_CACHE_CAPACITY", "70m"),
        ("NF_DISK_CACHE_CAPACITY", "20m"),
    ];
    settings.extend(fixed.map(|(name, value)| (name, value.into())));
    settings
}

/// What stands in the first element `name` of `text`.
fn within<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let rest = text.split_once(&format!("<{name}>"))?.1;
    Some(rest.split_once(&format!("</{name}>"))?.0.trim())
}

/// `sh -c COMMAND`, asked by the program. It answers at once, as a command with `&` does.
pub fn shell(words: &[String]) -> ExitCode {
    let is_splash = matches!(words, [c, command] if c == "-c" && command.contains(SPLASH));
    if !is_splash {
        eprintln!("lumo-streaming: Netflix asked for another program and got none");
        return ExitCode::from(127);
    }
    let answer = Command::new("/proc/self/exe")
        .arg(ANSWER_SPLASH)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    match answer {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(127),
    }
}

/// Open and close the pipe once the program listens there. No picture is shown.
pub fn answer_splash() -> Result<()> {
    let late = Instant::now() + PATIENCE;
    loop {
        // Without somebody who reads, this says so instead of waiting.
        let mut options = OpenOptions::new();
        let pipe = options.write(true).custom_flags(libc::O_NONBLOCK);
        match pipe.open(SPLASH_PIPE) {
            Ok(_) => return Ok(()),
            Err(error) if Instant::now() > late => return Err(error),
            Err(_) => sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_read_from_the_programs_own_file() {
        let about = "<a>\n <platformVersion>4.3.5</platformVersion>\n<platformBuildNum> 7a </platformBuildNum></a>";
        assert_eq!(within(about, "platformVersion"), Some("4.3.5"));
        assert_eq!(within(about, "platformBuildNum"), Some("7a"));
        assert_eq!(within(about, "other"), None);
        assert_eq!(within("<a>open", "a"), None);
    }

    #[test]
    fn the_shell_knows_the_splash_picture_and_nothing_else() {
        let ask = |words: &[&str]| {
            let words: Vec<_> = words.iter().map(|word| word.to_string()).collect();
            format!("{:?}", shell(&words)) == format!("{:?}", ExitCode::from(127))
        };
        assert!(ask(&["-c", "reboot"]) && ask(&[]) && ask(&[SPLASH]));
    }
}
