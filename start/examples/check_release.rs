// SPDX-License-Identifier: GPL-2.0-or-later
//! Exercise the TV's archive reader on the private package just built.
//! Only for the builder's own output, in its private working directory.
use lumo_start::{archive, cover, releases};
use std::fs::File;
use std::io::{Error, Result};
use std::path::Path;

fn main() -> Result<()> {
    let file = "release.tar";
    let tree = Path::new("./opened");
    let data = archive::read(&mut File::open(file)?)?;
    let release = archive::Release::parse(&data, archive::Layout::Owner)?;
    release.unpack(tree)?;
    cover::check(tree)?;
    release.compare(tree)?;
    let name = releases::version(tree).ok_or_else(|| Error::other("missing version"))?;
    println!("{name}");
    Ok(())
}
