// SPDX-License-Identifier: GPL-2.0-or-later
//! The program `lumo-desktop` on the TV. Base starts `open` with a Unix stream as standard
//! input and speaks the messages of `lumo_line::desktop`. It runs as root, has one thread
//! and stays outside the desktop. The same file runs again as the session's monitor.
//!
//! `open` goes through these steps and undoes them in reverse order: folder and stamp
//! (`store`), Home (`home`), memory, mounts (`place`), the session. A step that fails is
//! reported to Base as `News::Ended` with the reason in its `Trouble`.
//!
//! `check` and `repair` are for a damaged Home, see `repair`. They answer with their exit
//! status only and go on if Base ends.
use lumo_desktop::repair;
use lumo_desktop::session::{self, BROWSER_SESSION_MIB, Folders, PRESSURE_MIB, Session};
use lumo_desktop::stages;
use lumo_desktop::store::{FOLDER, INTERFACE, Store};
use lumo_desktop::visit::{self, News};
use lumo_desktop::{Trouble, browser, home, place::Place};
use lumo_line::desktop::Care;
use std::io::{self, Error, Result};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

/// What the workspace of a session may use, without its tabs. A desktop that opens with
/// less would have to close again at the first pause.
const WORKSPACE_MIB: u32 = BROWSER_SESSION_MIB - 256;

/// The first process of the desktop. It starts the programs, waits up to 40 seconds for
/// the window manager and then runs the helper on the channel. For **Sharper text** it
/// waits until the window manager has the other size. The helper ends with the window
/// manager.
/// If the others are still there three seconds later, the helper itself has failed.
const START: &str = r#"
set -u
export WAYLAND_DISPLAY=wayland-0 XDG_SESSION_TYPE=wayland
export XKB_DEFAULT_LAYOUT="$2" XKB_DEFAULT_VARIANT="$3"
/bin/bash /usr/local/bin/lumo-session "$1" "$2" "$3" "$4" "$5" </dev/null >/dev/null 2>&1 &
desktop=$!
# For the browser's window, which the helper starts. The others get theirs in the session.
export TZ="$5" XDG_CURRENT_DESKTOP=LXQt:labwc QT_QPA_PLATFORM=wayland QT_QPA_PLATFORMTHEME=lxqt
export QT_STYLE_OVERRIDE=Fusion QT_QUICK_BACKEND=software QT_FONT_DPI=96 NO_AT_BRIDGE=1
[[ $1 == 1920 ]] && export QT_SCALE_FACTOR=1.5
for ((i = 0; i < 400; i++)); do
    [[ -S /run/user/wayland-0 && ( $1 == 1280 || -e /run/user/lumo-ready ) ]] && break
    kill -0 "$desktop" 2>/dev/null || exit 1
    sleep .1
done
[[ -S /run/user/wayland-0 ]] || exit 1
/usr/local/bin/bridge-guest --channel
for ((i = 0; i < 30; i++)); do
    if ! kill -0 "$desktop" 2>/dev/null; then
        wait "$desktop"
        exit
    fi
    sleep .1
done
exit 1
"#;

const USAGE: &str = "lumo-desktop version\n\
    lumo-desktop open 1280|1920 LAYOUT VARIANT 12|24 ZONE   from the Hub only\n\
    lumo-desktop check    look for damage in the files of Desktop, change nothing\n\
    lumo-desktop repair   repair them, some can be lost";

fn main() -> ExitCode {
    if let Err(error) = session::supervise().and_then(|()| browser::supervise()) {
        eprintln!("Lumo Desktop: {error}");
        return ExitCode::FAILURE;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["version"] => {
            println!(
                "Lumo Desktop {}, image interface {INTERFACE}",
                env!("CARGO_PKG_VERSION")
            );
            ExitCode::SUCCESS
        }
        ["open", ref wishes @ ..] if fit(wishes) => match base() {
            Ok(owner) => open(&owner, wishes),
            Err(error) => {
                eprintln!("Lumo Desktop: {error}");
                ExitCode::FAILURE
            }
        },
        [word] if word == Care::Check.word() => care(Care::Check),
        [word] if word == Care::Repair.word() => care(Care::Repair),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The desktop's own script checks the time zone's grammar once more.
fn fit(wishes: &[&str]) -> bool {
    let name = |text: &str| {
        text.len() <= 64
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    };
    matches!(wishes, ["1280" | "1920", layout, variant, "12" | "24", zone]
        if !layout.is_empty() && name(layout) && name(variant)
            && (1..=96).contains(&zone.len()) && zone.bytes().all(|b| b.is_ascii_graphic()))
}

/// The other end belongs to Base. An unnamed socket of root can't come from anybody else.
fn base() -> Result<UnixStream> {
    let owner = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    // SAFETY: this only reads the calling identity.
    if unsafe { libc::geteuid() } != 0 || !owner.peer_addr().is_ok_and(|a| a.is_unnamed()) {
        return Err(Error::other("only the Hub on the TV can open it."));
    }
    Ok(owner)
}

fn open(owner: &UnixStream, wishes: &[&str]) -> ExitCode {
    let ended = run(owner, wishes);
    let why = ended.as_ref().err().map(Trouble::why);
    if let Err(trouble) = &ended {
        eprintln!("{trouble}");
    }
    // Base may be gone. Then nobody needs the reason.
    let _ = News::Ended(why).write(owner);
    if why.is_none() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// No reset of the TV has begun.
fn stays() -> std::result::Result<(), Trouble> {
    if lumo_line::reset::pending(Path::new(lumo_line::reset::BASE))? {
        return Err(Trouble::Other(Error::other("the TV is being reset")));
    }
    Ok(())
}

fn care(care: Care) -> ExitCode {
    let done = stays()
        .and_then(|()| Store::open(Path::new(FOLDER)))
        .and_then(|store| repair::run(&store, care));
    match done {
        Ok(health) => {
            eprintln!("{health:?}");
            ExitCode::from(health as u8)
        }
        Err(trouble) => {
            eprintln!("{trouble}");
            ExitCode::FAILURE
        }
    }
}

fn run(owner: &UnixStream, wishes: &[&str]) -> std::result::Result<(), Trouble> {
    stays()?;
    stages::begin();
    let store = Store::open(Path::new(FOLDER))?;
    let image = store.image()?;
    let needed = u64::from(PRESSURE_MIB + WORKSPACE_MIB) << 20;
    if session::memory_sample().is_none_or(|sample| sample.available < needed) {
        return Err(Trouble::NoMemory);
    }
    let home = home::open(store.folder())?;
    stages::over("the stamp and Home are right");
    let place = Place::make(&store, &image, home)?;
    stages::over("the image and Home are mounted");
    let (root, disk) = (place.image(), place.disk());
    let mut argv = vec!["/bin/bash", "-c", START, "desktop"];
    argv.extend(wishes);
    let folders = Folders {
        root: &root,
        disk: &disk,
    };
    let visit = Session::spawn(folders, BROWSER_SESSION_MIB, &argv)
        .map_err(Trouble::from)
        .and_then(|session| {
            stages::over("the session has begun");
            // An image without a browser has none of its parts, and Base says so.
            let parts = browser::parts(&root, &disk);
            visit::serve(owner, session, parts.as_ref().map(browser::Paths::borrow))
        });
    // Also after a crash of the desktop. The first failure is the one to report.
    let closed = place.close();
    visit?;
    Ok(closed?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_checked_wishes_reach_the_shell() {
        assert!(fit(&["1280", "us", "", "24", "UTC0"]));
        assert!(fit(&["1920", "de", "nodeadkeys", "12", "<+01>-1"]));
        for bad in [
            &["1280", "us", "", "24"][..],
            &["720", "us", "", "24", "UTC0"],
            &["1280", "", "", "24", "UTC0"],
            &["1280", "us;id", "", "24", "UTC0"],
            &["1280", "us", "a b", "24", "UTC0"],
            &["1280", "us", "", "13", "UTC0"],
            &["1280", "us", "", "24", ""],
            &["1280", "us", "", "24", "UTC0\n"],
        ] {
            assert!(!fit(bad), "{bad:?}");
        }
    }
}
