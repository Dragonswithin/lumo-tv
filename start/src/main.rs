// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-start`: the program that a start of the TV asks, and the owner's tool for it.
//!
//! `choose` belongs to the line in the original's script (`hook`). `init` waits for it, so it
//! must never take long: the kernel ends it after `PATIENCE`, and then the original starts.
//! `login` runs as long as Lumo does. All other commands are for a login of the owner or for
//! programs of Lumo. Under the name `login::SHELL` this program is the shell of Lumo's own login.
use lumo_start::plan::{self, Plan, System};
use lumo_start::{
    FOLDER, SYSTEM, TREE, clean, cover, distribution, extra, hook, install, login, model, parts,
    releases, restart, update, versions,
};
use std::io::{Error, ErrorKind, Read, Result, Write, stdin};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const HELP: &str = "lumo-start [root=FOLDER] COMMAND

  status                 which system runs, and what the next starts do
  check                  whether this TV can have Lumo. Changes nothing
  next lumo              start Lumo from now on (development versions)
  approve-signed TRIAL   keep a running signed trial after checking both logins
  next original          start the TV's own system from now on
  next lumo original     start Lumo once, and then the TV's own system again
  next original lumo     start the TV's own system once, and then Lumo again
  restart                start the TV again now
  inside PROGRAM [ARGUMENT...]   run a program that sees the original at /system
  inspect-signed FILE    verify a public first installation without writing
  stage-signed FILE      verify and stage it on the original TV. No restart
                         FILE is a mounted file or - for the SSH stream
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

  Lumo as the only system (docs/alone.md):
  can-update             ask Base whether a release can start now
  trial-check            read a running trial's power state after proof
  deploy awake|standby   read a release and restart only in the checked state
  release                read a release from the standard input. If Lumo is the only system, the
                         next start has it a single time, and `settle` keeps it
  settle                 keep the release that runs, and delete all others. A new one has to
                         work for a minute first
  settle remove-player   also remove the old Player and all its saved sign-ins
  hostkey                read the key of an SSH server on this TV (Dropbear) from the standard
                         input. Lumo's own login then has the same one, so no computer asks again
  first                  read the first program of the TV (lumo-first with the owner's key) from
                         the standard input. The next start needs nothing of the original
  first back             put the original's first program back. Only before `clean now`
  clean                  name everything that is not part of Lumo. Changes nothing
  clean now              delete it. There is no way back to the original from here

  Programs of others, which are not part of Lumo:
  extra cast             read Google's Cast receiver from the standard input, as one squashfs
                         image. Lumo offers it as an input after its next start
  extra cast remove      take it away again, also after the next start
  parts FILE             put the TV's own browser, YouTube and Netflix back where the original had them, from a file
                         that was made of your own saved copy. It writes only what is missing

  login                  the same: Lumo's own login, as long as Lumo runs. Port 2222, or 22 if
                         Lumo is the only system

root= is for tests. It names a folder that stands for the whole TV.";

/// The seconds after which the kernel ends `choose`. The work takes a small part of one, and
/// the power controller waits about 40 for a first sign of life.
const PATIENCE: u32 = 10;
/// Where `remove` goes on while it deletes the installed program. This folder is in memory, and
/// only root can write there.
const COPY: &str = "/dev/lumo-start-remove";
/// Where a new key of the TV is until it is on the system partition.
const DRAFT_KEY: &str = "/dev/lumo-host-key";
/// Where `clean` looks at a partition that Lumo never uses.
const PLACE: &str = "/dev/lumo-part";
const PARTITIONS: &str = "/dev/block/platform/sigma-sdhci.0/by-name";
const UNUSED: [&str; 2] = ["cast", "cache"];
const DATA: &str = "/data";
/// A release has about 5 MB, and the image of the Cast receiver about 51.
const LARGEST: u64 = 64 << 20;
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
        ["can-update"] => can_update(&places),
        ["trial-check"] => trial_check(&places),
        ["deploy", mode @ ("awake" | "standby")] => deploy(&places, mode),
        ["release"] => release(&places),
        ["settle"] => settled(&places, false, None),
        ["settle", "remove-player"] => settled(&places, true, None),
        ["settle", "after-trial", receipt] => settled(&places, false, Some(receipt)),
        ["hostkey"] => read(MOST_KEYS).and_then(|key| {
            cover::lift(&places.system)?;
            login::take_host_key(&places.system, &key)
        }),
        ["first"] => read(LARGEST).and_then(|program| {
            model::check(&places.root)?;
            cover::lift(&places.system)?;
            // The owner's own server does not start any more after this.
            if !login::is_on(&places.system) || login::count(&places.system) == 0 {
                return Err(Error::other("Lumo's own login is off or has no key"));
            }
            clean::put_first(&places.system, &program)
        }),
        ["first", "back"] => {
            cover::lift(&places.system).and_then(|()| clean::take_first_back(&places.system))
        }
        ["extra", name] => read(LARGEST).and_then(|image| {
            model::check(&places.root)?;
            extra::put(&below(extra::FOLDER), name, &image)
        }),
        ["extra", name, "remove"] => extra::remove(&below(extra::FOLDER), name),
        ["parts", _] => bring_back(&places, Path::new(&words[1])),
        ["clean"] => clean_up(&places, false),
        ["clean", "now"] => clean_up(&places, true),
        ["inspect-signed", _] => signed(&places, Path::new(&words[1]), false),
        [
            "next" | "update" | "install" | "remove" | "inside" | "stage-signed" | "approve-signed",
            ..,
        ] if releases::is_alone(&places.seen) => {
            Err(Error::other("Lumo is the only system of this TV"))
        }
        ["stage-signed", _] => signed(&places, Path::new(&words[1]), true),
        ["approve-signed", trial] => approve(&places, trial),
        ["next", next] => decide(&places, next, next),
        ["next", next, later] => decide(&places, next, later),
        ["inside", _, ..] => cover::lift(&places.system).and_then(|()| {
            // This only comes back with an error.
            Err(Command::new(&words[1]).args(&words[2..]).exec())
        }),
        ["update"] if distribution::requires_signature() => Err(Error::other(
            "this starter requires a signed first installation",
        )),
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
        ["login"] => login::serve(
            &places.system,
            [&below(login::MENU), &below(update::MENU)],
            note,
        )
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
fn signed(places: &Places, path: &Path, stage: bool) -> Result<()> {
    if stage {
        if runs_lumo(places) {
            return Err(Error::other(
                "a first installation needs the original system",
            ));
        }
        examine(places)?;
        install::first_check(&places.system, &fs::read("/proc/self/exe")?)?;
    }
    let package = distribution::Package::open(path)?;
    let release = package.verify()?;
    if stage {
        // Resume after a dropped connection to an identical first trial
        // only. No stage can replace an installed version or an armed plan.
        if install::is_there(&places.system) && !versions::has_new(&places.folder) {
            return Err(Error::other("this starter is already installed"));
        }
        versions::first(&places.folder, &release)?;
    }
    println!("version {}", release.version);
    Ok(())
}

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

/// The standard input, as far as it is not too large.
fn read(largest: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    stdin().lock().take(largest + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > largest {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "input exceeds its size limit",
        ));
    }
    Ok(bytes)
}

/// Match the running system before choosing how to stage an archive.
/// Only the unmodified partition and a known reversible installation
/// allow first installation. An unknown live tree must never turn a
/// normal trial into a replacement.
fn running_release(system: &Path, seen: &Path, reversible: &Path) -> Result<Option<PathBuf>> {
    if is_same(system, seen) || is_same(reversible, seen) {
        return Ok(None);
    }
    releases::running(system, seen).map(Some)
}

fn can_update(places: &Places) -> Result<()> {
    let original = places.seen.join(cover::ORIGINAL);
    let running = releases::running(&original, &places.seen)?;
    releases::can_update(&original, &running)?;
    let mode = restart::before_update(&places.root.join(restart::BASE.trim_start_matches('/')))?;
    println!("{mode}");
    Ok(())
}

fn deploy(places: &Places, mode: &str) -> Result<()> {
    model::check(&places.root)?;
    let archive = read(LARGEST)?;
    cover::lift(&places.system)?;
    let running = releases::running(&places.system, &places.seen)?;
    let base = places.root.join(restart::BASE.trim_start_matches('/'));
    releases::deploy(&places.system, &archive, &running, &base, mode)
}

fn release(places: &Places) -> Result<()> {
    model::check(&places.root)?;
    let archive = read(LARGEST)?;
    cover::lift(&places.system)?;
    let system = &places.system;
    let release = match running_release(system, &places.seen, &places.folder.join(TREE))? {
        Some(running) => releases::offer(system, &archive, &running)?,
        None => releases::replace(system, &archive)?,
    };
    let version = releases::version(&release);
    println!("version {}", version.as_deref().unwrap_or("unknown"));
    Ok(())
}

fn trial_check(places: &Places) -> Result<()> {
    let original = places.seen.join(cover::ORIGINAL);
    let running = releases::running(&original, &places.seen)?;
    if releases::is_kept(&original, &running) || releases::has_next(&original) {
        return Err(Error::other("expected a running trial"));
    }
    proof(places)?;
    let mode = restart::before_update(&places.root.join(restart::BASE.trim_start_matches('/')))?;
    println!("{mode}");
    Ok(())
}

/// A new release has to show first that it works. Its login says nothing about that, because it
/// does not need `lumo-base`.
fn proof(places: &Places) -> Result<()> {
    let uptime = fs::read_to_string(places.root.join("proc/uptime"))?;
    let seconds = uptime.split('.').next().and_then(|text| text.parse().ok());
    if seconds.is_none_or(|seconds: u64| seconds < update::PROOF) {
        let text = format!(
            "a new release has to run for {} seconds first",
            update::PROOF
        );
        return Err(Error::new(ErrorKind::WouldBlock, text));
    }
    restart::is_alive(&places.root.join(restart::BASE.trim_start_matches('/')))
}

fn settled(places: &Places, remove_player: bool, receipt: Option<&str>) -> Result<()> {
    cover::lift(&places.system)?;
    let running = releases::running(&places.system, &places.seen)?;
    let check = || {
        proof(places)?;
        if restart::before_update(&places.root.join(restart::BASE.trim_start_matches('/')))?
            != restart::AWAKE
        {
            return Err(Error::other("first switch on to check this release"));
        }
        Ok(())
    };
    if let Some(ticket) = receipt {
        return releases::guarded_settle(&places.system, &running, None, || {
            if !releases::unattended_trial(&places.system, &running)? {
                return Err(Error::other("the automatic trial has ended"));
            }
            check()?;
            update::automatic::verify(&places.root, &running, ticket)
        });
    }
    if !releases::is_kept(&places.system, &running) {
        check()?;
    }
    let data = places.root.join("data");
    releases::settle_update(
        &places.system,
        &running,
        remove_player.then_some(data.as_path()),
    )
}

/// Put back files of the original that are missing, see `parts`.
fn bring_back(places: &Places, file: &Path) -> Result<()> {
    model::check(&places.root)?;
    cover::lift(&places.system)?;
    let data = places.root.join(DATA.trim_start_matches('/'));
    let to = parts::Places {
        system: &places.system,
        data: &data,
    };
    let plan = parts::plan(file, &to, parts::files())?;
    plan.found.iter().for_each(|line| println!("{line}"));
    plan.check_space(&to, parts::free)?;
    let apply = || plan.apply(file, &to, parts::LINKS, |line| println!("{line}"));
    if plan.changes_system(&to, parts::LINKS) {
        install::writable(&places.system, apply)
    } else {
        apply()
    }
}

/// Name or delete what is not part of Lumo, on all partitions that this TV has for its system.
fn clean_up(places: &Places, is_real: bool) -> Result<()> {
    model::check(&places.root)?;
    cover::lift(&places.system)?;
    let running = releases::running(&places.system, &places.seen)?;
    let look = |part: &clean::Part, name: &str| {
        for path in part.kept() {
            println!("{name}: keeps {}", path.display());
        }
        for path in part.list()? {
            println!("{name}: {}", path.display());
        }
        if is_real { part.clean() } else { Ok(()) }
    };
    // An error here comes before anything has gone.
    let system = clean::system(&places.system, &running)?;
    let data = clean::data(Path::new(DATA), &running)?;
    // The unused partitions come first, and the one that the TV starts from last.
    let place = Path::new(PLACE);
    for name in UNUSED {
        let device = Path::new(PARTITIONS).join(name);
        cover::with(&device, place, is_real, || look(&clean::empty(place), name))?;
    }
    look(&data, "data")?;
    if !is_real {
        return look(&system, "system");
    }
    install::writable(&places.system, || look(&system, "system"))
}

/// Take the owner's keys for Lumo's own login. A version that waits for its start counts first.
fn allow(places: &Places, draft: &Path) -> Result<usize> {
    model::check(&places.root)?;
    let mut text = String::new();
    stdin()
        .lock()
        .take(MOST_KEYS + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MOST_KEYS {
        return Err(Error::other("too many public keys"));
    }
    cover::lift(&places.system)?;
    let version = match releases::running(&places.system, &places.seen) {
        Ok(release) => release,
        Err(_) if install::is_there(&places.system) => versions::latest(&places.folder),
        Err(_) => return Err(Error::other("Lumo is not installed")),
    };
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
    if releases::is_alone(&places.seen) {
        return status_alone(places);
    }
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
    if distribution::requires_signature() {
        println!("signed release yes");
        if let Some(trial) = trial_id(places) {
            println!("trial {trial}");
        }
    }
}

/// Match two fresh logins and the final decision to one boot of one
/// version. This is a public identifier, never a login credential.
/// Missing evidence of the automatic return makes a trial ineligible.
fn trial_id(places: &Places) -> Option<String> {
    use ring::digest::{Context, SHA256};
    let original = places.seen.join(cover::ORIGINAL);
    if !distribution::requires_signature()
        || !runs_lumo(places)
        || !install::is_there(&original)
        || !login::is_on(&original)
        || login::count(&original) == 0
        || versions::has_new(&places.folder)
        || !plan::returns_to_original(&places.folder)
    {
        return None;
    }
    let name = releases::version(&places.seen)?;
    if name.len() != 12
        || !name.bytes().all(|b| b.is_ascii_hexdigit())
        || versions::name(&places.folder).as_ref() != Some(&name)
    {
        return None;
    }
    let boot = fs::read_to_string(places.root.join("proc/sys/kernel/random/boot_id")).ok()?;
    let boot = boot.trim();
    if boot.len() != 36
        || !boot.bytes().enumerate().all(|(i, byte)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
    {
        return None;
    }
    let mut id = Context::new(&SHA256);
    id.update(b"Lumo first trial");
    id.update(name.as_bytes());
    id.update(boot.as_bytes());
    Some(
        id.finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

fn approve(places: &Places, trial: &str) -> Result<()> {
    let same_trial = || {
        if trial_id(places).as_deref() == Some(trial) {
            Ok(())
        } else {
            Err(Error::other("the signed trial is no longer running"))
        }
    };
    same_trial()?;
    // Both login servers can still answer while the TV is stuck.
    // Wait before locking so the owner can still request a return.
    let base = places.root.join(restart::BASE.trim_start_matches('/'));
    restart::is_alive(&base).map_err(|error| {
        Error::other(format!("Base did not respond to the trial check ({error})"))
    })?;
    let dir = fs::File::open(&places.folder)?;
    dir.try_lock().map_err(Error::from)?;
    same_trial()?;
    plan::save(&places.folder, Plan::new(System::Lumo, System::Lumo))
}

/// What a TV says that has nothing but Lumo.
fn status_alone(places: &Places) {
    let system = places.seen.join(cover::ORIGINAL);
    let yes = |is| if is { "yes" } else { "no" };
    let version = releases::version(&places.seen);
    let is_kept = releases::running(&system, &places.seen)
        .is_ok_and(|running| releases::is_kept(&system, &running));
    println!("runs lumo\nonly system yes");
    println!("checked update yes");
    println!("version {}", version.as_deref().unwrap_or("unknown"));
    println!("kept {}", yes(is_kept));
    if let Ok(installed) = releases::has_player(&places.seen) {
        println!("player installed {}", yes(installed));
    }
    if let Ok(removing) = releases::removes_player(&system, &places.seen) {
        println!("player removal {}", yes(removing));
    }
    println!("another version waits {}", yes(releases::has_next(&system)));
    let on = if login::is_on(&system) { "on" } else { "off" };
    println!("own login {on}");
    println!("keys for the own login {}", login::count(&system));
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
    if distribution::requires_signature() && later == System::Lumo {
        return Err(Error::other("use the installer to approve a signed trial"));
    }
    plan::save(&places.folder, Plan::new(next, later))
}

/// A line in the kernel's log, where `init` and Lumo's other programs also write.
fn note(text: &str) {
    let log = fs::OpenOptions::new().write(true).open("/dev/kmsg");
    if let Ok(mut log) = log {
        let _ = log.write_all(format!("<6>lumo: start: {text}\n").as_bytes());
    }
}

#[cfg(test)]
#[test]
fn a_missing_or_unidentified_live_mount_cannot_select_first_installation() {
    let root = env::temp_dir().join(format!("lumo-choice-{}", std::process::id()));
    let reversible = root.join("data/tree");
    let system = root.join("system");
    let live = system.join("lumo/r-1234567890ab");
    let choose = |seen: &Path| running_release(&system, seen, &reversible);
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(&reversible).unwrap();
    fs::create_dir_all(&live).unwrap();
    assert_eq!(choose(&system).unwrap(), None);
    assert_eq!(choose(&reversible).unwrap(), None);
    assert_eq!(choose(&live).unwrap(), Some(live.clone()));
    assert!(choose(&root.join("absent")).is_err());
    assert!(choose(&root).is_err());
    fs::remove_dir_all(root).unwrap();
}
