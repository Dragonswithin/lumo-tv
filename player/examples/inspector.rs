// SPDX-License-Identifier: GPL-2.0-or-later
//! The development command accepts no app folder or socket.
use lumo_player::mcp::{self, Target};
use std::io;

fn main() -> io::Result<()> {
    if std::env::args_os().len() != 1 {
        return Err(io::Error::other("usage: lumo-player-mcp"));
    }
    mcp::serve(Target::sample(), io::stdin().lock(), io::stdout().lock())
}
