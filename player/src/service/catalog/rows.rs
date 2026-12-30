// SPDX-License-Identifier: GPL-2.0-or-later
//! The only fields the phone may see. Provider IDs, account names,
// stream details, raw errors and file locations never go on this wire.
use super::*;
use crate::words;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shelf {
    Watching,
    Listening,
    Next,
    Added,
}

impl Shelf {
    fn name(self) -> &'static str {
        match self {
            Self::Watching => "Continue Watching",
            Self::Listening => "Continue Listening",
            Self::Next => "Next Episodes",
            Self::Added => "Recently Added",
        }
    }

    pub(super) fn items(self, home: Home) -> Vec<Item> {
        match self {
            Self::Watching | Self::Listening => home
                .begun
                .into_iter()
                .filter(|i| (i.kind == Kind::Book) == (self == Self::Listening))
                .collect(),
            Self::Next => home.next,
            Self::Added => home.added,
        }
    }
}

pub(super) struct Rows {
    headings: Vec<Key>,
    pub(super) items: Vec<Item>,
}

impl Rows {
    pub(super) fn sources(library: &dyn Library, local: bool) -> Self {
        let headings = Source::ALL
            .into_iter()
            .filter(|s| available(library, local, *s))
            .map(Key::Source)
            .collect();
        Self {
            headings,
            items: Vec::new(),
        }
    }

    pub(super) fn home(home: Home) -> Self {
        let mut headings = Vec::new();
        for (shelf, any) in [
            (
                Shelf::Watching,
                home.begun.iter().any(|i| i.kind != Kind::Book),
            ),
            (
                Shelf::Listening,
                home.begun.iter().any(|i| i.kind == Kind::Book),
            ),
            (Shelf::Next, !home.next.is_empty()),
            (Shelf::Added, !home.added.is_empty()),
        ] {
            if any {
                headings.push(Key::Shelf(shelf));
            }
        }
        let mut items = home.folders;
        items.truncate(MOST_ITEMS - headings.len());
        Self { headings, items }
    }

    pub(super) fn items(mut items: Vec<Item>) -> Self {
        items.truncate(MOST_ITEMS);
        Self {
            headings: Vec::new(),
            items,
        }
    }

    fn count(&self) -> usize {
        self.headings.len() + self.items.len()
    }

    /// Retain only the row's public values and its private lookup key.
    /// A provider's possibly large notes, artwork and playback information
    /// never go into the snapshot. Charge the entire row allocation first.
    pub(super) fn snapshot(&self, list: &str, now: Instant) -> Option<Snapshot> {
        let bytes = size_of::<Snapshot>() + list.len() + self.count() * size_of::<Card>();
        let mut room = SNAPSHOT_BYTES.checked_sub(bytes)?;
        let mut cards = Vec::with_capacity(self.count());
        cards.extend(self.headings.iter().cloned().map(Card::heading));
        let mut seen = HashMap::new();
        for item in &self.items {
            let occurrence = seen.entry((item.kind as u8, item.id.as_str())).or_insert(0);
            let card = Card::item(item, *occurrence);
            *occurrence += 1;
            // The key is a new String. Name and subtitle use exact-size
            // boxed strings. Leave room for allocation alignment as well.
            room =
                room.checked_sub(item.id.len() + card.name.len() + card.subtitle.len() + 3 * 16)?;
            cards.push(card);
        }
        Some(Snapshot {
            list: list.into(),
            cards: cards.into_boxed_slice(),
            touched: now,
        })
    }

    /// An unusually large list is still usable, one window at a time.
    pub(super) fn page(
        &self,
        list: &mut List,
        offset: usize,
        limit: usize,
        cap: usize,
    ) -> Result<Value> {
        let mut window = Vec::new();
        for index in offset..(offset + limit).min(self.count()) {
            let card = match self.headings.get(index) {
                Some(heading) => Card::heading(heading.clone()),
                None => {
                    let at = index - self.headings.len();
                    let item = &self.items[at];
                    let occurrence = self.items[..at]
                        .iter()
                        .filter(|i| i.kind == item.kind && i.id == item.id)
                        .count();
                    Card::item(item, occurrence)
                }
            };
            window.push(card);
        }
        page(list, offset, cap, self.count(), &window)
    }
}

pub(super) struct Snapshot {
    pub(super) list: Box<str>,
    pub(super) touched: Instant,
    cards: Box<[Card]>,
}

impl Snapshot {
    pub(super) fn page(
        &self,
        list: &mut List,
        offset: usize,
        limit: usize,
        cap: usize,
    ) -> Result<Value> {
        let total = self.cards.len();
        page(
            list,
            offset,
            cap,
            total,
            &self.cards[offset.min(total)..(offset + limit).min(total)],
        )
    }
}

struct Card {
    key: Key,
    name: Box<str>,
    subtitle: Box<str>,
    duration: Option<i64>,
    resume: Option<i64>,
    art: bool,
}

fn page(
    list: &mut List,
    offset: usize,
    cap: usize,
    total: usize,
    window: &[Card],
) -> Result<Value> {
    // null reserves four bytes, enough for every legal next offset.
    let mut page = json!({"STATE":"PAGE","LIST":list.id,"NEXT_OFFSET":null,"ROWS":[]});
    let mut used = page.to_string().len();
    let mut rows = Vec::new();
    for card in window {
        let token = match list.refs.iter().find(|(_, k)| k == &card.key) {
            Some((token, _)) => token.clone(),
            None => random_id().map_err(|_| UNAVAILABLE)?,
        };
        let row = card.show(&token, cap <= 4096);
        used += row.to_string().len() + usize::from(!rows.is_empty());
        if used > cap {
            if rows.is_empty() {
                return Err(UNAVAILABLE);
            }
            break;
        }
        list.remember(token, card.key.clone());
        rows.push(row);
    }
    let after = offset + rows.len();
    if after < total {
        page["NEXT_OFFSET"] = after.into();
    }
    page["ROWS"] = Value::Array(rows);
    Ok(page)
}

fn heading(reference: &str, kind: &str, name: &str, search: bool) -> Value {
    let flags = if search {
        json!(["LIST", "SEARCH"])
    } else {
        json!(["LIST"])
    };
    json!({"REF":reference, "KIND":kind, "NAME":name, "SUBTITLE":"",
        "DURATION_MS":null, "RESUME_MS":null, "FLAGS":flags})
}

fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Folder => "folder",
        Kind::Show => "show",
        Kind::Season => "season",
        Kind::Film => "film",
        Kind::Episode => "episode",
        Kind::Artist => "artist",
        Kind::Album => "album",
        Kind::Song => "song",
        Kind::Book => "book",
        Kind::Chapter => "chapter",
        Kind::Photo => "photo",
        Kind::Video => "video",
    }
}

fn milliseconds(duration: Duration) -> Option<i64> {
    i64::try_from(duration.as_millis()).ok().filter(|n| *n > 0)
}

fn about(value: &str) -> String {
    // Only descriptions filter individual location words. A slash in
    // the name of a song, artist or album belongs in its display text.
    let location = |word: &str| {
        let w = word.trim_matches(['"', '\'', '(', ')', ',', ';', '<', '>']);
        w.contains("://")
            || w.contains('\\')
            || w.starts_with('/') && w.len() > 1
            || w.starts_with("./")
            || w.starts_with("../")
            || w.starts_with("~/")
            || w.starts_with("www.")
            || w.contains('@') && w.contains('.')
            || w.parse::<std::net::IpAddr>().is_ok()
            || w.parse::<std::net::SocketAddr>().is_ok()
    };
    let text = value
        .split_whitespace()
        .filter(|w| !location(w))
        .collect::<Vec<_>>()
        .join(" ");
    words::clean(&text, 512).unwrap_or_default()
}

impl Card {
    fn heading(key: Key) -> Self {
        Self {
            key,
            name: "".into(),
            subtitle: "".into(),
            duration: None,
            resume: None,
            art: false,
        }
    }

    fn item(item: &Item, occurrence: usize) -> Self {
        let subtitle = words::list([
            item.show.clone(),
            Some(words::number(item)),
            item.artist.clone(),
            item.album.clone(),
            item.year.map(|y| y.to_string()),
            (item.kind == Kind::Folder && crate::usb::owns(&item.id))
                .then(|| item.note.clone())
                .flatten(),
        ]);
        Self {
            key: Key::Item(item.kind, item.id.clone(), occurrence),
            name: words::clean(&item.name, 96)
                .unwrap_or_else(|| "Untitled".into())
                .into_boxed_str(),
            subtitle: words::clean(&subtitle, 96)
                .unwrap_or_default()
                .into_boxed_str(),
            duration: milliseconds(item.length),
            resume: milliseconds(item.position).filter(|_| item.resumable()),
            art: super::super::thumbnail::offered(item),
        }
    }

    fn show(&self, reference: &str, radio: bool) -> Value {
        let media = match self.key {
            Key::Source(s) => return heading(reference, "source", s.name(), s != Source::Usb),
            Key::Shelf(s) => return heading(reference, "shelf", s.name(), false),
            Key::Item(kind, ..) => kind,
        };
        let mut flags = if leaf(media) {
            vec!["TITLE", "PLAY"]
        } else {
            vec!["LIST"]
        };
        if self.resume.is_some() {
            flags.push("RESUME");
        }
        if self.art && !radio {
            flags.push("ART");
        }
        json!({"REF":reference, "KIND":kind(media), "NAME":self.name, "SUBTITLE":self.subtitle,
            "DURATION_MS":self.duration, "RESUME_MS":self.resume, "FLAGS":flags})
    }
}

pub(super) fn title(
    reader: &mut dyn Library,
    item: &Item,
    reference: &str,
    radio: bool,
) -> Result<Value> {
    let (row, about) = match item.kind {
        Kind::Film | Kind::Episode | Kind::Video => {
            let title = checked_title(reader, item)?;
            (
                Card::item(&title.item, 0).show(reference, radio),
                about(&title.about),
            )
        }
        Kind::Photo | Kind::Song | Kind::Chapter => {
            let about = about(item.note.as_deref().unwrap_or_default());
            (Card::item(item, 0).show(reference, radio), about)
        }
        _ => return Err(UNAVAILABLE),
    };
    Ok(json!({"STATE":"TITLE", "ROW":row, "ABOUT":about}))
}
