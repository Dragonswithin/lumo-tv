// SPDX-License-Identifier: GPL-2.0-or-later
//! The program `/usr/local/bin/bridge-guest` in the desktop image. It runs as the desktop's
//! user and has no rights of its own.
//!
//! - `--channel` is the helper. `lumo-desktop` starts it with one end of `Session::channel`
//!   as standard input. It ends with the window manager.
//! - `--return` is **Return to Hub** in the start menu. It asks all windows to close, and
//!   then the window manager.
//! - `--browser` is **Browser** in the start menu. It only asks the helper, see `request`.
//!
//! The image needs it for Alpine's ARM with a shared libxkbcommon, see `desktop/build.sh`.
use lumo_desktop::{Bridge, channel, request, windows};
use std::io::{self, Error, Result};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--channel"] => helper(),
        ["--return"] => leave(),
        ["--browser"] => request::browser(),
        _ => {
            eprintln!("bridge-guest --channel | --return | --browser");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = result {
        eprintln!("bridge-guest: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn helper() -> Result<()> {
    let stream = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    channel::serve(&stream, Bridge::connect()?)
}

/// A window with unsaved work stays, and then the desktop stays too.
fn leave() -> Result<()> {
    if !windows::return_to_hub()? {
        return Ok(());
    }
    let status = Command::new("/usr/bin/labwc").arg("--exit").status()?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| Error::other("the window manager didn't end"))
}
