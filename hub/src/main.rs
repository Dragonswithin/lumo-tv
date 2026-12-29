// SPDX-License-Identifier: GPL-2.0-or-later
//! A supervised optional process. No network listener and no external commands. On the TV it has
//! a user of its own and no network at all, so a fault in reading an app cannot reach further.
use lumo_hub::Hub;
use lumo_hub::mcp::{self, Target};
use lumo_line::client::Client;
use lumo_line::process::{become_user, end_signal, is_root, leave_network};
use lumo_line::server::{self, Server};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Error, ErrorKind, Result};
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, chown};
use std::path::{Path, PathBuf};
use std::time::Duration;

// Separate from phone control (7345) and its group. Hub never needs a
// credential for the TV's control socket.
const USER: u32 = 7346;
const HELP: &str = "usage: lumo-hub [settings=DIR] [run=DIR] [catalog=DIR]\n       lumo-hub mcp [catalog=DIR | run=DIR]";

fn private(folder: &Path) -> Result<File> {
    let created = match fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => false,
        Err(e) => return Err(e),
    };
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(folder)?;
    dir.try_lock()
        .map_err(|_| Error::other("The Hub folder is in use."))?;
    if is_root() && created {
        chown(folder, Some(USER), Some(USER))?;
    }
    if is_root() && dir.metadata()?.uid() != USER {
        return Err(ErrorKind::PermissionDenied.into());
    }
    dir.set_permissions(Permissions::from_mode(0o700))?;
    Ok(dir)
}

fn serve(settings: &Path, run: &Path, catalog: &Path) -> Result<()> {
    let end = end_signal()?;
    let _run = private(run)?;
    let _settings = private(settings)?;
    if is_root() {
        leave_network()?;
        become_user(USER, USER)?;
    }
    let mut app = Hub::open(settings, catalog)?;
    let mut socket = Server::private(run)?;
    eprintln!("{}", lumo_line::hub::READY);
    loop {
        let files: Vec<_> = std::iter::once(end.as_fd()).chain(socket.files()).collect();
        if lumo_line::wait(&files, Duration::MAX)?[0] {
            break;
        }
        app.hear(&mut socket);
    }
    fs::remove_file(server::socket(run))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    let mcp = args.next_if(|arg| arg == "mcp").is_some();
    let mut settings: Option<PathBuf> = None;
    let mut run: Option<PathBuf> = None;
    let mut catalog: Option<PathBuf> = None;
    let usage = || Error::new(ErrorKind::InvalidInput, HELP);
    for arg in args {
        let (name, path) = arg.split_once('=').ok_or_else(usage)?;
        if !Path::new(path).is_absolute() {
            return Err(usage());
        }
        match name {
            "settings" if settings.is_none() && !mcp => settings = Some(path.into()),
            "run" if run.is_none() => run = Some(path.into()),
            "catalog" if catalog.is_none() => catalog = Some(path.into()),
            _ => return Err(usage()),
        }
    }
    if mcp && run.is_some() && catalog.is_some() {
        return Err(usage());
    }
    let catalog = catalog.unwrap_or_else(|| "/system/share/lumo-hub".into());
    if mcp {
        let target = match run {
            Some(folder) => Target::Local(Client::open(&folder, Duration::from_secs(2))?),
            None => Target::Sample(Hub::sample(&catalog)),
        };
        return mcp::serve(target, io::stdin().lock(), io::stdout().lock());
    }
    let settings = settings.unwrap_or_else(|| "/data/lumo-hub".into());
    let run = run.unwrap_or_else(|| "/tmp/lumo-hub".into());
    if settings == run || settings == catalog || run == catalog {
        return Err(usage());
    }
    serve(&settings, &run, &catalog)
}
