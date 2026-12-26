// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-start`: the program that a start of the TV asks, and the owner's tool for it.
//!
//! `choose` belongs to the line in the original's script (`hook`). `init` waits for it, so it
//! must never take long: the kernel ends it after `PATIENCE`, and then the original starts.
//! `login` runs as long as Lumo does. All other commands are for a login of the owner or for
//! programs of Lumo. Under the name `login::SHELL` this program is the shell of Lumo's own login.
use lumo_start::plan::{self, Plan, System};
use lumo_start::{FOLDER, SYSTEM, TREE, cover, hook, install, login, model, restart, versions};
use std::io::{Error, ErrorKind, Read, Result, Write, stdin};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const HELP: &str = "lumo-start [root=FOLDER] COMMAND

  status                 which system runs, and what the next starts do
  check                  whether this TV can have Lumo. Changes nothing
  next lumo              start Lumo from now on
  next original          start the TV's own system from now on
  next lumo original     start Lumo once, and then the TV's own system again
  next original lumo     start the TV's own system once, and then Lumo again
  restart                start the TV again now
  inside PROGRAM [ARGUMENT...]   run a program that sees the original at /system
  update                 read a version of Lumo from the standard input (lumo-system.tar).
                         The next start of Lumo takes it. If it fails three times in a row,
                         the version before it comes back
  install                let the TV ask this program at each start. It goes on with its
                         own system until `next` says something else. Only an M60-D1 can
                         have it
  allow                  read public SSH keys from the standard input, one in each line. Only
                         they can use Lumo's own login, beside the ones before
  remove                 take all that away again. Lumo's folder on the data partition stays
  choose                 for the start of the TV only
  login                  the same: Lumo's own login, port 2222, as long as Lumo runs

root= is for tests. It names a folder that stands for the whole TV.";

/// The seconds after which the kernel ends `choose`. The work takes a small part of one, and
/// the power controller waits about 40 for a first sign of life.
const PATIENCE: u32 = 10;
/// Where `remove` goes on while it deletes the installed program. This folder is in memory, and
/// only root can write there.
const COPY: &str = "/dev/lumo-start-remove";
/// Where a new key of the TV is until it is on the system partition.
const DRAFT_KEY: &str = "/dev/lumo-host-key";
/// More than anybody has keys for, in bytes.
const MOST_KEYS: u64 = 64 * 1024;

struct Places {
    system: PathBuf,
    /// The same as `init` sees it. In the owner's login it is another one while Lumo runs.
    seen: PathBuf,
    folder: PathBuf,
    copy: PathBuf,
    root: PathBuf,
}

fn main() -> ExitCode {
    let name = env::args_os().next().unwrap_or_default();
    // The first shell of a login has a dash before its name.
    let name = Path::new(&name).file_name().and_then(|name| name.to_str());
    if name.is_some_and(|name| name.trim_start_matches('-') == login::SHELL) {
        let words: Vec<_> = env::args_os().skip(1).collect();
        eprintln!("{}", login::shell(Path::new(SYSTEM), &words));
        return ExitCode::FAILURE;
    }
    let mut words: Vec<_> = env::args_os().skip(1).collect();
    let mut root = PathBuf::from("/");
    if let Some(other) = words
        .first()
        .and_then(|word| word.to_str()?.strip_prefix("root="))
    {
        root = other.into();
        words.remove(0);
    }
    let below = |path: &str| root.join(path.trim_start_matches('/'));
    let places = Places {
        system: below(SYSTEM),
        seen: match root.parent() {
            None => PathBuf::from("/proc/1/root").join(SYSTEM.trim_start_matches('/')),
            Some(_) => below(SYSTEM),
        },
        folder: below(FOLDER),
        copy: below(COPY),
        root: root.clone(),
    };
    let text: Vec<_> = words
        .iter()
        .map(|word| word.to_str().unwrap_or(""))
        .collect();
    let done = match text[..] {
        ["choose"] => {
            // SAFETY: Without a handler the signal ends this process, whatever it waits for.
            unsafe { libc::alarm(PATIENCE) };
            choose(&places).inspect_err(|error| note(&error.to_string()))
        }
        ["status"] => {
            status(&places);
            Ok(())
        }
        ["check"] => examine(&places).map(|()| println!("This TV can have Lumo")),
        ["restart"] if runs_lumo(&places) => restart::lumo(&below(restart::BASE)),
        ["restart"] => restart::original(&below(restart::TOOL)),
        ["next", next] => decide(&places, next, next),
        ["next", next, later] => decide(&places, next, later),
        ["inside", _, ..] => cover::lift(&places.system).and_then(|()| {
            // This only comes back with an error.
            Err(Command::new(&words[1]).args(&words[2..]).exec())
        }),
        ["update"] => model::check(&places.root)
            .and_then(|()| versions::offer(&places.folder, &mut stdin().lock())),
        ["install"] => fs::read("/proc/self/exe").and_then(|program| {
            model::check(&places.root)?;
            cover::lift(&places.system)?;
            install::install(&places.system, &program)
        }),
        ["allow"] => allow(&places, &below(DRAFT_KEY)).map(|keys| match keys {
            1 => println!("1 key can log in"),
            _ => println!("{keys} keys can log in"),
        }),
        ["login"] => login::serve(&places.system, &below(login::MENU), note)
            .inspect_err(|error| note(&error.to_string())),
        ["remove"] => cover::lift(&places.system).and_then(|()| {
            leave(&places)?;
            install::remove(&places.system)
        }),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lumo-start: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Everything that an installation needs, without changing anything.
fn examine(places: &Places) -> Result<()> {
    // SAFETY: The call takes nothing and always works.
    if unsafe { libc::geteuid() } != 0 {
        let text = "Only root can install Lumo";
        return Err(Error::new(ErrorKind::PermissionDenied, text));
    }
    model::check(&places.root)?;
    cover::lift(&places.system)?;
    install::check(&places.system)
}

/// Take the owner's keys for Lumo's own login. A version that waits for its start counts first.
fn allow(places: &Places, draft: &Path) -> Result<usize> {
    model::check(&places.root)?;
    let mut text = String::new();
    stdin().lock().take(MOST_KEYS).read_to_string(&mut text)?;
    cover::lift(&places.system)?;
    if !install::is_there(&places.system) {
        return Err(Error::other("Lumo is not installed"));
    }
    let version = versions::latest(&places.folder);
    login::allow(&places.system, &version, draft, &text)
}

fn runs_lumo(places: &Places) -> bool {
    cover::is_laid(&places.seen)
}

/// Choose the system for the start that happens now.
fn choose(places: &Places) -> Result<()> {
    let folder = &places.folder;
    let noted = plan::load(folder);
    // Another version has all its tries before it.
    let takes_new = versions::has_new(folder);
    let goes_back = noted.has_failed() && !takes_new && versions::has_former(folder);
    let tries = match noted.tries {
        _ if takes_new || goes_back => 0,
        tries => tries,
    };
    let (system, after) = Plan { tries, ..noted }.begin();
    if system == System::Lumo {
        model::check(&places.root)?;
    }
    if after != noted {
        // Without this Lumo must not begin: nobody would know later that it has failed.
        plan::save(folder, after)?;
    }
    if system == System::Original {
        if noted.has_failed() {
            note("Lumo has not worked, so the original starts");
        }
        return Ok(());
    }
    if goes_back {
        note("this version of Lumo has not worked, so the former one starts");
        versions::go_back(folder)?;
    } else {
        versions::settle(folder, noted.tries == 0)?;
    }
    cover::lay(&folder.join(TREE), &places.system)?;
    note(
        match after.tries {
            0 => "Lumo starts once".into(),
            tries => format!("Lumo starts, try {tries} of {}", plan::MOST),
        }
        .as_str(),
    );
    Ok(())
}

/// The installed program cannot go while it runs. So it goes on as a copy in memory, which
/// deletes its own file first.
fn leave(places: &Places) -> Result<()> {
    let own = Path::new("/proc/self/exe");
    if is_same(own, &places.copy) {
        return fs::remove_file(&places.copy);
    }
    // It can have several names, see `cover`.
    if !is_same(own, &places.system.join(hook::PROGRAM)) {
        return Ok(());
    }
    // One that was ended before it could delete its file.
    let _ = fs::remove_file(&places.copy);
    let mut copy = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&places.copy)?;
    copy.write_all(&fs::read(own)?)?;
    drop(copy);
    // This only comes back with an error.
    let error = Command::new(&places.copy)
        .args(env::args_os().skip(1))
        .exec();
    fs::remove_file(&places.copy)?;
    Err(error)
}

/// Whether both names lead to one file.
fn is_same(one: &Path, other: &Path) -> bool {
    let file = |path| {
        fs::metadata(path)
            .map(|about| (about.dev(), about.ino()))
            .ok()
    };
    file(one).is_some_and(|found| Some(found) == file(other))
}

fn status(places: &Places) {
    let Plan { next, later, tries } = plan::load(&places.folder);
    let (runs, system) = if runs_lumo(places) {
        (System::Lumo, places.seen.join(cover::ORIGINAL))
    } else {
        (System::Original, places.seen.clone())
    };
    let yes = |there| if there { "yes" } else { "no" };
    println!(
        "runs {}\nnext {}\nlater {}",
        runs.name(),
        next.name(),
        later.name()
    );
    println!("tries {tries} of {}", plan::MOST);
    println!("the TV asks {}", yes(install::is_there(&system)));
    let name = versions::name(&places.folder);
    println!("version {}", name.as_deref().unwrap_or("unknown"));
    let on = if login::is_on(&system) { "on" } else { "off" };
    println!("own login {on}");
    println!("keys for the own login {}", login::count(&system));
    let (new, former) = (versions::has_new, versions::has_former);
    println!("new version {}", yes(new(&places.folder)));
    println!("former version {}", yes(former(&places.folder)));
}

fn decide(places: &Places, next: &str, later: &str) -> Result<()> {
    let [Some(next), Some(later)] = [next, later].map(System::named) else {
        let text = format!(
            "choose from {} and {}",
            System::Lumo.name(),
            System::Original.name()
        );
        return Err(Error::new(ErrorKind::InvalidInput, text));
    };
    plan::save(&places.folder, Plan::new(next, later))
}

/// A line in the kernel's log, where `init` and Lumo's other programs also write.
fn note(text: &str) {
    let log = fs::OpenOptions::new().write(true).open("/dev/kmsg");
    if let Ok(mut log) = log {
        let _ = log.write_all(format!("<6>lumo: start: {text}\n").as_bytes());
    }
}
