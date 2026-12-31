// SPDX-License-Identifier: GPL-2.0-or-later
//! A TV extra with a private socket. Only the library needs the network. `fetch` is a word of its own for
//! `lumo-web`, see the module. It needs neither the socket nor the settings.
use lumo_line::{
    player,
    process::{become_user, end_signal, is_root},
    server::{self, Server},
    wait,
};
use lumo_player::{logins::Allowed, service::Service};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, fchown};
use std::path::{Path, PathBuf};

const HELP: &str = "usage: lumo-player [settings=DIR] [run=DIR]\n       lumo-player mcp [run=DIR]\n       lumo-player fetch ADDRESS BYTES";

fn private(path: &Path, user: u32) -> Result<File> {
    let created = match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => false,
        Err(e) => return Err(e),
    };
    let dir = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    if created && is_root() {
        fchown(&dir, Some(user), Some(user))?;
    }
    let meta = dir.metadata()?;
    if meta.uid() != user || meta.mode() & 0o7777 != 0o700 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

fn roots(bundle: &[u8]) -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(bundle) {
        roots
            .add(cert.map_err(Error::other)?)
            .map_err(Error::other)?;
    }
    if roots.is_empty() {
        return Err(Error::other("missing public trust roots"));
    }
    Ok(roots)
}

#[cfg(target_arch = "arm")]
fn certificates() -> Result<RootCertStore> {
    roots(include_bytes!(env!("LUMO_PLAYER_ROOTS")))
}

// Host integration tests use a disposable directory and loopback server.
// No workstation proxy or local certificate is inherited.
#[cfg(not(target_arch = "arm"))]
fn certificates() -> Result<RootCertStore> {
    match option_env!("LUMO_PLAYER_ROOTS") {
        Some(path) => roots(&fs::read(path)?),
        None => Ok(RootCertStore::empty()),
    }
}

fn serve(settings: &Path, run: &Path, door: PathBuf) -> Result<()> {
    let end = end_signal()?;
    // SAFETY: only reads the effective user before the privilege drop.
    let tv_user = unsafe { libc::geteuid() };
    let user = if is_root() { player::USER } else { tv_user };
    let allowed = Allowed::after_reset(Path::new(lumo_line::reset::BASE))?;
    let run_dir = private(run, user)?;
    run_dir.try_lock()?;
    drop(private(settings, user)?);
    if is_root() {
        become_user(user, user)?;
    }
    let (library, access) = allowed.saved_with_access(settings, certificates()?.into())?;
    let mut service = Service::new(Box::new(library), door, tv_user, access)?;
    let mut socket = Server::private(run)?;
    eprintln!("{}", player::READY);
    let result = (|| -> Result<()> {
        loop {
            let files: Vec<_> = std::iter::once(end.as_fd())
                .chain(socket.files())
                .chain(service.files())
                .collect();
            if wait(&files, service.timeout())?[0] {
                return service.leave(&mut socket);
            }
            service.run(&mut socket)?;
        }
    })();
    fs::remove_file(server::socket(run))?;
    result
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_some_and(|a| a == "mcp") {
        use lumo_player::mcp::{Connection, Target};
        args.next();
        let target = match args.next() {
            None => Target::sample(),
            Some(arg) if args.next().is_none() && arg.starts_with("run=/") => {
                Target::Local(Connection::open(Path::new(&arg[4..]))?)
            }
            _ => return Err(Error::new(ErrorKind::InvalidInput, HELP)),
        };
        return lumo_player::mcp::serve(target, std::io::stdin().lock(), std::io::stdout().lock());
    }
    if args.peek().is_some_and(|a| a == "fetch") {
        let words: Vec<_> = args.skip(1).collect();
        let [address, most] = words.as_slice() else {
            return Err(Error::new(ErrorKind::InvalidInput, HELP));
        };
        let most = most.parse().map_err(Error::other)?;
        let roots = certificates()?.into();
        if is_root() {
            become_user(player::USER, player::USER)?;
        }
        let file = lumo_player::fetch::fetch(address, most, roots)?;
        return std::io::stdout().lock().write_all(&file);
    }
    let mut settings = None;
    let mut run = None;
    let mut door = None;
    let usage = || Error::new(ErrorKind::InvalidInput, HELP);
    for arg in &mut args {
        let (name, path) = arg.split_once('=').ok_or_else(usage)?;
        if !Path::new(path).is_absolute() {
            return Err(usage());
        }
        match name {
            "settings" if settings.is_none() => settings = Some(PathBuf::from(path)),
            "run" if run.is_none() => run = Some(PathBuf::from(path)),
            "door" if door.is_none() && !is_root() && cfg!(not(target_arch = "arm")) => {
                door = Some(path.into())
            }
            _ => return Err(usage()),
        }
    }
    let settings = settings.unwrap_or_else(|| "/data/lumo-player".into());
    let run = run.unwrap_or_else(|| "/tmp/lumo-player".into());
    if settings == run {
        return Err(usage());
    }
    serve(&settings, &run, door.unwrap_or_else(|| player::DOOR.into()))
}
