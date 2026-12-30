// SPDX-License-Identifier: GPL-2.0-or-later
//! TV browsing. Three readers keep their connections while the letter
//! index is in use. They sample one name per border block, then fetch
//! only the selected letter. The first screen never waits for its tail.
use super::catalog::{STEP, album};
use super::letters::{block, ordered};
use super::names::Top;
use super::*;
use crate::library::{
    Item, Kind, MOST_ITEMS,
    music::{CHANCE, Letter},
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Condvar, Mutex};

const FIRST: usize = CHANCE - 1; // One place for the remaining groups.
const READERS: usize = 3;
// Bound speculative traffic even if the server has millions of albums.
// Larger indexes still use the same search on demand.
const PROBES: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Read {
    Sample(usize),
    Block(usize),
}

type Entries = Vec<(Letter, Option<Item>)>;

#[derive(Default)]
struct State {
    // Block numbers, never byte or album offsets.
    samples: BTreeMap<usize, Option<Letter>>,
    rows: BTreeMap<usize, Entries>,
    pending: BTreeSet<Read>,
    selected: Option<Letter>,
    warming: bool,
    failed: Option<&'static str>,
    closed: bool,
}

fn next(letter: Letter) -> Option<Letter> {
    Letter::all().skip_while(|l| *l != letter).nth(1)
}

impl State {
    fn edge(&self, target: Option<Letter>) -> std::result::Result<usize, usize> {
        if target == Some(Letter::Signs) {
            return Ok(0);
        }
        block(|n| {
            let value = self.samples.get(&n).ok_or(n)?;
            Ok(value.is_some_and(|l| target.is_none_or(|t| l < t)))
        })
    }

    fn need(&self, read: Read) -> bool {
        !self.pending.contains(&read)
            && match read {
                Read::Sample(n) => !self.samples.contains_key(&n),
                Read::Block(n) => !self.rows.contains_key(&n),
            }
    }

    fn work(&self) -> Option<Read> {
        if let Some(letter) = self.selected {
            let first = self.edge(Some(letter));
            let last = self.edge(next(letter));
            for edge in [first, last] {
                if let Err(n) = edge
                    && self.need(Read::Sample(n))
                {
                    return Some(Read::Sample(n));
                }
            }
            if let Ok(start) = first {
                let end = last.unwrap_or(start);
                if end.saturating_sub(start) < MOST_ITEMS / STEP
                    && let Some(read) = (start..=end).map(Read::Block).find(|r| self.need(*r))
                {
                    return Some(read);
                }
            }
        }
        if !self.warming
            && self
                .selected
                .is_some_and(|l| self.edge(Some(l)).is_ok() && self.edge(next(l)).is_ok())
        {
            return None;
        }
        // Resolve only the branches that can separate two letters.
        // Three independent coarse probes avoid a serial doubling walk.
        let end = self
            .samples
            .iter()
            .find(|(_, value)| value.is_none())
            .map_or(PROBES + 1, |(&n, _)| n);
        let powers = (0..=PROBES.ilog2()).map(|n| 1 << n);
        if let Some(n) = powers
            .take_while(|&n| n < end)
            .find(|&n| self.need(Read::Sample(n)))
        {
            return Some(Read::Sample(n));
        }
        // Breadth first. A midpoint divisible by a larger power of
        // two cuts a wider interval, often helping several letters.
        Letter::all()
            .map(Some)
            .chain([None])
            .filter_map(|t| self.edge(t).err())
            .filter(|&n| n <= PROBES && self.need(Read::Sample(n)))
            .max_by_key(|&n| (n.trailing_zeros(), n))
            .map(Read::Sample)
    }

    // None means waiting. An empty letter is a completed, empty list.
    fn page(&self, letter: Letter, more: bool) -> Result<Option<Vec<Item>>> {
        let next = next(letter);
        let (Ok(lo), Ok(hi)) = (self.edge(Some(letter)), self.edge(next)) else {
            return Ok(None);
        };
        if hi < lo {
            return Err(GONE);
        }
        let Some(first) = self.rows.get(&lo) else {
            return Ok(None);
        };
        let start = lo * STEP + first.partition_point(|(kind, _)| *kind < letter);
        let end = match self.rows.get(&hi) {
            Some(last) => {
                hi * STEP + last.partition_point(|(kind, _)| next.is_none_or(|t| *kind < t))
            }
            None if !more && hi * STEP > start + FIRST => hi * STEP,
            None => return Ok(None),
        };
        if start > end {
            return Err(GONE);
        }
        let split = end.min(start + FIRST);
        let range = if more { split..end } else { start..split };
        let mut out = Vec::with_capacity(range.len() + 1);
        for at in range {
            let Some(rows) = self.rows.get(&(at / STEP)) else {
                return Ok(None);
            };
            if let Some(item) = rows.get(at % STEP).ok_or(GONE)?.1.as_ref() {
                out.push(item.clone());
            }
        }
        if !more && split < end {
            let group = letter.page("sm-albums");
            out.push(Item::new(
                format!("{}-more", group.id),
                Kind::Folder,
                format!("More albums · {}", group.name),
            ));
        }
        Ok(Some(out))
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

pub(super) struct Browser(Arc<Shared>);

impl Drop for Browser {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.closed = true;
            self.0.changed.notify_all();
        }
    }
}

impl Browser {
    fn start(active: &Active) -> Result<Self> {
        let browser = Self(Arc::default());
        browser.0.state.lock().map_err(|_| BAD)?.warming = true;
        for _ in 0..READERS {
            let shared = browser.0.clone();
            let client = active.client.clone();
            let path = active.path("getAlbumList2", "type=alphabeticalByName");
            std::thread::Builder::new()
                .name("album".into())
                .spawn(move || run(shared, client, path))
                .map_err(|_| BAD)?;
        }
        Ok(browser)
    }

    fn list(&self, letter: Letter, more: bool, until: Instant) -> Result<Option<Vec<Item>>> {
        let mut state = self.0.state.lock().map_err(|_| BAD)?;
        state.warming = false;
        if state.selected != Some(letter) {
            state.selected = Some(letter);
            state.rows.clear();
            self.0.changed.notify_all();
        }
        loop {
            if let Some(why) = state.failed {
                return Err(why);
            }
            if let (Ok(lo), Ok(hi)) = (state.edge(Some(letter)), state.edge(next(letter)))
                && hi.saturating_sub(lo) >= MOST_ITEMS / STEP
            {
                return Ok(None);
            }
            if let Some(rows) = state.page(letter, more)? {
                return Ok(Some(rows));
            }
            let left = until.checked_duration_since(Instant::now()).ok_or(BAD)?;
            state = self.0.changed.wait_timeout(state, left).map_err(|_| BAD)?.0;
        }
    }
}

// The endpoint also sends artwork URLs, disc metadata and ratings.
// A one-row border probe needs just the two possible sorting fields.
#[derive(Deserialize)]
struct Page<T> {
    #[serde(rename = "subsonic-response")]
    reply: ListReply<T>,
}

#[derive(Deserialize)]
struct ListReply<T> {
    status: String,
    error: Option<answers::Refused>,
    #[serde(rename = "albumList2")]
    list: Option<Albums<T>>,
}

#[derive(Deserialize)]
struct Albums<T> {
    album: Option<Vec<T>>,
}

#[derive(Deserialize)]
struct SortKey {
    name: String,
    #[serde(rename = "sortName")]
    sort_name: Option<String>,
}

fn albums<T: serde::de::DeserializeOwned>(
    client: &Client,
    path: &str,
    size: usize,
) -> Result<Vec<T>> {
    let page: Page<T> = client
        .read(path, Instant::now() + PATIENCE)
        .map_err(error)?;
    if let Some(denied) = page.reply.error {
        return Err(refusal(denied.code));
    }
    let rows = page
        .reply
        .list
        .and_then(|list| list.album)
        .unwrap_or_default();
    if page.reply.status != "ok" || rows.len() > size {
        return Err(BAD);
    }
    Ok(rows)
}

fn fetch(lists: &Client, path: &str, read: Read) -> Result<Entries> {
    let (n, size) = match read {
        Read::Sample(n) => (n, 1),
        Read::Block(n) => (n, STEP),
    };
    let offset = n
        .checked_mul(STEP)
        .filter(|n| *n <= i32::MAX as usize)
        .ok_or(BAD)?;
    let path = format!("{path}&size={size}&offset={offset}");
    if size == 1 {
        return Ok(albums::<SortKey>(lists, &path, size)?
            .into_iter()
            .map(|key| {
                let row = answers::Album {
                    name: key.name,
                    sort_name: key.sort_name,
                    ..Default::default()
                };
                (ordered(&row), None)
            })
            .collect());
    }
    Ok(albums::<answers::Album>(lists, &path, size)?
        .iter()
        .map(|row| (ordered(row), album(row)))
        .collect())
}

fn run(shared: Arc<Shared>, client: Client, path: String) {
    let Ok(mut state) = shared.state.lock() else {
        return;
    };
    loop {
        if state.closed || state.failed.is_some() {
            return;
        }
        let Some(read) = state.work() else {
            let Ok(next) = shared.changed.wait(state) else {
                return;
            };
            state = next;
            continue;
        };
        let selected = state.selected;
        state.pending.insert(read);
        drop(state);
        let result = fetch(&client, &path, read);
        let Ok(again) = shared.state.lock() else {
            return;
        };
        state = again;
        state.pending.remove(&read);
        match (read, result) {
            (Read::Block(_), _) if selected != state.selected => (),
            (_, Err(why)) => state.failed = Some(why),
            (Read::Sample(n), Ok(rows)) => {
                state.samples.insert(n, rows.first().map(|row| row.0));
            }
            (Read::Block(n), Ok(rows)) => {
                let first = rows.first().map(|row| row.0);
                if state.samples.get(&n).is_some_and(|old| *old != first) {
                    state.failed = Some(GONE);
                } else {
                    state.rows.insert(n, rows);
                }
            }
        }
        shared.changed.notify_all();
    }
}

impl Subsonic {
    pub(crate) fn browse(&mut self, name: &str) -> Result<Vec<Item>> {
        self.with(|active, until| {
            if name == "sm-albums" {
                let letters = active.list(name, until)?;
                if active.many_albums(until)? {
                    if let Some(browser) = &active.display {
                        browser.0.state.lock().map_err(|_| BAD)?.warming = true;
                        browser.0.changed.notify_all();
                    } else {
                        active.display = Browser::start(active).ok();
                    }
                }
                return Ok(letters);
            }
            let short = name.strip_suffix("-more");
            if let Some(Name::Group(Top::Albums, letter, None)) = Name::read(short.unwrap_or(name))
            {
                if active.display.is_none() {
                    active.display = Browser::start(active).ok();
                }
                if let Some(browser) = &active.display {
                    match browser.list(letter, short.is_some(), until) {
                        Ok(Some(items)) => return Ok(items),
                        Ok(None) => (),
                        Err(why) => {
                            active.display = None;
                            return Err(why);
                        }
                    }
                }
            }
            active.list(name, until)
        })
    }

    pub(crate) fn leave_browse(&mut self) {
        if let Some(active) = &mut self.session {
            active.display = None;
            active.client.close_idle();
            active.index = Default::default();
        }
    }
}

#[cfg(test)]
mod tests;
