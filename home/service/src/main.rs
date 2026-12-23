// SPDX-License-Identifier: GPL-2.0-or-later
//! Runs Lumo's manager in the place of the TV's own one.
//!
//! The TV's web server starts it through Lumo's starter (home/starter) and hands over a
//! listening socket as standard input, where one FastCGI request after the other comes
//! in. The program waits for these requests, for the TV and for the window, and handles
//! one thing at a time. It opens no address and starts no thread.
//!
//! It answers nobody before the TV has taken the connection, so an early request waits at
//! the web server. For a while after that, the TV can only answer questions
//! (lumo_service::bridge). The starter keeps this program for the next start once the TV
//! has also asked for a sign of life and taken it, or says that it is not on: it asks for
//! none then. If the connection breaks later, the program ends, and the TV starts its own
//! manager instead until it restarts.
//!
//! The few messages on standard error reach the TV's log. They never name a phone, a
//! key, a PIN or what someone asked for. A program of the TV is the only exception
//! (lumo_service::programs).
#![forbid(unsafe_code)]
use lumo_home::browser::{CAPABILITIES, return_keys};
use lumo_home::fastcgi::Request;
use lumo_service::bridge::{Bridge, Stage};
use lumo_service::color::Color;
use lumo_service::extras::Extras;
use lumo_service::file::Folder;
use lumo_service::launcher::Launcher;
use lumo_service::pairing::Pairing;
use lumo_service::phones::{Phones, Trouble};
use lumo_service::picture::Picture;
use lumo_service::programs::Programs;
use lumo_service::properties::Properties;
use lumo_service::service::Service;
use lumo_service::window::Program;
use lumo_starter::MANAGER;
use lumo_wait::{readable, ready};
use std::fs;
use std::io::{self, ErrorKind};
use std::os::fd::AsFd;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::thread::sleep;
use std::time::{Duration, Instant};

const PARTS: &str = "/system/lumo";
const LIBRARIES: &str = "/system/lib:/lib";
/// What the TV's graphics library needs to find its own files. The library that knows the
/// colors of the picture is built on parts of it.
const GRAPHICS: [(&str, &str); 3] = [
    ("DIRECTFBPATH", "/system/misc"),
    ("DFBARGS", "module-dir=/system/lib/directfb-1.4-0"),
    ("FSARGS", "tmpfs=/dev/shm"),
];
const FILES: &str = "/data/lumo";
const ORIGINAL: &str = "/data/tv/save/pairedDevices";
const SIGN_IN: &str = "/tmp/cred.dat";
/// The program that announces the TV in the home network does not run as root. This is
/// its group, which the TV's locked start program calls `mdns`. The Cast receiver is in
/// it as well.
const ANNOUNCER: u32 = 1015;
/// The TV's interface program makes a file with this beginning when it can be called.
const INTERFACE: &[u8] = b"DslSysSupply.";
/// It gives this property this value as the last thing before it takes its first change.
/// That is the same in every kind of start, and nothing else sets it.
const RUNS: (&str, &str) = ("sysinfo.propertyready", "true");
/// How long the TV may take to start. The starter allows a minute for everything.
const START: Duration = Duration::from_secs(40);
/// How often to look whether the TV is on, as long as it has not accepted this start. In
/// Eco Mode only a few seconds remain between its refusal and the end of its power.
const LOOK: Duration = Duration::from_millis(500);
/// The web server sends and takes everything at once.
const CLIENT: Duration = Duration::from_secs(5);

fn note(text: impl std::fmt::Display) {
    eprintln!("lumo-manager: {text}");
}

/// One of the small programs with the TV's libraries.
fn part(name: &str) -> Command {
    let mut command = Command::new(Path::new(PARTS).join(name));
    command.env_clear().env("LD_LIBRARY_PATH", LIBRARIES);
    command
}

/// One of them that needs the TV's graphics library or parts of it.
fn graphic(name: &str) -> Command {
    let mut command = part(name);
    command.envs(GRAPHICS);
    command
}

/// The TV starts its manager before its interface. The original is so slow that it
/// never notices.
fn connect() -> io::Result<Bridge> {
    let until = Instant::now() + START;
    let announced = || {
        let mut files = fs::read_dir("/tmp").into_iter().flatten().flatten();
        files.any(|file| file.file_name().as_encoded_bytes().starts_with(INTERFACE))
    };
    while !announced() && Instant::now() < until {
        sleep(Duration::from_millis(100));
    }
    let properties = Properties::find();
    if let Err(error) = &properties {
        note(format!(
            "cannot tell whether the TV is still starting: {error}"
        ));
    }
    // If nobody knows, changes wait as long as they ever may (lumo_service::bridge).
    let runs = move || {
        let all = properties.as_ref();
        all.is_ok_and(|all| all.is(RUNS.0, RUNS.1))
    };
    let color = Color::new(|| graphic("lumo-color"));
    let mut bridge = Bridge::start(&mut part("lumo-bridge"), color, runs)?;
    while bridge.stage() == Stage::Starting {
        readable(bridge.sources(), Some(Instant::now() + START))?.ok_or(ErrorKind::TimedOut)?;
        bridge.notice();
        kept(&bridge)?;
    }
    Ok(bridge)
}

/// Whether the TV can still be reached.
fn kept(bridge: &Bridge) -> io::Result<()> {
    bridge.lost().map_or(Ok(()), |error| {
        Err(io::Error::new(
            error.kind(),
            format!("lost the TV: {error}"),
        ))
    })
}

fn serve(service: &mut Service<Bridge, Program>, listener: &UnixListener) -> io::Result<()> {
    let (mut stream, _) = listener.accept()?;
    stream.set_read_timeout(Some(CLIENT))?;
    stream.set_write_timeout(Some(CLIENT))?;
    // A client that breaks off only loses its own answer.
    if let Ok(request) = Request::read(&mut stream) {
        let _ = match service.answer(&request, Instant::now()) {
            Ok(reply) => request.reply_smartcast(&mut stream, &reply),
            Err(outcome) => request.reply(&mut stream, outcome),
        };
    }
    Ok(())
}

fn run() -> io::Result<()> {
    let listener = UnixListener::from(io::stdin().as_fd().try_clone_to_owned()?);
    listener.set_nonblocking(false)?;
    let folder = Folder::open(Path::new(FILES))
        .map_err(|error| io::Error::new(error.kind(), format!("cannot use {FILES}: {error}")))?;
    let folder = Rc::new(folder);
    if let Err(error) = return_keys(Path::new(CAPABILITIES)) {
        note(format!(
            "the TV's browser may keep the volume keys: {error}"
        ));
    }
    let tv = connect()?;
    let (phones, trouble) = Phones::read(Rc::clone(&folder), Path::new(ORIGINAL));
    match trouble {
        Some(Trouble::Damaged) => note("the list of phones is damaged, so all have to pair again"),
        Some(Trouble::Unreadable) => note("phones from before Lumo have to pair again"),
        None => {}
    }
    let programs = Programs::new()?;
    if let Err(error) = programs.publish(Path::new(SIGN_IN), ANNOUNCER) {
        note(format!("phones cannot find the TV by themselves: {error}"));
    }
    let window = Program::new(|| graphic("lumo-window"));
    let mut service = Service {
        tv,
        launcher: Launcher::new(window),
        phones,
        programs,
        extras: Extras::new(folder),
        pairing: Pairing::default(),
        picture: Picture::default(),
    };
    // When to look next, until this start counts as a good one.
    let mut look = Some(Instant::now());
    loop {
        service.launcher.draw(Instant::now());
        let times = [service.deadline(), service.tv.deadline(), look];
        let until = times.into_iter().flatten().min();
        // The TV comes first, because it restarts a manager that seems to be stuck. Its
        // notices also stand in for a window that is not there, and are found in their own
        // place then.
        let [notices, calls] = service.tv.sources().map(|source| (source, false));
        let window = service.launcher.window.source().unwrap_or(notices);
        let requests = (listener.as_fd(), false);
        // Nothing may come before this. Everything else can also hear the TV or the
        // window, and would use up what is ready.
        match ready([notices, calls, window, requests], until)? {
            Some(0 | 1) => service.tv.notice(),
            Some(2) => service.launcher.receipt(Instant::now()),
            Some(_) => {
                serve(&mut service, &listener)?;
                service.arrange(Instant::now());
            }
            None => {}
        }
        let now = Instant::now();
        service.expire(now);
        // After a power cut the TV may start into standby and stay there for days, or turn
        // itself off at once. If this program gets stuck in standby, the TV notices it when
        // somebody turns it on.
        if let Some(at) = look {
            let due = at <= now;
            if service.tv.stage() == Stage::Trusted || due && service.tv.resting() {
                look = None;
                match MANAGER.confirm(Path::new("/")) {
                    Ok(()) => note("the TV has accepted Lumo's manager"),
                    Err(error) => note(format!("the next start uses the stock manager: {error}")),
                }
            } else if due {
                // A TV that takes long to say it leaves some time for everybody else.
                look = Some(Instant::now() + LOOK);
            }
        }
        // Events also arrive while something above waits for the TV.
        while let Some(event) = service.tv.event() {
            service.event(event, now);
            service.arrange(now);
        }
        kept(&service.tv)?;
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            note(error);
            ExitCode::FAILURE
        }
    }
}
