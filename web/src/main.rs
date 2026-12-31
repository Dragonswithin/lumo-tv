// SPDX-License-Identifier: GPL-2.0-or-later
//! Owner operations run on the TV itself. The only host entry is a
//! read-only inspector for a named release and payload, over stdio.
//! Base starts `ready`, `open`, `render` and `forget`, and from its menu the two words for a USB
//! drive (`usb`), the two for the Internet (`online`), `enable`, `disable` and `remove`.
mod app_update;
mod kept;
mod mcp;
mod online;
mod package;
mod profile;
mod ready;
mod seen;
mod service;
mod store;
#[cfg(test)]
mod tests;
mod usb;
mod visit;

use lumo_line::desktop::Outcome;
use lumo_line::web::EXTRAS;
use package::{FIXED, PREVIOUS, RELEASE, Receipt};
use std::io::{self, Error, Result};
use std::path::Path;
use std::process::ExitCode;
use store::Store;

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    match run(&words) {
        Ok(None) => ExitCode::SUCCESS,
        // `usb` and `online` answer Base like the desktop's program.
        Ok(Some(outcome)) => ExitCode::from(outcome as u8),
        Err(e) => {
            eprintln!("Lumo Web Engine: {e}");
            ExitCode::from(visit::status(&e))
        }
    }
}

// The immediate predecessor permits upgrades and their inverse. The
// fixed fallback only permits a return from this controller's engine.
fn other_engine(
    current: &Receipt,
    from: &str,
    to: &str,
    previous: &[u8],
    fixed: &[u8],
) -> Result<Receipt> {
    if from != to && !previous.is_empty() {
        let other = Receipt::read(previous)?;
        if (from == other.sha256 && to == current.sha256)
            || (from == current.sha256 && to == other.sha256)
        {
            return Ok(other);
        }
    }
    if from != to && from == current.sha256 && !fixed.is_empty() {
        let other = Receipt::read(fixed)?;
        if to == other.sha256 {
            return Ok(other);
        }
    }
    Err(Error::other("unexpected Web Engine pair"))
}

fn run(words: &[&str]) -> Result<Option<Outcome>> {
    if words == ["version"] {
        println!("Lumo Web Engine · WPE WebKit {}", package::VERSION);
        return Ok(None);
    }
    if let ["mcp", "--review", place] = words {
        return mcp::review(Path::new(place)).map(|()| None);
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
        ["mcp"] => return mcp::serve(mcp::Scope::Local(&store)).map(|()| None),
        ["usb-look"] => return usb::look(),
        ["net-look"] => return online::look(root),
        ["status"] => {
            println!("{}", store.status()?);
            return Ok(None);
        }
        ["verify"] => {
            store.check()?;
            println!("verified {}", release.sha256);
            return Ok(None);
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
        let other = other_engine(&release, from, to, PREVIOUS, FIXED)?;
        let (source, target) = if *from == release.sha256 {
            (&release, &other)
        } else {
            (&other, &release)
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
        return Ok(None);
    }
    if words == ["render"] {
        return store.render().map(|()| None);
    }
    if words == ["ready"] {
        let store = store.remembering(Path::new(seen::PLACE));
        return store.get_ready().map(|()| None);
    }
    if let ["open", id] = words {
        return store
            .remembering(Path::new(seen::PLACE))
            .open(id)
            .map(|()| None);
    }
    if !matches!(
        words,
        ["install"]
            | ["refresh", _, _]
            | ["add", _]
            | ["update-app", _, _, _]
            | ["usb-install" | "net-install", _]
            | ["enable" | "disable" | "remove"]
            | ["enable" | "disable" | "remove" | "forget", _]
    ) {
        return Err(Error::other(
            "expected status, verify, install, refresh, add, update-app, usb-look, usb-install, net-look, net-install, ready, open, enable, disable, remove, forget or mcp",
        ));
    }
    let _lock = store.lock()?;
    match words {
        ["install"] => store.install(io::stdin().lock())?,
        ["refresh", previous, indexes] => store.refresh(previous, indexes, io::stdin().lock())?,
        ["add", sum] => store.add(io::stdin().lock(), sum)?,
        ["usb-install", sum] => return usb::take(&store, sum).map(Some),
        ["net-install", sum] => return online::take(&store, sum).map(Some),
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
    Ok(None)
}
