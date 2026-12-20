// SPDX-License-Identifier: GPL-2.0-or-later
//! Native installation, permission checks and media handoff for local pages.
mod runtime;
mod store;
use crate::{
    Event, Result,
    tv::{APPS, BROWSER, JELLYFIN, Key, Library, Page, Tv, WATCHLIST},
};
pub use runtime::Reply;
use runtime::{Action, Frame};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, mpsc::SyncSender},
    time::{Duration, Instant},
};
use store::{Stage, Store};

const BAD: &str = "The app requested an unavailable action.";
const CLOSED: &str = "The page stopped responding.";
const EMPTY: &str = "Start the lab with make run-jellyfin to connect.";
const STEP: Duration = Duration::from_millis(125);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Page,
    Jellyfin,
    Watchlist,
}

impl Origin {
    fn name(self) -> &'static str {
        match self {
            Self::Page => "Browser",
            Self::Jellyfin => "Jellyfin",
            Self::Watchlist => "Watchlist",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Install,
    Cancel,
    Restore,
    Uninstall,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct State {
    pub enabled: bool,
    pub version: u8,
    pub watchlist: bool,
    pub offline: bool,
    pub size: usize,
    pub notice: Option<&'static str>,
    pub progress: Option<u8>,
    pub row: usize,
    pub confirm: bool,
    pub frame: Option<Arc<Frame>>,
    pub problem: Option<&'static str>,
    pub home_at: Option<Instant>,
    change: Option<Change>,
    input: Vec<Value>,
}

impl State {
    pub fn current_version(&self) -> u8 {
        if self.offline {
            u8::from(self.watchlist)
        } else {
            self.version
        }
    }

    pub fn selecting(&self) -> bool {
        self.frame
            .as_ref()
            .and_then(|f| f.rows.get(f.focus))
            .is_some_and(|r| r.input)
    }

    pub fn text(&mut self, text: &str) -> bool {
        if !self.selecting() || !runtime::printable(text, 24) || !self.input.is_empty() {
            return false;
        }
        self.input.push(json!({"type":"text","value":text}));
        true
    }

    pub fn key(&mut self, key: Key) {
        let key = match key {
            Key::Left => "ArrowLeft",
            Key::Right => "ArrowRight",
            Key::Up => "ArrowUp",
            Key::Down => "ArrowDown",
            Key::Ok => "Enter",
            _ => return,
        };
        if self.input.len() < 16 {
            self.input.push(json!({"type":"key","key":key}));
        }
    }
}

pub fn manage(tv: &mut Tv, key: Key) {
    let s = &mut tv.apps;
    if s.change.is_some() {
        return;
    }
    if s.progress.is_some() {
        if key == Key::Back {
            s.change = Some(Change::Cancel);
        }
        return;
    }
    let end = if s.confirm {
        1
    } else if s.current_version() != 0 {
        if s.offline { 1 } else { 2 }
    } else {
        0
    };
    match key {
        Key::Left | Key::Right if !s.confirm => {
            s.offline = key == Key::Right;
            s.notice = None;
            s.row = 0;
        }
        Key::Up => s.row = s.row.saturating_sub(1),
        Key::Down => s.row = (s.row + 1).min(end),
        Key::Ok | Key::Back if s.confirm => {
            if key == Key::Ok && s.row == 1 {
                s.change = Some(Change::Uninstall);
            }
            s.confirm = false;
            s.row = if s.offline { 1 } else { 2 };
        }
        Key::Back => {
            tv.focus = APPS;
            tv.page = Page::Home;
            s.notice = None;
        }
        Key::Ok if s.current_version() == 0 => s.change = Some(Change::Install),
        Key::Ok if s.row == 0 => {
            tv.focus = if s.offline { WATCHLIST } else { JELLYFIN };
            tv.page = Page::Opening;
        }
        Key::Ok if s.row == 1 && !s.offline => {
            s.change = Some(if s.version == 2 {
                Change::Restore
            } else {
                Change::Install
            });
        }
        Key::Ok => {
            s.confirm = true;
            s.row = 0;
        }
        _ => {}
    }
}

fn library(lib: &Library, restore: bool) -> Value {
    let films: Vec<_> = lib
        .titles
        .iter()
        .map(|film| {
            json!({
                "title":film.name,
                "position":film.resume.as_millis(),
                "duration":film.timeline.duration().as_millis(),
                "selectable":film.has_720p_option,
                "conversion":film.conversion,
                "hdr":film.hdr,
            })
        })
        .collect();
    json!({"type":"library","films":films,"quality":if lib.prefer_720 {720} else {1080},
           "selected":lib.row,"restore":restore})
}

// No document ever sees the server address, link code, access token,
// stream URL, storage offsets or native playlist identifiers.
fn apply(tv: &mut Tv, frame: Frame, action: Action, user_key: Option<&str>) -> Result<()> {
    if tv.page == Page::Opening && tv.focus == JELLYFIN {
        if action != Action::Connect {
            return Err(BAD);
        }
        if tv.library.is_none() {
            return Err(EMPTY);
        }
        tv.open_library();
        return Ok(());
    }
    if tv.page == Page::Opening && matches!(tv.focus, BROWSER | WATCHLIST) && action == Action::None
    {
        tv.page = Page::Browser;
    }
    let row = frame.rows.get(frame.focus).ok_or(BAD)?;
    if tv.page == Page::Browser && tv.focus == BROWSER {
        match action {
            Action::Preview if user_key == Some("Enter") => tv.page = Page::Player,
            Action::None => {}
            _ => return Err(BAD),
        }
    } else if tv.page == Page::Browser && tv.focus == WATCHLIST {
        match action {
            Action::None => {}
            Action::Save(_) if user_key == Some("Enter") => {}
            _ => return Err(BAD),
        }
    } else if tv.page == Page::Library && tv.focus == JELLYFIN {
        let lib = tv.library.as_mut().ok_or(BAD)?;
        if let Some(item) = row.item {
            let film = lib.titles.get(item).ok_or(BAD)?;
            if row.label != film.name || film.has_720p_option != (row.quality != 0) {
                return Err(BAD);
            }
            lib.row = item;
        }
        match action {
            Action::None => {}
            Action::Play(item, q)
                if user_key == Some("Enter")
                    && row.item == Some(item)
                    && row.quality == q
                    && (q == 0 || (q == 720) == lib.prefer_720) =>
            {
                tv.page = Page::Download;
            }
            Action::Quality(q)
                if row.item.is_some()
                    && row.quality == q
                    && matches!(
                        (user_key, q),
                        (Some("ArrowLeft"), 720) | (Some("ArrowRight"), 1080)
                    ) =>
            {
                lib.prefer_720 = q == 720;
            }
            Action::SignOut if user_key == Some("Enter") && row.item.is_none() && !row.input => {
                *lib = Library::default();
                tv.page = Page::Home;
            }
            _ => return Err(BAD),
        }
    } else {
        return Err(BAD);
    }
    tv.apps.frame = Some(Arc::new(frame));
    Ok(())
}

struct Session {
    id: u32,
    app: Origin,
    input: SyncSender<Value>,
    queue: VecDeque<Value>,
    waiting: Option<Value>,
    pid: u32,
    started: Option<Instant>,
}

impl Session {
    fn pump(&mut self) -> Result<()> {
        if self.waiting.is_none()
            && let Some(message) = self.queue.pop_front()
        {
            self.waiting = Some(message["key"].clone());
            self.input.try_send(message).map_err(|_| CLOSED)?;
        }
        Ok(())
    }

    fn memory(&self) {
        let name = self.app.name();
        if let Ok(status) = std::fs::read_to_string(format!("/proc/{}/status", self.pid))
            && let Some(peak) = status.lines().find(|s| s.starts_with("VmHWM:"))
        {
            println!("LUMO web {name} playing {peak}");
        }
    }
}

pub struct Shell {
    store: Store,
    stage: Option<Stage>,
    deadline: Option<Instant>,
    session: Option<Session>,
    revision: u32,
    events: SyncSender<Event>,
}

impl Shell {
    pub fn open(tv: &mut Tv, events: SyncSender<Event>) -> Option<Self> {
        let store = Store::open()?;
        tv.apps.enabled = true;
        tv.apps.notice = store.recover();
        tv.apps.version = store.version();
        tv.apps.watchlist = store.watchlist();
        if let Some(lib) = &mut tv.library {
            lib.prefer_720 = store.prefers_720();
            lib.prefer_alternate = store.alternate_audio();
        }
        println!("LUMO app version {}", tv.apps.version);
        if tv.apps.notice.is_some() {
            println!("LUMO app recovered");
        }
        Some(Self {
            store,
            stage: None,
            deadline: None,
            session: None,
            revision: 0,
            events,
        })
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    fn change(&mut self, tv: &mut Tv, now: Instant) -> Result<()> {
        let state = &mut tv.apps;
        if tv.page != Page::Apps {
            state.change = None;
            if self.stage.is_some() {
                self.cancel(state);
            }
            state.row = 0;
            state.confirm = false;
            state.offline = false;
            return Ok(());
        }
        match state.change.take() {
            Some(Change::Install) => {
                self.stage = Some(self.store.begin(state.offline)?);
                self.deadline = Some(now + STEP);
                state.progress = Some(0);
                state.notice = None;
            }
            Some(Change::Cancel) => self.cancel(state),
            Some(Change::Restore) => {
                self.store.restore()?;
                state.notice = Some("Version 1 restored. Settings kept.");
            }
            Some(Change::Uninstall) if state.offline => {
                self.store.uninstall_watchlist();
                state.notice = Some("Watchlist and its entries were removed.");
            }
            Some(Change::Uninstall) => {
                self.store.uninstall();
                if let Some(lib) = &mut tv.library {
                    *lib = Library::default();
                }
                state.notice = Some("Jellyfin and its local data were removed.");
            }
            None if self.deadline.is_some_and(|t| t <= now) => {
                let stage = self.stage.as_mut().ok_or(BAD)?;
                if self.store.advance(stage)? {
                    self.deadline = None;
                    self.stage = None;
                    state.progress = None;
                    state.notice = Some(if state.offline {
                        "Installed. Open Watchlist to add a title."
                    } else if state.version == 0 {
                        "Installed. Open Jellyfin to sign in."
                    } else {
                        "Updated. Use your phone to search."
                    });
                } else {
                    state.progress = Some(stage.percent());
                    self.deadline = Some(now + STEP);
                }
            }
            None => {}
        }
        if state.version != self.store.version() {
            state.version = self.store.version();
            state.row = 0;
            println!("LUMO app version {}", state.version);
        }
        if state.watchlist != self.store.watchlist() {
            state.watchlist = self.store.watchlist();
            state.row = 0;
            println!("LUMO Watchlist installed {}", state.watchlist);
        }
        state.size = self.store.offer_bytes(state.offline);
        Ok(())
    }

    fn cancel(&mut self, state: &mut State) {
        self.stage = None;
        self.deadline = None;
        self.store.cancel();
        state.notice = Some("Installation canceled.");
        state.progress = None;
    }

    pub fn tick(&mut self, tv: &mut Tv, now: Instant) {
        // A failed page can be reopened immediately. Never send the viewer
        // Home from a new page, input or session when an old timer expires.
        if tv.page != Page::AppError {
            tv.apps.home_at = None;
        } else if tv.apps.home_at.is_some_and(|t| t <= now) {
            tv.apps.home_at = None;
            tv.key(Key::Back, now);
        }
        if let Err(reason) = self.change(tv, now) {
            self.cancel(&mut tv.apps);
            tv.apps.notice = Some(reason);
        }
    }

    fn fail(&mut self, tv: &mut Tv, reason: &'static str) {
        self.session = None;
        tv.apps.frame = None;
        tv.apps.problem = Some(reason);
        tv.apps.home_at = (reason != EMPTY).then(|| Instant::now() + Duration::from_secs(3));
        tv.page = Page::AppError;
        println!("LUMO web error {reason}");
    }

    pub fn receive(&mut self, tv: &mut Tv, id: u32, reply: Result<Reply>) {
        let Some(session) = &mut self.session else {
            return;
        };
        if session.id != id {
            return;
        }
        let key = session.waiting.take();
        let result = reply.and_then(|r| {
            session.pid = r.pid;
            if !matches!(tv.page, Page::Opening | Page::Browser | Page::Library) {
                return Ok(());
            }
            let save = matches!(r.action, Action::Quality(_));
            let data = if let Action::Save(value) = &r.action {
                Some(value.clone())
            } else {
                None
            };
            apply(tv, r.frame, r.action, key.as_ref().and_then(Value::as_str))?;
            if let Some(data) = data {
                self.store.save(&data)?;
            }
            if save && let Some(lib) = &tv.library {
                self.store.set_quality(lib.prefer_720);
            }
            Ok(())
        });
        if let Err(reason) = result {
            self.fail(tv, reason);
        }
    }

    fn transition(&mut self, tv: &mut Tv, last: &Tv) -> Result<()> {
        let origin = match tv.focus {
            JELLYFIN => Some(Origin::Jellyfin),
            WATCHLIST => Some(Origin::Watchlist),
            BROWSER => Some(Origin::Page),
            _ => None,
        };
        let keep = origin.is_some()
            && matches!(
                tv.page,
                Page::Opening
                    | Page::SignIn
                    | Page::Manual
                    | Page::Authorizing
                    | Page::Library
                    | Page::LibraryError
                    | Page::Download
                    | Page::Browser
                    | Page::Player
                    | Page::Paused
                    | Page::PlayerError
            );
        let inputs = std::mem::take(&mut tv.apps.input);
        if !keep {
            self.session = None;
            tv.apps.frame = None;
            return Ok(());
        }
        if tv.page == Page::Opening && (last.page != Page::Opening || last.focus != tv.focus) {
            let start = Instant::now();
            self.session = None;
            tv.apps.frame = None;
            tv.apps.problem = None;
            self.store.prepare_runtime()?;
            let app = origin.ok_or(BAD)?;
            let open = self.store.document(app)?;
            if app == Origin::Jellyfin
                && let Some(lib) = &mut tv.library
            {
                lib.prefer_720 = self.store.prefers_720();
                lib.prefer_alternate = self.store.alternate_audio();
            }
            self.revision = self.revision.wrapping_add(1);
            let input = runtime::launch(self.events.clone(), self.revision, app)?;
            self.session = Some(Session {
                id: self.revision,
                app,
                input,
                queue: VecDeque::from([open]),
                waiting: None,
                pid: 0,
                started: Some(start),
            });
        }
        if tv.audio_pair().is_some()
            && last.audio_pair().is_some()
            && tv.alternate_audio() != last.alternate_audio()
        {
            self.store.set_audio(tv.alternate_audio());
        }
        let session = self.session.as_mut().ok_or(CLOSED)?;
        if tv.page == Page::Library
            && let Some(lib) = &tv.library
        {
            let entering = last.page != Page::Library;
            if entering
                || last
                    .library
                    .as_ref()
                    .is_none_or(|old| old.titles != lib.titles)
            {
                session.queue.push_back(library(lib, entering));
            }
        }
        if tv.page == Page::Browser && (last.in_player() || last.page == Page::PlayerError) {
            session.queue.push_back(json!({"type":"return"}));
        }
        if matches!(tv.page, Page::Library | Page::Browser) {
            for input in inputs {
                if session.queue.len() == 16 {
                    break;
                }
                session.queue.push_back(input);
            }
        } else if tv.page != Page::Opening {
            session.queue.clear();
        }
        session.pump()
    }

    pub fn update(&mut self, tv: &mut Tv, last: &Tv) {
        if let Err(reason) = self.transition(tv, last) {
            self.fail(tv, reason);
        }
    }

    pub fn presented(&mut self, tv: &Tv, last: &Tv) {
        if tv.apps.progress != last.apps.progress
            && let Some(p) = tv.apps.progress
        {
            println!("LUMO app staging {p}");
        }
        if tv.text_focus() != last.text_focus() {
            println!(
                "LUMO web input {}",
                if tv.text_focus() { "on" } else { "off" }
            );
        }
        let Some(session) = &mut self.session else {
            return;
        };
        if tv.page != Page::Opening
            && let Some(start) = session.started.take()
        {
            let name = session.app.name();
            println!("LUMO web {name} launch {} ms", start.elapsed().as_millis());
        }
        if tv.in_player() && !last.in_player() {
            session.memory();
        }
        if matches!(tv.page, Page::Browser | Page::Library)
            && tv.apps.frame != last.apps.frame
            && let Some(frame) = &tv.apps.frame
        {
            println!(
                "LUMO web rendered {} rows {}",
                frame.focus,
                frame.rows.len()
            );
        }
    }
}

#[cfg(test)]
mod tests;
