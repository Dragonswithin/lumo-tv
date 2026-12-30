// SPDX-License-Identifier: GPL-2.0-or-later
//! Stands in for Base in a private ARM guest. Never for a TV.
//!
//!     visit PROGRAM walk PICTURE.ppm    open, look, pause, resume, end
//!     visit PROGRAM browser PICTURE.ppm choose Browser in the start menu, there is none yet
//!     visit PROGRAM window PICTURE.ppm  the same with one, three times with a crash between
//!     visit PROGRAM crash PART          open, then kill base, program, monitor, helper or manager
//!     visit FILE read AT COUNT          these bytes of a file, to standard output
//!     visit FILE write AT               standard input over the bytes from there on
//!
//! `walk` also says when each program started, beside the steps that `lumo-desktop` prints.
//! Each run ends with a look for anything that is left: processes of the desktop's users,
//! mounts, loop devices, control groups. It prints numbers and fixed words only. `read` and
//! `write` are for damage to the file of a closed Home. The TV's own `dd` cuts a file short.
use lumo_desktop::disk::{self, Kernel, Loops};
use lumo_desktop::session::{End, USER};
use lumo_desktop::store::FOLDER;
use lumo_desktop::visit::{Ask, News};
use lumo_desktop::{FRAME_BYTES, HEIGHT, Input, WIDTH};
use lumo_line::desktop::Why;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Error, Read, Result, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

struct Visit {
    program: Child,
    line: UnixStream,
    picture: Option<File>,
}

fn wrong(text: impl Into<String>) -> Error {
    Error::other(text.into())
}

impl Visit {
    fn open(program: &str) -> Result<Self> {
        let (line, other) = UnixStream::pair()?;
        let program = Command::new(program)
            .args(["open", "1280", "us", "", "24", "UTC0"])
            .stdin(Stdio::from(OwnedFd::from(other)))
            .spawn()?;
        Ok(Self {
            program,
            line,
            picture: None,
        })
    }

    fn next(&self, wait: Duration) -> Result<Option<News>> {
        let mut fd = libc::pollfd {
            fd: self.line.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one live pollfd.
        match unsafe { libc::poll(&mut fd, 1, wait.as_millis() as i32) } {
            0 => Ok(None),
            1 => News::read(&self.line).map(Some),
            _ => Err(Error::last_os_error()),
        }
    }

    fn first(&mut self) -> Result<Duration> {
        let begun = Instant::now();
        let news = self.next(Duration::from_secs(90))?;
        let Some(News::Picture(picture)) = news else {
            return Err(wrong(format!("no picture but {news:?}")));
        };
        self.picture = Some(picture);
        self.change(Duration::from_secs(1))?
            .then(|| begun.elapsed())
            .ok_or_else(|| wrong("no first change"))
    }

    /// Takes one change. False if there is none in time.
    fn change(&self, wait: Duration) -> Result<bool> {
        match self.next(wait)? {
            None => Ok(false),
            Some(News::Changed(_)) => Ask::Taken.send(&self.line).map(|()| true),
            Some(other) => Err(wrong(format!("no change but {other:?}"))),
        }
    }

    /// Changes until there is none for so many seconds.
    fn settle(&self, quiet: u64) -> Result<u32> {
        let end = Instant::now() + Duration::from_secs(60);
        let mut changes = 0;
        while Instant::now() < end && self.change(Duration::from_secs(quiet))? {
            changes += 1;
        }
        Ok(changes)
    }

    /// Waits for one word and still takes the changes before it.
    fn until(&self, wanted: fn(&News) -> bool) -> Result<Duration> {
        let begun = Instant::now();
        loop {
            match self.next(Duration::from_secs(20))? {
                Some(news) if wanted(&news) => return Ok(begun.elapsed()),
                Some(News::Changed(_)) => Ask::Taken.send(&self.line)?,
                other => return Err(wrong(format!("unexpected {other:?}"))),
            }
        }
    }

    fn save(&self, path: &str) -> Result<usize> {
        let mut raw = vec![0; FRAME_BYTES];
        self.picture.as_ref().unwrap().read_exact_at(&mut raw, 0)?;
        let mut out = BufWriter::new(File::create(path)?);
        writeln!(out, "P6\n{WIDTH} {HEIGHT}\n255")?;
        let mut edges = 0;
        for pair in raw.as_chunks::<8>().0 {
            edges += usize::from(pair[..4] != pair[4..]);
        }
        for p in raw.as_chunks::<4>().0 {
            let p = u32::from_ne_bytes(*p).to_be_bytes();
            out.write_all(&p[1..])?;
        }
        out.flush()?;
        Ok(edges)
    }
}

struct Process {
    id: i32,
    parent: i32,
    name: String,
    user: u32,
}

fn processes() -> Vec<Process> {
    let mut found = vec![];
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let Ok(id) = entry.file_name().to_string_lossy().parse() else {
            continue;
        };
        let text = fs::read_to_string(entry.path().join("status")).unwrap_or_default();
        let field = |name: &str| {
            let line = text.lines().find_map(|l| l.strip_prefix(name))?;
            line.split_whitespace().next().map(str::to_owned)
        };
        let number = |name| field(name).and_then(|n| n.parse::<u32>().ok());
        if let (Some(parent), Some(user)) = (number("PPid:"), number("Uid:")) {
            found.push(Process {
                id,
                parent: parent as i32,
                name: field("Name:").unwrap_or_default(),
                user,
            });
        }
    }
    found
}

fn count(folder: &str) -> usize {
    fs::read_dir(folder).map_or(0, |list| list.count())
}

/// What a session changes outside itself. Compared before and after.
fn traces() -> Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    let users = [USER, 26189, 26190, 26191];
    let programs = processes()
        .into_iter()
        .filter(|p| {
            // The monitor and a tab's guard run as /proc/self/exe, so their name says less.
            let line = fs::read(format!("/proc/{}/cmdline", p.id)).unwrap_or_default();
            let line = String::from_utf8_lossy(&line);
            users.contains(&p.user)
                || line.contains("lumo-desktop\0open")
                || line.contains("--lumo-desktop-supervisor")
        })
        .count();
    found.insert("processes".into(), programs.to_string());
    let mounts = fs::read_to_string("/proc/self/mountinfo")?;
    let mounts = mounts.lines().filter(|l| l.contains(FOLDER)).count();
    found.insert("mounts".into(), mounts.to_string());
    let loops = Kernel {
        nodes: "/dev/block".into(),
    };
    for number in [disk::IMAGE, disk::HOME] {
        let used = loops.look(number)?.is_some();
        found.insert(format!("loop{number} in use"), used.to_string());
    }
    for line in fs::read_to_string("/proc/cgroups")?.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if let ["memory" | "freezer", _, groups, _] = fields[..] {
            found.insert(fields[0].into(), groups.into());
        }
    }
    found.insert(
        "mount point".into(),
        count(&format!("{FOLDER}/mnt")).to_string(),
    );
    Ok(found)
}

fn clean(before: &BTreeMap<String, String>) -> Result<()> {
    let begun = Instant::now();
    loop {
        let now = traces()?;
        if now == *before {
            println!("nothing left after {} ms", begun.elapsed().as_millis());
            return Ok(());
        }
        if begun.elapsed() > Duration::from_secs(10) {
            return Err(wrong(format!("left behind: {now:?}, before: {before:?}")));
        }
        sleep(Duration::from_millis(20));
    }
}

/// When the kernel started each program of the desktop, in milliseconds after `lumo-desktop`.
fn starts(main: i32) -> Result<()> {
    let start = |id: i32| {
        let text = fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
        let after = text.rsplit(") ").next()?.split(' ').nth(19)?;
        after.parse::<u64>().ok()
    };
    let begin = start(main).ok_or_else(|| wrong("lumo-desktop is gone"))?;
    let list = processes().into_iter().filter(|p| p.user == USER);
    let mut list: Vec<_> = list.filter_map(|p| Some((start(p.id)?, p.name))).collect();
    list.sort();
    for (at, name) in list {
        // The kernel of the TV counts 100 of these ticks a second.
        println!("{:>6} ms  {name} started", at.saturating_sub(begin) * 10);
    }
    Ok(())
}

fn walk(program: &str, path: &str) -> Result<()> {
    let mut visit = Visit::open(program)?;
    println!("first picture after {} ms", visit.first()?.as_millis());
    starts(visit.program.id() as i32)?;
    // The panel and the icons still come.
    let changes = visit.settle(5)?;
    let edges = visit.save(path)?;
    println!("settled after {changes} changes, {edges} edges in the picture");
    if edges < 1000 {
        return Err(wrong("the picture has no desktop in it"));
    }
    let open = traces()?;
    if open["loop1 in use"] != "true" || open["loop2 in use"] != "true" || open["mounts"] != "0" {
        return Err(wrong(format!("unexpected mounts while open: {open:?}")));
    }
    let (mut tasks, mut files, mut programs) = (0, 0, 0);
    for Process { id, user, .. } in processes() {
        if user == USER {
            programs += 1;
            tasks += count(&format!("/proc/{id}/task"));
            files = files.max(count(&format!("/proc/{id}/fd")));
            let limits = fs::read_to_string(format!("/proc/{id}/limits"))?;
            for (name, most) in [
                ("Max processes", "240"),
                ("Max open files", "400"),
                ("Max core file size", "0"),
            ] {
                let line = limits.lines().find_map(|l| l.strip_prefix(name));
                let mut values = line.unwrap_or_default().split_whitespace();
                if [values.next(), values.next()] != [Some(most); 2] {
                    return Err(wrong(format!("another limit: {name}")));
                }
            }
        }
    }
    let total = fs::read_to_string("/proc/sys/fs/file-max")?;
    println!(
        "programs={programs} tasks={tasks} most files in one={files} file-max={}",
        total.trim()
    );
    let step = Ask::Input(Input::Motion { dx: 90, dy: 60 });
    let moved = |visit: &Visit| -> Result<()> {
        step.send(&visit.line)?;
        visit
            .change(Duration::from_secs(10))?
            .then_some(())
            .ok_or_else(|| wrong("the pointer didn't move"))
    };
    moved(&visit)?;
    visit.settle(2)?;
    for round in 1..=2 {
        let begun = Instant::now();
        Ask::Pause.send(&visit.line)?;
        visit.until(|news| matches!(news, News::Paused))?;
        let paused = begun.elapsed();
        // A report that crosses with the pause must have no effect at all.
        step.send(&visit.line)?;
        if let Some(news) = visit.next(Duration::from_secs(3))? {
            return Err(wrong(format!("not quiet while paused: {news:?}")));
        }
        let begun = Instant::now();
        Ask::Resume.send(&visit.line)?;
        visit.until(|news| matches!(news, News::Resumed))?;
        println!(
            "round {round}: paused in {} ms, resumed in {} ms",
            paused.as_millis(),
            begun.elapsed().as_millis()
        );
        moved(&visit)?;
        visit.settle(2)?;
    }
    let begun = Instant::now();
    Ask::Close(End::Update).send(&visit.line)?;
    visit.until(|news| matches!(news, News::Ended(None)))?;
    let status = visit.program.wait()?;
    println!("ended in {} ms", begun.elapsed().as_millis());
    status
        .success()
        .then_some(())
        .ok_or_else(|| wrong("a bad end"))
}

/// With the pointer and the keyboard, as a person does it. The start menu is in the lower
/// left corner of the picture and opens with its first entry selected.
/// Chooses Browser in the start menu.
fn choose_browser(visit: &Visit, picture: Option<&str>) -> Result<()> {
    const BUTTON: u16 = 0x110;
    let motion = |dx, dy| Ask::Input(Input::Motion { dx, dy }).send(&visit.line);
    let press = |code| -> Result<()> {
        for value in [1, 0] {
            Ask::Input(Input::Key { code, value }).send(&visit.line)?;
        }
        Ok(())
    };
    motion(-4000, -4000)?;
    motion(50, 1044)?;
    press(BUTTON)?;
    visit.settle(3)?;
    // Editor, Pictures, Terminal, Browser.
    for _ in 0..4 {
        press(108)?;
    }
    visit.settle(1)?;
    if let Some(path) = picture {
        visit.save(path)?;
    }
    press(28)
}

fn end(mut visit: Visit) -> Result<()> {
    Ask::Close(End::Update).send(&visit.line)?;
    visit.until(|news| matches!(news, News::Ended(None)))?;
    visit.program.wait().map(|_| ())
}

fn browser(program: &str, path: &str) -> Result<()> {
    let mut visit = Visit::open(program)?;
    visit.first()?;
    visit.settle(3)?;
    choose_browser(&visit, Some(path))?;
    let took = visit.until(|news| matches!(news, News::NoBrowser))?;
    println!("Browser answered in {} ms", took.as_millis());
    end(visit)
}

/// For a `lumo-desktop` that has parts for a browser.
fn window(program: &str, path: &str) -> Result<()> {
    let windows = || -> Vec<i32> {
        let list = processes().into_iter();
        let list = list.filter(|p| p.user == USER && p.name == "browser-ui");
        list.map(|p| p.id).collect()
    };
    let mut visit = Visit::open(program)?;
    visit.first()?;
    visit.settle(3)?;
    let mut last = None;
    for (step, what) in ["opens", "comes to the front", "opens after a crash"]
        .iter()
        .enumerate()
    {
        choose_browser(&visit, None)?;
        let begun = Instant::now();
        while windows().is_empty() && begun.elapsed() < Duration::from_secs(10) {
            visit.change(Duration::from_millis(20))?;
        }
        println!(
            "{what}: the program is there after {} ms",
            begun.elapsed().as_millis()
        );
        visit.settle(4)?;
        visit.save(&path.replace('.', &format!("-{step}.")))?;
        let [now] = windows()[..] else {
            return Err(wrong(format!("{} windows", windows().len())));
        };
        if (last == Some(now)) != (step == 1) {
            return Err(wrong("another window than expected"));
        }
        last = Some(now);
        if step == 0 {
            // It fills the screen. Its button for the taskbar is at this place.
            for (dx, dy) in [(-4000, -4000), (1774, 30)] {
                Ask::Input(Input::Motion { dx, dy }).send(&visit.line)?;
            }
            for value in [1, 0] {
                let code = 0x110;
                Ask::Input(Input::Key { code, value }).send(&visit.line)?;
            }
            visit.settle(4)?;
            visit.save(&path.replace('.', "-away."))?;
        }
        if step == 1 {
            // SAFETY: a process of this guest that was just listed.
            unsafe { libc::kill(now, libc::SIGKILL) };
            visit.settle(2)?;
        }
    }
    end(visit)
}

fn crash(program: &str, part: &str) -> Result<()> {
    let mut visit = Visit::open(program)?;
    visit.first()?;
    visit.settle(2)?;
    let main = visit.program.id() as i32;
    let list = processes();
    let find = |test: &dyn Fn(&Process) -> bool| list.iter().find(|p| test(p)).map(|p| p.id);
    let id = match part {
        "base" => None,
        "program" => Some(main),
        "monitor" => find(&|p| p.parent == main),
        "helper" => find(&|p| p.user == USER && p.name == "bridge-guest"),
        "manager" => find(&|p| p.user == USER && p.name == "labwc"),
        _ => return Err(wrong("no such part")),
    };
    if part != "base" {
        let id = id.ok_or_else(|| wrong("that part isn't running"))?;
        // SAFETY: a process of this guest that was just listed.
        unsafe { libc::kill(id, libc::SIGKILL) };
    }
    if matches!(part, "base" | "program") {
        // The next desktop may be asked for at once. It has to wait for the old one.
        drop(visit.line);
        if part == "program" {
            visit.program.wait()?;
            let mut again = Visit::open(program)?;
            println!("opened again in {} ms", again.first()?.as_millis());
            drop(again.line);
            again.program.wait()?;
            return Ok(());
        }
        let status = visit.program.wait()?;
        return status
            .success()
            .then_some(())
            .ok_or_else(|| wrong("a bad end"));
    }
    visit.until(|news| matches!(news, News::Ended(Some(Why::Crashed))))?;
    visit.program.wait().map(|_| ())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let place = |text: &str| text.parse().map_err(|_| wrong("not a number"));
    match args[..] {
        [file, "read", at, count] => {
            let mut bytes = vec![0; place(count)? as usize];
            File::open(file)?.read_exact_at(&mut bytes, place(at)?)?;
            return io::stdout().write_all(&bytes);
        }
        [file, "write", at] => {
            let mut bytes = Vec::new();
            io::stdin().read_to_end(&mut bytes)?;
            let file = File::options().write(true).open(file)?;
            file.write_all_at(&bytes, place(at)?)?;
            return file.sync_all();
        }
        _ => {}
    }
    let before = traces()?;
    if before["processes"] != "0" || before["mounts"] != "0" {
        return Err(wrong("a desktop is open already"));
    }
    match args[..] {
        [program, "walk", path] => walk(program, path)?,
        [program, "browser", path] => browser(program, path)?,
        [program, "window", path] => window(program, path)?,
        [program, "crash", part] => crash(program, part)?,
        _ => {
            return Err(wrong(
                "visit PROGRAM walk PICTURE | browser PICTURE | window PICTURE | crash PART, visit FILE read AT COUNT | write AT",
            ));
        }
    }
    clean(&before)
}
