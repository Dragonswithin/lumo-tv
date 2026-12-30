// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo's own way in for the owner: a small SSH server that takes only their keys.
//!
//! The owner's own login goes on beside it, but it starts from a script of the original. If Lumo is
//! the only system, that one is gone, and this one answers on its port. This
//! one needs nothing of the original. `init` starts it together with Lumo (`tree.sh`), before
//! that script and apart from `lumo-base`, so neither a fault in a picture nor a missing
//! original can shut the owner out.
//!
//! The server and the tool for its key are Dropbear in Lumo's folder, see `home/fallback`. The
//! `keys` are on the system partition in `ACCESS`, because every program of the original can
//! write to the data partition, and whoever changes this folder is root. `allow` puts them there, and
//! `install::remove` takes them away with the rest of Lumo. A person can turn the login off,
//! which is written down in the same folder. A reset leaves all of that alone, so it opens no
//! port that somebody has closed.
//!
//! `serve` keeps the server running and answers for its page in the `menu` of the TV. That page
//! is the only thing that needs `lumo-base`. The same service answers for the page of `update`.
//!
//! `shell` is what a login runs. It shows the TV as if Lumo were not there, like the owner's
//! own login. If Lumo is the only system, or the original has no shell any more, it takes the one of
//! the locked part and shows the TV as it is.
mod keys;
mod menu;

use crate::cover::{self, ORIGINAL};
use crate::install::{replace, writable};
use crate::releases;
use crate::update::{self, Update};
use lumo_line::page::{Order, go};
use lumo_line::server::Server;
use lumo_line::wait;
use menu::{State, Step};
use std::ffi::OsString;
use std::fs::{self, DirBuilder, Permissions};
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

/// The name under which `lumo-start` is the shell of a login.
pub const SHELL: &str = "lumo-shell";
/// Beside the original 22 belongs to the owner's own server.
pub const PORT: u16 = 2222;
const OTHER_PORT: u16 = 22;
/// If Lumo is the only system, it has the only login, on the port where everybody looks first.
const ONLY_PORT: u16 = 22;
/// The folder with the socket for the menu.
pub const MENU: &str = "/tmp/lumo-login";
const ACCESS: &str = "lumo/access";
const KEYS: &str = "authorized_keys";
const HOST_KEY: &str = "host_key";
const HOST_NAME: &str = "host_key.pub";
/// This file is there while the login is off.
const OFF: &str = "off";
const SERVER: &str = "bin/lumo-fallback";
/// In a version of Lumo, see `versions`.
const KEY_MAKER: &str = "bin/lumo-hostkey";
/// The owner's keys in a release that was made for this TV (`lumo-first`). They only count if the
/// system partition has none.
const BROUGHT: &str = "owner/authorized_keys";
/// Dropbear refuses keys in a folder or a file that others can change.
const ONLY_ROOT: u32 = 0o700;
const SECRET: u32 = 0o600;
const PUBLIC: u32 = 0o644;
/// How long until a server that has ended starts again, and until a change by another program
/// counts.
const PAUSE: Duration = Duration::from_secs(5);

/// Whether the TV has the server at all. `system` is where the system partition usually is.
pub fn is_there(system: &Path) -> bool {
    cover::is_laid(system) && system.join(SERVER).exists()
}

/// Whether nobody has turned it off. `system` is the system partition here and below.
pub fn is_on(system: &Path) -> bool {
    !system.join(ACCESS).join(OFF).exists()
}

/// How many keys can log in.
pub fn count(system: &Path) -> usize {
    match system.join(ACCESS).join(HOST_KEY).is_file() {
        true => read(system).len(),
        false => 0,
    }
}

/// Damaged letters only cost the line that they are in.
fn read(system: &Path) -> Vec<keys::Key> {
    let text = fs::read(system.join(ACCESS).join(KEYS)).unwrap_or_default();
    keys::list(&String::from_utf8_lossy(&text))
}

/// Let the owners of these public keys in, too, one key in each line of `text`. `version` is
/// the folder of a version of Lumo. `draft` is a new file in a place that is only in memory.
/// The key of the TV itself stays as long as it is good, so a computer that knows it is not
/// asked again. The answer is how many keys there are now.
pub fn allow(system: &Path, version: &Path, draft: &Path, text: &str) -> Result<usize> {
    let keys = keys::join(read(system), keys::sort_out(text)?);
    let access = system.join(ACCESS);
    let maker = version.join(KEY_MAKER);
    let own = match is_good(&maker, &access.join(HOST_KEY)) {
        true => None,
        false => Some(make_key(&maker, draft)?),
    };
    writable(system, || {
        open_folder(&access)?;
        if let Some([secret, public]) = own {
            replace(&access.join(HOST_NAME), &public, PUBLIC, None)?;
            replace(&access.join(HOST_KEY), &secret, SECRET, None)?;
        }
        write(&access, &keys)
    })?;
    Ok(keys.len())
}

/// Give Lumo's own login the key of another server on this TV. That one has made it, in the form of
/// Dropbear: the lengths and the texts of its kind and of its two halves.
pub fn take_host_key(system: &Path, key: &[u8]) -> Result<()> {
    const BEGIN: &[u8] = b"\0\0\0\x0bssh-ed25519\0\0\0\x40";
    if key.len() != BEGIN.len() + 64 || !key.starts_with(BEGIN) {
        let text = "this is no Ed25519 key of a Dropbear server";
        return Err(Error::new(ErrorKind::InvalidData, text));
    }
    let access = system.join(ACCESS);
    writable(system, || {
        open_folder(&access)?;
        // The public half belongs to the former key. Nothing needs it.
        let _ = fs::remove_file(access.join(HOST_NAME));
        replace(&access.join(HOST_KEY), key, SECRET, None)
    })
}

fn open_folder(access: &Path) -> Result<()> {
    if !access.is_dir() {
        DirBuilder::new().mode(ONLY_ROOT).create(access)?;
    }
    fs::set_permissions(access, Permissions::from_mode(ONLY_ROOT))
}

fn write(access: &Path, keys: &[keys::Key]) -> Result<()> {
    replace(
        &access.join(KEYS),
        keys::text(keys).as_bytes(),
        SECRET,
        None,
    )
}

fn switch(system: &Path, on: bool) -> Result<()> {
    let access = system.join(ACCESS);
    writable(system, || {
        open_folder(&access)?;
        match on {
            false => replace(&access.join(OFF), b"", SECRET, None),
            true => match fs::remove_file(access.join(OFF)) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    })
}

fn remove(system: &Path, id: &str) -> Result<()> {
    let mut keys = read(system);
    keys.retain(|key| key.id() != id);
    writable(system, || write(&system.join(ACCESS), &keys))
}

/// Whether the file has a whole key of the TV. A server with a damaged one ends at once.
fn is_good(maker: &Path, key: &Path) -> bool {
    let mut command = Command::new(maker);
    command.args(["-y", "-f"]).arg(key);
    let done = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
    key.is_file() && done.is_ok_and(|status| status.success())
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

/// Keep the server running as long as Lumo runs, and answer the menu in these two folders: about
/// the login, and about updates. `note` writes a line into the kernel's log.
pub fn serve(system: &Path, [menu, news]: [&Path; 2], note: impl Fn(&str)) -> Result<()> {
    if !cover::is_laid(system) {
        return Err(Error::other("Lumo does not run"));
    }
    // `init` can end the group of a service when that ends.
    // SAFETY: The call takes nothing. It fails for the first process of a group, which has one
    // of its own already.
    unsafe { libc::setsid() };
    let port = match releases::is_alone(system) {
        true => ONLY_PORT,
        false => PORT,
    };
    bring_keys(system).unwrap_or_else(|error| note(&format!("the own login: {error}")));
    let mut login = Login {
        port,
        original: system.join(ORIGINAL),
        program: system.join(SERVER),
        brought: system.join(BROUGHT),
        server: None,
        is_known: false,
        last_end: String::new(),
        note: &note,
    };
    let mut pages = None;
    let mut update = update::is_there(system).then(|| Update::new(system, &note));
    let mut update_pages = None;
    loop {
        login.follow();
        // The login has to work without its page, so a fault here is only tried again.
        pages = pages.or_else(|| open_pages(menu).ok());
        if let Some(update) = &mut update {
            update.follow();
            update_pages = update_pages.or_else(|| open_pages(news).ok());
            if update_pages.is_some() {
                update.clock.start(system, news);
            }
        }
        let both = pages.iter().chain(&update_pages);
        let files: Vec<_> = both.flat_map(Server::files).collect();
        if wait(&files, PAUSE).is_err() {
            sleep(PAUSE);
        }
        if let Some(pages) = &mut pages {
            reply(pages, |line| login.answer(line));
        }
        if let (Some(pages), Some(update)) = (&mut update_pages, &mut update) {
            reply(pages, |line| update.answer(line));
        }
    }
}

fn reply(pages: &mut Server, mut answer: impl FnMut(&str) -> Vec<String>) {
    for (client, line) in pages.news().lines {
        let lines = answer(&line);
        lines.iter().for_each(|line| pages.say(client, line));
    }
}

/// Only root may ask here. The other programs of Lumo that take part in the group of
/// `lumo_line` are open to the network, and none of them has to do with this login.
fn open_pages(folder: &Path) -> Result<Server> {
    fs::create_dir_all(folder)?;
    let pages = Server::open(folder)?;
    fs::set_permissions(folder, Permissions::from_mode(ONLY_ROOT))?;
    Ok(pages)
}

/// Restore mode brings a release, but no `ACCESS`. If that is lost, the login begins anew with the
/// keys from the release and a new key of the TV. It looks the same after somebody has removed the
/// last key, so those keys come back then, too, and the menu says so. A login that is off stays off.
fn bring_keys(system: &Path) -> Result<()> {
    let (brought, original) = (system.join(BROUGHT), system.join(ORIGINAL));
    if count(&original) > 0 || !brought.is_file() || !is_on(&original) {
        return Ok(());
    }
    // It has to see the partition itself, which this process must not.
    let program = system.join("bin/lumo-start");
    let done = Command::new(program)
        .arg("allow")
        .stdin(fs::File::open(brought)?)
        .stdout(Stdio::null())
        .status()?;
    match done.success() {
        true => Ok(()),
        false => Err(Error::other("the keys of the release do not fit")),
    }
}

struct Login<N> {
    port: u16,
    /// Where the system partition is while Lumo runs.
    original: PathBuf,
    program: PathBuf,
    /// The keys of the running release, which `bring_keys` uses when there are no others.
    brought: PathBuf,
    server: Option<Child>,
    /// Whether the log has the port, and why the server has ended last. A server that ends again
    /// and again does not fill the log.
    is_known: bool,
    last_end: String,
    note: N,
}

impl<N: Fn(&str)> Login<N> {
    /// Start or end the server, so that it is as the folder says.
    fn follow(&mut self) {
        let server = self.server.as_mut();
        if let Some(end) = server.and_then(|server| server.try_wait().transpose()) {
            self.server = None;
            self.say_end(&match end {
                Ok(status) => format!("has ended: {status}"),
                Err(error) => format!("is lost: {error}"),
            });
        }
        let is_wanted = is_on(&self.original) && count(&self.original) > 0;
        if !is_wanted && self.server.is_some() {
            self.end();
        } else if is_wanted && self.server.is_none() {
            match self.start() {
                Ok(server) => self.server = Some(server),
                Err(error) => return self.say_end(&format!("does not start: {error}")),
            }
            if !self.is_known {
                (self.note)(&format!("the own login is on port {}", self.port));
                self.is_known = true;
            }
        }
    }

    fn say_end(&mut self, end: &str) {
        if self.last_end != end {
            (self.note)(&format!("the own login {end}"));
            self.last_end = end.into();
        }
    }

    fn start(&self) -> Result<Child> {
        let access = self.original.join(ACCESS);
        Command::new(&self.program)
            .args(["-F", "-p", &self.port.to_string(), "-r"])
            .arg(access.join(HOST_KEY))
            .arg("-D")
            .arg(&access)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    }

    /// End the server and everybody who is logged in over it. Each of them has a process of the
    /// same program, which has left the group of the server.
    fn end(&mut self) {
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
        let file = |path: &Path| fs::metadata(path).ok().map(|file| (file.dev(), file.ino()));
        let program = file(&self.program);
        for process in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let id = process.file_name().to_str().and_then(|id| id.parse().ok());
            if let Some(id) = id
                && program.is_some()
                && file(&process.path().join("exe")) == program
            {
                // SAFETY: This only sends a signal to a process that has just been there.
                unsafe { libc::kill(id, libc::SIGKILL) };
            }
        }
        self.is_known = false;
        (self.note)("the own login is closed");
    }

    /// Answer a line of the menu.
    fn answer(&mut self, line: &str) -> Vec<String> {
        let Some(order) = Order::read(line) else {
            return vec!["{\"failed\":\"\",\"why\":\"no such order\"}".into()];
        };
        let state = State {
            is_on: is_on(&self.original),
            port: self.port,
            keys: read(&self.original),
            has_other: self.port != OTHER_PORT && answers(OTHER_PORT),
            brings_keys: self.brought.is_file(),
        };
        let outcome = match &order {
            Order::Page(id) => {
                let page = menu::page(&state, id).map(|page| page.lines(id));
                page.ok_or(menu::GONE)
            }
            Order::Choose { page, row, choice } => {
                menu::choose(&state, page, row, choice).and_then(|step| self.take(step))
            }
        };
        order.answer(outcome)
    }

    fn take(&mut self, step: Step) -> std::result::Result<Vec<String>, &'static str> {
        let done = match &step {
            Step::Show(page) => return Ok(vec![go(page)]),
            Step::Switch(on) => switch(&self.original, *on),
            Step::Remove(id) => remove(&self.original, id),
        };
        if let Err(error) = done {
            (self.note)(&format!("the own login cannot save its state: {error}"));
            return Err("The TV cannot save that.");
        }
        // Somebody with the key that has gone can still be logged in.
        if matches!(step, Step::Remove(_)) && self.server.is_some() {
            self.end();
        }
        self.follow();
        Ok(vec![go("")])
    }
}

/// Whether a program of this TV waits for connections to this port.
fn answers(port: u16) -> bool {
    let tables = ["/proc/net/tcp", "/proc/net/tcp6"];
    let mut texts = tables
        .iter()
        .filter_map(|table| fs::read_to_string(table).ok());
    texts.any(|text| listens(&text, port))
}

/// The same from the text of one table: the second word is the own address with the port, and the
/// fourth is the state, both in hexadecimal digits.
fn listens(table: &str, port: u16) -> bool {
    const LISTEN: &str = "0A";
    let port = format!(":{port:04X}");
    table.lines().any(|line| {
        let mut words = line.split_ascii_whitespace().skip(1);
        words.next().is_some_and(|own| own.ends_with(&port)) && words.nth(1) == Some(LISTEN)
    })
}

/// Become the shell of a login. This only comes back with an error.
pub fn shell(system: &Path, arguments: &[OsString]) -> Error {
    // The folder of the keys would be in use otherwise, and `remove` could not take it away.
    let _ = std::env::set_current_dir("/");
    let own = system.join(ORIGINAL).join("bin/sh");
    let is_beside = own.symlink_metadata().is_ok() && !releases::is_alone(system);
    if is_beside && cover::lift(system).is_ok() {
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

    #[test]
    fn only_a_waiting_program_counts_as_a_login() {
        let table = "  sl  local_address rem_address   st tx_queue\n   \
             0: 00000000:0016 00000000:0000 0A 00000000:00000000\n   \
             1: 0F02A8C0:08AE 0202A8C0:D431 01 00000000:00000000\n";
        assert!(listens(table, 22));
        assert!(!listens(table, 2222));
        assert!(!listens(table, 0x0160) && !listens("", 22));
    }
}
