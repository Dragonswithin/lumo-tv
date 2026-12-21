// SPDX-License-Identifier: GPL-2.0-or-later
//! Pipe-only fixture for Lumo Remote's JVM tests. A synthetic TV supplies
//! the parts still owned by the platform. Nothing listens on a socket.
#[path = "../fixture.rs"]
mod fixture;
use fixture::Fixture;
use serde_json::json;
use std::io::{self, BufRead, Write};

fn main() -> io::Result<()> {
    let mut lab = Fixture::new();
    let mut stdout = io::stdout().lock();
    for row in io::stdin().lock().lines() {
        let row = row?;
        let request = serde_json::from_str(&row).map_err(|_| io::ErrorKind::InvalidInput)?;
        let (owner, reply) = lab.exchange(request);
        // Owner and screen are out-of-band observations, never SmartCast fields.
        let answer = json!({"owner":owner,"reply":reply,"screen":lab.home.screen()});
        writeln!(stdout, "{answer}")?;
        stdout.flush()?;
    }
    Ok(())
}
