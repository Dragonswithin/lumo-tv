// SPDX-License-Identifier: GPL-2.0-or-later
//! The stand-in server as a program of its own, for a guest without a network.
//!
//! `server FOLDER [ADDRESS]` answers at 127.0.0.1:8096 until it is stopped. The folder has the
//! films, see `tests/support/server.rs`. It says its address once it can answer.
#[path = "../tests/support/server.rs"]
mod server;

use std::io::Result;
use std::net::TcpListener;
use std::path::Path;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().expect("usage: server FOLDER [ADDRESS]");
    let address = args.next().unwrap_or_else(|| "127.0.0.1:8096".into());
    let listener = TcpListener::bind(address)?;
    println!("http://{}", listener.local_addr()?);
    server::serve(listener, Path::new(&folder));
    Ok(())
}
