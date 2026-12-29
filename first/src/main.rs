// SPDX-License-Identifier: GPL-2.0-or-later
//! The first program of the TV on a system partition that belongs to Lumo.
//!
//! The locked `init` runs it as `/system/bin/partition_mount.sh` before everything else and waits
//! until it ends. It lays the one release of Lumo over `/system` (`lumo_start::cover`), so that
//! `init` finds only Lumo's programs from then on. That needs no other program, no data
//! partition and no network.
//!
//! **Restore mode** begins instead if somebody holds a Volume button on the back of the TV at
//! this moment, or if there is no whole release. The light on the front blinks. Then this
//! program waits for a USB drive with a `package` that the owner has signed, puts the release
//! from it into the place of the present one, and starts the TV again. It never runs anything
//! from the drive. Without a drive it goes on with the present release after `LONGEST`, so
//! a stuck button cannot keep the TV from starting.
//!
//! The power controller restarts a TV that gives no sign of life. In restore mode that is the
//! matter of this program. It shares no code with `lumo-base`, because it has to work when that
//! one does not. Whatever hangs here ends with a new start of the TV.
//!
//! It never replaces itself. A TV without this one file does not start any more.
use lumo_first::controller::{Controller, Light};
use lumo_first::{drive, package};
use lumo_start::{SYSTEM, cover, model, releases};
use std::fs;
use std::io::{Result, Write};
use std::path::Path;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// A held button is reported about every 0.17 seconds, so one report fits into this in any case.
const LISTEN: Duration = Duration::from_millis(250);
/// How long restore mode waits for a drive if there is a release to go on with.
const LONGEST: Duration = Duration::from_secs(300);
/// Where the kernel writes the memory of a program that has crashed. Nowhere if this is empty.
const CRASHES: &str = "/proc/sys/kernel/core_pattern";
/// How long the driver of the controller may take until this goes on without it.
const ANSWER: Duration = Duration::from_secs(1);
/// Less than `WORKING`, or the controller would act before.
const LONGEST_HOLD: Duration = Duration::from_secs(60);
/// The time between two looks at the sockets. The light changes as often.
const LOOK: Duration = Duration::from_millis(500);
/// In seconds, for the power controller: while waiting, and for reading and writing a release.
/// A slow drive needs 15 seconds for the largest package.
const WAITING: u8 = 30;
const WORKING: u8 = 180;

fn main() -> ExitCode {
    let system = Path::new(SYSTEM);
    match std::env::args().nth(1).as_deref() {
        None if cover::is_laid(system) => eprintln!("Lumo runs already"),
        None => return begin(system),
        // An offline drive builder can identify this inventory
        // contract without starting the program or touching a TV.
        Some("reader") => {
            println!("Lumo restore inventory 1");
            return ExitCode::SUCCESS;
        }
        Some("check") => match package::key() {
            Ok(key) => {
                println!("key {}", key.map(|byte| format!("{byte:02x}")).concat());
                return ExitCode::SUCCESS;
            }
            Err(error) => eprintln!("{error}"),
        },
        Some(_) => eprintln!("only `init` starts this. `check` names the owner's key"),
    }
    ExitCode::FAILURE
}

fn begin(system: &Path) -> ExitCode {
    // Without this a program that crashes would leave a copy of its memory in the memory of the TV.
    let _ = fs::write(CRASHES, "\n");
    let mut release = releases::begin(system);
    if release.is_ok() && is_volume_held() {
        restore(system, true);
        release = releases::begin(system);
    }
    while let Err(error) = release.and_then(|release| cover::lay(&release, system)) {
        note(&format!("no release can start: {error}"));
        restore(system, false);
        release = releases::begin(system);
    }
    ExitCode::SUCCESS
}

/// Whether somebody wants restore mode. Another process asks the controller, so the TV starts even
/// if its driver does not answer.
fn is_volume_held() -> bool {
    // SAFETY: This process has a single thread, so the new one can do everything that this one can.
    let child = unsafe { libc::fork() };
    if child == 0 {
        let held = Controller::open().map(|controller| controller.hears_volume(LISTEN));
        // SAFETY: Nothing of this process has to be put in order.
        unsafe { libc::_exit(matches!(held, Ok(true)).into()) };
    }
    let begin = Instant::now();
    while child > 0 && begin.elapsed() < ANSWER {
        let mut status = 0;
        // SAFETY: The kernel writes one number, and `status` lives longer than the call.
        if unsafe { libc::waitpid(child, &mut status, libc::WNOHANG) } != 0 {
            return libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 1;
        }
        sleep(Duration::from_millis(10));
    }
    // It ends by itself when the driver answers. A signal could not reach it there.
    note("the power controller does not answer");
    false
}

/// Wait for a drive with a good package, and start the TV again with the release from it. This only
/// comes back if the TV shall go on without that: no drive came, or the button is stuck, which would
/// lead here at each start.
fn restore(system: &Path, can_go_on: bool) {
    note("restore mode: waiting for a USB drive");
    let controller = Controller::open().inspect_err(|error| note(&error.to_string()));
    let controller = controller.as_ref().ok();
    let tell = |light, seconds| {
        if let Some(controller) = controller {
            let _ = controller.sign_of_life(seconds);
            let _ = controller.light(light);
        }
    };
    let (begin, mut refused, mut turn) = (Instant::now(), None, 0_u32);
    while !can_go_on || begin.elapsed() < LONGEST {
        turn += 1;
        // A refused drive gets three short flashes and a pause, instead of the even blinking.
        let on = match refused {
            None => turn % 2 == 0,
            Some(_) => turn % 8 < 6 && turn % 2 == 0,
        };
        tell(if on { Light::On } else { Light::Off }, WAITING);
        let found = drive::find();
        if found.is_none() {
            refused = None;
        }
        if let Some(drive) = found.filter(|drive| refused.as_ref() != Some(drive)) {
            tell(Light::On, WORKING);
            match take(system, &drive) {
                Ok(name) => {
                    note(&format!("{name} is restored, the TV starts again"));
                    // Somebody who still holds the button would get here again. The light stays on.
                    let begin = Instant::now();
                    while controller.is_some_and(|controller| controller.hears_volume(LISTEN)) {
                        if begin.elapsed() > LONGEST_HOLD {
                            return note("the button is stuck, so Lumo starts now");
                        }
                    }
                    start_again(controller);
                }
                Err(error) => note(&format!("restore mode: {error}")),
            }
            refused = Some(drive);
        }
        sleep(LOOK);
    }
    note("restore mode: no drive came, so Lumo starts as it is");
}

/// Put the release of a drive into its place. The answer is its name.
fn take(system: &Path, drive: &drive::Drive) -> Result<String> {
    model::check(Path::new("/"))?;
    let file = drive.read(package::FILE, package::LARGEST)?;
    let archive = package::open(&file, &package::key()?)?;
    let release = releases::replace(system, archive)?;
    Ok(releases::version(&release).unwrap_or_default())
}

/// This never ends by itself. The controller takes the power from this program.
fn start_again(controller: Option<&Controller>) -> ! {
    loop {
        if let Some(controller) = controller {
            let _ = controller.restart();
        }
        sleep(Duration::from_secs(5));
    }
}

/// A line in the kernel's log. All of them are about something unusual, so they are warnings, which
/// the kernel also shows on the TV's serial port.
fn note(text: &str) {
    if let Ok(mut log) = fs::OpenOptions::new().write(true).open("/dev/kmsg") {
        let _ = log.write_all(format!("<4>lumo: first: {text}\n").as_bytes());
    }
}
