// SPDX-License-Identifier: GPL-2.0-or-later
//! The visit from Base's side, with a thread or a small script as the desktop's program.
use super::*;
use lumo_base::settings::Settings;
use lumo_line::desktop::{FRAME_BYTES, HOME, Job};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};

const LONG: Duration = Duration::from_secs(20);

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("lumo-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn script(&self, text: &str) -> PathBuf {
        let path = self.0.join("program");
        // Nobody can start a file that is open for writing. The child of a test beside this
        // one has our open files until its exec, so this process must not write it.
        let from = self.0.join("text");
        fs::write(&from, format!("#!/bin/sh\n{text}\n")).unwrap();
        let copied = Command::new("cp").args([&from, &path]).status();
        assert!(copied.unwrap().success());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    /// Every pixel is its own number, and the file is the one that `News` accepts.
    fn picture(&self) -> (File, File) {
        let path = self.0.join("picture");
        let mut file = File::create(&path).unwrap();
        let pixels: Vec<u8> = (0..WIDTH * HEIGHT)
            .flat_map(|n| (n | 0xff00_0000).to_ne_bytes())
            .collect();
        file.write_all(&pixels).unwrap();
        (file, File::open(path).unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn owner(program: &Path) -> (Owner, Receiver<crate::Event>) {
    let (events, news) = channel();
    let owner = Owner {
        program: program.into(),
        ..Owner::new(events)
    };
    (owner, news)
}

/// An owner with an open line to nobody, and the other end of that.
fn linked(ticket: u64) -> (Owner, UnixStream) {
    let (stream, other) = UnixStream::pair().unwrap();
    other.set_nonblocking(true).unwrap();
    let mut owner = owner(Path::new("/none")).0;
    owner.line = Some(Line {
        ticket,
        stream,
        is_visible: true,
        has_keys: false,
        access: None,
        makes_room: false,
        is_away: false,
        returns: None,
        leave: None,
    });
    (owner, other)
}

fn wish(ticket: u64, is_visible: bool) -> Option<DesktopWish> {
    Some(DesktopWish {
        ticket,
        is_visible,
        has_keys: false,
        access: Access::Nothing,
        leave: None,
    })
}

fn with_keys(ticket: u64) -> Option<DesktopWish> {
    wish(ticket, true).map(|wish| DesktopWish {
        has_keys: true,
        ..wish
    })
}

fn clock() -> (&'static str, String) {
    ("24", "UTC0".into())
}

fn asked(other: &UnixStream) -> Option<Ask> {
    match Ask::read(other) {
        Ok(ask) => Some(ask),
        Err(error) if error.kind() == ErrorKind::WouldBlock => None,
        Err(error) => panic!("{error}"),
    }
}

fn next(news: &Receiver<crate::Event>) -> Event {
    match news.recv_timeout(LONG) {
        Ok(crate::Event::Desktop(event)) => event,
        _ => panic!("no news of the desktop"),
    }
}

fn change(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn only_the_changed_rows_come_from_the_file() {
    let folder = Folder::new("desktop-rows");
    let (writer, file) = folder.picture();
    let pixel = |frame: &Frame, x: u32, y: u32| frame.row(x as usize, y as usize, 1)[0];
    let first = copy(&file, &[change(5, 5, 1, 1)], None).unwrap();
    for (x, y) in [(0, 0), (WIDTH - 1, 0), (0, 700), (WIDTH - 1, HEIGHT - 1)] {
        let number = (y * WIDTH + x) | 0xff00_0000;
        assert_eq!(pixel(&first, x, y), number);
    }

    let white = vec![0xff; FRAME_BYTES];
    writer.write_all_at(&white, 0).unwrap();
    let rects = [change(100, 20, 30, 2), change(120, 50, 40, 10)];
    let next = copy(&file, &rects, Some(&first)).unwrap();
    assert_eq!(next.damage_since(&first), (100, 20, 60, 40));
    for (x, y, is_new) in [
        (100, 20, true),
        (159, 59, true),
        (99, 20, false),
        (160, 59, false),
        (100, 19, false),
        (159, 60, false),
    ] {
        assert_eq!(pixel(&next, x, y) == u32::MAX, is_new, "{x} {y}");
    }
    let whole = copy(&file, &[change(0, 1000, WIDTH, 80)], Some(&next)).unwrap();
    assert_eq!(pixel(&whole, WIDTH - 1, HEIGHT - 1), u32::MAX);
    assert_ne!(pixel(&whole, 0, 999), u32::MAX);

    writer.set_len(FRAME_BYTES as u64 / 2).unwrap();
    let error = copy(&file, &rects[..1], Some(&whole)).is_err();
    assert!(!error, "the first half is still there");
    let error = copy(&file, &[change(0, 1000, WIDTH, 1)], Some(&whole)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
}

#[test]
fn news_reach_the_main_loop_until_the_last_one() {
    let folder = Folder::new("desktop-news");
    let (_writer, file) = folder.picture();
    let (stream, program) = UnixStream::pair().unwrap();
    let (events, news) = channel();
    let watcher = thread::spawn(move || watch(&events, 7, &stream));
    for word in [
        News::Picture(file),
        News::Changed(vec![change(0, 0, WIDTH, HEIGHT)]),
        News::Paused,
        News::Ended(Some(Why::NoMemory)),
    ] {
        word.write(&program).unwrap();
    }
    assert!(matches!(next(&news), Event::Picture(7, _)));
    assert!(matches!(next(&news), Event::News(7, News::Paused)));
    assert_eq!(watcher.join().unwrap().unwrap(), Some(Why::NoMemory));

    // A change without a picture makes no sense.
    let (stream, program) = UnixStream::pair().unwrap();
    News::Changed(vec![change(0, 0, 1, 1)])
        .write(&program)
        .unwrap();
    assert!(watch(&channel().0, 7, &stream).is_err());
}

#[test]
fn it_only_hears_what_is_new() {
    let (mut owner, program) = linked(7);
    owner.obey(wish(7, true), clock).unwrap();
    assert!(asked(&program).is_none());
    for (is_visible, ask) in [(false, Ask::Pause), (true, Ask::Resume)] {
        owner.obey(wish(7, is_visible), clock).unwrap();
        owner.obey(wish(7, is_visible), clock).unwrap();
        assert!(asked(&program) == Some(ask));
        assert!(asked(&program).is_none());
    }
    // Nobody wants it any more, so it sees the end of the line.
    owner.obey(None, clock).unwrap();
    let error = Ask::read(&program).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
}

#[test]
fn it_lets_go_of_the_keys_when_the_tv_takes_them_back() {
    let (mut owner, program) = linked(7);
    let press = Input::Key { code: 30, value: 1 };
    owner.pass_on(vec![Ask::Input(press)]).unwrap();
    assert!(asked(&program).is_none(), "it doesn't have the keys yet");
    owner.obey(with_keys(7), clock).unwrap();
    owner.pass_on(vec![Ask::Input(press)]).unwrap();
    assert!(asked(&program) == Some(Ask::Input(press)));
    for _ in 0..2 {
        owner.obey(wish(7, true), clock).unwrap();
        owner.pass_on(vec![Ask::Input(press)]).unwrap();
    }
    assert!(asked(&program) == Some(Ask::Input(Input::Cancel)));
    assert!(asked(&program).is_none());
    // A pause does that itself.
    owner.obey(with_keys(7), clock).unwrap();
    owner.obey(wish(7, false), clock).unwrap();
    assert!(asked(&program) == Some(Ask::Pause));
    assert!(asked(&program).is_none());
}

#[test]
fn it_hears_what_its_pages_may_reach_first_and_after_each_change() {
    let (mut owner, program) = linked(7);
    let with = |access| wish(7, false).map(|wish| DesktopWish { access, ..wish });
    // Also while it is paused.
    for access in [Access::Nothing, Access::InternetAndHome, Access::Nothing] {
        for _ in 0..2 {
            owner.allow(with(access)).unwrap();
        }
        assert!(asked(&program) == Some(Ask::Network(access)));
        assert!(asked(&program).is_none());
    }
    owner.allow(None).unwrap();
    owner.allow(wish(8, true)).unwrap();
    assert!(asked(&program).is_none());
}

#[test]
fn it_makes_room_once_and_only_while_nobody_sees_it() {
    let now = Instant::now();
    let mut tv = Tv::new(Settings::default(), now);
    let (mut owner, program) = linked(7);
    let memory = |ticket| Event::News(ticket, News::Memory(28));
    owner.hear(memory(7), &mut tv, now);
    assert!(asked(&program).is_none());
    for _ in 0..2 {
        owner.obey(wish(7, false), clock).unwrap();
        assert!(asked(&program) == Some(Ask::Pause));
        owner.hear(memory(6), &mut tv, now);
        owner.hear(memory(7), &mut tv, now);
        owner.hear(memory(7), &mut tv, now);
        assert!(asked(&program) == Some(Ask::Close(End::Memory)));
        assert!(asked(&program).is_none());
        owner.obey(wish(7, true), clock).unwrap();
        assert!(asked(&program) == Some(Ask::Resume));
    }
}

#[test]
fn a_desktop_on_the_storage_opens_like_any_other() {
    let now = Instant::now();
    let mut tv = Tv::new(Settings::default(), now);
    let (mut owner, program) = linked(7);
    owner.obey(wish(7, false), clock).unwrap();
    assert!(asked(&program) == Some(Ask::Pause));
    owner.hear(Event::News(6, News::Away(1, 1)), &mut tv, now);
    assert!(!owner.line.as_ref().unwrap().is_away);
    owner.hear(Event::News(7, News::Away(90, 2000)), &mut tv, now);
    assert!(owner.line.as_ref().unwrap().is_away);
    // Nothing closes it, so nothing is asked.
    assert!(asked(&program).is_none());
    owner.obey(wish(7, true), clock).unwrap();
    assert!(asked(&program) == Some(Ask::Resume));
    owner.hear(Event::News(7, News::Resumed), &mut tv, now);
    assert!(!owner.line.as_ref().unwrap().is_away);
}

#[test]
fn what_a_killed_desktop_has_left_goes_before_the_next_one() {
    let folder = Folder::new("tidy");
    let program = folder.script("[ \"$*\" = tidy ] && rm \"${0%/*}\"/swap.*");
    let (mut owner, news) = owner(&program);
    owner.folder = folder.0.clone();
    owner.tidy();
    assert_eq!(owner.running.strong_count(), 0, "nothing is left");
    fs::write(folder.0.join("swap.3"), "work").unwrap();
    owner.tidy();
    assert!(matches!(next(&news), Event::Done(0, None)));
    assert!(!folder.0.join("swap.3").exists());
    assert_eq!(owner.running.strong_count(), 0);
}

#[test]
fn it_hears_once_that_the_tv_turns_off_and_after_its_pause() {
    let (mut owner, program) = linked(7);
    let with = |leave| wish(7, false).map(|wish| DesktopWish { leave, ..wish });
    let close = DesktopLeave::Close(End::Timer);
    owner.obey(with(Some(close)), clock).unwrap();
    assert!(asked(&program) == Some(Ask::Pause));
    for (leave, ask) in [
        (Some(close), Some(Ask::Close(End::Timer))),
        (None, None),
        (Some(close), Some(Ask::Close(End::Timer))),
        (
            Some(DesktopLeave::GiveUp),
            Some(Ask::Choose(Decision::CloseAnyway)),
        ),
    ] {
        owner.close(with(leave)).unwrap();
        owner.close(with(leave)).unwrap();
        assert!(asked(&program) == ask);
        assert!(asked(&program).is_none());
    }
    // It goes on when somebody wants to save.
    owner.obey(wish(7, true), clock).unwrap();
    assert!(asked(&program) == Some(Ask::Resume));
}

#[test]
fn a_program_that_does_not_listen_loses_its_line() {
    let (mut owner, program) = linked(7);
    // A child of another test can hold a copy for a moment, so closing it is not enough.
    program.shutdown(Shutdown::Both).unwrap();
    assert_eq!(owner.obey(wish(7, false), clock), Err(Why::Crashed));
    assert!(owner.line.is_none());
}

#[test]
fn a_program_that_dies_or_is_missing_says_so_and_can_start_again() {
    let folder = Folder::new("desktop-dies");
    for (program, expected) in [
        (folder.script("exit 1"), Why::Crashed),
        (folder.0.join("nothing"), Why::NotInstalled),
    ] {
        let (mut owner, news) = owner(&program);
        for ticket in [1, 2] {
            owner.obey(wish(ticket, true), clock).unwrap();
            assert!(
                matches!(next(&news), Event::Ended(t, Some(why)) if t == ticket && why == expected)
            );
            assert_eq!(owner.running.strong_count(), 0);
            owner.line = None;
        }
    }
}

#[test]
fn the_menu_knows_the_files_that_a_visit_has_made() {
    let folder = Folder::new("desktop-files");
    let now = Instant::now();
    let mut tv = Tv::new(Settings::default(), now);
    let mut owner = Owner {
        folder: folder.0.clone(),
        ..owner(&folder.script("exit 0")).0
    };
    owner.follow(&mut tv, now);
    assert!(tv.desktop().has_program && !tv.desktop().has_files);
    fs::write(folder.0.join(HOME), "").unwrap();
    owner.hear(Event::Ended(7, None), &mut tv, now);
    assert!(tv.desktop().has_files);
}

#[test]
fn the_next_one_waits_until_the_last_one_has_gone() {
    let folder = Folder::new("desktop-waits");
    let words = folder.0.join("words");
    // It ends with its standard input, as the real one does.
    let program = folder.script(&format!(
        "echo \"$@\" >> '{}'\ncat > /dev/null\nsleep .3",
        words.display()
    ));
    let (mut owner, news) = owner(&program);
    owner.obey(wish(1, true), clock).unwrap();
    let begun = Instant::now();
    while !words.exists() && begun.elapsed() < LONG {
        thread::sleep(Duration::from_millis(5));
    }
    owner.obey(wish(2, true), clock).unwrap();
    assert!(owner.line.is_none(), "the first one still has the files");
    assert!(matches!(next(&news), Event::Ended(1, _)));
    owner.obey(wish(2, true), clock).unwrap();
    assert!(owner.line.is_some());
    while fs::read_to_string(&words).unwrap().lines().count() < 2 && begun.elapsed() < LONG {
        thread::sleep(Duration::from_millis(5));
    }
    owner.end();
    owner.wait();
    assert_eq!(owner.running.strong_count(), 0);
    assert_eq!(
        fs::read_to_string(&words).unwrap(),
        format!("open {PROTOCOL} 1280 us  24 UTC0\n").repeat(2)
    );
}

#[test]
fn a_job_answers_with_its_status_and_the_desktop_waits_for_it() {
    let folder = Folder::new("work");
    let program = folder.script(
        "[ \"$1$#\" = install1 ] || exit 1\necho 7\necho nonsense\necho 300\n\
         read line < \"${0%/*}/go\"\necho 100\nexit 30",
    );
    let go = folder.0.join("go");
    let made = Command::new("mkfifo").arg(&go).status();
    assert!(made.unwrap().success());
    let (mut owner, news) = owner(&program);
    owner.work(7, Job::Install);
    assert!(owner.obey(wish(8, true), clock).is_ok());
    assert!(owner.line.is_none(), "it would open the same files");
    let progress = |percent| {
        let Event::Progress(7, found) = next(&news) else {
            panic!("something else came first");
        };
        assert_eq!(found, percent);
    };
    progress(7);
    // A power cut would do no harm now, so nobody waits.
    let begun = Instant::now();
    owner.wait();
    assert!(begun.elapsed() < LAST / 2);
    fs::write(&go, "\n").unwrap();
    progress(100);
    let Event::Done(7, outcome) = next(&news) else {
        panic!("something else came first");
    };
    assert_eq!(outcome, Some(Outcome::Installed));
    assert_eq!(owner.running.strong_count(), 0);

    owner.work(9, Job::Repair);
    assert!(matches!(next(&news), Event::Done(9, None)));
    assert!(!owner.may_cut);
}
