// SPDX-License-Identifier: GPL-2.0-or-later
//! The optional browser never owns the display or a key device. A single
//! reader waits for its complete frames away from the TV loop. There can
//! be at most one unacknowledged frame and sixteen commands waiting here.
//! The films of an app come through a `door` of their own. `work` installs, updates and
//! removes apps for the menu, and gets the engine ready while Hub is open. `pace` writes into the
//! log where the time of a start went, and `page` gives the page to somebody who asks for it.
//!
//! `streaming` has the visits to streaming apps. They run in another program that needs the screen
//! layer for itself, but take their turn with the web apps here. `child` starts and ends the
//! process of either.
mod child;
mod door;
mod pace;
mod page;
mod streaming;
mod work;

pub(crate) use door::Door;
use lumo_base::clients::FOLDER;
use lumo_base::dolby;
use lumo_base::note;
use lumo_base::tv::{Package, PackageEnd, Tv};
use lumo_line::streaming::{self as services, Browser};
use lumo_line::web::{self, EXTRAS, Input, Message, PROGRAM};
use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, sync_channel};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};
pub(crate) use streaming::Chips;

// This marker is an ordinary, receipt-covered file of the installed
// package. Never look in a page, private browser data or a remote URL.
fn keep_awake(root: &Path, id: &str) -> bool {
    if !web::valid_id(id) {
        return false;
    }
    let app = root.join(web::APPS).join(id);
    let assets = app.join("assets");
    [&app, &assets]
        .iter()
        .all(|dir| dir.symlink_metadata().is_ok_and(|m| m.is_dir()))
        && assets
            .join("lumo-keep-awake")
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == 0)
}

pub enum Event {
    FromView(u64, Message, SyncSender<()>),
    /// An app brings films, see `door`.
    Film(u64, UnixStream),
    /// With whether the app has closed itself, which needs no words.
    Closed(u64, bool),
    Forgot(u64, bool),
    /// `work` is over, with the apps that are installed now.
    Worked(u64, PackageEnd, Option<Vec<Package>>),
}
impl Event {
    /// The answer is the connection of an app that may play.
    pub fn apply(self, tv: &mut Tv, now: Instant) -> Option<UnixStream> {
        match self {
            Self::Film(ticket, film) => return tv.web_may_play(ticket).then_some(film),
            Self::FromView(ticket, message, ack) => {
                match message {
                    Message::Picture(frame) => tv.web_picture(ticket, frame),
                    Message::Keyboard { secret } => tv.web_begin_entry(ticket, secret),
                    Message::BackInside(available) => tv.web_back_inside(ticket, available),
                    Message::Below => tv.web_below(ticket),
                }
                let _ = ack.try_send(());
            }
            Self::Closed(ticket, true) => tv.web_left(ticket),
            Self::Closed(ticket, false) => tv.web_stopped(ticket, now),
            Self::Forgot(ticket, ok) => tv.forget_result(ticket, ok, now),
            Self::Worked(ticket, end, installed) => {
                tv.packages_found(installed);
                tv.package_done(ticket, &end, now);
            }
        }
        None
    }
}

/// Down into the measured twelve-title shelf, then eleven moves
/// across it. Even when the worker is busy, OK must land on that
/// title. Keep four more places for OK, Back, text and Cancel.
const ARROWS: usize = 12;
const CAPACITY: usize = ARROWS + 4;

struct Keys {
    ticket: u64,
    // Invalidate the backlog before disconnecting the sender.
    queued: Arc<AtomicUsize>,
    send: SyncSender<Input>,
    waiting: Option<Receiver<Input>>,
}

impl Keys {
    fn new(ticket: u64) -> Self {
        let (send, receive) = sync_channel(CAPACITY);
        Self {
            ticket,
            queued: Arc::default(),
            send,
            waiting: Some(receive),
        }
    }

    fn push(&self, key: Input) -> bool {
        if matches!(key, Input::Key(b'U' | b'D' | b'L' | b'R'))
            && self.queued.load(Ordering::Relaxed) >= ARROWS
        {
            return true;
        }
        // One producer. Count before sending, since the worker can take
        // the key immediately. The channel itself synchronizes the data.
        self.queued.fetch_add(1, Ordering::Relaxed);
        self.send.try_send(key).is_ok()
    }
}

struct Visit {
    receive: Receiver<Input>,
    queued: Weak<AtomicUsize>,
    /// Keep the next visit waiting until this one's child is reaped.
    _running: Arc<()>,
}

impl Visit {
    fn next(&self, timeout: Duration) -> Result<Input, RecvTimeoutError> {
        let key = self.receive.recv_timeout(timeout)?;
        // Dropping a sender normally leaves its backlog readable. Do
        // not drain the previous keyboard's text after changing tickets.
        let queued = self
            .queued
            .upgrade()
            .ok_or(RecvTimeoutError::Disconnected)?;
        queued.fetch_sub(1, Ordering::Relaxed);
        Ok(key)
    }

    /// Nobody waits for this app any more.
    fn is_over(&self) -> bool {
        self.queued.strong_count() == 0
    }
}

pub struct Player {
    events: Sender<super::Event>,
    current: Option<Keys>,
    running: Weak<()>,
    /// Alive while `lumo-web ready` runs.
    getting_ready: Weak<()>,
    /// The apps that the menu knows about. The outer None is before the first look.
    listed: Option<Option<Vec<web::App>>>,
    /// Without it, no streaming app opens.
    chips: Option<Chips>,
    /// Whether the last visit was one to a streaming app.
    is_streaming: bool,
}
impl Player {
    pub fn new(events: Sender<super::Event>) -> Self {
        Self {
            events,
            current: None,
            running: Weak::new(),
            getting_ready: Weak::new(),
            listed: None,
            chips: None,
            is_streaming: false,
        }
    }

    pub fn with(self, chips: Chips) -> Self {
        let chips = Some(chips);
        Self { chips, ..self }
    }

    /// Whether a streaming app needs the screen layer, or has not given it back yet. The Cast
    /// receiver has to rest until then.
    pub fn streams(&self, tv: &Tv) -> bool {
        tv.streaming_open() || self.is_streaming && self.running.strong_count() != 0
    }

    fn queue(&mut self, ticket: u64, key: Option<Input>) -> Result<Option<Visit>, ()> {
        if self
            .current
            .as_ref()
            .is_some_and(|keys| keys.ticket != ticket)
        {
            self.current = None;
        }
        let keys = self.current.get_or_insert_with(|| Keys::new(ticket));
        if key.is_some_and(|key| !keys.push(key)) {
            // The receiver is gone or even the reserved places are full.
            // Close visibly instead of silently losing a keyboard action.
            self.current = None;
            return Err(());
        }
        // The old worker sends Closed after dropping Visit. That event
        // calls follow again even if the owner presses no further keys.
        if self.running.strong_count() != 0 {
            return Ok(None);
        }
        let Some(receive) = keys.waiting.take() else {
            return Ok(None);
        };
        let running = Arc::new(());
        self.running = Arc::downgrade(&running);
        Ok(Some(Visit {
            receive,
            queued: Arc::downgrade(&keys.queued),
            _running: running,
        }))
    }

    pub fn follow(&mut self, tv: &mut Tv) {
        if let Some((ticket, id)) = tv.forget_command() {
            // Verification and the durable unlink must stay off the TV loop.
            let events = self.events.clone();
            if thread::Builder::new()
                .name("forget sign-in".into())
                .spawn(move || {
                    let ok = Command::new(PROGRAM)
                        .args(["forget", &id])
                        .env_clear()
                        .current_dir("/")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|status| status.success());
                    let _ = events.send(super::Event::Web(Event::Forgot(ticket, ok)));
                })
                .is_err()
            {
                tv.forget_result(ticket, false, Instant::now());
            }
        }
        // The first time for the menu, which can open before the Hub.
        let is_hub_open = tv.needs_web_offers();
        if self.listed.is_none() || is_hub_open {
            if self.listed.is_none() {
                tv.packages_online(work::online(Path::new(EXTRAS)));
            }
            let list = work::listed();
            if self.listed.as_ref() != Some(&list) {
                let installed = |list: &Vec<_>| work::installed(Path::new(EXTRAS), list);
                tv.packages_found(list.as_ref().map(installed));
                self.listed = Some(list.clone());
            }
            let services = streaming::installed(list.as_deref().unwrap_or_default());
            let has_apps = list.iter().flatten().any(|app| app.enabled)
                || services.iter().any(|app| app.browser == Browser::Lumo);
            let kept = services
                .iter()
                .filter(|app| lumo_line::streaming::has_kept(app));
            tv.streaming_kept(kept.map(|app| app.id.clone()).collect());
            tv.streaming_found(services);
            tv.web_offers(list.as_deref());
            if is_hub_open && has_apps {
                self.get_ready();
            }
        }
        self.work(tv);
        let Some((ticket, id, key)) = tv.web_command() else {
            self.current = None;
            return;
        };
        let keys = match self.queue(ticket, key) {
            Ok(Some(keys)) => keys,
            Ok(None) => return,
            Err(()) => return tv.web_stopped(ticket, Instant::now()),
        };
        let name = id.to_owned();
        self.is_streaming = tv.streaming_open();
        if keep_awake(Path::new(EXTRAS), &name) {
            tv.web_keep_awake(ticket);
        }
        let events = self.events.clone();
        let chips = self.is_streaming.then(|| self.chips.clone());
        let may_close_itself = tv.may_close_itself();
        let zone = tv.zone_for_pages();
        let task = thread::Builder::new()
            .name("web visit".into())
            .spawn(move || {
                let end = match chips {
                    Some(chips) => streaming::visit(&events, chips, ticket, (&name, zone), keys),
                    None => visit(&events, ticket, (&name, zone), keys, may_close_itself),
                };
                let is_over = end.unwrap_or(false);
                let _ = events.send(super::Event::Web(Event::Closed(ticket, is_over)));
            });
        if task.is_err() {
            self.current = None;
            tv.web_stopped(ticket, Instant::now())
        }
    }
}

/// What our player can do that it could not when apps got their first films, in words for the engine.
/// An engine from before that does not look, and a later one offers a page only what is here.
fn learned() -> &'static str {
    match dolby::is_ready() {
        true => "vp8 dolby-vision video-counts",
        false => "vp8 video-counts",
    }
}

/// Stay with the app until its end. True if somebody has left it or it has closed itself. Only an app
/// of the streaming list may do that, so the end of any other one is a failure. Its pages have the
/// clocks of `zone`, see `Tv::zone_for_pages`.
fn visit(
    events: &Sender<super::Event>,
    ticket: u64,
    (id, zone): (&str, Option<String>),
    keys: Visit,
    may_close_itself: bool,
) -> io::Result<bool> {
    if keys.is_over() {
        return Ok(may_close_itself);
    }
    let films = events.clone();
    let take = move |film| {
        let film = super::Event::Web(Event::Film(ticket, film));
        films.send(film).is_ok()
    };
    // Without it, the app only plays no films.
    let door = Door::open(&Path::new(FOLDER).join("film"), door::PAGE, take)
        .inspect_err(|error| note!("no films in this app: {error}"));
    let mut command = Command::new(PROGRAM);
    command
        .args(["open", id])
        .env_clear()
        .envs(door.iter().map(|door| ("LUMO_WEB_MOVIE", door.path())))
        .env("LUMO_WEB_MOVIE_ALSO", learned())
        .env("LUMO_WEB_REGIONS", "1")
        .env("LUMO_WEB_MOTION", "1")
        .envs(zone.map(|zone| ("TZ", zone)))
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    child::end_with_us(&mut command);
    // Only the pages of streaming services, and nobody's own apps.
    let mut page = may_close_itself
        .then(|| page::Page::find(services::FOLDER))
        .flatten();
    let shown = page.as_ref().map(|page| page.last.clone());
    let start = pace::Start::now();
    let mut child = command.spawn()?;
    let launcher = child.id();
    let input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let frames = events.clone();
    let reader = thread::Builder::new()
        .name("web frames".into())
        .spawn(move || {
            let (ack, done) = sync_channel(1);
            let mut last = None;
            let mut start = Some(start);
            while let Ok(message) = Message::following(&mut output, last.as_ref()) {
                let is_picture = matches!(message, Message::Picture(_));
                let first = start.take_if(|_| is_picture).map(pace::Start::ends);
                if let Message::Picture(frame) = &message {
                    last = Some(frame.clone());
                    if let Some(shown) = &shown {
                        shown.is(frame);
                    }
                }
                if frames
                    .send(super::Event::Web(Event::FromView(
                        ticket,
                        message,
                        ack.clone(),
                    )))
                    .is_err()
                    || done.recv_timeout(Duration::from_secs(5)).is_err()
                {
                    break;
                }
                // The picture is on its way to the screen by now.
                if let Some(first) = first {
                    first.tell(launcher);
                }
            }
        });
    let mut end = None;
    if let Ok(reader) = reader {
        child::pass_keys(&keys, input, &mut child, || {
            if let Some(page) = &mut page {
                page.follow();
            }
            reader.is_finished()
        });
        if !keys.is_over() {
            end = child::wait(&mut child, streaming::LAST)?;
            // The only trace of a page that has crashed. `lumo-web` ends with the app's own number.
            match end {
                Some(end) => note!("Web app: {id} has ended by itself, {end}"),
                None => note!("Web app: {id} has stopped answering"),
            }
        }
    }
    let is_left = keys.is_over() || end.is_some_and(|end| end.success());
    // A key that comes now ends the visit on the screen at once.
    drop(keys.receive);
    child::end(child)?;
    Ok(may_close_itself && is_left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_awake_only_reads_an_empty_regular_marker_inside_the_app() {
        use std::{env, fs};
        let root = env::temp_dir().join(format!("lumo-web-awake-{}", std::process::id()));
        let folder = root.join(web::APPS).join("clock").join("assets");
        fs::create_dir_all(&folder).unwrap();
        let marker = folder.join("lumo-keep-awake");
        assert!(!keep_awake(&root, "clock"));
        fs::write(&marker, b"").unwrap();
        assert!(keep_awake(&root, "clock"));
        assert!(!keep_awake(&root, "../clock"));
        fs::write(&marker, b"x").unwrap();
        assert!(!keep_awake(&root, "clock"));
        fs::remove_file(&marker).unwrap();
        fs::write(folder.join("other"), b"").unwrap();
        std::os::unix::fs::symlink("other", &marker).unwrap();
        assert!(!keep_awake(&root, "clock"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_web_sink_can_recognize_the_count_offer() {
        assert!(
            learned()
                .split_ascii_whitespace()
                .any(|word| word == "video-counts")
        );
    }

    fn player() -> Player {
        Player::new(std::sync::mpsc::channel().0)
    }

    fn waiting(player: &mut Player, ticket: u64, key: Input) {
        assert!(matches!(player.queue(ticket, Some(key)), Ok(None)));
    }

    #[test]
    fn reach_last_movie_before_accepting_it() {
        let mut player = player();
        let visit = player.queue(1, None).unwrap().unwrap();
        // A busy worker must still open the last title on the row.
        let row = b"DRRRRRRRRRRRO";
        for &key in row {
            waiting(&mut player, 1, Input::Key(key));
        }
        for &key in row {
            assert_eq!(visit.next(Duration::ZERO), Ok(Input::Key(key)), "{key}");
        }
        assert_eq!(visit.next(Duration::ZERO), Err(RecvTimeoutError::Timeout));
    }

    #[test]
    fn arrow_bursts_leave_room_for_keyboard_back_and_ok_in_order() {
        let mut player = player();
        let visit = player.queue(1, None).unwrap().unwrap();
        for _ in 0..3 {
            let arrows = (*b"UDLR").map(Input::Key);
            for key in arrows.iter().cycle().take(100) {
                waiting(&mut player, 1, key.clone());
            }
            let actions = [
                Input::Text("sample".into()),
                Input::Key(b'O'),
                Input::Cancel,
                Input::Key(b'B'),
            ];
            for key in &actions {
                waiting(&mut player, 1, key.clone());
                waiting(&mut player, 1, Input::Key(b'R'));
            }
            for key in arrows.into_iter().cycle().take(ARROWS).chain(actions) {
                assert_eq!(visit.next(Duration::ZERO), Ok(key));
            }
            assert_eq!(visit.next(Duration::ZERO), Err(RecvTimeoutError::Timeout));
        }
    }

    #[test]
    fn an_undeliverable_action_ends_only_its_visit() {
        let mut player = player();
        let visit = player.queue(1, None).unwrap().unwrap();
        for _ in 0..CAPACITY {
            waiting(&mut player, 1, Input::Key(b'O'));
        }
        assert!(player.queue(1, Some(Input::Cancel)).is_err());
        assert!(player.current.is_none());
        assert_eq!(
            visit.next(Duration::ZERO),
            Err(RecvTimeoutError::Disconnected)
        );
        drop(visit);

        let next = player.queue(2, None).unwrap().unwrap();
        drop(next);
        assert!(player.queue(2, Some(Input::Key(b'B'))).is_err());
        assert!(player.current.is_none());
    }

    #[test]
    fn a_rapid_reopen_waits_for_reaping_and_discards_obsolete_entries() {
        let mut player = player();
        let old = player
            .queue(1, Some(Input::Text("first".into())))
            .unwrap()
            .unwrap();
        // Leaving an app closes its channel. An unread entry must be
        // discarded even though the channel was still holding it.
        player.current = None;
        assert_eq!(
            old.next(Duration::ZERO),
            Err(RecvTimeoutError::Disconnected)
        );
        waiting(&mut player, 2, Input::Text("second".into()));
        drop(old.receive);
        // The child still holds its browser lease. No new worker yet.
        waiting(&mut player, 3, Input::Key(b'O'));
        waiting(&mut player, 3, Input::Text("third".into()));
        drop(old._running);
        // The old Closed event wakes follow. Only one worker starts,
        // even if another event arrives before the first picture.
        let new = player.queue(3, None).unwrap().unwrap();
        assert!(matches!(player.queue(3, None), Ok(None)));
        assert_eq!(new.next(Duration::ZERO), Ok(Input::Key(b'O')));
        assert_eq!(new.next(Duration::ZERO), Ok(Input::Text("third".into())));
        assert_eq!(new.next(Duration::ZERO), Err(RecvTimeoutError::Timeout));
    }
}
