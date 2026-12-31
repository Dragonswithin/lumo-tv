// SPDX-License-Identifier: GPL-2.0-or-later
//! A single private visit. Page navigation is separate from playback.
//! Back and focus belong to Base. Actions apply to the last page sent.
mod account;
mod details;
mod phone;
mod shelves;
mod songs;
mod sorting;
mod sources;
mod special;
#[cfg(test)]
mod tests;
use crate::library::{Account, Home, Library, Medium, Result, Server, Source, Title};
use crate::playback::Program;
use crate::words;
pub use account::Access;
pub use details::{Selection, Start};
use lumo_line::{
    page::{self, Choice, Order, Page, Question, Row, Value},
    player,
};
pub(crate) use phone::Pending as PhoneSelection;
pub use songs::Queue;
use std::time::Duration;

const STALE: &str = "Open this page again.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Effect {
    #[default]
    None,
    Play(Box<Start>),
    Select(Selection),
    Music(Queue),
    /// Another song of the music that plays.
    Song(usize),
    /// Another place in the film that plays.
    Jump(Duration),
}

pub struct Reply {
    pub lines: Vec<String>,
    pub effect: Effect,
}

fn link(row: &str, title: &str, id: &str, summary: &str) -> Row {
    Row::new(
        row,
        &words::cut(title, 64),
        Value::Page {
            id: id.into(),
            summary: words::cut(summary, 64),
        },
    )
}

fn ask(id: &str, title: &str, text: &str) -> Row {
    Row::new(
        id,
        title,
        Value::Text(Question {
            title: title.into(),
            text: text.into(),
            shortest: 1,
            longest: 128,
            secret: false,
        }),
    )
}

#[derive(Default)]
pub struct Visit {
    ticket: u64,
    local: bool,
    pub(crate) clients: usize,
    access: Access,
    access_file: Option<crate::logins::Preferences>,
    access_notice: Option<&'static str>,
    signed_in: bool,
    setup: account::Setup,
    logins: special::Forms,
    source: Option<Source>,
    home: Option<Home>,
    shelf: Option<shelves::Shelf>,
    /// The lists on the way here, for a return to one of them.
    trail: Vec<shelves::Seen>,
    /// The order of each library that somebody has changed.
    sorts: std::collections::BTreeMap<String, crate::library::sort::Sort>,
    details: Option<details::Details>,
    languages: details::Languages,
    /// The music that was started last, and which of its songs plays while one does.
    queue: Option<Queue>,
    pub(crate) song: Option<usize>,
    /// Where the film is that plays.
    pub(crate) position: Option<Duration>,
    search: String,
    visible: Option<(String, Page)>,
    pub(crate) pending_phone: Option<Box<PhoneSelection>>,
    phone: Option<phone::Opened>,
}

fn medium(name: &str) -> Result<Medium> {
    match name.split_once('.') {
        Some(("sound", _)) => Ok(Medium::Sound),
        Some(("subtitles", _)) => Ok(Medium::Subtitles),
        _ => Err(STALE),
    }
}

fn valid(row: &Row, choice: &Choice) -> bool {
    if !row.obstacle.is_empty() {
        return false;
    }
    match (&row.value, choice) {
        (Value::Action | Value::Pick { .. }, Choice::Action) => true,
        (Value::Text(q), Choice::Text(text)) => {
            (q.shortest..=q.longest).contains(&text.trim().chars().count())
                && !text.contains(char::is_control)
        }
        _ => false,
    }
}

impl Visit {
    pub fn new(ticket: u64) -> Self {
        Self {
            ticket,
            ..Self::default()
        }
    }

    pub(crate) fn local_only(mut self, local: bool) -> Self {
        self.local = local;
        self
    }

    /// Never let a page name turn a drive into an account or a local
    /// visit into a network request. USB IDs are opaque, even to Base.
    fn allowed(&self, library: &dyn Library, name: &str) -> bool {
        if phone::private(name) {
            return self.phone_allowed(library, name);
        }
        if name == player::ROOT {
            return true;
        }
        if name == Source::Usb.page() {
            return library.has_usb() && matches!(self.source, None | Some(Source::Usb));
        }
        let file = name.split_once('.').is_some_and(|(kind, id)| {
            matches!(kind, "list" | "title" | "chapters" | "sound" | "subtitles")
                && crate::usb::owns(id)
        });
        if self.source == Some(Source::Usb) {
            file || matches!(name, player::TRACKS | player::FILM)
        } else {
            !self.local && !file
        }
    }

    /// An assistant may start only a title already open on the TV, or
    /// a song or a chapter in the list there.
    pub(crate) fn offer(&self) -> Option<Program> {
        if self.source == Some(Source::Usb) {
            return None;
        }
        let (name, _) = self.visible.as_ref()?;
        if let Some(shelf) = self.shelf.as_ref().filter(|shelf| shelf.has(name)) {
            let queue = Queue::resume(&shelf.items);
            let queue = queue.or_else(|| Queue::new(&shelf.items, None));
            return queue.map(Program::Music);
        }
        let d = self.details.as_ref()?;
        if name.strip_prefix("title.") != Some(&d.title.item.id) {
            return None;
        }
        let Effect::Play(start) = d.resume() else {
            return None;
        };
        Some(Program::Film(start))
    }

    pub(crate) fn selected(&mut self, id: &str, medium: Medium, row: &str) {
        if let Some(d) = &mut self.details
            && d.title.item.id == id
        {
            let _ = d.pick(medium, row, &mut self.languages);
        }
    }

    pub fn access(&self) -> Access {
        if !self.signed_in || self.local || self.source == Some(Source::Usb) {
            return Access::Off;
        }
        self.access
    }

    pub fn request(
        &mut self,
        library: &mut dyn Library,
        order: &Order,
        watching: bool,
    ) -> Result<Reply> {
        let address = match order {
            Order::Page(name) | Order::Choose { page: name, .. } => name,
        };
        let (ticket, name) = player::read_address(address).ok_or(STALE)?;
        if ticket != self.ticket || !self.allowed(library, name) {
            return Err(STALE);
        }
        let is_over_film = [player::TRACKS, player::FILM].contains(&name)
            || name.starts_with(details::CHAPTERS)
            || medium(name).is_ok();
        if watching && !is_over_film {
            return Err("Stop the film first.");
        }
        if !watching
            && name != player::ROOT
            && !phone::private(name)
            && self.source == Some(Source::Usb)
            && self.home.is_some()
            && !library.same_usb()
        {
            return self.drive_gone(library, address, name);
        }
        let signed_in = matches!(library.identity(), Account::SignedIn { .. });
        // Losing a login disconnects clients without erasing the TV's
        // choice. Only a signed-in page may open access again.
        self.signed_in = signed_in;
        let target = match order {
            Order::Page(_) => Ok((name.into(), Effect::None)),
            Order::Choose { row, choice, .. } => {
                let (current, page) = self.visible.as_ref().ok_or(STALE)?;
                if current != name || !page.rows.iter().any(|r| r.id == *row && valid(r, choice)) {
                    return Err(STALE);
                }
                self.choose(library, name, row, choice, watching)
            }
        };
        let poll = matches!(order, Order::Page(_));
        let result = target.and_then(|(next, effect)| {
            let page = self.load(library, &next, poll, watching)?;
            Ok((next, effect, page))
        });
        let (next, effect, page) = match result {
            Ok(reply) => reply,
            Err(crate::usb::CHANGED) if self.source == Some(Source::Usb) => {
                return self.drive_gone(library, address, name);
            }
            Err(why)
                if self
                    .source
                    .is_some_and(|s| s != Source::Usb && !sources::signed_in(library, s)) =>
            {
                self.forget();
                let mut page = self.root(library, false);
                page.about = words::cut(why, 64);
                (player::ROOT.into(), Effect::None, page)
            }
            Err(why) if signed_in && matches!(library.identity(), Account::Nobody) => {
                let mut page = self.root(library, false);
                if sources::multiple(library) {
                    page.about = words::cut(why, 64);
                } else {
                    page.rows.insert(
                        0,
                        Row::new("retry", "Try Again", Value::Action).with_help(why),
                    );
                }
                (player::ROOT.into(), Effect::None, page)
            }
            Err(why) => return Err(why),
        };
        let mut lines = page.lines(address);
        if name != next {
            lines.push(page::go(&next));
        }
        self.visible = Some((next, page));
        Ok(Reply { lines, effect })
    }

    fn load(
        &mut self,
        library: &mut dyn Library,
        name: &str,
        poll: bool,
        watching: bool,
    ) -> Result<Page> {
        // A film can have fallen back to 1080p since its page was made.
        if let Some(details) = &mut self.details {
            details.reduced = library.reduced(&details.title.item.id);
        }
        if name == player::ROOT {
            self.cancel_phone();
            return Ok(self.root(library, poll));
        }
        if !self.allowed(library, name) {
            return Err(STALE);
        }
        if name == Source::Usb.page() {
            return self.drive(library);
        }
        if phone::private(name) {
            return self.phone_page(library, name);
        }
        if let Some(which) = special::page(name) {
            return self.logins.page(library, which);
        }
        match name {
            // Whoever has no Jellyfin can look for one, with or without music.
            "servers" | account::SETUP if library.main_account() == Account::Nobody => {
                return Ok(match name {
                    "servers" => self.setup.found(),
                    _ => self.setup.picker(Vec::new()),
                });
            }
            _ => {}
        }
        if self.source != Some(Source::Usb)
            && !matches!(library.identity(), Account::SignedIn { .. })
        {
            return Err(STALE);
        }
        if let Some(source) = Source::read(name) {
            return self.source(library, source);
        }
        if let Some(which) = special::logout_page(name) {
            return special::logout(library, which);
        }
        match name {
            "settings" => Ok(self.settings(library)),
            "access" => Ok(self.access_page()),
            _ if sorting::is_page(name) => self.sort_page(name),
            "logout" => Ok(self.logout()),
            player::TRACKS if self.song.is_some() => {
                let queue = self.queue.as_ref().ok_or(STALE)?;
                Ok(queue.page(self.song.unwrap_or_default()))
            }
            player::TRACKS | player::FILM if watching => {
                Ok(self.details.as_ref().ok_or(STALE)?.page(true))
            }
            _ if let Some(id) = name.strip_prefix(details::CHAPTERS) => {
                let details = self.details.as_ref().ok_or(STALE)?;
                if id != details.title.item.id {
                    return Err(STALE);
                }
                Ok(details.chapters(self.position.filter(|_| watching)))
            }
            _ if name.starts_with("title.") => {
                let id = name.strip_prefix("title.").ok_or(STALE)?;
                if self.details.as_ref().is_none_or(|d| d.title.item.id != id) {
                    let title = match library.title(id) {
                        Ok(title) => title,
                        Err(why)
                            if (self.source == Some(Source::Usb) && why != crate::usb::CHANGED)
                                || (self.source == Some(Source::Immich)
                                    && sources::signed_in(library, Source::Immich)) =>
                        {
                            let item = self
                                .shelf
                                .as_ref()
                                .and_then(|s| {
                                    s.items.iter().find(|item| {
                                        item.id == id && item.kind == crate::library::Kind::Video
                                    })
                                })
                                .ok_or(why)?;
                            // Never leave a different playable title behind the
                            // error page, including for the local controller.
                            self.details = None;
                            return Ok(details::unavailable(item, why));
                        }
                        Err(why) => return Err(why),
                    };
                    if title.item.id != id || !title.item.kind.plays() {
                        return Err(STALE);
                    }
                    let before = self.details.take();
                    let mut details = details::Details::after(title, &self.languages, before);
                    details.reduced = library.reduced(id);
                    self.details = Some(details);
                }
                Ok(self.details.as_ref().ok_or(STALE)?.page(false))
            }
            _ if medium(name).is_ok() => {
                let details = self.details.as_ref().ok_or(STALE)?;
                if name.split_once('.').ok_or(STALE)?.1 != details.title.item.id {
                    return Err(STALE);
                }
                Ok(details.picks(medium(name)?))
            }
            _ => self.shelf(library, name),
        }
    }

    /// The first page has the code. It also says why there is none, but not if it has another library.
    fn after_connecting(&self, library: &dyn Library) -> String {
        let is_hidden = matches!(library.identity(), Account::SignedIn { .. });
        let stays = (is_hidden || sources::multiple(library)) && self.setup.has_failed();
        if stays { account::SETUP } else { player::ROOT }.into()
    }

    fn choose(
        &mut self,
        library: &mut dyn Library,
        name: &str,
        row: &str,
        choice: &Choice,
        watching: bool,
    ) -> Result<(String, Effect)> {
        if phone::private(name) {
            return Ok((name.into(), self.phone_choice(name, row)?));
        }
        let mut effect = Effect::None;
        let mut next = String::from(player::ROOT);
        match (name, row, choice) {
            (_, "retry", _) if Source::read(name).is_some() => {
                self.home = None;
                self.shelf = None;
                next = name.into();
            }
            (player::ROOT, "retry" | "refresh", _) => {
                self.home = None;
                self.shelf = None;
            }
            (player::ROOT | "servers" | account::SETUP, "discover", _) => {
                self.setup.search(library);
                next = "servers".into();
            }
            // Only a visible text row can submit an edited address.
            (player::ROOT | account::SETUP, "address", Choice::Text(address))
            | ("servers", _, Choice::Text(address)) => {
                self.setup
                    .connect(library, crate::jellyfin::server_address(address));
                next = self.after_connecting(library);
            }
            (player::ROOT | account::SETUP, "reconnect", _) => {
                self.setup.retry(library)?;
                next = self.after_connecting(library);
            }
            ("servers", _, Choice::Action) => {
                let i: usize = row
                    .strip_prefix("server.")
                    .and_then(|n| n.parse().ok())
                    .ok_or(STALE)?;
                let address = self.setup.servers.get(i).ok_or(STALE)?.address.clone();
                self.setup.connect(library, &address);
                next = self.after_connecting(library);
            }
            _ if let Some(which) = special::page(name) => {
                if !self.logins.choose(library, which, row, choice) {
                    next = name.into();
                } else {
                    self.forget();
                }
            }
            (player::ROOT, "cancel", _)
                if !matches!(library.identity(), Account::SignedIn { .. }) =>
            {
                library.sign_out()?;
                self.forget();
            }
            _ if self.source != Some(Source::Usb)
                && !matches!(library.identity(), Account::SignedIn { .. }) =>
            {
                return Err(STALE);
            }
            (_, "search", Choice::Text(words))
                if name == player::ROOT || Source::read(name).is_some() =>
            {
                self.shelf = None;
                self.search = words.trim().into();
                next = "found".into();
            }
            ("logout", "confirm", _) => {
                self.forget();
                library.sign_out()?;
            }
            (_, "confirm", _) if let Some(which) = special::logout_page(name) => {
                self.forget();
                library.sign_out_special(which)?;
            }
            _ if sorting::is_page(name) => next = self.choose_sort(name, row)?,
            ("access", id, _) => {
                next = self.choose_access(id)?.into();
            }
            (_, "retry", Choice::Action) if name.starts_with("title.") => {
                next = name.into();
            }
            (_, "resume" | "play" | "silent", _) if name.starts_with("title.") => {
                let details = self.details.as_ref().ok_or(STALE)?;
                effect = if row == "resume" {
                    details.resume()
                } else {
                    details.play(Duration::ZERO, row == "silent")
                };
                next = name.into();
            }
            _ if name.starts_with(details::CHAPTERS) => {
                let details = self.details.as_ref().ok_or(STALE)?;
                let to = details.chapter(row).ok_or(STALE)?;
                if watching {
                    effect = Effect::Jump(to);
                    next = player::FILM.into();
                } else {
                    effect = details.start(to);
                    next = name.into();
                }
            }
            (_, details::MARK, _) if name.starts_with("title.") => {
                let details = self.details.as_ref().ok_or(STALE)?;
                let (files, is_seen) = (details.names(), !details.is_seen());
                for id in files {
                    library.mark(&id, is_seen)?;
                    self.marked(&id, is_seen);
                }
                next = name.into();
            }
            (player::TRACKS, row, _) if self.song.is_some() => {
                let number = row.strip_prefix("song.").and_then(|n| n.parse().ok());
                let number: usize = number.ok_or(STALE)?;
                self.song = Some(number);
                effect = Effect::Song(number);
                next = name.into();
            }
            _ if shelves::is_one(name) => {
                let shelf = self.shelf.as_ref().filter(|shelf| shelf.has(name));
                let queue = shelf.and_then(|shelf| songs::chosen(&shelf.items, row));
                let queue = queue.ok_or(STALE)?;
                self.queue = Some(queue.clone());
                effect = Effect::Music(queue);
                next = name.into();
            }
            _ => {
                let details = self.details.as_mut().ok_or(STALE)?;
                details.pick(medium(name)?, row, &mut self.languages)?;
                if watching {
                    effect = Effect::Select(details.selected);
                    next = player::TRACKS.into();
                } else {
                    next = format!("title.{}", details.title.item.id);
                }
            }
        }
        Ok((next, effect))
    }
}
