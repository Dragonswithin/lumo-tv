// SPDX-License-Identifier: GPL-2.0-or-later
//! A paired controller's short-lived references and one bounded snapshot.
mod rows;
#[cfg(test)]
mod tests;

use crate::library::{Account, Home, Item, Kind, Library, MOST_ITEMS, Source, Special};
use crate::logins::random_id;
use crate::pages::Visit;
use rows::{Rows, Shelf, Snapshot};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const LISTS: usize = 8;
const REFERENCES: usize = 200;
const SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;
const SNAPSHOT_LIFE: Duration = Duration::from_secs(60);
const UNAVAILABLE: &str = "UNAVAILABLE";
const STALE: &str = "STALE";
type Result<T> = std::result::Result<T, &'static str>;

fn available(library: &dyn Library, local: bool, source: Source) -> bool {
    if source == Source::Usb {
        return library.has_usb();
    }
    if local {
        return false;
    }
    let account = match source {
        Source::Jellyfin => Some(library.main_account()),
        Source::Immich => library.special_account(Special::Photos),
        Source::Music => library.special_account(Special::Music),
        Source::Usb => None,
    };
    matches!(account, Some(Account::SignedIn { .. }))
}

#[derive(Clone, PartialEq, Eq)]
enum Path {
    Root,
    Source(Source),
    Shelf(Source, Shelf),
    // On USB keep the ancestor keys as well. A different folder can
    // displace the current one in the drive's bounded directory cache.
    Folder(Source, Vec<String>),
    Search(Source, String),
}

impl Path {
    fn source(&self) -> Result<Source> {
        match self {
            Self::Root => Err(UNAVAILABLE),
            Self::Source(s) | Self::Shelf(s, _) | Self::Folder(s, _) | Self::Search(s, _) => Ok(*s),
        }
    }

    fn child(self, key: Key) -> Result<Self> {
        match key {
            Key::Source(s) => Ok(Self::Source(s)),
            Key::Shelf(shelf) => Ok(Self::Shelf(self.source()?, shelf)),
            Key::Item(kind, id, _) if !leaf(kind) => {
                let source = self.source()?;
                let mut trail = match self {
                    Self::Folder(Source::Usb, trail) => trail,
                    _ => Vec::new(),
                };
                trail.push(id);
                Ok(Self::Folder(source, trail))
            }
            _ => Err(UNAVAILABLE),
        }
    }

    fn load(&self, reader: &mut dyn Library, drive: Option<&Home>) -> Result<Rows> {
        let items = match self {
            Self::Root => return Err(UNAVAILABLE),
            Self::Source(source) => {
                let home = match drive {
                    Some(home) => home.clone(),
                    None => reader.source_home(*source).map_err(|_| UNAVAILABLE)?,
                };
                return Ok(Rows::home(home));
            }
            Self::Shelf(source, shelf) => {
                let home = reader.source_home(*source).map_err(|_| UNAVAILABLE)?;
                let items = shelf.items(home);
                if items.is_empty() {
                    return Err(UNAVAILABLE);
                }
                items
            }
            Self::Search(source, query) => reader
                .source_search(*source, query)
                .map_err(|_| UNAVAILABLE)?,
            Self::Folder(source, trail) => {
                let (id, ancestors) = trail.split_last().ok_or(UNAVAILABLE)?;
                if *source == Source::Immich
                    && let Some(people) = crate::immich::visible_parent(id)
                    && !reader
                        .list(&people)
                        .map_err(|_| UNAVAILABLE)?
                        .iter()
                        .any(|item| item.id == *id)
                {
                    return Err(UNAVAILABLE);
                }
                match reader.list(id) {
                    Err(crate::usb::CHOOSE) if *source == Source::Usb => {
                        for parent in ancestors {
                            reader.list(parent).map_err(|_| UNAVAILABLE)?;
                        }
                        reader.list(id).map_err(|_| UNAVAILABLE)?
                    }
                    result => result.map_err(|_| UNAVAILABLE)?,
                }
            }
        };
        Ok(Rows::items(items))
    }
}

fn leaf(kind: Kind) -> bool {
    kind.plays() || kind == Kind::Photo
}

fn checked_title(reader: &mut dyn Library, item: &Item) -> Result<crate::library::Title> {
    reader
        .title(&item.id)
        .ok()
        .filter(|title| title.item.id == item.id && title.item.kind == item.kind)
        .ok_or(UNAVAILABLE)
}

#[derive(Clone, PartialEq, Eq)]
enum Key {
    Source(Source),
    Shelf(Shelf),
    // A playlist can contain the same song more than once.
    Item(Kind, String, usize),
}

struct List {
    id: String,
    path: Path,
    refs: VecDeque<(String, Key)>,
}

impl List {
    fn remember(&mut self, token: String, key: Key) {
        if let Some(at) = self.refs.iter().position(|(id, _)| id == &token) {
            self.refs.remove(at);
        } else if self.refs.len() == REFERENCES {
            self.refs.pop_front();
        }
        self.refs.push_back((token, key));
    }
}

struct Usb {
    reader: Box<dyn Library>,
    home: Home,
}

#[derive(Default)]
pub(super) struct Catalog {
    visit: String,
    lists: VecDeque<List>,
    usb: Option<Usb>,
    snapshot: Option<Snapshot>,
}

impl Catalog {
    // Leave an unrelated stick in the service loop. A blocked network
    // operation must not keep it mounted after cancellation or expiry.
    pub(super) fn dispatch(&mut self, request: &Value) -> Self {
        let mut work = std::mem::take(self);
        if work.usb.is_some() {
            let usb = work.lists.iter().any(|list| {
                list.refs.iter().any(|(token, key)| {
                    request["REF"] == *token
                        && (matches!(key, Key::Source(Source::Usb))
                            || list.path.source() == Ok(Source::Usb))
                })
            });
            if !usb {
                self.usb = work.usb.take();
            }
        }
        work
    }

    pub(super) fn finish(&mut self, mut work: Self) {
        if work.usb.is_none() {
            work.usb = self.usb.take();
        }
        *self = work;
    }

    pub(super) fn expiry(&self) -> Option<Instant> {
        self.snapshot.as_ref().map(|s| s.touched + SNAPSHOT_LIFE)
    }

    pub(super) fn expire(&mut self, now: Instant) {
        if self.expiry().is_some_and(|end| now >= end) {
            self.snapshot = None;
        }
    }

    // Dispatch leaves USB behind for every other source, so this tags
    // only replies tied to the mount, never a concurrent network read.
    pub(super) fn uses_usb(&self) -> bool {
        self.usb.is_some()
    }

    pub(super) fn forget_usb(&mut self) {
        self.usb = None;
        self.lists.retain(|l| l.path.source() != Ok(Source::Usb));
        if self
            .snapshot
            .as_ref()
            .is_some_and(|s| !self.lists.iter().any(|l| l.id == s.list.as_ref()))
        {
            self.snapshot = None;
        }
    }

    /// A drive is pinned only after its first successful home read.
    /// Drop the drive's own references when Base reports its removal.
    pub(super) fn connected(&mut self) -> bool {
        self.usb.as_mut().is_none_or(|usb| usb.reader.same_usb())
    }

    fn list(&mut self, path: Path) -> Result<&mut List> {
        if let Some(at) = self.lists.iter().position(|list| list.path == path) {
            return Ok(&mut self.lists[at]);
        }
        let id = random_id().map_err(|_| UNAVAILABLE)?;
        if self.lists.len() == LISTS {
            self.lists.pop_front();
        }
        self.lists.push_back(List {
            id,
            path,
            refs: VecDeque::new(),
        });
        self.lists.back_mut().ok_or(UNAVAILABLE)
    }

    fn lookup(&mut self, reference: &str, expected: Option<&str>) -> Result<(Path, Key)> {
        for list in &mut self.lists {
            if let Some((_, key)) = list.refs.iter().find(|(id, _)| id == reference) {
                if expected.is_some_and(|id| id != list.id) {
                    return Err(UNAVAILABLE);
                }
                let key = key.clone();
                list.remember(reference.into(), key.clone());
                return Ok((list.path.clone(), key));
            }
        }
        Err(STALE)
    }

    // The caller enforces the TV's locks and visit before dispatch and
    // delivery. Here recheck the selected source on every read, including
    // a title opened from an old search or shelf.
    fn with_rows<T>(
        &mut self,
        library: &mut dyn Library,
        local: bool,
        path: &Path,
        use_rows: impl FnOnce(&mut dyn Library, Rows) -> Result<T>,
    ) -> Result<T> {
        if *path == Path::Root {
            let rows = Rows::sources(library, local);
            return use_rows(library, rows);
        }
        let source = path.source()?;
        if !available(library, local, source) {
            return Err(UNAVAILABLE);
        }
        if source == Source::Usb {
            if let Some(usb) = &mut self.usb {
                if matches!(path, Path::Source(Source::Usb)) {
                    usb.home = usb.reader.source_home(source).map_err(|_| UNAVAILABLE)?;
                }
            } else {
                // Never fall back to the TV's selected drive or mutate
                // its current folder, picture reader or captions.
                let mut reader = library.catalog_reader(source).ok_or(UNAVAILABLE)?;
                let home = reader.source_home(source).map_err(|_| UNAVAILABLE)?;
                if home.folders.is_empty() {
                    return Err(UNAVAILABLE);
                }
                self.usb = Some(Usb { reader, home });
            }
            let usb = self.usb.as_mut().ok_or(UNAVAILABLE)?;
            let reader = usb.reader.as_mut();
            let rows = path.load(reader, Some(&usb.home))?;
            return use_rows(reader, rows);
        }
        let mut own = library.catalog_reader(source);
        let reader: &mut dyn Library = match own.as_mut() {
            Some(reader) => reader.as_mut(),
            None => library,
        };
        let rows = path.load(reader, None)?;
        use_rows(reader, rows)
    }

    // Leave the original artwork key and complete ordered queue inside
    // Player. No caller-supplied string can be used as a provider ID.
    fn recheck<T>(
        &mut self,
        library: &mut dyn Library,
        local: bool,
        reference: &str,
        expected: Option<&str>,
        select: impl FnOnce(&mut dyn Library, Vec<Item>, usize) -> Result<T>,
    ) -> Result<T> {
        let (path, key) = self.lookup(reference, expected)?;
        let Key::Item(kind, id, occurrence) = key else {
            return Err(UNAVAILABLE);
        };
        self.with_rows(library, local, &path, |reader, rows| {
            let index = rows
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.id == id && item.kind == kind)
                .nth(occurrence)
                .map(|(index, _)| index)
                .ok_or(UNAVAILABLE)?;
            select(reader, rows.items, index)
        })
    }

    /// A one-use handoff. Only Base sees the private page name.
    pub(super) fn play(
        &mut self,
        library: &mut dyn Library,
        local: bool,
        request: &Value,
        visit: &mut Visit,
    ) -> Value {
        match self.prepare(library, local, request, visit) {
            Ok((page, row, action)) => {
                json!({"STATE":"OPEN", "PAGE":page, "ROW":row, "ACTION":action})
            }
            Err(state) => json!({"STATE":state}),
        }
    }

    fn prepare(
        &mut self,
        library: &mut dyn Library,
        local: bool,
        request: &Value,
        visit: &mut Visit,
    ) -> Result<(String, usize, &'static str)> {
        if request["VISIT"] != self.visit || !self.connected() {
            return Err(STALE);
        }
        let resume = match request["MODE"].as_str() {
            Some("START") => false,
            Some("RESUME") => true,
            _ => return Err(UNAVAILABLE),
        };
        let list = request["LIST"].as_str().ok_or(UNAVAILABLE)?;
        let reference = request["REF"].as_str().ok_or(UNAVAILABLE)?;
        let source = self
            .lists
            .iter()
            .find(|s| s.id == list)
            .ok_or(STALE)?
            .path
            .source()?;
        self.recheck(
            library,
            local,
            reference,
            Some(list),
            |reader, items, at| {
                visit
                    .prepare_phone(reader, source, items, at, resume)
                    .map_err(|_| UNAVAILABLE)
            },
        )
    }

    fn query(
        &mut self,
        library: &mut dyn Library,
        local: bool,
        request: &Value,
        cap: usize,
    ) -> Result<Value> {
        let reference = request["REF"].as_str().ok_or(UNAVAILABLE)?;
        let path = match request["OP"].as_str() {
            Some("LIST") if reference == "ROOT" => Path::Root,
            Some("LIST") => {
                let (path, key) = self.lookup(reference, None)?;
                path.child(key)?
            }
            Some("SEARCH") => {
                let (_, Key::Source(source)) = self.lookup(reference, None)? else {
                    return Err(UNAVAILABLE);
                };
                let query = request["QUERY"].as_str().ok_or(UNAVAILABLE)?;
                if source == Source::Usb || query.trim().is_empty() || query.chars().count() > 128 {
                    return Err(UNAVAILABLE);
                }
                Path::Search(source, query.into())
            }
            Some("ART") if cap > 4096 => {
                return self.recheck(
                    library,
                    local,
                    reference,
                    None,
                    |reader, mut items, index| {
                        let item = items.swap_remove(index);
                        drop(items);
                        let jpeg = super::thumbnail::jpeg(reader, &item).ok_or(UNAVAILABLE)?;
                        Ok(json!({"STATE":"ART", "JPEG":jpeg}))
                    },
                );
            }
            Some("TITLE") => {
                return self.recheck(library, local, reference, None, |reader, items, index| {
                    rows::title(reader, &items[index], reference, cap <= 4096)
                });
            }
            _ => return Err(UNAVAILABLE),
        };
        let offset = request["OFFSET"]
            .as_u64()
            .filter(|n| *n <= MOST_ITEMS as u64)
            .ok_or(UNAVAILABLE)?;
        let limit = request["LIMIT"]
            .as_u64()
            .filter(|n| (1..=20).contains(n))
            .ok_or(UNAVAILABLE)?;
        let (offset, limit) = (offset as usize, limit as usize);
        if let Ok(source) = path.source()
            && !available(library, local, source)
        {
            self.snapshot = None;
            return Err(UNAVAILABLE);
        }
        // Only paging can use a snapshot. TITLE and any other operation
        // using recheck always read the original list again.
        if offset > 0
            && let Some(snapshot) = &mut self.snapshot
            && let Some(list) = self
                .lists
                .iter_mut()
                .find(|l| l.path == path && l.id == snapshot.list.as_ref())
        {
            snapshot.touched = Instant::now();
            return snapshot.page(list, offset, limit, cap);
        }
        self.snapshot = None;
        let rows = self.with_rows(library, local, &path, |_, rows| Ok(rows))?;
        let list = self.list(path)?;
        let Some(snapshot) = rows.snapshot(&list.id, Instant::now()) else {
            return rows.page(list, offset, limit, cap);
        };
        let page = snapshot.page(list, offset, limit, cap)?;
        self.snapshot = Some(snapshot);
        Ok(page)
    }

    pub(super) fn read(
        &mut self,
        library: &mut dyn Library,
        local: bool,
        request: &Value,
        cap: usize,
    ) -> Value {
        let visit = request["VISIT"].as_str().unwrap_or_default();
        if self.visit != visit {
            *self = Self {
                visit: visit.into(),
                ..Self::default()
            };
        }
        if !self.connected() {
            return json!({"STATE": STALE});
        }
        self.expire(Instant::now());
        match self.query(library, local, request, cap) {
            Ok(result) if result.to_string().len() <= cap => result,
            Ok(_) => json!({"STATE": UNAVAILABLE}),
            Err(state) => json!({"STATE": state}),
        }
    }
}

#[cfg(test)]
mod http_tests;
