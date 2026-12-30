// SPDX-License-Identifier: GPL-2.0-or-later
//! No network, privileges, console or independent launch path.
mod sandbox;
mod usb;
use lumo_bluetooth::diagnostics;
use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

// The worker's /run is private tmpfs storage. An empty root-owned
// marker selects the comparison read size for one worker lifetime.
// No contents are opened or parsed. The worker cannot create this
// marker, and cleanup always uses the normal read size.
fn event_bytes(file: &std::path::Path) -> usize {
    use std::os::unix::fs::MetadataExt;
    if std::fs::symlink_metadata(file).is_ok_and(|m| {
        m.is_file() && m.uid() == 0 && m.mode() & 0o7777 == 0o600 && m.nlink() == 1 && m.len() == 0
    }) {
        64
    } else {
        16
    }
}

fn start() -> io::Result<()> {
    // SAFETY: process identity queries take no arguments.
    if unsafe { libc::getuid() == 0 || libc::geteuid() == 0 } {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    use lumo_bluetooth::Mode;
    let mode = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => Mode::Input,
        [arg] if arg == "remote" => {
            // SAFETY: Check the inherited descriptor before opening any
            // files or creating any worker threads. This mode transfers
            // ownership of descriptor 4 to the service exactly once.
            if unsafe { libc::fcntl(4, libc::F_GETFD) } < 0 {
                return Err(io::Error::last_os_error());
            }
            Mode::Remote(unsafe { UnixStream::from_raw_fd(4) })
        }
        [arg] if arg == "listen" => Mode::Listen,
        [arg] if arg == "clean" => Mode::Clean,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    // A missing descriptor from the launcher must not turn this copy
    // of the control socket into the reader's USB file.
    if control.as_raw_fd() == 3 {
        return Err(io::ErrorKind::NotConnected.into());
    }
    let bytes = match mode {
        Mode::Remote(_) | Mode::Input => event_bytes(std::path::Path::new("/run/interrupt-64")),
        _ => 16,
    };
    diagnostics::request_size(bytes);
    let (wire, reader) = usb::open(sandbox::begin, bytes)?;
    // run drops the wire (and its bounded receive queue) on every return.
    let run = lumo_bluetooth::run(control, wire, mode, std::path::Path::new("/run"));
    run.and(reader.finish())
}
fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|info| diagnostics::finish(false, Some(info))));
    let ok = start().is_ok();
    diagnostics::finish(ok, None);
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
