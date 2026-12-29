// SPDX-License-Identifier: GPL-2.0-or-later
//! `seal LIBRARY PROGRAM [ROOT]`: ask the sealed part of the chip what it can do for protected movies.
//!
//! A lab tool for the TV and for the emulator. It is never part of a release. It starts the process
//! `lumo-cast-seal` from Lumo's Cast library LIBRARY, but without the receiver and without a movie. So it
//! shows whether the chip takes Widevine's signed PROGRAM and this TV's box of keys before anything else
//! depends on that. The maker's libraries and the keys come out of the space of the running `lumo-cast`, or
//! from below ROOT, and the table of licences goes to a folder in `/tmp` that is deleted at the end.
//!
//! The questions are the ones that Widevine's interface has about the chip itself. Each line has the
//! result, the numbers of the answer and the time. A line never has a key, a name or anything else that
//! belongs to this one TV: of these there is only the length. After that come the windows of registers that
//! the maker's library has opened, and the end.
//!
//! Only one process at a time can use this program of the chip. So nobody may cast a protected movie now.
use lumo_line::cast::seal::Opener;
use std::fs;
use std::io::{Error, Result};
use std::os::fd::{AsFd, AsRawFd};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

/// An address that is 0, in the form of `licence::form`.
const NOTHING: u32 = u32::MAX;
/// What it is, the number of the function and the words behind it.
const QUESTIONS: [(&str, u32, &[u32]); 9] = [
    ("the program and the keys are accepted", 1, &[]),
    ("version of the interface", 22, &[]),
    ("level of security", 23, &[]),
    ("copy protection of the screen now and at most", 44, &[0, 0]),
    ("sessions now", 37, &[0]),
    ("sessions at most", 38, &[0]),
    ("counts licences in a table", 29, &[]),
    ("has a counter of its own against old tables", 39, &[]),
    // It has no room for the answer, so there is only the length.
    ("length of the name for Google", 4, &[NOTHING, 0]),
];
const END: (&str, u32, &[u32]) = ("the end", 2, &[]);
const KEYS: &str = "protected/widevine/kbox.bin.enc";

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let ([library, program], root) = match &words[..] {
        [library, program] => ([library, program], None),
        [library, program, root] => ([library, program], Some(PathBuf::from(root))),
        _ => {
            eprintln!("seal LIBRARY PROGRAM [ROOT]");
            return ExitCode::from(2);
        }
    };
    match run(library, program, root) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("seal: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The root folder of the process that sees the receiver's files and the TV's keys.
fn receiver() -> Result<PathBuf> {
    let mut roots = fs::read_dir("/proc")?
        .flatten()
        .map(|entry| entry.path().join("root"));
    let has_keys = |root: &PathBuf| root.join(KEYS).is_file() && root.join("cast/oem").is_dir();
    (roots.find(has_keys)).ok_or(Error::other("no receiver is running, or it has no keys"))
}

fn run(library: &str, program: &str, root: Option<PathBuf>) -> Result<()> {
    let root = root.map_or_else(receiver, Ok)?;
    let table = PathBuf::from(format!("/tmp/seal.{}", std::process::id()));
    fs::create_dir(&table)?;
    let result = ask(library, program, &root, &table);
    fs::remove_dir_all(&table)?;
    result
}

fn ask(library: &str, program: &str, root: &Path, table: &Path) -> Result<()> {
    let makers = root.join("cast/oem");
    // A receiver that can play protected movies has the maker's library here, and Lumo's in its old place.
    let moved = root.join("cast/chip/liboemcrypto_libtee.so");
    let theirs = if moved.is_file() {
        moved
    } else {
        makers.join("liboemcrypto_libtee.so")
    };
    // This side of the two connections works like the receiver's and the base's.
    let (receiver, its_end) = Opener::pair()?;
    let (_base, bases_end) = Opener::pair()?;
    let mut child = Command::new("/lib/ld-linux-armhf.so.3")
        .args([library, "seal"])
        .arg(theirs)
        .env_clear()
        .env("LD_LIBRARY_PATH", format!("{}:/lib", makers.display()))
        .env("WV_XTASK_FILE", program)
        .env("WV_KBOX_PATH", root.join("protected/widevine"))
        .env("WV_UT_PATH", format!("{}/", table.display()))
        .stdin(Stdio::from(its_end))
        .stdout(Stdio::from(bases_end))
        .spawn()?;
    let (mut end, mut is_running) = (Ok(0), false);
    for question in QUESTIONS {
        end = exchange(&receiver, question);
        // Without the first one the others have no answer.
        is_running |= question.1 == 1 && matches!(end, Ok(0));
        if end.is_err() || !is_running {
            break;
        }
    }
    windows(child.id())?;
    if end.is_ok() && is_running {
        exchange(&receiver, END)?;
    }
    drop(receiver);
    let late = Instant::now() + Duration::from_secs(5);
    while child.try_wait()?.is_none() {
        if Instant::now() >= late {
            println!("the process does not end");
            child.kill()?;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("{}", child.wait()?);
    end.map(drop)
}

/// Print the answer to one question. Returns its result.
fn exchange(to: &Opener, (what, number, words): (&str, u32, &[u32])) -> Result<u32> {
    let mut question = number.to_le_bytes().to_vec();
    question.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    let mut room = [0u8; 256];
    let begin = Instant::now();
    // SAFETY: the kernel reads and writes only within these lengths.
    let got = unsafe {
        let file = to.as_fd().as_raw_fd();
        libc::send(
            file,
            question.as_ptr().cast(),
            question.len(),
            libc::MSG_NOSIGNAL,
        );
        libc::recv(file, room.as_mut_ptr().cast(), room.len(), 0)
    };
    let time = begin.elapsed();
    let length = usize::try_from(got).map_err(|_| Error::last_os_error())?;
    let Some((result, rest)) = room[..length].split_first_chunk() else {
        return Err(Error::other(format!("{what}: the process is gone")));
    };
    let result = u32::from_le_bytes(*result);
    let answer = match number {
        // The only one that answers with letters.
        23 => String::from_utf8_lossy(rest).into_owned(),
        _ => format!(
            "{:?}",
            rest.as_chunks()
                .0
                .iter()
                .map(|word| u32::from_le_bytes(*word))
                .collect::<Vec<_>>()
        ),
    };
    println!(
        "{what}: {result} {answer} in {:.1} ms",
        time.as_secs_f64() * 1000.0
    );
    Ok(result)
}

/// Which parts of the chip the process has in its memory. The third word of such a line is the place.
fn windows(process: u32) -> Result<()> {
    let maps = fs::read_to_string(format!("/proc/{process}/maps"))?;
    let is_chip = |line: &&str| line.ends_with("/dev/hidtvreg") || line.ends_with("/dev/armorgate");
    for line in maps.lines().filter(is_chip) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [range, rights, place, _, _, device] = words[..] else {
            continue;
        };
        let ends: Vec<u64> = range
            .split('-')
            .flat_map(|end| u64::from_str_radix(end, 16))
            .collect();
        let length = ends
            .last()
            .zip(ends.first())
            .map_or(0, |(end, begin)| end - begin);
        println!("window {device} {place} {length:#x} {rights}");
    }
    Ok(())
}
