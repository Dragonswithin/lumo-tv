// SPDX-License-Identifier: GPL-2.0-or-later
//! A visit to a streaming service that opens in Lumo's own engine. It is an app of the list in
//! `lumo_line::streaming`, so it has no package: the engine goes to the service's page for this TV.
//! What the page stores, such as who is signed in, stays in a folder of `kept`.
//!
//! Such a page finds what it found in the TV's first browser: a screen of the size it is made for,
//! the words of `lumo_line::marks` in the browser's name, and Lumo's helper script. `lumo-streaming`
//! serves that script for both browsers. It runs beside the visit, because it has to be on the TV
//! itself and the engine's processes may not open a port. `net/src/going.rs` lets the engine's
//! network process reach those ports, and nothing else at home.
//!
//! If somebody wants to look, see `lumo_line::look`, `lumo-streaming` also keeps what the engine and
//! the page say, and an engine that knows `LOOK` passes on the page's console. An app that got the number
//! of this TV, see `lumo_line::streaming::device`, has no such messages.
use crate::kept::{self, Kept};
use crate::visit;
use lumo_line::look::{Look, MESSAGES, WRITER};
use lumo_line::marks::Versions;
use lumo_line::streaming::device::{self, Given};
use lumo_line::streaming::{ANSWERS, App, Browser, FOLDER, PROGRAM, TV_PAGE, apps};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Result, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(100);
/// How often this looks whether the app stores too much.
const LOOK: Duration = Duration::from_secs(10);
/// How long the launcher may take to end its processes.
const PATIENCE: Duration = Duration::from_secs(2);
/// How `web/runtime/launch.c` hears that somebody wants the page's console.
const LOOK_TOO: &str = "LUMO_WEB_LOOK";
/// How long the writer of the messages may take for the last ones.
const LAST_WORDS: Duration = Duration::from_millis(300);

pub(super) fn find(id: &str) -> Option<App> {
    let mut apps = apps(Path::new(FOLDER)).into_iter();
    apps.find(|app| app.id == id && app.browser == Browser::Lumo)
}

/// The value of `TV_PAGE`, in the form that `web/runtime/service.h` reads.
fn page(app: &App, versions: &Versions) -> String {
    let marks = versions.user_agent().unwrap_or_default();
    let webgl = if app.webgl { ",webgl" } else { "" };
    format!("LUMO_TV={}{webgl}{marks}", app.size.pixels().0)
}

/// Show `app` until it closes itself, which is a success, or the base ends the visit. The caller
/// keeps its locks for that time.
pub(super) fn open(mut launch: Command, app: &App) -> Result<()> {
    let kept = Kept::new(kept::home(), &app.id);
    kept.prepare(kept::USER)?;
    let versions = Versions::read();
    launch
        .env("LUMO_WEB_ONLINE", "1")
        .env("LUMO_WEB_APP", &app.id)
        .env(super::store::WEBSITE, &app.start)
        .env(TV_PAGE, page(app, &versions));
    let given = Given::find(app, kept::USER);
    if app.device && given.is_none() {
        eprintln!("Lumo Web Engine: this TV has no number for the page");
    }
    // Most pages wait for the script in vain without it, but some do not need it.
    let answers = answer(&versions.firmware, given.as_ref())
        .inspect_err(|error| eprintln!("Lumo Web Engine: no answers for the page: {error}"));
    let mut writer = None;
    let look = Look::find(FOLDER);
    if let (Some(look), Some(_)) = (&look, &given) {
        look.file(MESSAGES)?.write_all(device::UNSAID.as_bytes())?;
    } else if let Some(look) = &look {
        match write(look) {
            Ok((child, words)) => {
                launch.env(LOOK_TOO, "1").stderr(words);
                writer = Some(child);
            }
            Err(error) => eprintln!("Lumo Web Engine: no messages of the page: {error}"),
        }
    }
    drop(given);
    let end = visit::start(launch, None).and_then(|child| watch(child, || kept.is_full()));
    if let Some(writer) = writer {
        let _ = finish(writer);
    }
    if let Ok(mut answers) = answers {
        let _ = answers.kill();
        let _ = answers.wait();
    }
    end
}

/// It ends with this process, see `streaming/src/answers.rs`. The names of missing calls go into the
/// kernel's log, as in a visit of `lumo-streaming`.
fn answer(firmware: &str, given: Option<&Given>) -> Result<Child> {
    let log = OpenOptions::new().write(true).open("/dev/kmsg")?;
    let mut command = Command::new(PROGRAM);
    command
        .args([ANSWERS, firmware])
        .env_clear()
        .current_dir("/")
        .stdout(Stdio::null())
        .stderr(log);
    device::start(command, given)
}

/// The process that cleans and keeps the messages, and the way to it. It ends when nobody has that
/// any more, and it has no rights but the open file.
fn write(look: &Look) -> Result<(Child, ChildStdin)> {
    let mut child = Command::new(PROGRAM)
        .arg(MESSAGES)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(look.file(MESSAGES)?)
        .stderr(Stdio::null())
        .gid(WRITER)
        .uid(WRITER)
        .spawn()?;
    let words = child.stdin.take().ok_or(ErrorKind::BrokenPipe)?;
    Ok((child, words))
}

fn finish(mut writer: Child) -> Result<()> {
    let late = Instant::now() + LAST_WORDS;
    while writer.try_wait()?.is_none() {
        if Instant::now() >= late {
            writer.kill()?;
        }
        sleep(TICK / 10);
    }
    Ok(())
}

fn watch(mut child: Child, is_full: impl Fn() -> bool) -> Result<()> {
    let mut late: Option<Instant> = None;
    let mut look = Instant::now() + LOOK;
    loop {
        if let Some(end) = child.try_wait()? {
            return visit::result(end);
        }
        match late {
            Some(time) if Instant::now() >= time => {
                let _ = child.kill();
            }
            None if visit::is_to_end() => {
                visit::ask_to_end(&child);
                late = Some(Instant::now() + PATIENCE);
            }
            None if Instant::now() >= look => {
                look = Instant::now() + LOOK;
                if is_full() {
                    eprintln!("Lumo Web Engine: the app stores too much, so it ends");
                    visit::ask_to_end(&child);
                    late = Some(Instant::now() + PATIENCE);
                }
            }
            _ => (),
        }
        sleep(TICK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::streaming::Size;

    #[test]
    fn the_viewer_hears_the_size_and_the_words() {
        let mut app = App {
            id: "test".into(),
            name: "Test".into(),
            start: "https://tv.example.test/?a=1".into(),
            hosts: vec!["tv.example.test".into()],
            browser: Browser::Lumo,
            size: Size::Hd,
            webgl: false,
            device: false,
        };
        let mut versions = Versions {
            firmware: "1.2".into(),
            browser: "3.4".into(),
        };
        let words = "LUMO_TV=1280 VIZIO SmartCast(Conjure/3.4 FW/1.2 Model/M60-D1)";
        assert_eq!(page(&app, &versions), words);
        versions.browser.clear();
        app.size = Size::FullHd;
        app.webgl = true;
        assert_eq!(page(&app, &versions), "LUMO_TV=1920,webgl");
        // The sources that these names come from.
        let launcher = include_str!("../runtime/launch.c");
        assert!(launcher.contains(&format!("getenv(\"{TV_PAGE}\")")));
        let reader = include_str!("../runtime/service.h");
        assert!(reader.contains("#define TV_PAGE \"LUMO_TV=\""));
        assert!(reader.contains("#define TV_WEBGL \",webgl\""));
    }

    #[test]
    fn an_app_that_closes_itself_is_no_failure() {
        let end = |script: &str| {
            let child = Command::new("sh").args(["-c", script]).spawn().unwrap();
            watch(child, || false)
        };
        assert!(end("exit 0").is_ok());
        let number = |script| visit::status(&end(script).unwrap_err());
        assert_eq!(number("exit 3"), 3);
        assert_eq!(number("kill -9 $$"), 137);
        assert_eq!(visit::status(&std::io::Error::other("no app")), 1);
    }
}
