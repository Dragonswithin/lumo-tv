// SPDX-License-Identifier: GPL-2.0-or-later
//! Runs a program of the original, shut in: the TV's own browser, Cobalt for YouTube, or Netflix's.
//!
//! - `lumo-streaming open ID [ADDRESS]` is how `lumo-base` starts it, see `lumo_line::streaming`: one
//!   app of the list in the extra's folder, at its own start page or at ADDRESS on one of its hosts.
//! - `lumo-streaming [cobalt] FOLDER SECONDS ADDRESS [OPTION...]` is a trial at the login, which
//!   ends after the seconds. `lumo-streaming netflix FOLDER SECONDS` has no address.
//!
//! Each of the letters `UDLROB` on standard input is one press of an arrow, OK or Back, which the page
//! receives through `keys` in the library. `watch` passes them on and ends the visit. The program
//! itself and the libraries of the original are those of the TV, see `program` and `cage`. FOLDER, or the
//! extra's folder, has what Lumo brings:
//!
//! - `oem` has Lumo's library for the browser under the names of the maker's ones, `programs` the
//!   one for Cobalt and Netflix's, and `netflix` the way to Netflix's signed program.
//! - `fonts` and `etc/fonts.conf` are what it writes with.
//! - `home`, `home-cobalt` and `home-netflix` are made here and stay: what a service keeps in the program, such as
//!   who is signed in.
//! - `look`, if root has put it there, asks for a view of the page, see `look`.
//!
//! The page of Prime Video shows nothing without a server of Amazon's on the TV, see `amazon`.
//!
//! Protected films, with Widevine, go the way of the Cast receiver's: the browser or Cobalt asks a
//! process of its own for every step with a key, see `seal`, and the base has the pictures opened.
//! Netflix's program needs another such process already to say hello to its service, see `nfseal`.
//!
//! The browser is from 2019, Cobalt is still older, and both open pages of others. So, like Google's
//! receiver in `cast/src`, each runs as a user without rights in mounts of its own, see `cage`. The
//! browser's own sandbox is off, as the original started it. `answers` gives the browser's pages what
//! they ask about the TV.
//!
//! Up to five processes: this one mounts and watches, a helper shows the finished pictures on the
//! screen layer, with the only other device, see `cast/src/screen.rs`, and the first process in a
//! namespace of its own starts the program and waits for it. The browser has two more, those of `seal`
//! and `answers`, and Cobalt that of `seal`. When the first process ends, the kernel ends every process of the program.
/// The parts of the Cast receiver's program that this one shares. They are declared inside one
/// module so that `screen` finds its own parts, and are named at the root as they expect.
#[path = "../amazon.rs"]
mod amazon;
#[path = "../answers.rs"]
mod answers;
#[path = "../cage.rs"]
mod cage;
#[path = "../look.rs"]
mod look;
#[path = "../netflix.rs"]
mod netflix;
#[path = "../nfseal.rs"]
mod nfseal;
#[cfg(test)]
#[path = "../original_tests.rs"]
mod original_tests;
#[path = "../prkept.rs"]
mod prkept;
#[path = "../program.rs"]
mod program;
#[path = "../../../cast/src/protected.rs"]
mod protected;
#[path = "../prseal.rs"]
mod prseal;
#[path = "../seal.rs"]
mod seal;
#[path = "../watch.rs"]
mod watch;
#[path = "../../../cast/src"]
mod shared {
    pub use crate::cage::mount;
    pub mod frames;
    pub mod image;
    pub mod names;
    pub mod screen;
}

use cage::{SCREEN_DEVICE, check, mount};
use lumo_line::cast::seal::{SOCKET as LICENCE, adopt};
use lumo_line::look::{MESSAGES, WRITER};
use lumo_line::marks::Versions;
use lumo_line::streaming::device::{self, Given};
use lumo_line::streaming::{self, ANSWERS, FOLDER, OPEN, OPENER};
use program::Program;
use shared::names::Names;
use shared::{frames, screen};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

/// The files that the browser's libraries find at these numbers. The media library has the base's
/// connection and, if there is one, its memory for pictures (`lumo_line::cast::media`). The keys are
/// `keys::FILE` of the other library.
const MEDIA: libc::c_int = 5;
const PICTURES: libc::c_int = 6;
const KEYS: libc::c_int = 8;
/// The connection to the process with the sealed part, `lumo_line::cast::seal::SOCKET`. Only the
/// browser gets it, see `seal`.
const _: () = assert!(LICENCE == PICTURES + 1 && KEYS == LICENCE + 1);
const _: () = assert!(amazon::FILMS[0] == MEDIA && amazon::FILMS[1] == PICTURES);
const _: () = assert!(screen::PICTURE_FILE == KEYS + 1);
/// The connection to the process of `nfseal`, only for Netflix's program.
const SIGNED: libc::c_int = webcrypto::client::FILE;
/// The connection to `lumo-playready`, for Netflix's program or for Amazon's server.
const PLAYREADY: libc::c_int = prseal::PROGRAM_FILE;
/// Above the last number with a place of its own.
const FREE: libc::c_int = SIGNED + 1;
const _: () = assert!(PLAYREADY > screen::PICTURE_FILE && SIGNED > PLAYREADY);
/// All that is only for the program, and nothing for a helper.
const PROGRAMS: [libc::c_int; 7] = [
    MEDIA,
    PICTURES,
    LICENCE,
    KEYS,
    screen::PICTURE_FILE,
    PLAYREADY,
    SIGNED,
];
/// The base leaves those two open for this program and names their numbers here. Without them the
/// numbers are taken all the same, or the browser would open something of its own there, which the
/// media library would take for the base.
const HANDED: [(&str, libc::c_int); 2] = [
    ("LUMO_STREAMING_MEDIA", MEDIA),
    ("LUMO_STREAMING_PICTURES", PICTURES),
];
/// The argument that makes this program the first process of the browser's namespace.
const FIRST: &str = "first";
const MYSELF: &str = "/proc/self/exe";

fn main() -> ExitCode {
    // The helpers' users have to get into the folders that are made for them, also after a check from a
    // login that keeps new files to itself.
    // SAFETY: the call changes one number of this process.
    unsafe { libc::umask(0o022) };
    let mut args = std::env::args();
    let name = args.next().unwrap_or_default();
    let args: Vec<_> = args.collect();
    if Path::new(&name)
        .file_name()
        .is_some_and(|name| name == "sh")
    {
        return netflix::shell(&args);
    }
    let end = match args.split_first() {
        Some((word, _)) if word == screen::ARGUMENT => screen::run(),
        Some((word, _)) if word == MESSAGES => look::keep_messages(),
        Some((word, rest)) if word == FIRST && std::process::id() == 1 => first(rest),
        Some((word, rest)) if word == ANSWERS => answers::run(rest),
        _ => match args.as_slice() {
            [word, server] if word == amazon::DOOR => amazon::door(server),
            [word, server] if word == amazon::way::WAY => amazon::way::run(server),
            [word] if word == amazon::CHECK => amazon::check(None),
            [word, folder] if word == amazon::CHECK => amazon::check(Some(folder)),
            [word] if word == prseal::CHECK => prseal::check(None),
            [word, folder] if word == prseal::CHECK => prseal::check(Some(folder)),
            [word] if word == nfseal::CHECK => nfseal::check(None),
            [word, folder] if word == nfseal::CHECK => nfseal::check(Some(folder)),
            [word, id] if word == OPEN => open(id, None),
            [word, id, address] if word == OPEN => open(id, Some(address)),
            [word] if word == netflix::ANSWER_SPLASH => netflix::answer_splash(),
            [word, rest @ ..] if word == Program::Cobalt.word() => {
                return trial(Program::Cobalt, rest, false);
            }
            [word, rest @ ..] if word == amazon::TRIAL => {
                return trial(Program::Browser, rest, true);
            }
            [word, folder, seconds, rest @ ..] if word == Program::Netflix.word() => {
                let args = [&[folder.clone(), seconds.clone(), String::new()], rest].concat();
                return trial(Program::Netflix, &args, false);
            }
            rest => return trial(Program::Browser, rest, false),
        },
    };
    told(end)
}

fn told(end: Result<()>) -> ExitCode {
    match end {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lumo-streaming: {error}");
            ExitCode::FAILURE
        }
    }
}

fn trial(program: Program, args: &[String], with_amazon: bool) -> ExitCode {
    let [folder, seconds, address, options @ ..] = args else {
        return usage();
    };
    let Ok(seconds) = seconds.parse() else {
        return usage();
    };
    let time = Duration::from_secs(seconds);
    told(show(
        program,
        folder,
        Some(time),
        address,
        options,
        with_amazon,
        None,
    ))
}

fn usage() -> ExitCode {
    eprintln!(
        "lumo-streaming open ID [ADDRESS] | webcrypto-check [FOLDER] | playready-check [FOLDER] | amazon-check [FOLDER] | [cobalt | amazon] FOLDER SECONDS ADDRESS [OPTION...] | netflix FOLDER SECONDS"
    );
    ExitCode::from(2)
}

/// A visit of the base to one app of the list.
fn open(id: &str, address: Option<&str>) -> Result<()> {
    let listed = streaming::apps(Path::new(FOLDER));
    let app = listed.into_iter().find(|app| app.id == id);
    let app = app.ok_or(ErrorKind::NotFound)?;
    let program = Program::of(&app).ok_or(ErrorKind::NotFound)?;
    let app = match address {
        Some(address) => app.at(address).ok_or(ErrorKind::PermissionDenied)?,
        None => app,
    };
    // A start page without TLS is one of Lumo's own, for tests. The browser then asks there whether
    // it is connected, so that such a test needs no Internet.
    let own = program == Program::Browser && app.start.starts_with("http://");
    let asked = own.then(|| format!("--connectivity-check-url={}", app.start));
    // The base throws the standard error away. What this program and `answers` have to say, names
    // of missing calls among it, goes into the kernel's log. The browser's own lines, which have
    // addresses in them, go nowhere, see `first`.
    let log = fs::OpenOptions::new().write(true).open("/dev/kmsg")?;
    // SAFETY: the call makes standard error another name for the log.
    cage::check(unsafe { libc::dup2(log.as_raw_fd(), 2) })?;
    // Prime Video's page asks a server of Amazon's on the TV.
    let amazon = app.has_amazon();
    // Before the cage covers the file.
    let given = Given::find(&app, program.user());
    if app.device && given.is_none() {
        eprintln!("lumo-streaming: this TV has no number for the page");
    }
    let (start, asked) = (&app.start, asked.as_slice());
    show(program, FOLDER, None, start, asked, amazon, given)
}

/// Run the program on `address` until the visit ends, after `time` if it is a trial. Only its page hears
/// what is `given`.
fn show(
    program: Program,
    folder: &str,
    time: Option<Duration>,
    address: &str,
    options: &[String],
    with_amazon: bool,
    given: Option<Given>,
) -> Result<()> {
    watch::watch_for_the_end();
    // Before anything else is open, so that the numbers are free.
    // A trial has no base and no film, but its pages can still ask for a licence. The process for
    // protected films then gets a connection that is closed at the other end.
    let opener = match base_opener()? {
        None if time.is_some() => Some(above(pair()?.0.into_raw_fd())?),
        opener => opener,
    };
    let handed = for_the_media_library()?;
    // A connection that nobody answers, so that nothing else gets the number.
    let nobody = above(pair()?.0.into_raw_fd())?;
    let keys = key_pipe()?;
    // Not with copies of it: `try_clone` takes the lowest numbers that are free, and those are the
    // places themselves. What came there would be closed again with the copy.
    let taken = [LICENCE, screen::PICTURE_FILE, PLAYREADY, SIGNED].map(|place| (&nobody, place));
    for (file, place) in handed
        .iter()
        .map(|(file, place)| (file, *place))
        .chain(taken)
    {
        // SAFETY: nothing of this program uses the number. The copy stays open over `exec`.
        check(unsafe { libc::dup2(file.as_raw_fd(), place) })?;
    }
    drop(handed);
    let screen_number = fs::metadata(format!("/dev/{SCREEN_DEVICE}"))?.rdev();
    let mut names = Names::find();
    // SAFETY: this program has one thread. The call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC) })?;
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let versions = Versions::read();
    let mut look = look::Look::find(folder);
    // Protected films need the base, which has their pictures opened. The process for them starts
    // here, while the TV's own files can still be seen.
    // `ways` are the program's ends of the connections to such processes, and their numbers.
    let mut ways = Vec::new();
    let mut playready = None;
    // Amazon's server plays the films of Prime Video, with PlayReady. The chip has one user at a time.
    let mut for_amazon = None;
    let seal = match (program, opener) {
        (_, Some(opener)) if with_amazon => {
            let (questions, servers) = pair()?;
            match prseal::start(folder, questions, opener, &PROGRAMS) {
                Ok(Some(process)) => {
                    for_amazon = Some(servers);
                    playready = Some(process);
                }
                Ok(None) => eprintln!("lumo-streaming: no PlayReady files for Prime Video"),
                Err(error) => eprintln!("lumo-streaming: no PlayReady: {error}"),
            }
            None
        }
        (Program::Browser | Program::Cobalt, Some(opener)) => {
            let (questions, programs) = pair()?;
            let others = [MEDIA, PICTURES, LICENCE, KEYS];
            let seal = seal::start(folder, questions, opener, others);
            ways.extend(seal.is_some().then_some((programs, LICENCE)));
            seal
        }
        // Without it the program says itself that it cannot go on.
        (Program::Netflix, opener) => {
            if let Some(opener) = opener {
                let (questions, programs) = pair()?;
                match prseal::start(folder, questions, opener, &PROGRAMS) {
                    Ok(Some(process)) => {
                        ways.push((programs, PLAYREADY));
                        playready = Some(process);
                    }
                    Ok(None) => {}
                    Err(error) => eprintln!("lumo-streaming: no PlayReady: {error}"),
                }
            }
            let (orders, programs) = pair()?;
            match nfseal::start(folder, orders, &PROGRAMS) {
                Ok(seal) => {
                    ways.push((programs, SIGNED));
                    Some(seal)
                }
                Err(error) => {
                    eprintln!("lumo-streaming: no way to Netflix's signed program: {error}");
                    None
                }
            }
        }
        _ => None,
    };
    // Amazon's server too: it sees the TV's own files before the cage covers them.
    let server = with_amazon
        .then(|| {
            let given = amazon::Given {
                has_films: true,
                playready: for_amazon,
            };
            amazon::start(folder, given, &PROGRAMS, false)
        })
        .and_then(|server| {
            server
                .inspect_err(|error| eprintln!("lumo-streaming: no server of Amazon's: {error}"))
                .ok()
        });
    if server.is_some() {
        // Base has one film at a time, and only one program may speak on its connection.
        for place in amazon::FILMS {
            // SAFETY: nothing of this program uses the number. The copy stays open over `exec`.
            check(unsafe { libc::dup2(nobody.as_raw_fd(), place) })?;
        }
    }
    cage::shut_in(folder, program)?;
    names.follow()?;

    let (helper_end, browser_end) = pair()?;
    let (words, for_screen) = pair()?;
    let mut helper = Command::new(MYSELF);
    helper
        .arg(screen::ARGUMENT)
        .arg(screen::TELL)
        .env_clear()
        .stdin(Stdio::from(helper_end))
        .stdout(Stdio::from(for_screen));
    // SAFETY: only system calls in the child, and this program has one thread.
    unsafe {
        helper.pre_exec(move || {
            cage::screen_space(
                screen_number,
                program.user(),
                [MEDIA, PICTURES, LICENCE, KEYS],
            )
        })
    };
    if let Some(look) = &look {
        helper.arg(screen::LOOK);
        // SAFETY: the number is taken by a connection of this program. The copy stays open over
        // `exec`.
        check(unsafe { libc::dup2(look.picture.as_raw_fd(), screen::PICTURE_FILE) })?;
    }
    let mut helper = helper.spawn()?;
    // SAFETY: as above.
    check(unsafe { libc::dup2(nobody.as_raw_fd(), screen::PICTURE_FILE) })?;
    // The program's words go to a process of their own if somebody wants them. In a trial they come
    // straight to the login, but not those of a program that may name this TV.
    let kept = match &look {
        Some(look) if given.is_some() => {
            (&look.messages).write_all(device::UNSAID.as_bytes())?;
            None
        }
        Some(look) => Some(Stdio::from(look.messages.try_clone()?)),
        None if time.is_some() && program.may_name_the_tv() => Some(std::io::stderr().into()),
        None => None,
    };
    let mut writer = None;
    let mut to_writer = None;
    if let Some(kept) = kept {
        let (from, to) = pipe()?;
        let mut command = Command::new(MYSELF);
        command
            .arg(MESSAGES)
            .env_clear()
            .stdin(Stdio::from(from))
            .stdout(kept);
        // SAFETY: only system calls in the child.
        unsafe { command.pre_exec(|| cage::change_user(WRITER)) };
        writer = Some(command.spawn()?);
        to_writer = Some(to);
    }
    // Only the pages in the browser ask.
    let mut answering = match program {
        Program::Browser => {
            let is_amazon_there = server.is_some();
            Some(answer(&versions.firmware, is_amazon_there, given.as_ref())?)
        }
        Program::Cobalt | Program::Netflix => None,
    };
    drop(given);
    // From here on, the next process is the first one in a namespace of its own.
    // SAFETY: as above.
    check(unsafe { libc::unshare(libc::CLONE_NEWPID) })?;
    let mut command = Command::new(MYSELF);
    let agent = versions
        .user_agent()
        .filter(|_| program == Program::Browser);
    let name = agent.map(|words| {
        [
            format!("--user-agent={words}"),
            "--user-agent-append-or-replace=append".into(),
        ]
    });
    command
        .arg(FIRST)
        .args([program.word(), &versions.firmware, address])
        .args(name.iter().flatten())
        .args(options)
        .env_clear()
        .envs(zone(program))
        .stdin(Stdio::from(browser_end))
        // Standard output is for the base alone.
        .stdout(Stdio::null());
    // SAFETY: one system call in the child.
    unsafe { command.pre_exec(cage::end_with_parent) };
    // The first process and the browser write there.
    match to_writer {
        Some(to) => {
            if program == Program::Browser {
                // Pages' own messages are among its lines from this level on.
                command.arg("--v=0");
            }
            command.stderr(Stdio::from(to));
        }
        None if time.is_none() => {
            command.stderr(Stdio::null());
        }
        None => {}
    }
    // Only now, so that no other helper gets it.
    for (way, number) in &ways {
        // SAFETY: the number is taken by a connection of this program. The copy stays open over
        // `exec`.
        check(unsafe { libc::dup2(way.as_raw_fd(), *number) })?;
    }
    let mut first = command.spawn()?;
    // It would keep the browser's end of the connection to the screen helper open. That one hides
    // the layer and ends only when nobody has this end any more.
    drop(command);
    // Each such process hears its end when the program's copies are the last ones.
    for (_, number) in ways.drain(..) {
        // SAFETY: as above.
        check(unsafe { libc::dup2(nobody.as_raw_fd(), number) })?;
    }

    let mut words = File::from(words);
    words.write_all(&[1])?;
    let visit = watch::Visit {
        keys,
        ends_by_key: program.ends_by_key(),
        screen: words.try_clone()?,
        look: look.take(),
        until: time.map(|time| Instant::now() + time),
    };
    let end = watch::run(visit, &mut first);
    first.kill()?;
    first.wait()?;
    if let Some(server) = server {
        server.end()?;
    }
    if let Some(mut answering) = answering.take() {
        answering.kill()?;
        answering.wait()?;
    }
    drop(words);
    helper.wait()?;
    if let Some(seal) = seal {
        seal.end()?;
    }
    if let Some(mut process) = playready {
        // It may wait for Base, which keeps its end for as long as this program runs.
        process.kill()?;
        process.wait()?;
    }
    if let Some(mut writer) = writer {
        // It ends with the browser, whose processes are gone.
        writer.wait()?;
    }
    end
}

/// The base's connection for the process with the sealed part, if it has left one.
fn base_opener() -> Result<Option<OwnedFd>> {
    let Ok(number) = std::env::var(OPENER) else {
        return Ok(None);
    };
    let number = number.parse().map_err(|_| ErrorKind::InvalidInput)?;
    let Some(file) = adopt(number) else {
        return Ok(None);
    };
    above(file.into_raw_fd()).map(Some)
}

/// One more number for an open file, above all those with a place of their own, and the old one
/// closed. It does not stay open over `exec`.
fn above(from: libc::c_int) -> Result<OwnedFd> {
    // SAFETY: the calls make one more number for a file that is open here, and close the old.
    unsafe {
        let copy = libc::fcntl(from, libc::F_DUPFD_CLOEXEC, FREE);
        check(copy)?;
        libc::close(from);
        Ok(OwnedFd::from_raw_fd(copy))
    }
}

/// The TV's time zone for the pages, as the base names it, such as `America/Los_Angeles`. The browser has
/// the rules of all zones in a file of its own. The other programs know no such names.
fn zone(program: Program) -> Option<(&'static str, OsString)> {
    let zone = std::env::var_os("TZ").filter(|_| program == Program::Browser);
    zone.map(|zone| ("TZ", zone))
}

/// The process that answers the pages, see `answers`.
fn answer(firmware: &str, is_amazon_there: bool, given: Option<&Given>) -> Result<Child> {
    let mut command = Command::new(MYSELF);
    command
        .args([ANSWERS, firmware])
        .args(is_amazon_there.then_some(answers::AMAZON))
        .env_clear()
        .stdout(Stdio::null());
    device::start(command, given)
}

/// What goes to `MEDIA` and `PICTURES`, as copies above all the numbers that are used here, because
/// the base's files can have any number now. A missing one is a connection whose other end is closed:
/// nothing can be sent into it, and it is no memory.
fn for_the_media_library() -> Result<Vec<(OwnedFd, libc::c_int)>> {
    let mut files = Vec::new();
    for (name, place) in HANDED {
        let from = match std::env::var(name) {
            Ok(number) => number.parse().map_err(|_| ErrorKind::InvalidInput)?,
            Err(_) => pair()?.0.into_raw_fd(),
        };
        files.push((above(from)?, place));
    }
    Ok(files)
}

/// The pipe through which the browser gets its keys. The end it reads stays open at `KEYS`.
fn key_pipe() -> Result<File> {
    let mut ends = [0; 2];
    // SAFETY: the kernel writes two numbers, and nobody else has these files yet.
    let (read, write) = unsafe {
        check(libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC))?;
        (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
    };
    // The writing end must not be in the way of `KEYS`, where a plain copy would go.
    // SAFETY: the call makes one more number for the same pipe, which nobody else has.
    let write = unsafe {
        let number = libc::fcntl(write.as_raw_fd(), libc::F_DUPFD_CLOEXEC, FREE);
        check(number)?;
        OwnedFd::from_raw_fd(number)
    };
    // SAFETY: nothing of this program uses the number yet. The copy stays open over `exec`.
    check(unsafe { libc::dup2(read.as_raw_fd(), KEYS) })?;
    Ok(File::from(write))
}

/// The first process of the program's namespace. It must have one thread only: Linux 3.10 did not get
/// to the end of a namespace whose first process had many, see `cast/src/main.rs`.
fn first(args: &[String]) -> Result<()> {
    let [word, firmware, address, options @ ..] = args else {
        return Err(ErrorKind::InvalidInput.into());
    };
    let program = Program::named(word).ok_or(ErrorKind::InvalidInput)?;
    // SAFETY: standard input is the connection to the helper, and nothing else uses number 4.
    check(unsafe { libc::dup2(0, frames::SCREEN) })?;
    let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // SAFETY: this process has one thread.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    mount("proc", "/proc", "proc", flags, "")?;
    cage::cover_the_rest_but(program.sees())?;
    let mut browser = program.command(address, firmware, options);
    browser
        .envs(zone(program))
        .current_dir(program.home())
        .stdin(Stdio::null())
        .stdout(std::io::stderr());
    // The second one has to come last, because the kernel forgets it with a change of the user.
    // SAFETY: both make system calls and take no lock.
    unsafe {
        browser
            .pre_exec(move || cage::give_up_rights(program.user()))
            .pre_exec(cage::end_with_parent)
    };
    let browser = browser.spawn()?.id();
    watch::pass_the_end_to(browser);
    cage::change_user(program.user())?;
    // Again, because the change of the user forgot it.
    cage::end_with_parent()?;
    loop {
        let mut status = 0;
        // SAFETY: the kernel writes one number to `status`.
        let ended = unsafe { libc::wait(&raw mut status) };
        if ended < 0 || ended as u32 == browser {
            eprintln!(
                "lumo-streaming: {} ended with status {status}",
                program.word()
            );
            // `watch` takes the end of this process for the browser's.
            return match status {
                0 => Ok(()),
                _ => Err(ErrorKind::Other.into()),
            };
        }
    }
}

/// A pipe whose ends do not stay open over `exec`: the end to read, and the one to write.
fn pipe() -> Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0; 2];
    // SAFETY: the kernel writes two numbers, and nobody else has these files yet.
    unsafe {
        check(libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC))?;
        Ok((OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])))
    }
}

/// Each message arrives as a whole or not at all.
fn pair() -> Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0; 2];
    let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
    // SAFETY: the kernel writes two numbers, and nobody else has these files yet.
    unsafe {
        check(libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()))?;
        Ok((OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])))
    }
}
