// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab tool: gives orders to a program of Lumo TV and prints the lines of its answers.
use lumo_line::client::Client;
use std::io::Result;
use std::path::Path;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(10);

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let Some(folder) = arguments.next() else {
        eprintln!(
            "usage: ask FOLDER ORDER...    as in: ask /tmp/lumo-base '{{\"order\":\"state\"}}'"
        );
        std::process::exit(2);
    };
    let mut client = Client::open(Path::new(&folder), PATIENCE)?;
    for order in arguments {
        client
            .ask(&order)?
            .iter()
            .for_each(|line| println!("{line}"));
    }
    Ok(())
}
