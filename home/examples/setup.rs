// SPDX-License-Identifier: GPL-2.0-or-later
//! Write only the initial, unconfigured screen as a single 1080p BGRA frame.
use lumo_home::{render, setup::Setup};
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let frame = render::setup_frame(Setup::default(), None).ok_or(io::ErrorKind::InvalidData)?;
    io::stdout().lock().write_all(&frame)
}
