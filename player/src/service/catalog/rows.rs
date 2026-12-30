// SPDX-License-Identifier: GPL-2.0-or-later
//! The only fields the phone may see. Provider IDs, account names,
// stream details, raw errors and file locations never go on this wire.
use super::*;
use crate::words;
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

    pub(super) fn page(
        &self,
        list: &mut List,
        offset: usize,
        limit: usize,
        cap: usize,
    ) -> Result<Value> {
        let total = self.headings.len() + self.items.len();
        // null reserves four bytes, enough for every legal next offset.
        let mut page = json!({"STATE":"PAGE","LIST":list.id,"NEXT_OFFSET":null,"ROWS":[]});
        let mut used = page.to_string().len();
        let mut rows = Vec::new();
        for index in offset..(offset + limit).min(total) {
            let (key, item) = match self.headings.get(index) {
                Some(heading) => (heading.clone(), None),
                None => {
                    let at = index - self.headings.len();
                    let item = &self.items[at];
                    let occurrence = self.items[..at]
                        .iter()
                        .filter(|i| i.kind == item.kind && i.id == item.id)
                        .count();
                    (
                        Key::Item(item.kind, item.id.clone(), occurrence),
                        Some(item),
                    )
                }
            };
            let token = match list.refs.iter().find(|(_, k)| k == &key) {
                Some((token, _)) => token.clone(),
                None => random_id().map_err(|_| UNAVAILABLE)?,
            };
            let row = match (&key, item) {
                (Key::Source(s), _) => heading(&token, "source", s.name(), *s != Source::Usb),
                (Key::Shelf(s), _) => heading(&token, "shelf", s.name(), false),
                (_, Some(item)) => details(&token, item),
                _ => return Err(UNAVAILABLE),
            };
            used += row.to_string().len() + usize::from(!rows.is_empty());
            if used > cap {
                if rows.is_empty() {
                    return Err(UNAVAILABLE);
                }
                break;
            }
            list.remember(token, key);
            rows.push(row);
        }
        let after = offset + rows.len();
        if after < total {
            page["NEXT_OFFSET"] = after.into();
        }
        page["ROWS"] = Value::Array(rows);
        Ok(page)
    }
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

fn plain(value: &str, limit: usize) -> String {
    let text = words::clean(value, limit).unwrap_or_default();
    // A description can itself contain a media URL or absolute path.
    if text.contains("://")
        || text
            .split_whitespace()
            .any(|word| word.starts_with('/') && word.len() > 1 || word.contains('\\'))
    {
        return String::new();
    }
    text
}

fn details(reference: &str, item: &Item) -> Value {
    let mut name = plain(&item.name, 96);
    if name.is_empty() {
        name = "Untitled".into();
    }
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
    let resume =
        milliseconds(item.position).filter(|_| !item.is_seen && item.position < item.length);
    let action = if leaf(item.kind) { "TITLE" } else { "LIST" };
    json!({"REF":reference,"KIND":kind(item.kind),"NAME":name,
        "SUBTITLE":plain(&subtitle, 96), "DURATION_MS":milliseconds(item.length),
        "RESUME_MS":resume,"FLAGS":[action]})
}

pub(super) fn title(reader: &mut dyn Library, item: &Item, reference: &str) -> Result<Value> {
    let (row, about) = match item.kind {
        Kind::Film | Kind::Episode | Kind::Video => {
            let title = reader.title(&item.id).map_err(|_| UNAVAILABLE)?;
            if title.item.id != item.id || title.item.kind != item.kind {
                return Err(UNAVAILABLE);
            }
            (details(reference, &title.item), plain(&title.about, 512))
        }
        Kind::Photo | Kind::Song | Kind::Chapter => {
            let about = plain(item.note.as_deref().unwrap_or_default(), 512);
            (details(reference, item), about)
        }
        _ => return Err(UNAVAILABLE),
    };
    Ok(json!({"STATE":"TITLE", "ROW":row, "ABOUT":about}))
}
