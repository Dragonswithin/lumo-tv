// SPDX-License-Identifier: GPL-2.0-or-later
//! One checked phone selection, presented through the TV's normal visit.
//! Read the title and build the page before Base stops any current item.
//! Base then requests the prepared page, presents it and chooses once.
use super::*;
use crate::library::{Item, Kind, UsbCursor};
use std::time::Instant;

const LIFE: Duration = Duration::from_secs(10);

pub(super) fn private(name: &str) -> bool {
    name.starts_with("title.phone-") || name.starts_with("list.phone-")
}

enum Pick {
    Movie(Box<Title>, Option<std::sync::Arc<crate::jellyfin::Edition>>),
    Music(Queue),
    Photos(shelves::Shelf),
}

pub(crate) struct Pending {
    pub(crate) name: String,
    pub(crate) expires: Instant,
    account: Option<Account>,
    source: Source,
    usb: Option<UsbCursor>,
    page: Page,
    pick: Pick,
}

pub(super) struct Opened {
    name: String,
    expires: Instant,
    // Photos use the normal slide show, including the adjacent groups.
    page: Page,
    photos: bool,
}

fn play_row(item: &Item, resume: bool, only_picture: bool) -> Page {
    let (id, label) = if resume {
        (
            "resume",
            format!("Resume at {}", words::place(item.position)),
        )
    } else if only_picture {
        ("start", "Play Without Sound".into())
    } else {
        ("start", "Play".into())
    };
    let row = Row::new(id, &label, Value::Action).with_art(item.art.as_deref());
    Page {
        title: words::cut(&item.name, 64),
        about: words::cut(
            &words::list([item.show.clone(), item.artist.clone(), item.album.clone()]),
            64,
        ),
        rows: vec![row],
        ..Page::default()
    }
}

impl Visit {
    pub(crate) fn cancel_phone(&mut self) {
        self.pending_phone = None;
        self.phone = None;
    }

    pub(crate) fn prepare_phone(
        &mut self,
        reader: &mut dyn Library,
        source: Source,
        items: Vec<Item>,
        at: usize,
        resume: bool,
    ) -> Result<(String, usize, &'static str)> {
        let item = items.get(at).ok_or(STALE)?;
        let action = if resume { "RESUME" } else { "START" };
        let token = crate::logins::random_id().map_err(|_| STALE)?;
        let name = format!(
            "{}.phone-{token}",
            if matches!(item.kind, Kind::Film | Kind::Episode | Kind::Video) {
                "title"
            } else {
                "list"
            }
        );
        let (row, action, pick, page) = match item.kind {
            Kind::Film | Kind::Episode | Kind::Video => {
                let title = reader.title(&item.id)?;
                if title.item.id != item.id
                    || title.item.kind != item.kind
                    || resume && !title.item.resumable()
                {
                    return Err(STALE);
                }
                let page = play_row(&title.item, resume, title.only_picture);
                (
                    0,
                    action,
                    Pick::Movie(Box::new(title), reader.edition()),
                    page,
                )
            }
            Kind::Song | Kind::Chapter => {
                if resume && !item.resumable() {
                    return Err(STALE);
                }
                let mut queue = Queue::new(&items, None).ok_or(STALE)?;
                // A playlist can contain the same track twice. Keep the
                // requested occurrence even among photos and subfolders.
                queue.at = items[..at].iter().filter(|i| i.kind.is_heard()).count();
                if resume {
                    queue.from = item.position;
                }
                (0, action, Pick::Music(queue), play_row(item, resume, false))
            }
            Kind::Photo if !resume => {
                let photo = |i: &Item| i.kind == Kind::Photo;
                let index = items[..at].iter().filter(|i| photo(i)).count();
                let shelf = shelves::Shelf {
                    name: name.clone(),
                    title: "Photos".into(),
                    items: items.into_iter().filter(photo).collect(),
                };
                let group = (shelf.items.len() > shelves::ROWS).then_some(index / shelves::ROWS);
                let view = shelf.page(group)?;
                (index % shelves::ROWS, "PHOTO", Pick::Photos(shelf), view)
            }
            _ => return Err(STALE),
        };
        let usb = if source == Source::Usb {
            Some(reader.usb_cursor().ok_or(STALE)?)
        } else {
            None
        };
        self.pending_phone = Some(Box::new(Pending {
            account: sources::account(reader, source),
            name: name.clone(),
            expires: Instant::now() + LIFE,
            source,
            usb,
            page,
            pick,
        }));
        Ok((name, row, action))
    }

    pub(super) fn phone_allowed(&self, library: &dyn Library, name: &str) -> bool {
        let source = match &self.pending_phone {
            Some(p)
                if p.name == name
                    && p.expires > Instant::now()
                    && p.account == sources::account(library, p.source) =>
            {
                Some(p.source)
            }
            _ if self.phone.as_ref().is_some_and(|o| {
                o.name == name || o.photos && self.shelf.as_ref().is_some_and(|s| s.has(name))
            }) =>
            {
                self.source
            }
            _ => None,
        };
        match source {
            Some(Source::Usb) => library.has_usb(),
            Some(s) => !self.local && sources::signed_in(library, s),
            None => false,
        }
    }

    fn open_phone(&mut self, library: &mut dyn Library, pending: Pending) -> Result<()> {
        if pending.expires <= Instant::now() {
            return Err(STALE);
        }
        // A stale selection cannot replace the TV's current drive reader.
        let home = match pending.usb {
            Some(cursor) => Some(library.select_usb(cursor)?),
            None => {
                library.release_usb();
                None
            }
        };
        let languages = std::mem::take(&mut self.languages);
        self.clear_shelves();
        self.languages = languages;
        self.source = Some(pending.source);
        self.home = home;
        match pending.pick {
            Pick::Movie(title, edition) => {
                if pending.source == Source::Jellyfin {
                    library.select_edition(edition);
                }
                self.details = Some(details::Details::new(*title, &self.languages));
            }
            Pick::Music(queue) => self.queue = Some(queue),
            Pick::Photos(shelf) => self.shelf = Some(shelf),
        }
        self.phone = Some(Opened {
            name: pending.name,
            expires: pending.expires,
            page: pending.page,
            photos: self.shelf.is_some(),
        });
        Ok(())
    }

    pub(super) fn phone_page(&mut self, library: &mut dyn Library, name: &str) -> Result<Page> {
        if self.pending_phone.as_ref().is_some_and(|p| p.name == name) {
            let pending = self.pending_phone.take().ok_or(STALE)?;
            self.open_phone(library, *pending)?;
        }
        if self.source == Some(Source::Usb) && !library.same_usb() {
            return Err(crate::usb::CHANGED);
        }
        let open = self.phone.as_ref().ok_or(STALE)?;
        if name == open.name {
            return Ok(open.page.clone());
        }
        self.shelf(library, name)
    }

    pub(super) fn phone_choice(&mut self, name: &str, row: &str) -> Result<Effect> {
        let open = self
            .phone
            .as_mut()
            .filter(|p| p.name == name && p.expires > Instant::now())
            .ok_or(STALE)?;
        if open.photos {
            return Err(STALE);
        }
        let page = &mut open.page;
        let action = page
            .rows
            .first_mut()
            .filter(|r| r.id == row && r.value == Value::Action)
            .ok_or(STALE)?;
        let effect = if let Some(d) = &self.details {
            if row == "resume" {
                d.resume()
            } else {
                d.start(Duration::ZERO)
            }
        } else {
            Effect::Music(self.queue.clone().ok_or(STALE)?)
        };
        // Base reloads this page on stop. That must never repeat PLAY.
        *action = Row::new("back", "Back", Value::Leave);
        Ok(effect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::Sample;

    #[test]
    fn phone_play_shows_the_selected_photo_and_keeps_adjacent_groups() {
        let mut library = Sample::default();
        let mut visit = Visit::new(8);
        let make = |i| Item::new(format!("p{i}"), Kind::Photo, format!("Photo {i}"));
        let mut photos: Vec<_> = (0..60).map(make).collect();
        photos.insert(1, Item::new("folder".into(), Kind::Folder, "Folder".into()));
        let (name, row, action) = visit
            .prepare_phone(&mut library, Source::Jellyfin, photos, 59, false)
            .unwrap();
        assert_eq!(action, "PHOTO");
        assert_eq!(row, 2);
        let address = player::address(8, &name);
        let reply = visit
            .request(&mut library, &Order::Page(address.clone()), false)
            .unwrap();
        let page = Page::read(&reply.lines, &address).unwrap();
        let Value::Photo(photo) = &page.rows[row].value else {
            panic!()
        };
        assert_eq!(photo.number, 59);
        assert_eq!(photo.count, 60);
        let earlier = page.rows.iter().find(|r| r.id == player::BEFORE).unwrap();
        let Value::Page { id, .. } = &earlier.value else {
            panic!()
        };
        let address = player::address(8, id);
        let reply = visit
            .request(&mut library, &Order::Page(address.clone()), false)
            .unwrap();
        assert_eq!(Page::read(&reply.lines, &address).unwrap().rows[0].id, "p0");
    }

    #[test]
    fn phone_play_resumes_the_right_occurrence_and_expires_before_a_late_choice() {
        let mut library = Sample::default();
        let mut visit = Visit::new(8);
        let mut item = Item::new("song".into(), Kind::Chapter, "Chapter".into());
        item.position = Duration::from_secs(80);
        item.length = Duration::from_secs(90);
        let (name, _, _) = visit
            .prepare_phone(
                &mut library,
                Source::Jellyfin,
                vec![item.clone(), item],
                1,
                true,
            )
            .unwrap();
        let address = player::address(8, &name);
        visit
            .request(&mut library, &Order::Page(address.clone()), false)
            .unwrap();
        let q = visit.queue.as_ref().unwrap();
        assert_eq!(q.at, 1);
        assert_eq!(q.from, Duration::from_secs(80));
        visit.phone.as_mut().unwrap().expires = Instant::now();
        let choose = Order::Choose {
            page: address,
            row: "resume".into(),
            choice: Choice::Action,
        };
        assert!(visit.request(&mut library, &choose, false).is_err());
    }
}
