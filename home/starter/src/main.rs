// SPDX-License-Identifier: GPL-2.0-or-later
//! The starter that a stock script runs right before its own command.
//!
//! usage: lumo-starter ask NAME
//!        lumo-starter run NAME STOCK [ARGUMENT...]
//!
//! `ask` prints `yes` only if Lumo's program NAME may start now. It then has
//! recorded the attempt, so a script must use `run` directly afterwards. The
//! word matters: a shell runs an empty file as an empty script and reports
//! success.
//!
//! `run` replaces itself with Lumo's program, which keeps the process number,
//! the input, the environment and the arguments of the stock program STOCK. If
//! the kernel refuses that file, it becomes STOCK instead.
//!
//! The rules are in src/lib.rs and the script line in src/line.rs. This
//! program runs as root, opens no path from its arguments except STOCK, and
//! reads no file.
use lumo_starter::Program;
use std::{ffi::OsString, path::Path, process::exit};

fn main() {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let word = |at: usize| arguments.get(at).and_then(|word| word.to_str());
    let (Some(action), Some(program)) = (word(0), word(1).and_then(Program::named)) else {
        exit(2)
    };
    let root = Path::new("/");
    let error = match (action, &arguments[2..]) {
        ("ask", []) => match Program::can_remember(root).and_then(|()| program.ask(root)) {
            Ok(()) => {
                print!("yes");
                return;
            }
            Err(error) => error,
        },
        ("run", [stock, rest @ ..]) => program.run(root, stock, rest),
        _ => exit(2),
    };
    eprintln!(
        "lumo-starter: Lumo's {} does not start: {error}",
        program.name
    );
    exit(1);
}
