// SPDX-License-Identifier: GPL-2.0-or-later
//! Prepare an optional, standalone catalog in the build directory. Only
//! the TV's own reader decides what constitutes an installable package.
use lumo_hub::library::Catalog;
use lumo_hub::package::MAX_APPS;
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;

fn main() -> Result<()> {
    let usage = || Error::new(ErrorKind::InvalidInput, "catalog SOURCE NEW_DIRECTORY");
    let mut args = std::env::args_os().skip(1);
    let source = PathBuf::from(args.next().ok_or_else(usage)?);
    let target = PathBuf::from(args.next().ok_or_else(usage)?);
    if args.next().is_some() || !source.symlink_metadata()?.is_dir() {
        return Err(usage());
    }
    // A TV can skip bad offers. A build must never publish a partial set.
    let count = fs::read_dir(&source)?
        .take(MAX_APPS + 1)
        .collect::<Result<Vec<_>>>()?
        .len();
    let catalog = Catalog::load(&source);
    if count == 0 || catalog.rejected != 0 || count != catalog.offers.len() {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("Choose a directory containing only 1 to {MAX_APPS} valid ID.lumo files."),
        ));
    }
    fs::create_dir(&target)?;
    let mut size = 0;
    for (id, app) in &catalog.offers {
        let bytes = serde_json::to_vec(app)?;
        fs::write(target.join(format!("{id}.lumo")), &bytes)?;
        size += bytes.len();
        println!(
            "{:5} bytes  {id}  version {}  {} screens  {}",
            bytes.len(),
            app.version,
            app.screens.len(),
            app.title
        );
    }
    let exported = Catalog::load(&target);
    if exported.rejected != 0 || exported.offers != catalog.offers {
        return Err(Error::other("The exported catalog did not read back."));
    }
    println!("{count} packages, {size} bytes of app data.");
    Ok(())
}
