// SPDX-License-Identifier: GPL-2.0-or-later
//! Stands for Lumo's manager if it is started as `lumo-manager`, and for the
//! stock one under any other name. It appends one line about itself to
//! /lab/report. As Lumo's manager it then does what /lab/act says: `confirm`
//! and stay, `end` at once, or `hang` until the starter's limit. The lab does
//! not wait a minute, so `hang` only shortens the time that is left. Every
//! other word means to stay without a confirmation.
use lumo_starter::MANAGER;
use std::{env, fs, io::Write, path::Path, process, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let words: Vec<String> = env::args().collect();
    let lumo = words[0].rsplit('/').next() == Some("lumo-manager");
    let name = if lumo { "lumo" } else { "stock" };
    let input = fs::read_link("/proc/self/fd/0")?;
    // SAFETY: takes no pointer. It reads the time left and stops the timer.
    let left = unsafe { libc::alarm(0) };
    let mut report = fs::OpenOptions::new().append(true).open("/lab/report")?;
    let id = process::id();
    writeln!(report, "{name} {left} {id} {input:?} {:?}", &words[1..])?;
    if lumo {
        match fs::read_to_string("/lab/act")?.trim() {
            "confirm" => MANAGER.confirm(Path::new("/"))?,
            "end" => process::exit(9),
            // SAFETY: takes no pointer. The default action ends the process.
            "hang" => drop(unsafe { libc::alarm(1) }),
            _ => {}
        }
    }
    writeln!(report, "ready")?;
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}
