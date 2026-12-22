// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab filter around src/line.rs. `add NAME` or `remove NAME` reads a stock
//! script from standard input and writes the changed one to standard output.
//! Exit 3 means that the script was refused and nothing was written.
#![forbid(unsafe_code)]
use lumo_starter::{Program, line};
use std::io::{self, Read, Write};

const LIMIT: usize = 65536;

fn main() -> io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [action, name] = &arguments[..] else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let program = Program::named(name).ok_or(io::ErrorKind::InvalidInput)?;
    let change = match action.as_str() {
        "add" => line::add,
        "remove" => line::remove,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let mut script = Vec::new();
    io::stdin()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut script)?;
    let Some(changed) = (script.len() <= LIMIT)
        .then(|| change(&script, program))
        .flatten()
    else {
        std::process::exit(3);
    };
    io::stdout().write_all(&changed)
}
