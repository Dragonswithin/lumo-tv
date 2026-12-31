// SPDX-License-Identifier: GPL-2.0-or-later
//! Google's Cast receiver, shut in.
//!
//! - `lumo-cast settings=FOLDER` is how `lumo-base` starts it, as one of its `parts`. It runs the
//!   receiver in `INSTALLED` with the owner's choices, see `daily`, and tells the base when somebody
//!   casts, see `messages`. The folder has what `identity` and `pages` keep.
//! - `lumo-cast FOLDER MINUTES [OPTION...]` is a trial at the login. The options go to the receiver,
//!   and its messages to `/tmp/cast.log`, with `--v=0` also its notices. It ends after the minutes,
//!   or when somebody makes the file `/tmp/cast.stop`. Nobody has accepted Google's terms there, so
//!   phones do not list it, and no page finds what it has stored. Otherwise it is the same device as in
//!   daily use.
//!
//! The folder of the receiver has it in `chrome`, the libraries that it needs besides in `oem`, its
//! font and app lists in `etc`. `INSTALLED` is the same in one file, see `image`.
//!
//! The receiver is a browser from 2020 that the whole home network can talk to. So it gets
//! namespaces of its own, a user without rights and nothing of Lumo's:
//!
//! - `/cast` is FOLDER, or what is in the file `INSTALLED`. `/data` and `/tmp` are new and in memory,
//!   so nothing stays but what `identity` and `pages` take from there. `/system` only leads to `xtask`
//!   in FOLDER, the programs for the sealed part of the chip, and has a copy of the list of name
//!   servers, see `names`.
//! - `/dev` has the few devices that `DEVICES` names, no storage, not the screen and nothing for the
//!   registers of the chip. Three other processes have those, see `helper`: one makes the signature
//!   that a phone wants to see, one has the sealed part of the chip open protected movies, see `seal`,
//!   and one shows the finished pictures.
//! - `/protected` is the TV's own data for Cast, see `certificate`. Only this program sees it.
//!
//! The first process in there is this program again, see `first`. When it ends, the kernel ends
//! every process of the receiver and takes all of these mounts away. Before that the receiver has a
//! moment to end by itself, because it writes some of what its pages have stored only then.
mod choices;
mod frames;
#[cfg(feature = "gpu-video")]
mod gpu;
mod helper;
mod identity;
mod image;
mod messages;
mod names;
mod pages;
#[cfg(feature = "software-video")]
mod paint;
#[cfg(feature = "software-video")]
mod pictures;
#[cfg(feature = "software-video")]
mod player;
mod screen;
mod seal;
#[cfg(feature = "software-video")]
mod timing;

use choices::Choices;
use identity::Identity;
use lumo_line::cast::memory::MEMORY;
#[cfg(feature = "software-video")]
use lumo_line::cast::memory::Memory;
use lumo_line::cast::seal::SOCKET as SEAL;
use lumo_line::cast::{DOLBY_VISION, priority};
use lumo_line::client::Client;
use messages::{Cast, Messages};
use names::Names;
use pages::Pages;
use std::ffi::CString;
use std::fs::{self, DirBuilder, File};
use std::io::{Error, Result, Write};
#[cfg(feature = "software-video")]
use std::os::fd::AsFd;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::ptr::null;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The folder of the certificate on the TV's protected partition is closed to everybody but this
/// user, and the partition must not change.
const USER: u32 = 1000;
/// What the receiver may open: the usual empty and random devices, and the chip that draws. That one
/// reaches the screen memory and memory of its own, but no other. The rest is for `helper`. What is
/// protected against copying needs the sealed part of the chip, and the receiver only asks for that.
const DEVICES: [&str; 6] = ["null", "zero", "full", "random", "urandom", "mali"];
/// The number of the receiver's connection to the signer. Its library has the same, see `signature`.
const SIGNER: i32 = 3;
/// Only between this program and `first`: the numbers of the player's socket, of the memory for the
/// pictures, of the connection to the process of `seal` and of the read end of the supervisor's pipe.
/// The receiver gets only the first three, at fixed numbers.
const MEDIA: &str = "LUMO_CAST_MEDIA";
/// The receiver keeps its settings and the pages' files there. It used less than 20 MB in the
/// emulator.
const ROOM: &str = "size=100m,mode=755";
/// The first to go when memory runs out, so that the TV itself goes on. 1000 is the most.
const GO_FIRST: &str = "800";
/// Where the receiver is on a TV that has it as an extra, see `image`. `base/src/parts.rs` looks
/// for the same file.
const INSTALLED: &str = "/data/lumo-extras/cast.img";
const BASE: &str = "/tmp/lumo-base";
/// The folder that the base names in daily use.
const SETTINGS: &str = "/data/lumo-cast";
/// The receiver's home folder, in memory.
const HOME: &str = "/data/chrome";
/// This program. It is the same one for all its processes, whatever is in FOLDER, and there is no
/// other way to it once `/system` is covered.
const MYSELF: &str = "/proc/self/exe";
/// Draw with the graphics chip, in the size of the frames in `frames`. Without the two for the
/// screen the pages would have 720 lines. Triple buffering lets the receiver use
/// all three frames at 60 pages per second. The picture stays at 1080 lines.
const PICTURE: [&str; 8] = [
    "--in-process-gpu",
    "--ozone-platform=cast",
    "--cast-graphics-width=1920",
    "--cast-graphics-height=1080",
    "--cast-initial-screen-width=1920",
    "--cast-initial-screen-height=1080",
    "--enable-features=enable_triple_buffer_720",
    // After a stall the receiver needs ten seconds before it resumes. With
    // six-second HLS segments that takes two complete appends. The largest
    // adjacent pair in the 67 Mbps test was 119 MiB. At the default quota
    // even the opening pair stalled. The receiver allocates memory on demand.
    "--mse-video-buffer-size-limit-mb=128",
];
/// How long the base has for each line of its answer.
const PATIENCE: Duration = Duration::from_secs(3);
/// How often this asks for the choices. Taking the terms back and deleting what apps have stored do
/// not wait for it, because the base ends this program then.
const LOOK: Duration = Duration::from_secs(5);
/// How long the receiver has for its own end. The base gives this program 3 seconds for all of it,
/// and what the pages have stored still has to get to the flash memory.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// How long this has to run before it starts again for a new signer. A chip that fails at every
/// question must not take the receiver away each time.
const STEADY: Duration = Duration::from_secs(600);

/// Somebody has asked this program to end.
static ENDS: AtomicBool = AtomicBool::new(false);
/// The number of the receiver's process, for `pass_on`.
static RECEIVER: AtomicI32 = AtomicI32::new(0);

fn main() -> ExitCode {
    let args = std::env::args().skip(1);
    if std::process::id() == 1 {
        return first(&args.collect::<Vec<_>>());
    }
    let args: Vec<_> = args.collect();
    #[cfg(feature = "software-video")]
    if args == [player::ARGUMENT] {
        return match player::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("lumo-cast: player stopped: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if args == [screen::ARGUMENT] {
        return match screen::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("lumo-cast: no picture: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let minutes = args.get(1).and_then(|minutes| minutes.parse::<u64>().ok());
    let end = match (args.as_slice(), minutes) {
        ([word], _) if word.starts_with("settings=") => {
            daily(Path::new(&word["settings=".len()..]))
        }
        ([folder, _, options @ ..], Some(minutes)) => trial(
            Path::new(folder),
            Duration::from_secs(minutes * 60),
            options,
        ),
        _ => {
            eprintln!("lumo-cast settings=FOLDER\nlumo-cast FOLDER MINUTES [OPTION...]");
            return ExitCode::from(2);
        }
    };
    // Nothing goes to the standard output, which is the memory for the pictures if the base starts this.
    match end {
        Ok(end) => {
            eprintln!("lumo-cast: {end}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("lumo-cast: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Run until the owner chooses something else, or until the receiver needs a new start, see
/// `Identity::follow`. Then the base starts this program again, and the receiver gets everything new
/// with its first step.
fn daily(settings: &Path) -> Result<String> {
    let mut builder = DirBuilder::new();
    builder.recursive(true).mode(0o700).create(settings)?;
    let identity = Identity::load(settings);
    // The receiver's space covers the TV's /tmp. A connection from before goes on working, and it
    // needs no second thread, which Linux 3.10 refuses to a program that asks for a namespace.
    let mut base = Client::open(Path::new(BASE), PATIENCE)?;
    // Without the right time the receiver would make a certificate that phones refuse.
    let choices = loop {
        let (choices, has_time) = choices::ask(&mut base)?;
        if !choices.terms {
            return Ok("nobody has accepted Google's terms".into());
        }
        if has_time {
            break choices;
        }
        sleep(LOOK);
    };
    let pages = match choices.remember {
        true => Pages::open(settings).unwrap_or_else(|error| {
            eprintln!("lumo-cast: what apps store now ends with the receiver: {error}");
            Pages::default()
        }),
        false => Pages::default(),
    };
    // Phones recognize the receiver by this number. Only the very first start has none yet, and that
    // one ends after some seconds, see above.
    if let Some(number) = identity.number() {
        choices::introduce(&mut base, &number)?;
    }
    let (mut receiver, its_end) = Messages::open()?;
    let mut next = Instant::now() + LOOK;
    let look = || {
        let casts = receiver.read();
        let is_new_app = casts.iter().any(|cast| matches!(cast, Cast::Begins { .. }));
        let mut casts = casts.into_iter();
        if casts.any(|cast| choices::report(&mut base, cast).is_err()) {
            return Next::End("the base does not answer");
        }
        if Instant::now() >= next {
            next = Instant::now() + LOOK;
            match choices::ask(&mut base) {
                Ok((now, _)) if now == choices => {}
                Ok(_) => return Next::End("the owner has chosen something else"),
                Err(_) => return Next::End("the base does not answer"),
            }
        }
        match choices::is_on_screen(&mut base) {
            Ok(on_screen) => Next::GoOn {
                on_screen,
                is_new_app,
            },
            Err(_) => Next::End("the base does not answer"),
        }
    };
    let options = PICTURE.map(String::from);
    let options = [&options[..], &[messages::NOTICES.into()]].concat();
    let end = run(
        Path::new(INSTALLED),
        &choices,
        identity,
        pages,
        &options,
        its_end.into(),
        look,
    );
    // Its last words can say why it has ended.
    receiver.read();
    end
}

fn trial(folder: &Path, time: Duration, options: &[String]) -> Result<String> {
    // Both are for the person at the login, so they come from the /tmp that everybody sees.
    let log = File::create("/tmp/cast.log")?;
    let outside = File::open("/tmp")?;
    let end = Instant::now() + time;
    let look = || {
        if Instant::now() >= end {
            return Next::End("the time is over");
        }
        // SAFETY: the name ends with a 0. The call only succeeds if the file was there.
        let removed = unsafe { libc::unlinkat(outside.as_raw_fd(), c"cast.stop".as_ptr(), 0) };
        match removed {
            0 => Next::End("somebody stopped it"),
            _ => Next::GoOn {
                on_screen: true,
                is_new_app: false,
            },
        }
    };
    let name = |mut base| choices::ask(&mut base).map(|(choices, _)| choices.name);
    let choices = Choices {
        name: Client::open(Path::new(BASE), PATIENCE)
            .and_then(name)
            .unwrap_or_default(),
        ..Choices::default()
    };
    let identity = Identity::load(Path::new(SETTINGS));
    let pages = Pages::default();
    run(folder, &choices, identity, pages, options, log.into(), look)
}

/// What `run` has to do next.
enum Next {
    GoOn {
        /// Whether the receiver's pictures belong on the screen now.
        on_screen: bool,
        /// Whether somebody has started an app since the last look.
        is_new_app: bool,
    },
    End(&'static str),
}

struct Outputs {
    screen: Child,
    player: Option<Child>,
    to_screen: OwnedFd,
    /// The player's socket and the memory for the pictures.
    media: [OwnedFd; 2],
}

/// With a matching media library, only the player can reach the base. The memory in which the library
/// leaves the pictures for the base comes from there as the standard output. All other runs, and a
/// base without such a memory, leave these descriptors pointing to an empty file.
fn outputs(screen: helper::Ready, words: OwnedFd, _playback: bool) -> Result<Outputs> {
    #[cfg(feature = "software-video")]
    if _playback {
        let (image, decoder) = pictures::Channel::pair()?;
        let (from_receiver, to_screen) = helper::connection()?;
        let (player, media) = std::os::unix::net::UnixStream::pair()?;
        let base = std::io::stdin().as_fd().try_clone_to_owned()?;
        let memory = std::io::stdout();
        let memory = match Memory::open(memory.as_fd()) {
            Ok(_) => memory.as_fd().try_clone_to_owned()?,
            Err(_) => nothing()?,
        };
        let screen = screen.spawn(from_receiver, Some(words), Some(image))?;
        let player = helper::PLAYER
            .find()
            .spawn(player.into(), Some(base), Some(decoder))?;
        return Ok(Outputs {
            screen,
            player: Some(player),
            to_screen,
            media: [media.into(), memory],
        });
    }
    let (screen, to_screen) = screen.start(Some(words))?;
    Ok(Outputs {
        screen,
        player: None,
        to_screen,
        media: [nothing()?, nothing()?],
    })
}

fn nothing() -> Result<OwnedFd> {
    Ok(File::open("/dev/null")?.into())
}

/// Whether to start again for a new signer, because phones refuse a receiver without one. It ends with
/// 1 if this TV has no key or no library for it, and another would do the same. In any other case it
/// has worked before: it has crashed, or the receiver has given up a question, see `signature::ask`.
fn needs_new_signer(ended: ExitStatus, ran: Duration, is_on_screen: bool) -> bool {
    ended.code() != Some(1) && ran >= STEADY && !is_on_screen
}

/// Run the receiver until there is a reason to end it.
fn run(
    folder: &Path,
    choices: &Choices,
    mut identity: Identity,
    mut pages: Pages,
    options: &[String],
    messages: Stdio,
    mut look: impl FnMut() -> Next,
) -> Result<String> {
    // The receiver's user has to get into the folders that this program makes, whatever the login
    // says about new ones.
    // SAFETY: the call changes one number of this process.
    unsafe { libc::umask(0o022) };
    helper::private_files()?;
    let signer = helper::SIGNER.find();
    let seal = seal::find();
    #[cfg(feature = "gpu-video")]
    let mut graphics = None;
    let screen = helper::SCREEN.find();
    #[cfg(feature = "gpu-video")]
    let mut screen = screen;
    let mut names = Names::find();
    // SAFETY: this program has one thread. The call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC) })?;
    // Without this, the mounts would show up for all programs.
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let playback = shut_in(
        folder,
        &choices.text(identity.fields()),
        #[cfg(feature = "gpu-video")]
        &mut graphics,
    )?;
    let home = Path::new(HOME);
    if let Err(error) = pages.put_back(home) {
        eprintln!("lumo-cast: apps find nothing of what they had stored: {error}");
    }
    if playback && let Err(error) = priority::allow() {
        eprintln!("lumo-cast: movies wait for a processor like everything else: {error}");
    }
    // Keep the supervisor alive through the last layer exchange. Only
    // the screen helper inherits the two connections.
    #[cfg(feature = "gpu-video")]
    let _renderer = graphics.map(|(service, pipes)| {
        screen.renderer = Some(pipes);
        service
    });
    names.follow()?;

    let (mut signer, to_signer) = signer.start(None)?;
    // The receiver's side of it is in the library that belongs to this program.
    let seal = seal.filter(|_| playback).and_then(seal::Found::start);
    let (seal, to_seal) = seal.unzip();
    let (words, for_screen) = helper::connection()?;
    let Outputs {
        mut screen,
        mut player,
        to_screen,
        media: [to_player, memory],
    } = outputs(screen, for_screen, playback)?;
    let media = [to_player, memory, to_seal.map_or_else(nothing, Ok)?];
    let mut words = File::from(words);
    let mut was_on = false;
    // From here on, the next process is the first one in a namespace of its own.
    // SAFETY: as above.
    check(unsafe { libc::unshare(libc::CLONE_NEWPID) })?;
    let mut first = Command::new(MYSELF);
    first
        .args(options)
        .stdin(to_signer)
        .stdout(to_screen)
        .stderr(messages);
    // It ends together with this program, however this one ends. A step like this also makes Rust
    // use `fork`. Its faster way shares the memory for a moment, and Linux 3.10 refuses that to a
    // program that has just asked for a new process namespace.
    // The signer and screen already use stdin and stdout in the next process.
    // Keep the receiver's own end of the other connections and the memory open as well.
    let [player_socket, memory, to_seal] = media.each_ref().map(AsRawFd::as_raw_fd);
    // No writer survives exec in the child. The supervisor holds
    // the only one until it has finished with this namespace.
    let (watch, _writer) = std::io::pipe()?;
    let parent = watch.as_raw_fd();
    let numbers = [player_socket, memory, to_seal, parent];
    first.env(MEDIA, numbers.map(|number| number.to_string()).join(" "));
    if choices.dolby_vision {
        first.env(DOLBY_VISION, "1");
    }
    // SAFETY: only system calls on this process and its own copy of the open descriptor.
    unsafe {
        first.pre_exec(end_with_parent).pre_exec(move || {
            let keep = |number: &i32| check(libc::fcntl(*number, libc::F_SETFD, 0));
            numbers.iter().try_for_each(keep)
        });
    }
    let running = first.spawn();
    drop(watch);
    // It still has this end of the connections, and the helpers wait for all of them to close.
    drop(first);
    drop(media);
    let mut first = running?;

    // Keep the outcome until the receiver has finished writing and the
    // helpers have left, including when a status or network read fails.
    let outcome = (|| -> Result<String> {
        on_end(end)?;
        let started = Instant::now();
        let said = loop {
            if ENDS.load(Ordering::Relaxed) {
                break "somebody has ended it".into();
            }
            if let Some(status) = first.try_wait()? {
                break format!("the receiver ended by itself: {status}");
            }
            if let Some(child) = &mut player
                && let Some(status) = child.try_wait()?
            {
                break format!("the player ended by itself: {status}");
            }
            if let Some(status) = signer.try_wait()?
                && needs_new_signer(status, started.elapsed(), was_on)
            {
                break format!("the signer ended by itself: {status}");
            }
            match look() {
                Next::End(why) => break why.into(),
                Next::GoOn {
                    on_screen,
                    is_new_app,
                } if on_screen != was_on || is_new_app => {
                    was_on = on_screen;
                    // Without its helper the receiver has no picture, and it ends by itself.
                    let _ = words.write_all(&[on_screen.into()]);
                }
                Next::GoOn { .. } => {}
            }
            names.follow()?;
            if let Err(error) = pages.follow(home, Instant::now()) {
                eprintln!("lumo-cast: apps may miss what they have stored last: {error}");
            }
            match identity.follow(home) {
                Ok(false) => {}
                Ok(true) => break "the receiver starts again, now with Google's page".into(),
                Err(error) => {
                    eprintln!(
                        "lumo-cast: phones will see a new device after the next start: {error}"
                    );
                }
            }
            sleep(Duration::from_millis(200));
        };
        Ok(said)
    })();
    finish_receiver(&mut first, &mut pages, home, &outcome)?;
    let _ = signer.kill();
    signer.wait()?;
    if let Some(seal) = seal {
        seal.end()?;
    }
    // Closing the receiver end stops the player. The screen hides its layer
    // on the independent page socket, even if decoding ended unexpectedly.
    if let Some(mut player) = player {
        player.wait()?;
    }
    screen.wait()?;
    outcome
}

/// Wait for the last writer before taking the final snapshot. A failed
/// wait leaves the previous snapshot intact.
fn finish_receiver(
    first: &mut Child,
    pages: &mut Pages,
    home: &Path,
    outcome: &Result<String>,
) -> Result<()> {
    dismiss(
        first,
        outcome.as_deref().unwrap_or("receiver supervision failed"),
    )?;
    if let Err(error) = pages.finish(home) {
        eprintln!("lumo-cast: apps may miss what they have stored last: {error}");
    }
    Ok(())
}

/// End the receiver. It has a moment for that, to write what its pages have stored.
fn dismiss(first: &mut Child, why: &str) -> Result<()> {
    let late = Instant::now() + LAST_WORDS;
    if first.try_wait()?.is_none() {
        eprintln!("lumo-cast: the receiver has to end: {why}");
        // SAFETY: nobody has waited for the end of this process yet, so the number is still its own.
        unsafe { libc::kill(first.id() as libc::pid_t, libc::SIGTERM) };
    }
    if !ends_by(first, late)? {
        eprintln!("lumo-cast: the receiver did not end in time, so a page may have lost something");
        first.kill()?;
        first.wait()?;
    }
    Ok(())
}

/// Whether a child ends by itself until then.
fn ends_by(child: &mut Child, late: Instant) -> Result<bool> {
    while child.try_wait()?.is_none() {
        if Instant::now() >= late {
            return Ok(false);
        }
        sleep(Duration::from_millis(10));
    }
    Ok(true)
}

/// The first process in the receiver's namespace: it starts the receiver and waits for its end.
///
/// The kernel hands it every process that has lost its parent. It must have one thread only. When
/// the receiver itself was the first process, with its many threads, the TV's Linux 3.10 did not
/// get to the end of it once: it waited in `zap_pid_ns_processes` until the next start of the TV.
///
/// The kernel also keeps signals from the first process unless it has asked for them, so this one asks
/// for the order to end and passes it on.
fn first(options: &[String]) -> ExitCode {
    let watch = match connections() {
        Ok(watch) => watch,
        Err(error) => {
            eprintln!("lumo-cast: no connection: {error}");
            return ExitCode::FAILURE;
        }
    };
    let receiver = match start(options) {
        Ok(child) => child.id(),
        Err(error) => {
            eprintln!("lumo-cast: the receiver does not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    // All mounts are private now. Reaping and passing SIGTERM to
    // the receiver work under its own user. Never wait here as root.
    if let Err(error) = drop_rights()
        .and_then(|()| end_with_parent())
        .and_then(|()| supervisor_present(&watch))
    {
        eprintln!("lumo-cast: cannot supervise the receiver: {error}");
        return ExitCode::FAILURE;
    }
    drop(watch);
    RECEIVER.store(receiver as i32, Ordering::Relaxed);
    if let Err(error) = on_end(pass_on) {
        eprintln!("lumo-cast: the receiver will not end by itself: {error}");
    }
    loop {
        let mut status = 0;
        // SAFETY: the kernel writes one number to `status`.
        let ended = unsafe { libc::wait(&raw mut status) };
        if ended < 0 || ended as u32 == receiver {
            eprintln!(
                "lumo-cast: the receiver ended with {:?}",
                ExitStatus::from_raw(status)
            );
            return ExitCode::FAILURE;
        }
    }
}

/// Call this instead of ending at once when somebody asks for the end of this process. A call that
/// waits, like the one in `first`, goes on afterwards.
fn on_end(call: extern "C" fn(libc::c_int)) -> Result<()> {
    // SAFETY: both functions that come here only do what is allowed between any two steps.
    match unsafe { libc::signal(libc::SIGTERM, call as libc::sighandler_t) } {
        libc::SIG_ERR => Err(Error::last_os_error()),
        _ => Ok(()),
    }
}

extern "C" fn end(_: libc::c_int) {
    ENDS.store(true, Ordering::Relaxed);
}

extern "C" fn pass_on(signal: libc::c_int) {
    // SAFETY: the call takes two numbers. The receiver is a child of this process, which ends as soon
    // as it has waited for it.
    unsafe { libc::kill(RECEIVER.load(Ordering::Relaxed), signal) };
}

/// Changing users clears the parent-death signal until end_with_parent
/// restores it. Inside this PID namespace getppid() is zero on either
/// side of a parent death. The pipe closes even in that short interval.
fn supervisor_present(watch: &OwnedFd) -> Result<()> {
    let mut pipe = libc::pollfd {
        fd: watch.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: poll borrows this one open descriptor for the call.
        let result = unsafe { libc::poll(&raw mut pipe, 1, 0) };
        if result == 0 {
            return Ok(());
        }
        if result > 0 {
            return Err(Error::other("the Cast supervisor has ended"));
        }
        let error = Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// The four numbers of `MEDIA`. Every one has to be there and to be another one, beside the three that
/// each program has.
fn numbers(text: &str) -> Result<[i32; 4]> {
    let numbers: Vec<_> = text.split(' ').map(str::parse).collect();
    let mut all = [0; 4];
    if numbers.len() != all.len() {
        return Err(Error::other("no media descriptors"));
    }
    for (i, number) in numbers.into_iter().enumerate() {
        let number = number.ok().filter(|n| *n >= 3 && !all[..i].contains(n));
        all[i] = number.ok_or_else(|| Error::other("wrong media descriptors"))?;
    }
    Ok(all)
}

fn connections() -> Result<OwnedFd> {
    let [media, memory, seal, parent] = numbers(&std::env::var(MEDIA).unwrap_or_default())?;
    // SAFETY: this is the single-threaded child of `run`, and nothing else in it uses these numbers.
    // The old ones can be among the new ones, so give all of them others first. Only the
    // supervisor's pipe keeps close-on-exec.
    unsafe {
        let others = [media, memory, seal, parent].map(|fd| {
            let other = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, SEAL + 1);
            libc::close(fd);
            other
        });
        let [media, memory, seal, parent] = others;
        for (fd, number) in [
            (0, SIGNER),
            (1, frames::SCREEN),
            (media, lumo_line::cast::media::SOCKET),
            (memory, MEMORY),
            (seal, SEAL),
        ] {
            check(libc::dup2(fd, number))?;
        }
        for fd in [media, memory, seal] {
            check(libc::close(fd))?;
        }
        check(parent)?;
        // The successful duplication gave us a new descriptor.
        let watch = OwnedFd::from_raw_fd(parent);
        supervisor_present(&watch)?;
        Ok(watch)
    }
}

fn start(options: &[String]) -> Result<Child> {
    let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // Its own processes only. The old view would show those of the TV under other numbers. `run` goes
    // on with that one, because it is not in the new one.
    // SAFETY: this process has one thread, and the call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    mount("proc", "/proc", "proc", flags, "")?;
    let mut command = Command::new("/cast/chrome/cast_shell");
    command
        .args([
            "--no-sandbox",
            "--no-zygote",
            "--no-wifi",
            "--setup-oem-app-only",
        ])
        .args([
            "--default-eureka-name-prefix=Lumo-TV-",
            "--app-config-path=/cast/etc/apps.json",
        ])
        // Phones only talk to it encrypted, for which it makes a certificate that is valid from now
        // on. By itself it waits for word that the clock is right, and nothing here sends that. So
        // start it only after `lumo-net` has set the clock.
        .args(["--initialize-tls-cert-immediately"])
        // Warnings and errors only. Its notices, up to ten per second, pushed everything else out of
        // the kernel's 64 KB within two minutes. `--log-level` does nothing in this program.
        .args(["--enable-logging=stderr", "--v=-1"])
        // Some seconds after a page has come, the receiver would compress its scripts to save a few
        // megabytes of memory. That is just when the first movie of a page starts and needs all
        // four processors. On the TV it took 1.75 s of one of them.
        .args(["--disable-features=CompressParkableStrings"])
        .args(options)
        .env_clear()
        .envs(std::env::var_os(DOLBY_VISION).map(|yes| (DOLBY_VISION, yes)))
        .env("PATH", "/sbin")
        .env("HOME", HOME)
        .env("LD_LIBRARY_PATH", "/cast/oem:/lib")
        .env("FONTCONFIG_FILE", "/cast/etc/fonts.conf")
        .env("CAST_CLIENT_CERT", "/protected/cast_auth/client.crt")
        .env(
            "CAST_CLIENT_PRIVKEY",
            "/protected/cast_auth/client_priv_key.bin.enc",
        )
        .current_dir(HOME)
        .stdin(Stdio::null())
        .stdout(std::io::stderr());
    // The second one has to come last, because the kernel forgets it with a change of the user.
    // SAFETY: both make system calls and take no lock.
    unsafe { command.pre_exec(give_up_rights).pre_exec(end_with_parent) };
    command.spawn()
}

/// Keep the bridge and the player in the same version of Lumo. Only this
/// receiver sees the new library. The installed image stays read-only and
/// an older launcher still sees the original files after a rollback.
fn media_library() -> Result<bool> {
    const FROM: &str = "/system/bin/libcast_lumo.so";
    const TO: &str = "/cast/oem/libcast_lumo.so";
    let source = match fs::symlink_metadata(FROM) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        other => other?,
    };
    if !source.is_file()
        || source.uid() != 0
        || source.mode() & 0o022 != 0
        || !fs::symlink_metadata("/cast/oem")?.is_dir()
    {
        return Err(Error::from_raw_os_error(libc::EINVAL));
    }
    cover(TO, FROM)?;
    // The receiver looks into its own folder first. With Google's empty file there it
    // still starts, but pages hear of a screen of 0x0, see `av_settings`.
    if let Err(error) = cover("/cast/chrome/lib/libcast_avsettings_1.0.so", FROM) {
        eprintln!("lumo-cast: the receiver does not know the screen: {error}");
    }
    Ok(true)
}

/// Show another file in the place of this one, only to read.
fn cover(place: &str, with: &str) -> Result<()> {
    if !fs::symlink_metadata(place)?.is_file() {
        return Err(Error::from_raw_os_error(libc::EINVAL));
    }
    mount(with, place, "", libc::MS_BIND, "")?;
    let flags =
        libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
    mount("", place, "", flags, "")
}

/// Build what the receiver sees of the TV.
fn shut_in(
    folder: &Path,
    settings: &str,
    #[cfg(feature = "gpu-video")] graphics: &mut Option<(gpu::Service, gpu::Pipes)>,
) -> Result<bool> {
    if let Err(error) = certificate() {
        eprintln!("lumo-cast: no certificate, so phones will refuse the receiver: {error}");
    }
    let folder = folder
        .to_str()
        .ok_or(Error::from_raw_os_error(libc::EINVAL))?;
    match Path::new(folder).is_file() {
        true => image::open(Path::new(folder), "/cast", 0)?,
        false => mount(folder, "/cast", "", libc::MS_BIND, "")?,
    }
    let playback = cfg!(feature = "software-video") && folder == INSTALLED && media_library()?;

    // Start the compositor alongside the receiver, before the first
    // page or media request. No graphics prerequisite for the base.
    #[cfg(feature = "gpu-video")]
    if playback {
        *graphics = gpu::start();
    }

    // The numbers of the devices have to be read before the new /dev covers them.
    let numbers =
        DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|about| about.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    for (name, number) in DEVICES.iter().zip(numbers) {
        match number {
            Ok(number) => device(&format!("/dev/{name}"), number)?,
            Err(error) => eprintln!("lumo-cast: no /dev/{name}: {error}"),
        }
    }
    fs::create_dir("/dev/shm")?;
    mount(
        "tmpfs",
        "/dev/shm",
        "tmpfs",
        quiet | libc::MS_NODEV,
        "size=64m,mode=1777",
    )?;

    let own = quiet | libc::MS_NODEV;
    mount("tmpfs", "/tmp", "tmpfs", own, "size=16m,mode=1777")?;
    mount("tmpfs", "/data", "tmpfs", own, ROOM)?;
    for name in [HOME, "/data/chrome/widevine"] {
        DirBuilder::new().mode(0o700).create(name)?;
        chown(name, Some(USER), Some(USER))?;
    }
    // Both folders are new and only in memory, so this is all that the receiver knows.
    let file = Path::new(HOME).join(choices::FILE);
    fs::write(&file, settings)?;
    chown(&file, Some(USER), Some(USER))?;
    // Of the system it gets only the programs that the maker's library loads into the sealed part,
    // where the library looks for them, and the name servers. `/etc` leads to `/system/etc`.
    mount("tmpfs", "/system", "tmpfs", own, "size=64k,mode=755")?;
    fs::create_dir("/system/misc")?;
    symlink("/cast/xtask", "/system/misc/xtask")?;
    fs::create_dir("/system/etc")?;
    Ok(playback)
}

/// Show the TV's data for Cast. The partition belongs to this one TV and must never change.
///
/// It was in use when the TV was last switched off, so it has an open journal. An ordinary
/// read-only mount writes that into the partition first. So the kernel gets the order to refuse
/// every write to it, which holds until the next start, and the mount leaves the journal alone.
fn certificate() -> Result<()> {
    const PARTITION: &str = "/dev/block/platform/sigma-sdhci.0/by-name/protected";
    /// `BLKROSET` of linux/fs.h.
    const FORBID_WRITING: libc::c_int = 0x125d;
    let partition = File::open(PARTITION)?;
    let yes: libc::c_int = 1;
    // SAFETY: the kernel reads one number.
    check(unsafe { libc::ioctl(partition.as_raw_fd(), FORBID_WRITING as _, &raw const yes) })?;
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    mount(PARTITION, "/protected", "ext4", flags, "noload")
}

fn device(path: &str, number: u64) -> Result<()> {
    let name = CString::new(path)?;
    // SAFETY: the name ends with a 0.
    check(unsafe { libc::mknod(name.as_ptr(), libc::S_IFCHR | 0o600, number as _) })?;
    chown(path, Some(USER), Some(USER))
}

fn end_with_parent() -> Result<()> {
    // SAFETY: the call changes one number of this process.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) })
}

/// The last steps in the new process, before it becomes the receiver.
fn give_up_rights() -> Result<()> {
    fs::write("/proc/self/oom_score_adj", GO_FIRST)?;
    drop_rights()
}

/// The namespace parent needs the same account and restrictions as
/// its child, but the kernel should choose the receiver first on OOM.
fn drop_rights() -> Result<()> {
    // SAFETY: these calls only take rights away from this process.
    unsafe {
        check(libc::setgroups(0, null()))?;
        check(libc::setgid(USER))?;
        check(libc::setuid(USER))?;
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))
    }
}

fn mount(what: &str, at: &str, kind: &str, flags: libc::c_ulong, options: &str) -> Result<()> {
    let [source, target, kind, options] = [what, at, kind, options].map(CString::new);
    let (source, target, kind, options) = (source?, target?, kind?, options?);
    // SAFETY: all four texts end with a 0 and live until the call is over.
    let result = unsafe {
        libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            kind.as_ptr(),
            flags,
            options.as_ptr().cast(),
        )
    };
    check(result).map_err(|error| Error::new(error.kind(), format!("{what} at {at}: {error}")))
}

fn check(result: libc::c_int) -> Result<()> {
    if result < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod supervisor_tests {
    use super::*;

    #[test]
    fn a_list_of_connections_with_any_fault_is_refused() {
        assert_eq!(numbers("7 12 3 9").unwrap(), [7, 12, 3, 9]);
        for wrong in [
            "",
            "7 12 3",
            "7 12 3 9 10",
            "7 x 12 3 9",
            "7 12 3 x",
            "7 12  3 9",
            "7 12 3 -9",
            "7 12 2 9",
            "7 12 7 9",
            "7 12 3 3",
        ] {
            assert!(numbers(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_parent_outside_the_pid_namespace_can_disappear_during_the_user_change() -> Result<()> {
        let (watch, parent) = std::io::pipe()?;
        let watch = OwnedFd::from(watch);
        supervisor_present(&watch)?;
        drop(parent);
        assert!(supervisor_present(&watch).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod signer_tests {
    use super::*;

    #[test]
    fn a_new_signer_is_only_worth_a_start_if_the_last_one_has_worked() {
        let ended = |script: &str| {
            let mut child = Command::new("sh").args(["-c", script]).spawn().unwrap();
            child.wait().unwrap()
        };
        let (given_up, crashed) = (ended("exit 0"), ended("kill -SEGV $$"));
        assert!(crashed.signal().is_some());
        for status in [given_up, crashed] {
            assert!(needs_new_signer(status, STEADY, false));
            // Not in the middle of a movie, and not again and again.
            assert!(!needs_new_signer(status, STEADY, true));
            assert!(!needs_new_signer(status, Duration::from_secs(20), false));
        }
        // This TV has nothing to sign with.
        assert!(!needs_new_signer(ended("exit 1"), STEADY, false));
    }
}
