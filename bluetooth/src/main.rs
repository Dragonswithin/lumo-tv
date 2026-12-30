// SPDX-License-Identifier: GPL-2.0-or-later
//! No network, privileges, console or independent launch path.
mod sandbox;
mod usb;
use lumo_bluetooth::diagnostics;
use std::io;
use std::os::fd::{AsFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

fn start() -> io::Result<()> {
    // SAFETY: process identity queries take no arguments.
    if unsafe { libc::getuid() == 0 || libc::geteuid() == 0 } {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    sandbox::begin()?;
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
    let wire = usb::open()?;
    let control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    lumo_bluetooth::run(control, wire, mode, std::path::Path::new("/run"))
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
