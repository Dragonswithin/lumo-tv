// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab filter around src/start.rs. `add` or `remove` reads a startup script
//! from standard input and writes the changed one to standard output. It opens
//! no file. Exit 3 means that the script was refused and nothing was written.
#![forbid(unsafe_code)]
use lumo_package_lab::start;
use std::io::{self, Read, Write};

const LIMIT: usize = 65536;

fn main() -> io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let change = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["add"] => start::add,
        ["remove"] => start::remove,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let mut script = Vec::new();
    io::stdin().take(LIMIT as u64 + 1).read_to_end(&mut script)?;
    let Some(changed) = (script.len() <= LIMIT).then(|| change(&script)).flatten() else {
        std::process::exit(3);
    };
    io::stdout().write_all(&changed)
}
