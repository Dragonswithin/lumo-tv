// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo's own way in for the owner: a small SSH server that takes only their keys.
//!
//! The owner's own login goes on beside it, but it starts from a script of the original. This
//! one needs nothing of the original. `init` starts it together with Lumo (`tree.sh`), before
//! that script and apart from `lumo-base`, so neither a fault in a picture nor a missing
//! original can shut the owner out.
//!
//! The server and the tool for its key are Dropbear in Lumo's folder, see `home/fallback`. The
//! keys are on the system partition in `ACCESS`, because every program of the original can
//! write to the data partition, and whoever changes this folder is root. `allow` puts them there, and
//! `install::remove` takes them away with the rest of Lumo. A reset leaves them alone.
//!
//! `shell` is what a login runs. It shows the TV as if Lumo were not there, like the owner's
//! own login. If the original has no shell any more, it takes the one of the locked part.
use crate::cover::{self, ORIGINAL};
use crate::install::{replace, writable};
use std::ffi::OsString;
use std::fs::{self, DirBuilder, Permissions};
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

/// The name under which `lumo-start` is the shell of a login.
pub const SHELL: &str = "lumo-shell";
/// 22 belongs to the owner's own server.
pub const PORT: &str = "2222";
const ACCESS: &str = "lumo/access";
const KEYS: &str = "authorized_keys";
const HOST_KEY: &str = "host_key";
const HOST_NAME: &str = "host_key.pub";
const SERVER: &str = "bin/lumo-fallback";
/// In a version of Lumo, see `versions`.
const KEY_MAKER: &str = "bin/lumo-hostkey";
/// The kinds of keys that the server knows.
const KINDS: [&str; 5] = [
    "ssh-ed25519",
    "ssh-rsa",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
];
/// Dropbear refuses keys in a folder or a file that others can change.
const ONLY_ROOT: u32 = 0o700;
const SECRET: u32 = 0o600;
const PUBLIC: u32 = 0o644;
/// How long until a server that has ended starts again, and until somebody looks for keys again.
const PAUSE: Duration = Duration::from_secs(5);

/// How many keys can log in.
pub fn count(system: &Path) -> usize {
    let access = system.join(ACCESS);
    let keys = fs::read_to_string(access.join(KEYS)).unwrap_or_default();
    match access.join(HOST_KEY).is_file() {
        true => keys.lines().count(),
        false => 0,
    }
}

/// Let only the owners of these public keys in, one key in each line of `text`. `version` is
/// the folder of a version of Lumo. `draft` is a new file in a place that is only in memory.
/// The key of the TV itself is made once and stays, so a computer that knows it is not asked again.
pub fn allow(system: &Path, version: &Path, draft: &Path, text: &str) -> Result<usize> {
    let keys = sort_out(text)?;
    let access = system.join(ACCESS);
    let own = match access.join(HOST_KEY).is_file() {
        true => None,
        false => Some(make_key(&version.join(KEY_MAKER), draft)?),
    };
    writable(system, || {
        if !access.is_dir() {
            DirBuilder::new().mode(ONLY_ROOT).create(&access)?;
        }
        fs::set_permissions(&access, Permissions::from_mode(ONLY_ROOT))?;
        if let Some([secret, public]) = own {
            replace(&access.join(HOST_NAME), &public, PUBLIC, None)?;
            replace(&access.join(HOST_KEY), &secret, SECRET, None)?;
        }
        replace(&access.join(KEYS), keys.as_bytes(), SECRET, None)
    })?;
    Ok(keys.lines().count())
}

/// The lines with keys. Dropbear skips a line that it does not know, and then nobody would
/// notice before they need it. Options before a key could run a program, so they are refused too.
fn sort_out(text: &str) -> Result<String> {
    let mut keys = String::new();
    let lines = text.lines().map(str::trim);
    for line in lines.filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let mut words = line.split_ascii_whitespace();
        let is_known = words.next().is_some_and(|kind| KINDS.contains(&kind));
        let is_code = |c: char| c.is_ascii_alphanumeric() || "+/=".contains(c);
        let is_key = words
            .next()
            .is_some_and(|key| key.starts_with("AAAA") && key.chars().all(is_code));
        if !is_known || !is_key {
            let text = "One line is not a public key that the login knows";
            return Err(Error::new(ErrorKind::InvalidData, text));
        }
        keys.push_str(line);
        keys.push('\n');
    }
    match keys.is_empty() {
        true => Err(Error::new(ErrorKind::InvalidData, "There is no key")),
        false => Ok(keys),
    }
}

/// The secret and the public half of a new key.
fn make_key(maker: &Path, draft: &Path) -> Result<[Vec<u8>; 2]> {
    let public = draft.with_extension("pub");
    let forget = || [draft, &public].map(|file| fs::remove_file(file).is_ok());
    // What a power cut cannot leave, but an ended program can.
    forget();
    let done = Command::new(maker)
        .args(["-t", "ed25519", "-f"])
        .arg(draft)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| Error::new(error.kind(), format!("{}: {error}", maker.display())))
        .and_then(|status| match status.success() {
            true => Ok([fs::read(draft)?, fs::read(&public)?]),
            false => Err(Error::other("The TV could not make its key")),
        });
    forget();
    done
}

/// Keep the server running as long as Lumo runs. It only takes logins once there is a key.
/// `note` writes a line into the kernel's log.
pub fn serve(system: &Path, note: impl Fn(&str)) -> Result<()> {
    if !cover::is_laid(system) {
        return Err(Error::other("Lumo does not run"));
    }
    // `init` can end the group of a service when that ends.
    // SAFETY: The call takes nothing. It fails for the first process of a group, which has one
    // of its own already.
    unsafe { libc::setsid() };
    let original = system.join(ORIGINAL);
    let access = original.join(ACCESS);
    let mut is_known = false;
    loop {
        if count(&original) > 0 {
            let server = Command::new(system.join(SERVER))
                .args(["-F", "-p", PORT, "-r"])
                .arg(access.join(HOST_KEY))
                .arg("-D")
                .arg(&access)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if !is_known {
                note(&format!("the own login is on port {PORT}"));
                is_known = true;
            }
            match server.and_then(|mut server| server.wait()) {
                Ok(end) => note(&format!("the own login has ended: {end}")),
                Err(error) => note(&format!("the own login: {error}")),
            }
        }
        sleep(PAUSE);
    }
}

/// Become the shell of a login. This only comes back with an error.
pub fn shell(system: &Path, arguments: &[OsString]) -> Error {
    // The folder of the keys would be in use otherwise, and `remove` could not take it away.
    let _ = std::env::set_current_dir("/");
    let own = system.join(ORIGINAL).join("bin/sh");
    if own.symlink_metadata().is_ok() && cover::lift(system).is_ok() {
        let _ = Command::new("/bin/sh").args(arguments).exec();
    }
    // The few tools of the locked part look for their library in the original. It is beside them too.
    Command::new("/sbin/ash")
        .args(arguments)
        .env("LD_LIBRARY_PATH", "/sbin")
        .exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB owner@desk";

    #[test]
    fn keys_come_through_without_the_rest() {
        let text = format!("# mine\n\n  {KEY}  \r\nssh-rsa AAAAB3+/=\n");
        let keys = sort_out(&text).unwrap();
        assert_eq!(keys, format!("{KEY}\nssh-rsa AAAAB3+/=\n"));
    }

    #[test]
    fn a_line_that_is_no_key_stops_everything() {
        assert!(sort_out("\n# only a remark\n").is_err());
        for bad in [
            "ssh-ed25519",
            "ssh-ed25519 ",
            "ssh-dss AAAAB3",
            "ssh-ed25519 secret",
            "command=\"reboot\" ssh-ed25519 AAAAC3",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
        ] {
            assert!(sort_out(bad).is_err(), "{bad}");
            assert!(sort_out(&format!("{KEY}\n{bad}")).is_err(), "{bad}");
        }
    }
}
