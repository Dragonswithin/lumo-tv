// SPDX-License-Identifier: GPL-2.0-or-later
//! `libplayready_lumo.so playready check|serve LIBRARY`: the process `lumo-playready`, the only one with the
//! maker's PlayReady library, the chip's devices and this TV's PlayReady files.
//!
//! `streaming/src/prseal.rs` starts it with a view of its own and a user of its own, without a
//! network. It moves the standard files out of the library's reach, because the library prints what
//! it does, loads the library, has the kernel refuse all that it does not need, and starts PlayReady
//! and ends it again. It writes only the names of the steps, their answers and the names of files that
//! the library asked for, in a check also the paths that it opened, see `opened`. A check also takes
//! the licence calls as far as they go without an account, see `check`.
//!
//! This is no program of its own. The maker's library needs the TV's C library, as this one does, and
//! the loader of the TV starts a library as well as a program if it has a first step, see `start`.
// This process takes its own lists, so the short ways in are not used.
#[cfg_attr(target_arch = "arm", allow(dead_code))]
#[path = "../../cast/src/sealed/filter.rs"]
mod filter;

use crate::check;
use crate::credential::{self, Folders};
use crate::licence::Licences;
use crate::maker::Maker;
use crate::opened;
use crate::serve::serve;
use std::ffi::{CStr, c_char, c_int};
use std::fmt::Arguments;
use std::fs::File;
use std::io::{Error, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};

/// Where `serve` finds its two sockets when it starts, as `streaming/src/prseal.rs` puts them there.
const BASE: i32 = 0;
const PROGRAM: i32 = 2;

/// The word that asks for this, and the name of the process.
const WORD: &CStr = c"playready";
const NAME: &CStr = c"lumo-playready";
/// The TV's log is small.
const LINES: u32 = 100;
/// The library's folder, with the store that it makes and a link to `keyfile.dat`.
const DRM: &str = "/data/drm/";
/// This TV's own files, only to read, see `streaming/src/prseal.rs`.
const IDENTITY: &str = "/data/identity";

/// Where this program's own words go.
static LOG: AtomicI32 = AtomicI32::new(2);

pub(crate) fn say(text: Arguments) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.fetch_add(1, Relaxed) >= LINES {
        return;
    }
    // Without any memory from the heap, because `filter` can call this at any time.
    let mut line = [0; 160];
    let mut rest = &mut line[..];
    let _ = writeln!(rest, "lumo-playready: {text}");
    let length = 160 - rest.len();
    // SAFETY: the kernel only reads so many bytes.
    unsafe { libc::write(LOG.load(Relaxed), line.as_ptr().cast(), length) };
}

// The first step if the loader starts this library. The kernel leaves the number of arguments and then
// the arguments on the stack. The loader has already taken its own ones away.
#[cfg(target_arch = "arm")]
std::arch::global_asm!(
    ".globl lumo_playready_start",
    ".type lumo_playready_start, %function",
    ".arm",
    "lumo_playready_start:",
    "mov fp, #0",
    "mov lr, #0",
    "ldr r1, [sp], #4",
    "mov r2, sp",
    "push {{r2}}",
    "push {{r0}}",
    "mov r3, #0",
    "push {{r3}}",
    "ldr r0, 2f",
    "1: add r0, pc, r0",
    "bl __libc_start_main",
    "udf #0",
    "2: .word {main} - (1b + 8)",
    main = sym start,
);

#[cfg_attr(not(target_arch = "arm"), expect(dead_code))]
unsafe extern "C" fn start(count: c_int, words: *const *const c_char) -> c_int {
    // SAFETY: the C library passes `count` texts.
    let word = |i| (count == 4).then(|| unsafe { CStr::from_ptr(*words.add(i)) });
    let library = word(3).filter(|_| word(1) == Some(WORD));
    let is_check = word(2) == Some(c"check");
    let Some(library) = library.filter(|_| is_check || word(2) == Some(c"serve")) else {
        say(format_args!(
            "this is a library, and `lumo-streaming` starts it"
        ));
        return 2;
    };
    match run(library, is_check) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            say(format_args!("{error}"));
            1
        }
    }
}

/// Start PlayReady, answer the two sockets unless this is only a check, and end it.
fn run(library: &CStr, is_check: bool) -> Result<bool> {
    // The second one keeps other programs of the same user away from the registers in here. With the
    // last one this ends even while the chip is at work.
    // SAFETY: the name ends with a 0, and the calls only change this process.
    unsafe {
        libc::prctl(libc::PR_SET_NAME, NAME.as_ptr(), 0, 0, 0);
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
    }
    // Before `quiet` takes their places away.
    let sockets = match is_check {
        true => None,
        false => Some([above(BASE)?, above(PROGRAM)?]),
    };
    quiet()?;
    credential::set(Folders {
        own: DRM.into(),
        tv: IDENTITY.into(),
    });
    let maker = Maker::open(library)?;
    let calls = maker.calls()?;
    let reader = match is_check {
        true => None,
        false => Some(maker.reader()?),
    };
    if is_check {
        opened::on();
    }
    // A check says whether the library wrote to its key file, which decides whether it has to be kept.
    let keys = is_check.then(key_file);
    // From here on the library works with what comes from outside.
    filter::begin_with(&[], &MORE_CALLS)?;
    // SAFETY: the functions are the maker's.
    let good = unsafe {
        let mut told = |step: &str, result: i32| {
            say(format_args!("{step}: {:#010x}", result as u32));
        };
        maker.run(DRM, credential::get_or_set, &mut told, &mut |state| {
            let log = |line: &str| say(format_args!("{line}"));
            let mut licences = Licences::new(&calls, state, &log);
            let (Some(reader), Some([base, program])) = (&reader, &sockets) else {
                check::run(&mut licences, &log);
                return;
            };
            if let Err(error) = serve(base.as_fd(), program.as_fd(), reader, &mut licences) {
                say(format_args!("{error}"));
            }
        })
    };
    if let Some(before) = keys {
        say(format_args!(
            "keyfile.dat changed: {}",
            key_file() != before
        ));
    }
    Ok(good)
}

/// The bytes of the library's key file, for comparison only.
fn key_file() -> Option<Vec<u8>> {
    let mut all = Vec::new();
    let file = File::open(format!("{DRM}keyfile.dat")).ok()?;
    file.take(1 << 20).read_to_end(&mut all).ok()?;
    Some(all)
}

/// The calls that keeping a store takes besides those of `filter`.
#[cfg(target_arch = "arm")]
const MORE_CALLS: [libc::c_long; 7] = [
    libc::SYS_fsync,
    libc::SYS_fdatasync,
    libc::SYS_ftruncate64,
    libc::SYS_rename,
    libc::SYS_mkdir,
    libc::SYS_flock,
    libc::SYS_poll,
];
#[cfg(not(target_arch = "arm"))]
const MORE_CALLS: [libc::c_long; 0] = [];

/// Another number for one of the standard files, behind them.
fn above(number: i32) -> Result<OwnedFd> {
    // SAFETY: the call makes a new number, which nobody else has.
    unsafe {
        let new = libc::fcntl(number, libc::F_DUPFD_CLOEXEC, 3);
        if new < 0 {
            return Err(Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(new))
    }
}

/// Keep the standard output of the start for this program's words, and leave the library nothing to
/// print to.
fn quiet() -> Result<()> {
    let nothing = File::options().read(true).write(true).open("/dev/null")?;
    // SAFETY: nothing else in this process uses these numbers yet.
    unsafe {
        let log = libc::fcntl(1, libc::F_DUPFD_CLOEXEC, 3);
        if log < 0 || (0..3).any(|number| libc::dup2(nothing.as_raw_fd(), number) < 0) {
            return Err(Error::last_os_error());
        }
        LOG.store(log, Relaxed);
    }
    Ok(())
}
