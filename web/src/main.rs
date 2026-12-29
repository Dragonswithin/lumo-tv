// SPDX-License-Identifier: GPL-2.0-or-later
//! Owner operations run on the TV itself. The only host entry is a
//! read-only inspector for a named release and payload, over stdio.
mod app_update;
mod mcp;
mod package;
mod profile;
mod seen;
mod store;
#[cfg(test)]
mod tests;

use lumo_line::web::EXTRAS;
use package::{PREVIOUS, RELEASE, Receipt};
use std::io::{self, Error, Result};
use std::path::Path;
use std::process::ExitCode;
use store::Store;

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    if let Err(e) = run(&words) {
        eprintln!("Lumo Web Engine: {e}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run(words: &[&str]) -> Result<()> {
    if words == ["version"] {
        println!("Lumo Web Engine · WPE WebKit {}", package::VERSION);
        return Ok(());
    }
    if let ["mcp", "--review", place] = words {
        return mcp::review(Path::new(place));
    }
    if RELEASE.is_empty() || !cfg!(target_arch = "arm") {
        return Err(Error::other(
            "use mcp --review with an absolute review folder",
        ));
    }
    if lumo_line::reset::pending(Path::new(lumo_line::reset::BASE))? {
        return Err(Error::other(
            "finish resetting the TV before using Web apps",
        ));
    }
    let release = Receipt::read(RELEASE)?;
    let root = Path::new(EXTRAS);
    let store = Store::new(root, &release);
    match words {
        ["mcp"] => return mcp::serve(mcp::Scope::Local(&store)),
        ["status"] => {
            println!("{}", store.status()?);
            return Ok(());
        }
        ["verify"] => {
            store.check()?;
            println!("verified {}", release.sha256);
            return Ok(());
        }
        _ => {}
    }
    // SAFETY: the manager is single-threaded. Only owner commands on this
    // set may change its installed extras. Never grant privileges.
    unsafe {
        package::require(libc::geteuid() == 0, "owner access required")?;
        libc::umask(0o022);
    }
    if let [
        command @ ("upgrade-check" | "upgrade" | "verify-upgrade"),
        from,
        to,
    ] = words
    {
        package::require(!PREVIOUS.is_empty(), "no previous Web Engine was approved")?;
        let previous = Receipt::read(PREVIOUS)?;
        let (source, target) = if *from == previous.sha256 && *to == release.sha256 {
            (&previous, &release)
        } else if *from == release.sha256 && *to == previous.sha256 {
            (&release, &previous)
        } else {
            return Err(Error::other("unexpected Web Engine pair"));
        };
        let target = Store::new(root, target);
        if *command == "upgrade" {
            let _lock = target.lock()?;
            target.upgrade(source, io::stdin().lock())?;
            println!("{}", target.status()?);
        } else {
            let _reader = target.reader()?;
            if *command == "upgrade-check" {
                println!("{}", target.upgrade_plan(source)?);
            } else {
                target.check()?;
                println!("verified {to}");
            }
        }
        return Ok(());
    }
    if words == ["render"] {
        return store.render();
    }
    if let ["open", id] = words {
        return store.remembering(Path::new(seen::PLACE)).open(id);
    }
    if !matches!(
        words,
        ["install"]
            | ["refresh", _, _]
            | ["add", _]
            | ["update-app", _, _, _]
            | ["enable" | "disable" | "remove"]
            | ["enable" | "disable" | "remove" | "forget", _]
    ) {
        return Err(Error::other(
            "expected status, verify, install, refresh, add, update-app, open, enable, disable, remove, forget or mcp",
        ));
    }
    let _lock = store.lock()?;
    match words {
        ["install"] => store.install(io::stdin().lock())?,
        ["refresh", previous, indexes] => store.refresh(previous, indexes, io::stdin().lock())?,
        ["add", sum] => store.add(io::stdin().lock(), sum)?,
        ["update-app", id, old, new] => store.update_app(id, old, new, io::stdin().lock())?,
        ["enable"] => store.toggle(None, true)?,
        ["disable"] => store.toggle(None, false)?,
        ["enable", name] => store.toggle(Some(name), true)?,
        ["disable", name] => store.toggle(Some(name), false)?,
        ["remove"] => store.remove(None)?,
        ["remove", name] => store.remove(Some(name))?,
        ["forget", name] => store.forget(name)?,
        _ => unreachable!(),
    }
    println!("{}", store.status()?);
    Ok(())
}
