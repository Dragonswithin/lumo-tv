// SPDX-License-Identifier: GPL-2.0-or-later
//! The program `lumo-desktop` on the TV. Base starts `open` with a Unix stream as standard
//! input and speaks the messages of `lumo_line::desktop`. It runs as root and
//! stays outside the desktop. It has one thread, and some more only while `session::away` turns
//! its files off. The same file runs again as the session's monitor.
//!
//! `open` goes through these steps and undoes them in reverse order: folder and stamp
//! (`store`), Home (`home`), memory, mounts (`place`), the session. A step that fails is
//! reported to Base as `News::Ended` with the reason in its `Trouble`.
//!
//! `mcp` answers an assistant and changes nothing.
//!
//! `tidy` is for a start of the TV: opening the folder deletes what `session::away` has left there.
//!
//! The other words are a `Job` each: `check` and `repair` for a damaged Home (`repair`),
//! `install` from a USB drive (`install`) and three ways to delete (`store`). They answer with
//! their exit status, and go on if Base ends. An image that is new from an update has to show
//! a picture in its first visit. Otherwise `open` brings the one before back.
use lumo_desktop::session::{self, Away, BROWSER_SESSION_MIB, Folders, PRESSURE_MIB, Session};
use lumo_desktop::stages;
use lumo_desktop::store::{FOLDER, INTERFACE, Store};
use lumo_desktop::visit::{self, News};
use lumo_desktop::{Trouble, browser, health, home, install, mcp, place::Place, repair};
use lumo_line::desktop::{Job, Outcome, PROTOCOL, TIDY};
use std::io::{self, Error, Result, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

/// What the workspace of a session may use, without its tabs. A desktop that opens with
/// less would have to close again at the first pause.
const WORKSPACE_MIB: u32 = BROWSER_SESSION_MIB - 256;
const NEEDED: u64 = ((PRESSURE_MIB + WORKSPACE_MIB) as u64) << 20;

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
    lumo-desktop open PROTOCOL 1280|1920 LAYOUT VARIANT 12|24 ZONE   from the Hub only\n\
    lumo-desktop check          look for damage in the files of Desktop, change nothing\n\
    lumo-desktop repair         repair them, some can be lost\n\
    lumo-desktop install        install or update Desktop from a USB drive\n\
    lumo-desktop remove         remove Desktop and keep its files\n\
    lumo-desktop delete-files   delete the files of Desktop and keep Desktop\n\
    lumo-desktop remove-all     delete both\n\
    lumo-desktop tidy           delete what a desktop has left that couldn't close\n\
    lumo-desktop mcp            answer an assistant on standard input, change nothing\n\
    lumo-desktop mcp --review FOLDER   the same for a desktop in a folder on a computer";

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
                "Lumo Desktop {}, image interface {INTERFACE}, {PROTOCOL}",
                env!("CARGO_PKG_VERSION")
            );
            ExitCode::SUCCESS
        }
        ["open", PROTOCOL, ref wishes @ ..] if fit(wishes) => match base() {
            Ok(owner) => open(&owner, wishes),
            Err(error) => {
                eprintln!("Lumo Desktop: {error}");
                ExitCode::FAILURE
            }
        },
        [TIDY] => match Store::open(Path::new(FOLDER)) {
            // Whoever has the lock does it.
            Ok(_) | Err(Trouble::InUse) => ExitCode::SUCCESS,
            Err(trouble) => {
                eprintln!("{trouble}");
                ExitCode::FAILURE
            }
        },
        ["mcp"] if cfg!(target_arch = "arm") => assist(Ok(mcp::Scope::tv(NEEDED))),
        ["mcp"] => assist(Err(Error::other("on a computer, use mcp --review FOLDER."))),
        ["mcp", "--review", folder] => assist(mcp::Scope::review(Path::new(folder))),
        [word] if let Some(job) = Job::from_word(word) => answer(job),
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
    let mut note = None;
    let ended = run(owner, wishes, &mut note);
    let why = ended.as_ref().err().map(Trouble::why);
    if let Err(trouble) = &ended {
        eprintln!("{trouble}");
    }
    // Base may be gone. Then nobody needs the reason.
    let _ = News::Ended(why).write(owner);
    // Nothing depends on these numbers. But Base waits until this program has exited, so
    // don't add anything here that takes longer than this one small write.
    if let Some(Err(error)) = note.map(health::Note::write) {
        eprintln!("the numbers for an assistant: {error}");
    }
    if why.is_none() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The questions of an assistant, until it goes away.
fn assist(scope: Result<mcp::Scope>) -> ExitCode {
    match scope.and_then(|scope| mcp::serve(&scope, io::stdin().lock(), io::stdout().lock())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Lumo Desktop: {error}");
            ExitCode::FAILURE
        }
    }
}

/// No reset of the TV has begun.
fn stays() -> std::result::Result<(), Trouble> {
    if lumo_line::reset::pending(Path::new(lumo_line::reset::BASE))? {
        return Err(Trouble::Other(Error::other("the TV is being reset")));
    }
    Ok(())
}

fn answer(job: Job) -> ExitCode {
    match work(job) {
        Ok(outcome) => {
            eprintln!("{outcome:?}");
            ExitCode::from(outcome as u8)
        }
        Err(trouble) => {
            eprintln!("{trouble}");
            ExitCode::FAILURE
        }
    }
}

fn work(job: Job) -> std::result::Result<Outcome, Trouble> {
    stays()?;
    let folder = Path::new(FOLDER);
    match job {
        Job::Check | Job::Repair => repair::run(&Store::open(folder)?, job),
        // Nobody may be there any more to read it, and the work goes on.
        Job::Install => match install::run(&Store::make(folder)?, &mut |percent| {
            let _ = writeln!(io::stdout(), "{percent}");
        }) {
            Err(Trouble::NoSpace) => Ok(Outcome::NoSpace),
            done => done,
        },
        Job::Remove | Job::DeleteFiles | Job::RemoveAll => {
            let store = Store::open(folder)?;
            if job != Job::DeleteFiles {
                store.remove()?;
            }
            if job != Job::Remove {
                store.delete_files()?;
            }
            Ok(Outcome::Gone)
        }
    }
}

fn run(
    owner: &UnixStream,
    wishes: &[&str],
    note: &mut Option<health::Note>,
) -> std::result::Result<(), Trouble> {
    stays()?;
    stages::begin();
    let store = Store::open(Path::new(FOLDER))?;
    let mut shown = false;
    let done = show(owner, &store, wishes, &mut shown);
    match done {
        _ if shown => {
            // The next visit does it otherwise.
            if let Err(error) = store.approve() {
                eprintln!("the former image: {error}");
            }
        }
        // These can be the fault of the image. All others have a reason of their own.
        Err(Trouble::DidNotStart | Trouble::WrongStamp | Trouble::Other(_)) if store.back()? => {
            return Err(Trouble::UpdateFailed);
        }
        _ => {}
    }
    *note = health::Note::of(&store, stages::until_picture(), &done);
    done
}

/// From the installed files to the desktop on the screen, and back.
fn show(
    owner: &UnixStream,
    store: &Store,
    wishes: &[&str],
    shown: &mut bool,
) -> std::result::Result<(), Trouble> {
    let image = store.image()?;
    if session::memory_sample().is_none_or(|sample| sample.available < NEEDED) {
        return Err(Trouble::NoMemory);
    }
    let home = home::open(store.folder())?;
    stages::over("the stamp and Home are right");
    let place = Place::make(store, &image, home)?;
    stages::over("the image and Home are mounted");
    let (root, disk) = (place.image(), place.disk());
    let mut argv = vec!["/bin/bash", "-c", START, "desktop"];
    argv.extend(wishes);
    let folders = Folders {
        root: &root,
        disk: &disk,
    };
    // It lives longer than the session, and its files go before Home closes.
    let mut away = Away::new(store.folder());
    let visit = Session::spawn(folders, BROWSER_SESSION_MIB, &argv)
        .map_err(Trouble::from)
        .and_then(|session| {
            stages::over("the session has begun");
            // An image without a browser has none of its parts, and Base says so.
            let parts = browser::parts(&root, &disk);
            let parts = parts.as_ref().map(browser::Paths::borrow);
            visit::serve(owner, session, &mut away, parts, shown)
        });
    drop(away);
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
