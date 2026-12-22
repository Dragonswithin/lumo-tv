// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab command that adds Lumo's backup login to a running TV or removes it.
//!
//! `add SOURCE` copies the login from SOURCE and adds its startup line.
//! `remove` takes both away. src/backup.rs owns the files and their order.
//! This program makes the system partition writable for that time only,
//! stops the server before its files are deleted and reads the mount table
//! to confirm the result. It never stops, starts or changes another program.
//!
//! SOURCE must be a private directory of root. A caller that can lose its
//! terminal has to ignore the hangup signal, or the partition could stay
//! writable until the next restart. The TV's shell knows signals only by
//! number, so that is `trap '' 1`. `trap '' HUP` ends the calling script.
//!
//! Exit 0 means done, with the partition as it was before. Exit 3 refuses the
//! script and changed nothing. Exit 5 refuses a removal from inside a backup
//! login, which would end that login halfway. Exit 6 means done, but the
//! partition stays writable until the TV restarts, usually because another
//! program still uses a deleted file. Exit 1 reports any other failure.
#![forbid(unsafe_code)]
use lumo_package_lab::backup::Place;
use std::{
    fs, io,
    os::unix::{fs::MetadataExt, process::parent_id},
    path::Path,
    process::{Command, Stdio, exit},
    thread::sleep,
    time::Duration,
};

const SYSTEM: &str = "/system";
const SERVER: &str = "/system/lumo/lumo-fallback";
const DEPTH: usize = 32;

fn require(ok: bool, kind: io::ErrorKind) -> io::Result<()> {
    ok.then_some(()).ok_or(kind.into())
}

/// One of the TV's own tools, which need the stock library folders.
fn tool(name: &str, arguments: &[&str]) -> io::Result<bool> {
    let status = Command::new(format!("/system/bin/{name}"))
        .args(arguments)
        .env("LD_LIBRARY_PATH", "/system/lib:/lib")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    Ok(status.success())
}

/// Device, type and whether it is writable. The last mount on a path counts.
fn mounted() -> io::Result<(String, String, bool)> {
    let table = fs::read_to_string("/proc/mounts")?;
    let row = table.lines().rev().find_map(|line| {
        let mut fields = line.split(' ');
        let (device, path) = (fields.next()?, fields.next()?);
        let (kind, options) = (fields.next()?, fields.next()?);
        let writable = options.split(',').any(|option| option == "rw");
        (path == SYSTEM).then(|| (device.to_owned(), kind.to_owned(), writable))
    });
    row.ok_or(io::ErrorKind::NotFound.into())
}

/// The mount table decides, not the tool's exit code.
fn remount(writable: bool, attempts: u32) -> io::Result<bool> {
    for attempt in 0..attempts {
        let (device, kind, now) = mounted()?;
        if now == writable {
            return Ok(true);
        }
        if attempt > 0 {
            sleep(Duration::from_millis(500));
        }
        let options = if writable { "remount,rw" } else { "remount,ro" };
        tool("mount", &["-t", &kind, "-o", options, &device, SYSTEM])?;
    }
    Ok(mounted()?.2 == writable)
}

fn is_server(pid: &str) -> bool {
    fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| {
        let exe = exe.to_string_lossy();
        exe.strip_suffix(" (deleted)").unwrap_or(&exe) == SERVER
    })
}

fn servers() -> io::Result<Vec<String>> {
    let names = fs::read_dir("/proc")?
        .flatten()
        .filter_map(|item| item.file_name().into_string().ok());
    Ok(names
        .filter(|name| name.bytes().all(|b| b.is_ascii_digit()) && is_server(name))
        .collect())
}

/// Ends the listener and its logins. An open login of the owner's own server
/// is a different program and stays.
fn stop() -> io::Result<()> {
    for attempt in 0..20 {
        let running = servers()?;
        if running.is_empty() {
            return Ok(());
        }
        // SIGTERM, then SIGKILL. The stock tool takes only numbers: with a name
        // it reports success and sends nothing.
        let signal = if attempt < 10 { "-15" } else { "-9" };
        let mut arguments = vec![signal];
        arguments.extend(running.iter().map(String::as_str));
        // A process can end between the search and the signal.
        tool("kill", &arguments)?;
        sleep(Duration::from_millis(250));
    }
    Err(io::ErrorKind::TimedOut.into())
}

/// Whether this command runs below the server that it would stop.
fn inside() -> io::Result<bool> {
    let mut pid = parent_id();
    for _ in 0..DEPTH {
        if pid <= 1 {
            return Ok(false);
        }
        if is_server(&pid.to_string()) {
            return Ok(true);
        }
        let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
        let parent = stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_ascii_whitespace().nth(1)?.parse().ok());
        pid = parent.ok_or(io::ErrorKind::InvalidData)?;
    }
    Err(io::ErrorKind::InvalidData.into())
}

fn main() -> io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let place = Place::new(Path::new(SYSTEM));
    let source = match arguments[..] {
        ["add", source] => Some(Path::new(source)),
        ["remove"] => None,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let accepted = match source {
        Some(source) => {
            let info = fs::symlink_metadata(source)?;
            let private = info.is_dir() && info.uid() == 0 && info.mode() & 0o7777 == 0o700;
            require(private, io::ErrorKind::PermissionDenied)?;
            place.can_add()?
        }
        None => place.can_remove()?,
    };
    if !accepted {
        exit(3);
    }
    if source.is_none() && inside()? {
        exit(5);
    }
    let (_, _, before) = mounted()?;
    require(remount(true, 3)?, io::ErrorKind::ReadOnlyFilesystem)?;
    let done = match source {
        Some(source) => place.add(source),
        None => place.remove(stop),
    };
    // Also after a failure, whose reason is still reported.
    let restored = remount(before, 20).unwrap_or_else(|error| {
        eprintln!("Cannot restore the mount: {error}");
        false
    });
    done?;
    if !restored {
        exit(6);
    }
    Ok(())
}
