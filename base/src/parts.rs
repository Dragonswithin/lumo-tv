// SPDX-License-Identifier: GPL-2.0-or-later
//! The other programs of Lumo TV, which the TV can do without.
//!
//! Each of them is a program of its own, so that a fault in it leaves the picture, the
//! sound and the keys alone. A person can turn it off, and it can be missing altogether.
//! It keeps what it has to remember in one folder of its own, so a `reset` knows what to
//! delete. That folder also goes when the owner has taken an extra away, and a part of it when
//! they do not want the program to keep that, see `Program::secrets`.
//!
//! A thread for each program starts it, writes what it says into the log, and starts it
//! again if it ends. One that ends again and again gets fewer and fewer tries. All of them
//! end together with this program, and the kernel takes them first if the memory runs out.
//!
//! Four of them read what others have written: `lumo-net` and `lumo-phone` hear the network and the
//! phones, and `lumo-hub` opens apps. Player reads films from a server. That must not cost the TV more than the program. So `hearing`
//! also ends these when they hang, and they have a `Limit` for their memory. `lumo-cast` does longer
//! work and is not asked.
use crate::input::Input;
use crate::settings::cast::{GOOGLE_TERMS, REMEMBER_APP_DATA};
use crate::settings::general::{CONTROL_WITHOUT_WIFI, HUB, NETWORK, PHONE_CONTROL, PLAYER};
use crate::settings::{Setting, Settings};
use crate::worker::{Job, MovieSource};
use crate::{note, reset};
use hearing::{Hearing, Pace};
use lumo_line::cast::media::Link;
use lumo_line::cast::memory::Memory;
use lumo_line::cast::seal::{OPENER, Opener};
use lumo_line::mailbox::{Mailbox, Slot, mailbox};
use lumo_line::wait;
use std::io::{Read, Result};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub mod bluetooth;
mod hearing;
pub use hearing::connect as connect_guest;

/// The phone service creates its own identity here on its first start.
pub const PHONE_FOLDER: &str = "/data/lumo-phone";
pub(crate) const HUB_FOLDER: &str = "/data/lumo-hub";

/// Generation for this Base process only. The starter compares two readings,
/// so there is no message to queue or file to write on an unexpected exit.
static PHONE_FAULTS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn phone_faults() -> u32 {
    PHONE_FAULTS.load(Ordering::Relaxed)
}

fn phone_failed() {
    PHONE_FAULTS.fetch_add(1, Ordering::Relaxed);
}

struct Program {
    path: &'static str,
    /// A file without which it is of no use. It is there only if somebody has installed that extra.
    /// For most programs it is the program itself.
    needs_file: &'static str,
    /// The folder with its socket. `lumo-cast` has none, and nobody asks it for pages of the menu,
    /// see `menu::visit`.
    folder: &'static str,
    /// The folder with everything that it remembers.
    settings: &'static str,
    switch: &'static Setting,
    /// One more switch that it cannot do without.
    needs: &'static Setting,
    /// For a program that reads what strangers have written.
    limit: Option<Limit>,
    /// What it may only remember while one more switch and its own are on: that one, and the name in
    /// `settings`. As soon as somebody turns one of them off, even for a moment, this ends the
    /// program and deletes it. The program itself may not run then.
    secrets: Option<(&'static Setting, &'static str)>,
}

/// What the settings want of a program.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wish {
    /// It has to run.
    runs: bool,
    /// Only Phone Control. Continue to serve its private socket, without
    /// any network listener or announcement.
    bluetooth_only: bool,
    /// It may keep its `secrets`.
    keeps: bool,
}

/// What a program can have before it has to start again.
#[derive(Clone, Copy)]
struct Limit {
    /// In bytes of addresses, which are always more than it uses. With more the kernel refuses, and
    /// the program ends.
    memory: libc::rlim_t,
    pace: Pace,
}

const LIMIT: Limit = Limit {
    memory: MEMORY,
    pace: Pace::USUAL,
};

const PROGRAMS: [Program; 5] = [
    Program {
        path: "/system/bin/lumo-net",
        needs_file: "/system/bin/lumo-net",
        folder: "/tmp/lumo-net",
        settings: "/data/lumo-net",
        switch: &NETWORK,
        needs: &NETWORK,
        limit: Some(LIMIT),
        secrets: None,
    },
    Program {
        path: "/system/bin/lumo-phone",
        needs_file: "/system/bin/lumo-phone",
        folder: "/tmp/lumo-phone",
        settings: PHONE_FOLDER,
        switch: &PHONE_CONTROL,
        needs: &NETWORK,
        limit: Some(LIMIT),
        secrets: None,
    },
    Program {
        path: "/system/bin/lumo-hub",
        needs_file: "/system/bin/lumo-hub",
        folder: "/tmp/lumo-hub",
        settings: HUB_FOLDER,
        switch: &HUB,
        needs: &HUB,
        limit: Some(LIMIT),
        secrets: None,
    },
    Program {
        path: "/system/bin/lumo-cast",
        // Google's receiver itself, which is not part of Lumo. `lumo-cast` opens it.
        needs_file: "/data/lumo-extras/cast.img",
        folder: "/tmp/lumo-cast",
        settings: "/data/lumo-cast",
        switch: &GOOGLE_TERMS,
        needs: &NETWORK,
        limit: None,
        // See `cast/src/pages.rs`.
        secrets: Some((&REMEMBER_APP_DATA, "pages")),
    },
    Program {
        path: "/system/bin/lumo-player",
        needs_file: "/system/bin/lumo-player",
        folder: "/tmp/lumo-player",
        settings: "/data/lumo-player",
        switch: &PLAYER,
        needs: &HUB,
        limit: Some(Limit {
            memory: PLAYER_MEMORY,
            ..LIMIT
        }),
        secrets: None,
    },
];

/// How long a program has for its end once it has to go.
const PATIENCE: Duration = Duration::from_secs(3);
/// The pause before another start. It doubles each time, unless the program ran for
/// `STEADY` in between or had to end because of its `secrets`.
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
const STEADY: Duration = Duration::from_secs(60);
/// Longer lines are cut, in bytes.
const LONGEST_LINE: usize = 200;
/// In the emulator `lumo-net` had 5.2 MB of addresses at most. `lumo-phone` had 5.1 MB with all 24
/// connections and 64 KB of a request in each. `lumo-hub` had 0.8 MB on the TV, and all its apps
/// together are at most 200 KB. The rest is room for what comes later.
const MEMORY: libc::rlim_t = 64 << 20;
/// Player keeps up to 48 MiB of a film that Base has not taken yet, see
/// `player/src/transport/reader.rs`. Everything else in it has to fit into 64 MiB, as in the others.
const PLAYER_MEMORY: libc::rlim_t = 128 << 20;
/// From -1000 to 1000: how early the kernel ends a program if there is no more memory.
const TAKE_FIRST: &str = "500";

/// The folders with what the programs remember. A program that is off or missing has left its
/// own there, too.
pub fn settings() -> [&'static Path; PROGRAMS.len() + 1] {
    // Bluetooth runs only on demand and has a private socket. Its
    // saved pairings still belong to the same household reset.
    std::array::from_fn(|i| Path::new(PROGRAMS.get(i).map_or(bluetooth::FOLDER, |p| p.settings)))
}

/// All programs that are there.
#[derive(Default)]
pub struct Parts {
    active: Vec<Part>,
    bluetooth: bool,
    /// No settings, menus or apps from a previous household during a failed reset.
    only_login: bool,
}

/// One program, in the hands of its thread.
struct Part {
    program: &'static Program,
    wish: Wish,
    reins: Reins,
}

/// What the thread of a program shares with everybody else.
struct Reins {
    /// Takes the wishes for the program.
    wishes: Slot<Wish>,
    /// Whether it runs now, or this still has to delete something after its end.
    runs: Arc<AtomicBool>,
}

impl Parts {
    /// Start the programs that a person wants, and forget the extras that are gone.
    pub fn start(
        settings: &Settings,
        jobs: &Sender<Job>,
        hub: impl Fn(bool) + Send + 'static,
        cast_ended: impl Fn() + Send + 'static,
    ) -> Self {
        let mut hub = Some(Watch::Hub(Box::new(hub)));
        let mut cast = Some(Watch::Cast(Box::new(cast_ended)));
        for program in PROGRAMS.iter().filter(|program| program.is_taken_away()) {
            if let Err(error) = reset::forget(Path::new(program.settings)) {
                note!("{}: {error}", program.path);
            }
        }
        // The Player needs Hub to draw it. USB works without Network.
        let there = PROGRAMS.iter().filter(|program| {
            program.is_there()
                && (program.switch != &PLAYER
                    || PROGRAMS
                        .iter()
                        .any(|other| other.switch == &HUB && other.is_there()))
        });
        let bluetooth = bluetooth::present();
        let parts = there.filter_map(|program| {
            let wish = program.wish(settings, bluetooth);
            let mut command = Command::new(program.path);
            command.arg(format!("settings={}", program.settings));
            let watch = if program.switch == &HUB {
                hub.take()
            } else if program.switch == &GOOGLE_TERMS {
                cast.take()
            } else if program.switch == &PHONE_CONTROL {
                Some(Watch::Phone(Box::new(phone_failed)))
            } else {
                None
            };
            let media = (program.switch == &GOOGLE_TERMS).then(|| jobs.clone());
            let limit = program.limit.map(|limit| (limit, program.folder.into()));
            let secrets = program
                .secrets
                .map(|(_, name)| Path::new(program.settings).join(name));
            match Keeper::start(command, wish, watch, media, limit, secrets) {
                Ok(reins) => Some(Part {
                    program,
                    wish,
                    reins,
                }),
                Err(error) => {
                    if program.switch == &PHONE_CONTROL && wish.runs {
                        phone_failed();
                    }
                    note!("{}: {error}", program.path);
                    None
                }
            }
        });
        Self {
            active: parts.collect(),
            bluetooth,
            only_login: false,
        }
    }

    /// The owner's login has its own supervisor. Leave it a route over the
    /// cable, even if part of the old data could not be removed. The old Wi-Fi
    /// credentials, fixed addresses and firewall exceptions must stay unused.
    pub fn for_login() -> Self {
        let folder = Path::new("/tmp/lumo-net-reset");
        let network = PROGRAMS.iter().find(|p| p.switch == &NETWORK);
        let start = |program: &'static Program| -> Result<Part> {
            let command = fresh_network(program, folder)?;
            let wish = Wish {
                runs: true,
                bluetooth_only: false,
                keeps: true,
            };
            let limit = program.limit.map(|limit| (limit, program.folder.into()));
            let reins = Keeper::start(command, wish, None, None, limit, None)?;
            Ok(Part {
                program,
                wish,
                reins,
            })
        };
        let part = network
            .filter(|program| program.is_there())
            .and_then(|program| {
                start(program)
                    .inspect_err(|error| note!("network during reset: {error}"))
                    .ok()
            });
        Self {
            active: part.into_iter().collect(),
            bluetooth: false,
            only_login: true,
        }
    }

    /// The switches of the programs.
    pub fn switches(&self) -> Vec<&'static Setting> {
        if self.only_login {
            return Vec::new();
        }
        self.active.iter().map(|part| part.program.switch).collect()
    }

    /// The switches again, each with the folder where its program can be asked for its
    /// pages of the menu.
    pub fn folders(&self) -> Vec<(&'static Setting, PathBuf)> {
        if self.only_login {
            return Vec::new();
        }
        let part = |part: &Part| (part.program.switch, part.program.folder.into());
        self.active.iter().map(part).collect()
    }

    /// Whether the Cast receiver runs, or still has to end. It is false on a TV without one.
    pub fn receiver_runs(&self) -> Arc<AtomicBool> {
        let is_receiver = |part: &&Part| part.program.switch == &GOOGLE_TERMS;
        let part = self.active.iter().find(is_receiver);
        part.map(|part| part.reins.runs.clone()).unwrap_or_default()
    }

    /// Start and end programs after a change of the settings. `setup` says that a phone is
    /// about to be paired over Bluetooth, which needs Phone Control also without a network.
    /// `streams` says that a streaming app has the screen layer and the frames of the Cast
    /// receiver, so that one rests.
    pub fn follow(&mut self, settings: &Settings, setup: bool, streams: bool) {
        if self.only_login {
            return;
        }
        for part in &mut self.active {
            let mut wish = part.program.wish_during(settings, self.bluetooth, setup);
            wish.runs &= !streams || part.program.switch != &GOOGLE_TERMS;
            part.want(wish);
        }
    }

    /// Ask all of them to end, because the TV goes to standby or starts again.
    pub fn end(&mut self) {
        for part in &mut self.active {
            part.want(Wish {
                runs: false,
                ..part.wish
            });
        }
    }

    /// Wait for the end of all of them, but not longer than each of them has for it.
    pub fn wait(&self) {
        let late = Instant::now() + PATIENCE;
        let runs = |part: &Part| part.reins.runs.load(Ordering::Relaxed);
        while self.active.iter().any(runs) && Instant::now() < late {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Repeated starts after an interrupted cleanup also begin with an empty
/// temporary directory. A link in its place is removed without its target.
fn fresh_network(program: &Program, folder: &Path) -> Result<Command> {
    use std::os::unix::fs::DirBuilderExt;
    reset::forget(folder)?;
    std::fs::DirBuilder::new().mode(0o700).create(folder)?;
    let mut command = Command::new(program.path);
    command.arg(format!("settings={}", folder.display()));
    Ok(command)
}

impl Program {
    fn is_there(&self) -> bool {
        [self.path, self.needs_file]
            .iter()
            .all(|file| Path::new(file).exists())
    }

    /// The program of Lumo is there, but not the extra that it is for. If nobody can tell, it counts
    /// as there, because this decides what gets deleted.
    fn is_taken_away(&self) -> bool {
        matches!(Path::new(self.needs_file).try_exists(), Ok(false))
            && Path::new(self.path).exists()
    }

    /// The same while a phone may be `setup` over Bluetooth. Only Phone Control starts for
    /// that, so it never ends or changes a program.
    fn wish_during(&self, settings: &Settings, bluetooth: bool, setup: bool) -> Wish {
        let mut wish = self.wish(settings, bluetooth);
        if setup && bluetooth && !wish.runs && self.is_for_phones(settings) {
            (wish.runs, wish.bluetooth_only) = (true, true);
        }
        wish
    }

    /// Whether this is Phone Control, and people want it.
    fn is_for_phones(&self, settings: &Settings) -> bool {
        self.switch == &PHONE_CONTROL && settings.value(self.switch, Input::ALL[0]) != 0
    }

    fn wish(&self, settings: &Settings, bluetooth: bool) -> Wish {
        let on = |setting| settings.value(setting, Input::ALL[0]) != 0;
        let bluetooth_only = self.switch == &PHONE_CONTROL
            && bluetooth
            && on(&PHONE_CONTROL)
            && on(&CONTROL_WITHOUT_WIFI)
            && !on(&NETWORK);
        Wish {
            runs: bluetooth_only || (on(self.switch) && on(self.needs)),
            bluetooth_only,
            keeps: self
                .secrets
                .is_none_or(|(switch, _)| on(switch) && on(self.switch)),
        }
    }
}

impl Part {
    fn want(&mut self, wish: Wish) {
        if self.wish != wish {
            self.wish = wish;
            self.reins.wishes.put(wish);
        }
    }
}

/// Hub announces its first frame. The receiver identifies itself to
/// Base directly, but a failed launch can end without such a message.
enum Watch {
    Hub(Box<dyn Fn(bool) + Send>),
    Cast(Box<dyn Fn() + Send>),
    Phone(Box<dyn Fn() + Send>),
}

/// The thread that takes care of one program. The kernel ends the program together with
/// this thread, so it stays for as long as the TV is on.
struct Keeper {
    name: String,
    command: Command,
    local: Option<Command>,
    changed_transport: bool,
    /// The switch can come back on while the previous process is ending.
    asked_to_stop: bool,
    wishes: Mailbox<Wish>,
    wish: Wish,
    /// There was a wish since the last deletion that it does not keep its `secrets`.
    forgets: bool,
    runs: Arc<AtomicBool>,
    watch: Option<Watch>,
    media: Option<Sender<Job>>,
    /// The number of a file that the next run gets beside its three usual ones, or less than 0.
    gift: Arc<AtomicI32>,
    /// How often to ask the program with the socket in this folder.
    asks: Option<(Pace, PathBuf)>,
    secrets: Option<PathBuf>,
}

impl Keeper {
    fn start(
        mut command: Command,
        wish: Wish,
        watch: Option<Watch>,
        media: Option<Sender<Job>>,
        limit: Option<(Limit, PathBuf)>,
        secrets: Option<PathBuf>,
    ) -> Result<Reins> {
        let name = Path::new(command.get_program()).file_name();
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        // A previous phone program refuses this argument. An environment
        // setting alone could be ignored and leave its ports open.
        let mut local = matches!(watch, Some(Watch::Phone(_))).then(|| {
            let mut local = Command::new(command.get_program());
            local.args(command.get_args()).arg("network=off");
            local
        });
        let memory = limit.as_ref().map(|(limit, _)| libc::rlimit {
            rlim_cur: limit.memory,
            rlim_max: limit.memory,
        });
        let gift = Arc::new(AtomicI32::new(-1));
        for command in std::iter::once(&mut command).chain(local.as_mut()) {
            command.stdin(Stdio::null()).stdout(Stdio::null());
            command.stderr(Stdio::piped());
            let given = gift.clone();
            // SAFETY: The new process only asks the kernel for something and uses no memory.
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if let Some(memory) = &memory
                        && libc::setrlimit(libc::RLIMIT_AS, memory) != 0
                    {
                        return Err(std::io::Error::last_os_error());
                    }
                    // It keeps its number. No other program that starts in this moment gets it.
                    let given = given.load(Ordering::Relaxed);
                    if given >= 0 {
                        libc::fcntl(given, libc::F_SETFD, 0);
                    }
                    Ok(())
                });
            }
        }
        let (slot, wishes) = mailbox()?;
        let runs = Arc::new(AtomicBool::new(false));
        let mut keeper = Self {
            name,
            command,
            local,
            changed_transport: false,
            asked_to_stop: false,
            wishes,
            wish,
            forgets: false,
            runs: runs.clone(),
            watch,
            media,
            gift,
            asks: limit.map(|(limit, folder)| (limit.pace, folder)),
            secrets,
        };
        let thread = std::thread::Builder::new().name("part".into());
        thread.spawn(move || keeper.keep())?;
        Ok(Reins { wishes: slot, runs })
    }

    fn keep(&mut self) {
        let mut pause = FIRST_PAUSE;
        loop {
            if std::mem::take(&mut self.changed_transport) || self.forgets {
                // Somebody has changed a switch, so this end is no fault of the program.
                pause = FIRST_PAUSE;
            }
            // The program does not run now, so it cannot write them again. The power may go only
            // after this.
            self.delete_secrets();
            self.runs.store(false, Ordering::Relaxed);
            if !self.wish.runs {
                self.listen(Duration::MAX);
                pause = FIRST_PAUSE;
                continue;
            }
            let start = Instant::now();
            self.runs.store(true, Ordering::Relaxed);
            self.asked_to_stop = false;
            let end = self.run().unwrap_or_else(|error| error.to_string());
            match &self.watch {
                Some(Watch::Hub(report)) => report(false),
                Some(Watch::Cast(ended)) if self.wish.runs && !self.forgets => ended(),
                Some(Watch::Phone(failed)) if !self.asked_to_stop => failed(),
                _ => {}
            }
            if !self.wish.runs {
                note!("{} is off", self.name);
                continue;
            }
            if self.changed_transport {
                continue;
            }
            if self.forgets {
                note!("{} starts again without what it has stored", self.name);
                continue;
            }
            if start.elapsed() >= STEADY {
                pause = FIRST_PAUSE;
            }
            let seconds = pause.as_secs();
            note!("{} ended with {end}, again in {seconds} s", self.name);
            let again = Instant::now() + pause;
            while self.wish.runs
                && !self.forgets
                && !self.changed_transport
                && Instant::now() < again
            {
                self.listen(again.saturating_duration_since(Instant::now()));
            }
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    /// Wait for another wish.
    fn listen(&mut self, time: Duration) {
        let _ = wait(&[self.wishes.as_fd()], time);
        while let Some(wish) = self.wishes.take() {
            self.changed_transport |= self.wish.bluetooth_only != wish.bluetooth_only;
            self.wish = wish;
            self.forgets |= !wish.keeps;
        }
    }

    fn delete_secrets(&mut self) {
        let goes = std::mem::take(&mut self.forgets) || !self.wish.keeps;
        let secrets = self.secrets.as_ref().filter(|_| goes);
        if let Some(Err(error)) = secrets.map(|place| reset::forget(place)) {
            note!("{}: {error}", self.name);
        }
    }

    /// Start the program and stay with it until its end. The answer says how it ended.
    fn run(&mut self) -> Result<String> {
        // Only the receiver gets this connection. Give each run a new one, so the chips
        // learn of its end even if the program cannot say anything more. The memory for the
        // pictures goes along as its output, which it does not need for anything else. Its helper for
        // protected movies answers the chips over one more connection.
        let mut helper = None;
        if let Some(jobs) = &self.media {
            let (base, receiver) = UnixStream::pair()?;
            let mut link = Link::new(base)?;
            match Memory::new() {
                Ok((memory, file)) => {
                    link = link.sharing(memory);
                    self.command.stdout(file);
                }
                Err(error) => note!("{}: no memory for the pictures: {error}", self.name),
            }
            let opener = match Opener::pair() {
                Ok((opener, file)) => {
                    self.command.env(OPENER, file.as_raw_fd().to_string());
                    self.gift.store(file.as_raw_fd(), Ordering::Relaxed);
                    helper = Some(file);
                    Some(opener)
                }
                Err(error) => {
                    note!("{}: no protected movies: {error}", self.name);
                    None
                }
            };
            let _ = jobs.send(Job::Media(MovieSource::Cast, link, opener));
            self.command.stdin(std::os::fd::OwnedFd::from(receiver));
        }
        let child = if self.wish.bluetooth_only {
            self.local
                .as_mut()
                .ok_or_else(|| std::io::Error::other("missing phone mode"))?
                .spawn()
        } else {
            self.command.spawn()
        };
        self.command.stdin(Stdio::null()).stdout(Stdio::null());
        self.command.env_remove(OPENER);
        self.gift.store(-1, Ordering::Relaxed);
        // The program has it now, so the chips can see its end.
        drop(helper);
        let mut child = child?;
        let _ = std::fs::write(format!("/proc/{}/oom_score_adj", child.id()), TAKE_FIRST);
        if let Some(words) = child.stderr.take() {
            self.follow(&child, words);
        }
        // It says nothing more, so it has ended or has to.
        let late = Instant::now() + PATIENCE;
        while child.try_wait()?.is_none() && Instant::now() < late {
            std::thread::sleep(Duration::from_millis(20));
        }
        child.kill()?;
        Ok(child.wait()?.to_string())
    }

    /// Write what the program says into the log until it stops to speak or hangs. Ask it to end in
    /// between if nobody wants it any more.
    fn follow(&mut self, child: &Child, mut words: ChildStderr) {
        let mut text = Vec::new();
        let mut buffer = [0; 1024];
        let mut late: Option<Instant> = None;
        let asks = self.asks.clone();
        let mut hearing = asks.map(|(pace, folder)| Hearing::new(folder, pace, Instant::now()));
        loop {
            let next = late.or(hearing.as_ref().map(Hearing::next));
            let left = next.map_or(Duration::MAX, |next| {
                next.saturating_duration_since(Instant::now())
            });
            let mut files = vec![words.as_fd(), self.wishes.as_fd()];
            files.extend(hearing.as_ref().and_then(Hearing::file));
            let ready = wait(&files, left).unwrap_or_default();
            if let Some(hearing) = &mut hearing {
                let now = Instant::now();
                if ready.get(2) == Some(&true) {
                    hearing.answered(now);
                }
                if late.is_none() && hearing.hangs(now) {
                    note!("{} does not answer any more", self.name);
                    return;
                }
            }
            if ready.first() == Some(&true) {
                match words.read(&mut buffer) {
                    Ok(length @ 1..) => text.extend(&buffer[..length]),
                    _ => return,
                }
                self.write_lines(&mut text);
            }
            self.listen(Duration::ZERO);
            match late {
                None if !self.wish.runs || self.forgets || self.changed_transport => {
                    late = Some(Instant::now() + PATIENCE);
                    self.asked_to_stop = true;
                    // SAFETY: Nobody has waited for the program yet, so the number is still
                    // its own.
                    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
                }
                Some(late) if late <= Instant::now() => return,
                _ => {}
            }
        }
    }

    /// Write the whole lines at the beginning of `text` into the log.
    fn write_lines(&self, text: &mut Vec<u8>) {
        while let Some(end) = text.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = text.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line[..end.min(LONGEST_LINE)]);
            if let Some(Watch::Hub(report)) = &self.watch
                && line == lumo_line::hub::READY
            {
                report(true);
                continue;
            }
            note!("{}: {line}", self.name);
        }
        if text.len() > LONGEST_LINE {
            text.push(b'\n');
            self.write_lines(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::server::Server;

    /// A shell script as the program, which writes into a file of its own. That file is also all
    /// that it may only keep with a yes.
    struct Trial {
        file: PathBuf,
        parts: Parts,
        faults: Arc<AtomicU32>,
    }

    impl Trial {
        fn new(name: &str, script: &str, runs: bool) -> Self {
            Self::with(name, script, runs, None, None)
        }

        fn with_limit(name: &str, script: &str, limit: Limit, folder: PathBuf) -> Self {
            Self::with(name, script, true, None, Some((limit, folder)))
        }

        fn with_media(name: &str, script: &str, jobs: Sender<Job>) -> Self {
            Self::with(name, script, true, Some(jobs), None)
        }

        fn with(
            name: &str,
            script: &str,
            runs: bool,
            media: Option<Sender<Job>>,
            limit: Option<(Limit, PathBuf)>,
        ) -> Self {
            let file = format!("lumo-base-part-{name}-{}", std::process::id());
            let file = std::env::temp_dir().join(file);
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script, "part"]).arg(&file);
            let wish = Wish {
                runs,
                bluetooth_only: false,
                keeps: true,
            };
            let secrets = Some(file.clone());
            let faults = Arc::new(AtomicU32::new(0));
            let reports = faults.clone();
            let watch = Watch::Phone(Box::new(move || {
                reports.fetch_add(1, Ordering::Relaxed);
            }));
            let part = Part {
                program: &PROGRAMS[0],
                wish,
                reins: Keeper::start(command, wish, Some(watch), media, limit, secrets).unwrap(),
            };
            let parts = Parts {
                active: vec![part],
                bluetooth: false,
                only_login: false,
            };
            Self {
                file,
                parts,
                faults,
            }
        }

        fn want(&mut self, runs: bool) {
            let keeps = self.parts.active[0].wish.keeps;
            self.parts.active[0].want(Wish {
                runs,
                keeps,
                bluetooth_only: false,
            });
        }

        fn keep(&mut self, keeps: bool) {
            let runs = self.parts.active[0].wish.runs;
            self.parts.active[0].want(Wish {
                runs,
                keeps,
                bluetooth_only: false,
            });
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.file).unwrap_or_default()
        }

        /// Wait until the program has written this.
        fn until(&self, text: &str) {
            let end = Instant::now() + Duration::from_secs(10);
            while self.text() != text {
                assert!(Instant::now() < end, "{:?}, not {text:?}", self.text());
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Wait until there are whole lines that do not begin with these, and tell them.
        fn after(&self, last: &str) -> String {
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                let text = self.text();
                if text.ends_with('\n') && (last.is_empty() || !text.starts_with(last)) {
                    return text;
                }
                assert!(Instant::now() < end, "{text:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// The thread has to go on for the rest of the tests, as it does on the TV.
        fn end(mut self) {
            self.parts.end();
            std::mem::forget(self.parts);
            let _ = std::fs::remove_file(self.file);
        }
    }

    #[test]
    fn a_program_runs_while_somebody_wants_it() {
        let script = "trap 'echo end >> $1; exit' TERM; echo start >> $1; \
                      while :; do sleep 0.02; done";
        let mut trial = Trial::new("wanted", script, false);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(trial.text(), "");
        trial.want(true);
        trial.until("start\n");
        trial.want(false);
        trial.until("start\nend\n");
        trial.want(true);
        trial.until("start\nend\nstart\n");
        // Its last word is there when the wait is over.
        trial.parts.end();
        trial.parts.wait();
        assert_eq!(trial.text(), "start\nend\nstart\nend\n");
        assert_eq!(trial.faults.load(Ordering::Relaxed), 0);
        trial.end();
    }

    #[test]
    fn a_program_that_ends_starts_again_after_a_pause() {
        let trial = Trial::new("again", "echo start >> $1; echo words >&2; exit 3", true);
        trial.until("start\n");
        let first = Instant::now();
        trial.until("start\nstart\n");
        assert!(first.elapsed() > FIRST_PAUSE - Duration::from_millis(100));
        assert!(trial.faults.load(Ordering::Relaxed) >= 1);
        trial.end();
    }

    #[test]
    fn a_program_that_hangs_starts_again_and_one_that_answers_stays() {
        let folder = std::env::temp_dir().join(format!("lumo-part-hangs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // The test has the socket, so the script answers as long as somebody does it here.
        let mut server = Server::open(&folder).unwrap();
        let answers = Arc::new(AtomicBool::new(true));
        let goes_on = answers.clone();
        let thread = std::thread::spawn(move || {
            while goes_on.load(Ordering::Relaxed) {
                for (client, _) in server.news().lines {
                    server.say(client, "{\"failed\":\"\"}");
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            server
        });
        let limit = Limit {
            memory: MEMORY,
            pace: Pace {
                every: Duration::from_millis(20),
                silence: Duration::from_secs(1),
            },
        };
        let script = "ulimit -v >> $1; exec sleep 60";
        let trial = Trial::with_limit("hangs", script, limit, folder.clone());
        let start = format!("{}\n", MEMORY >> 10);
        trial.until(&start);
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(trial.text(), start);
        answers.store(false, Ordering::Relaxed);
        let _server = thread.join().unwrap();
        trial.until(&start.repeat(2));
        assert_eq!(trial.faults.load(Ordering::Relaxed), 1);
        trial.end();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_receiver_gets_two_connections_and_a_memory_for_each_run() {
        let script = "cd /proc/$$/fd; readlink 0 1 $LUMO_CAST_OPENER | cut -c-8 >> $1";
        let (jobs, received) = std::sync::mpsc::channel();
        let trial = Trial::with_media("media", script, jobs);
        let run = "socket:[\n/memfd:l\nsocket:[\n";
        trial.until(run);
        trial.until(&run.repeat(2));
        let jobs: Vec<_> = received.try_iter().collect();
        assert!(matches!(
            jobs[..],
            [
                Job::Media(MovieSource::Cast, _, Some(_)),
                Job::Media(MovieSource::Cast, _, Some(_))
            ]
        ));
        trial.end();
    }

    #[test]
    fn only_the_receiver_rests_for_a_streaming_app() {
        let settings = Settings::read("google_terms = On");
        for program in &PROGRAMS {
            let is_receiver = program.switch == &GOOGLE_TERMS;
            let mut trial = Trial::new("rests", "echo run >> $1; exec sleep 60", true);
            trial.until("run\n");
            trial.parts.active[0].program = program;
            let runs = trial.parts.receiver_runs();
            assert_eq!(runs.load(Ordering::Relaxed), is_receiver);
            trial.parts.follow(&settings, false, true);
            assert_eq!(trial.parts.active[0].wish.runs, !is_receiver);
            if is_receiver {
                trial.parts.wait();
                assert!(!runs.load(Ordering::Relaxed));
                trial.parts.follow(&settings, false, false);
                trial.until("run\nrun\n");
                assert!(runs.load(Ordering::Relaxed));
            }
            trial.end();
        }
    }

    #[test]
    fn a_program_that_does_not_want_to_end_has_to() {
        let script = "trap '' TERM; echo $$ > $1; while :; do sleep 0.02; done";
        let mut trial = Trial::new("stubborn", script, true);
        while !trial.text().ends_with('\n') {
            std::thread::sleep(Duration::from_millis(5));
        }
        let process = format!("/proc/{}", trial.text().trim());
        assert!(Path::new(&process).exists());
        trial.parts.end();
        let start = Instant::now();
        trial.parts.wait();
        // Nobody waits longer for it, although it is still there.
        assert!((PATIENCE..PATIENCE * 2).contains(&start.elapsed()));
        while Path::new(&process).exists() {
            assert!(start.elapsed() < PATIENCE * 3);
            std::thread::sleep(Duration::from_millis(20));
        }
        trial.end();
    }

    #[test]
    fn what_a_program_may_not_keep_goes_whether_it_runs_or_not() {
        // Each run writes another number, and its last word.
        let script = "trap 'echo end >> $1; exit' TERM; echo $$ >> $1; \
                      while :; do sleep 0.02; done";
        let mut trial = Trial::new("secrets", script, true);
        let first = trial.after("");
        // The switch was off for a moment only.
        trial.keep(false);
        trial.keep(true);
        let second = trial.after(&first);
        assert_eq!(second.lines().count(), 1, "{first:?}, {second:?}");
        trial.want(false);
        trial.until(&format!("{second}end\n"));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(trial.text(), format!("{second}end\n"));
        trial.keep(false);
        trial.until("");
        // Without the switch it starts with nothing each time, but it does run.
        trial.want(true);
        let third = trial.after("");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(trial.text(), third);
        trial.want(false);
        trial.until("");
        trial.end();
    }

    #[test]
    fn a_deletion_does_not_wait_for_the_next_try() {
        let mut trial = Trial::new("pause", "echo start >> $1; exit 3", true);
        trial.until("start\nstart\n");
        let start = Instant::now();
        trial.keep(false);
        trial.keep(true);
        trial.until("start\n");
        assert!(start.elapsed() < FIRST_PAUSE * 2);
        // And the next pause is the first one again, not the third.
        trial.until("start\nstart\n");
        assert!(start.elapsed() < FIRST_PAUSE * 3);
        trial.end();
    }

    #[test]
    fn an_extra_that_is_gone_has_nothing_left() {
        let root = std::env::temp_dir().join(format!("lumo-base-gone-{}", std::process::id()));
        let place = |name: &str| root.join(name).to_str().unwrap().to_owned().leak() as &str;
        let program = Program {
            path: place("program"),
            needs_file: place("extra"),
            ..PROGRAMS[3]
        };
        std::fs::create_dir_all(&root).unwrap();
        let state = || (program.is_there(), program.is_taken_away());
        assert_eq!(state(), (false, false));
        std::fs::write(program.path, "").unwrap();
        assert_eq!(state(), (false, true));
        std::fs::write(program.needs_file, "").unwrap();
        assert_eq!(state(), (true, false));
        // Below a file there is no folder to look into, which is an error and no answer.
        let unclear = format!("{}/x", program.needs_file).leak();
        let unclear = Program {
            needs_file: unclear,
            ..program
        };
        let state = (unclear.is_there(), unclear.is_taken_away());
        assert_eq!(state, (false, false));
        std::fs::remove_dir_all(root).unwrap();
        // The programs of Lumo itself are no extras.
        let own = PROGRAMS.iter().filter(|it| it.path == it.needs_file);
        assert_eq!(own.count(), 4);
    }

    #[test]
    fn each_program_has_a_folder_of_its_own_to_forget() {
        let folders = settings();
        for (i, folder) in folders.iter().enumerate() {
            let name = folder.strip_prefix("/data").unwrap().to_str().unwrap();
            assert!(name.starts_with("lumo-") && !name.contains('/'), "{name}");
            assert!(!folders[..i].contains(folder));
        }
    }

    #[test]
    fn reset_keeps_only_a_fresh_network_for_the_separate_owner_login() {
        let root = std::env::temp_dir().join(format!("lumo-net-reset-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let folder = root.join("temporary");
        std::os::unix::fs::symlink(&root, &folder).unwrap();
        let old = root.join("network.json");
        std::fs::write(&old, "old address").unwrap();
        let network = PROGRAMS.iter().find(|p| p.switch == &NETWORK).unwrap();
        let command = fresh_network(network, &folder).unwrap();
        assert_eq!(command.get_program(), "/system/bin/lumo-net");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [std::ffi::OsString::from(format!(
                "settings={}",
                folder.display()
            ))]
        );
        assert!(old.is_file());
        assert!(folder.is_dir() && !folder.is_symlink());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(root).unwrap();
        let mut trial = Trial::with("reset", "exec sleep 60", true, None, None);
        trial.parts.only_login = true;
        trial
            .parts
            .follow(&Settings::read("network = Off"), false, false);
        assert!(trial.parts.active[0].wish.runs);
        assert!(trial.parts.switches().is_empty());
        assert!(trial.parts.folders().is_empty());
        trial.end();
    }

    #[test]
    fn a_first_pairing_starts_phone_control_and_changes_no_other_program() {
        let wishes = |text: &str, installed, setup| {
            let settings = Settings::read(text);
            PROGRAMS.map(|program| program.wish_during(&settings, installed, setup))
        };
        let state = |wishes: [Wish; 5]| wishes.map(|w| (w.runs, w.bluetooth_only));
        for text in [
            "",
            "network = Off",
            "network = Off\nphone_control = Off",
            "network = Off\ncontrol_without_wifi = On",
        ] {
            for installed in [false, true] {
                let before = state(wishes(text, installed, false));
                let mut expected = before;
                if text == "network = Off" && installed {
                    assert_eq!(expected[1], (false, false));
                    expected[1] = (true, true);
                }
                assert_eq!(state(wishes(text, installed, true)), expected, "{text}");
            }
        }
    }

    #[test]
    fn only_phone_control_can_use_the_private_transport() {
        let choice = "network = Off\ncontrol_without_wifi = On";
        let wishes = |extra: &str, installed| {
            let settings = Settings::read(&format!("{choice}\n{extra}"));
            PROGRAMS.map(|program| program.wish(&settings, installed))
        };
        let active = wishes("", true);
        assert_eq!(active.map(|w| w.runs), [false, true, true, false, true]);
        assert_eq!(
            active.map(|w| w.bluetooth_only),
            [false, true, false, false, false]
        );
        for off in [
            wishes("", false),
            wishes("phone_control = Off", true),
            wishes("control_without_wifi = Off", true),
        ] {
            assert!(!off[1].runs && !off[1].bluetooth_only);
        }
        let online = wishes("network = On", true);
        assert!(online[1].runs && !online[1].bluetooth_only);
    }

    #[test]
    fn changing_phone_transport_reaps_the_previous_service_before_restarting() {
        let script = "trap 'echo end >> $1; exit' TERM; echo ${2:-normal} >> $1; \
                      while :; do sleep 0.02; done";
        let mut trial = Trial::new("transport", script, true);
        trial.until("normal\n");
        let phone = &mut trial.parts.active[0];
        phone.want(Wish {
            bluetooth_only: true,
            ..phone.wish
        });
        trial.until("normal\nend\nnetwork=off\n");
        let phone = &mut trial.parts.active[0];
        phone.want(Wish {
            bluetooth_only: false,
            ..phone.wish
        });
        trial.until("normal\nend\nnetwork=off\nend\nnormal\n");
        trial.parts.end();
        trial.parts.wait();
        trial.until("normal\nend\nnetwork=off\nend\nnormal\nend\n");
        assert_eq!(trial.faults.load(Ordering::Relaxed), 0);
        trial.end();
    }

    #[test]
    fn without_bluetooth_phones_still_require_the_network() {
        let wanted = |lines: &str| {
            let settings = Settings::read(lines);
            PROGRAMS.map(|program| program.wish(&settings, false).runs)
        };
        // Google's software waits until the owner has accepted its terms.
        assert_eq!(wanted(""), [true, true, true, false, true]);
        assert_eq!(wanted("google_terms = On"), [true; 5]);
        assert_eq!(
            wanted("google_terms = On\nnetwork = Off"),
            [false, false, true, false, true]
        );
        assert_eq!(
            wanted("phone_control = Off"),
            [true, false, true, false, true]
        );
        assert_eq!(wanted("network = Off"), [false, false, true, false, true]);
        assert_eq!(wanted("hub = Off"), [true, true, false, false, false]);
        assert_eq!(wanted("player = Off"), [true, true, true, false, false]);
        // What apps have stored stays without the network, but not without the owner's two choices.
        let keeps = |lines: &str| {
            let settings = Settings::read(&format!("google_terms = On\n{lines}"));
            PROGRAMS.map(|program| program.wish(&settings, false).keeps)
        };
        assert_eq!(keeps(""), [true; 5]);
        assert_eq!(keeps("network = Off"), [true; 5]);
        assert_eq!(keeps("google_terms = Off"), [true, true, true, false, true]);
        assert_eq!(
            keeps("remember_app_data = Off"),
            [true, true, true, false, true]
        );
    }
}
