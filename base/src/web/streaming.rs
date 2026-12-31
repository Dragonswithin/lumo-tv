// SPDX-License-Identifier: GPL-2.0-or-later
//! One visit to a streaming app: starts `lumo-streaming`, gives it a way to the TV's player and
//! hears when its first picture is on the screen. `lumo_line::streaming` has what both agree on.
//! The app's description says which program it needs, and with it whose keys open its films.
//!
//! The program draws on the layer below the menu, in the same frames as the Cast receiver. So a
//! visit first waits until the receiver is gone. `Player::streams` keeps it away until the program
//! of the visit has been reaped.
use super::{Event, Visit, child};
use lumo_base::note;
use lumo_base::worker::{Job, MovieSource};
use lumo_line::cast::media::Link;
use lumo_line::cast::memory::Memory;
use lumo_line::cast::seal::{Keys, Opener};
use lumo_line::streaming::{App, MEDIA, OPEN, OPENER, PICTURES, PROGRAM};
use lumo_line::web::{self, Message};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

/// How long the receiver may take to end. `parts` kills it before that.
const RECEIVER: Duration = Duration::from_secs(10);
/// How long the program may take from the end of its output to its own.
pub(super) const LAST: Duration = Duration::from_secs(1);

/// What a visit needs of the rest of Base.
#[derive(Clone)]
pub(crate) struct Chips {
    jobs: Sender<Job>,
    /// Whether the Cast receiver still runs, see `Parts::receiver_runs`.
    receiver: Arc<AtomicBool>,
}

impl Chips {
    pub(crate) fn new(jobs: Sender<Job>, receiver: Arc<AtomicBool>) -> Self {
        Self { jobs, receiver }
    }

    /// Wait for the receiver. False if nobody waits for the app any more.
    fn are_free(&self, keys: &Visit) -> Result<bool> {
        let late = Instant::now() + RECEIVER;
        while self.receiver.load(Ordering::Relaxed) {
            if keys.is_over() {
                return Ok(false);
            }
            if Instant::now() >= late {
                return Err(Error::new(
                    ErrorKind::TimedOut,
                    "the Cast receiver still runs",
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(!keys.is_over())
    }
}

/// The streaming apps on this TV, for both browsers. A web app of the same name comes first.
pub(super) fn installed(web: &[web::App]) -> Vec<App> {
    let mut apps = lumo_line::streaming::installed();
    apps.retain(|app| web.iter().all(|other| other.id != app.id));
    apps
}

/// The keys for the films of an app.
fn whose_keys(id: &str) -> Keys {
    let apps = lumo_line::streaming::installed();
    let app = apps.into_iter().find(|app| app.id == id);
    match app.is_some_and(|app| app.has_playready()) {
        true => Keys::PlayReady,
        false => Keys::Widevine,
    }
}

/// Stay with the app until its end. True if it has closed itself or somebody has left it.
/// Its pages have the clocks of `zone`, see `Tv::zone_for_pages`.
pub(super) fn visit(
    events: &Sender<crate::Event>,
    chips: Option<Chips>,
    ticket: u64,
    (id, zone): (&str, Option<String>),
    keys: Visit,
) -> Result<bool> {
    let start = Instant::now();
    let chips = chips.ok_or(ErrorKind::NotConnected)?;
    if !chips.are_free(&keys)? {
        return Ok(true);
    }
    let (base, media) = UnixStream::pair()?;
    let (memory, pictures) = Memory::new()?;
    let link = Link::new(base)?.sharing(memory);
    // The way to have the pictures of a protected movie opened, as for the Cast receiver.
    let (opener, helpers) = match Opener::pair() {
        Ok((opener, file)) => (Some(opener.with(whose_keys(id))), Some(file)),
        Err(error) => {
            note!("Streaming app: no protected movies: {error}");
            (None, None)
        }
    };
    let job = Job::Media(MovieSource::Streaming, link, opener);
    let sent = chips.jobs.send(job);
    sent.map_err(|_| ErrorKind::BrokenPipe)?;
    let mut files = vec![media.as_raw_fd(), pictures.as_raw_fd()];
    let mut command = Command::new(PROGRAM);
    command
        .args([OPEN, id])
        .env_clear()
        .env(MEDIA, files[0].to_string())
        .env(PICTURES, files[1].to_string())
        .envs(zone.map(|zone| ("TZ", zone)))
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(file) = &helpers {
        command.env(OPENER, file.as_raw_fd().to_string());
        files.push(file.as_raw_fd());
    }
    child::end_with_us(&mut command);
    leave_open(&mut command, files);
    let mut child = command.spawn()?;
    // The program has them now, so the player can see its end.
    drop((media, pictures, helpers));
    let input = child.stdin.take().ok_or(ErrorKind::BrokenPipe)?;
    let output = child.stdout.take().ok_or(ErrorKind::BrokenPipe)?;
    let events = events.clone();
    let reader = thread::Builder::new()
        .name("streaming app".into())
        .spawn(move || listen(output, &events, ticket, start));
    let mut end = None;
    if let Ok(reader) = reader {
        child::pass_keys(&keys, input, &mut child, || reader.is_finished());
        if !keys.is_over() {
            end = child::wait(&mut child, LAST)?;
        }
    }
    let is_left = keys.is_over();
    // A key that comes now ends the visit on the screen at once.
    drop(keys.receive);
    child::end(child)?;
    if let Some(end) = end.filter(|end| !end.success()) {
        note!("A streaming app has failed: {end}");
    }
    Ok(is_left || end.is_some_and(|end| end.success()))
}

/// These files keep their numbers in the program. No other one that starts in this moment gets them.
fn leave_open(command: &mut Command, files: Vec<RawFd>) {
    // SAFETY: the new process only asks the kernel for something and uses no memory.
    unsafe {
        command.pre_exec(move || {
            for &file in &files {
                if libc::fcntl(file, libc::F_SETFD, 0) < 0 {
                    return Err(Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

/// Until the program ends or says anything that a streaming app may not say.
fn listen(mut output: impl Read, events: &Sender<crate::Event>, ticket: u64, start: Instant) {
    let mut is_first = true;
    while let Ok(message @ Message::Below) = Message::read(&mut output) {
        if std::mem::take(&mut is_first) {
            let time = start.elapsed().as_millis();
            note!("Streaming app: first picture after {time} ms");
        }
        // Nobody waits for the answer, because nothing of the picture comes this way.
        let event = Event::FromView(ticket, message, sync_channel(1).0);
        if events.send(crate::Event::Web(event)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::Player;
    use std::sync::mpsc::channel;

    fn visit() -> (Player, Visit) {
        let mut player = Player::new(channel().0);
        let visit = player.queue(1, None).unwrap().unwrap();
        (player, visit)
    }

    #[test]
    fn a_visit_waits_for_the_receiver_but_not_when_nobody_wants_it_any_more() {
        let receiver = Arc::new(AtomicBool::new(true));
        let chips = Chips::new(channel().0, receiver.clone());
        let (player, keys) = visit();
        let start = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(60));
                receiver.store(false, Ordering::Relaxed);
            });
            assert!(chips.are_free(&keys).unwrap());
        });
        assert!(start.elapsed() >= Duration::from_millis(60));
        receiver.store(true, Ordering::Relaxed);
        drop(player);
        assert!(!chips.are_free(&keys).unwrap());
    }

    #[test]
    fn only_the_word_about_the_layer_below_counts() {
        let (events, heard) = channel();
        // The first word is right. The second one is for a web app, which shows its pictures here.
        listen(&b"LWS1LWB1LWS1"[..], &events, 7, Instant::now());
        drop(events);
        let heard: Vec<_> = heard.iter().collect();
        assert!(matches!(
            heard[..],
            [crate::Event::Web(Event::FromView(7, Message::Below, _))]
        ));
    }

    #[test]
    fn the_program_gets_its_files_and_nobody_else_does() {
        let (media, other) = UnixStream::pair().unwrap();
        let files = [media.as_raw_fd(), other.as_raw_fd()];
        let look = format!(
            "[ -S /proc/self/fd/{} ] && [ -S /proc/self/fd/{} ]",
            files[0], files[1]
        );
        let run = |leave: bool| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", &look]);
            if leave {
                leave_open(&mut command, files.to_vec());
            }
            command.status().unwrap().success()
        };
        assert!(run(true) && !run(false));
    }
}
