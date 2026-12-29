// SPDX-License-Identifier: GPL-2.0-or-later
//! Development client entry point for the TV's stdio MCP implementation.
//! Only accepts a local sample catalog. No TV connection or service mode.
use lumo_hub::Hub;
use lumo_hub::mcp::{self, Target};
use std::io::{self, Error, ErrorKind, Result};
use std::path::PathBuf;

fn main() -> Result<()> {
    let usage = || {
        Error::new(
            ErrorKind::InvalidInput,
            "usage: lumo-hub-mcp /PATH/TO/CATALOG",
        )
    };
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().ok_or_else(usage)?);
    if args.next().is_some() || !path.is_absolute() || !path.symlink_metadata()?.is_dir() {
        return Err(usage());
    }
    let sample = Target::Sample(Hub::sample(&path));
    mcp::serve(sample, io::stdin().lock(), io::stdout().lock())
}
