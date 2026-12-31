// SPDX-License-Identifier: GPL-2.0-or-later
//! The library of the program: Jellyfin, a music server and a photo server, as many as there are.
//!
//! Each has its own sign-in and none knows of the others. The name of an entry says whose it is, see
//! `subsonic::is_own` and `immich::is_own`. The TV only asks the chosen server. Explicit whole-library
//! calls for the local assistant still ask all signed-in servers at
//! the same time, so that servers that do not answer cost no more than one `library::PATIENCE`. Their
//! part is missing then, and the first page says so.
//!
//! A song can follow one of another server, for example in what a search has found. A report belongs
//! to the server of the song that plays, and that is not always the one that was opened last.
use crate::immich::{self, Immich};
use crate::jellyfin::Jellyfin;
use crate::library::sort::Sort;
use crate::library::*;
use crate::subsonic::{self, Subsonic};
use crate::{usb, wire};
use lumo_line::player::{art::Art, day::Day};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Main,
    Special(Special),
    Usb,
}

const MUSIC: Side = Side::Special(Special::Music);
const PHOTOS: Side = Side::Special(Special::Photos);

impl Side {
    fn of(name: &str) -> Self {
        if usb::owns(name) {
            Self::Usb
        } else if subsonic::is_own(name) {
            MUSIC
        } else if immich::is_own(name) {
            PHOTOS
        } else {
            Self::Main
        }
    }
}

pub struct Servers {
    main: Jellyfin,
    music: Subsonic,
    photos: Immich,
    usb: usb::Drive,
    /// Of what was opened last, and of what plays.
    opened: Side,
    playing: Side,
}

/// The pictures of all.
struct Covers {
    main: Option<Arc<dyn Pictures>>,
    music: Option<Arc<dyn Pictures>>,
    photos: Option<Arc<dyn Pictures>>,
}

impl Pictures for Covers {
    fn picture(&self, name: &str) -> Option<Art> {
        let side = match Side::of(name) {
            Side::Main => &self.main,
            MUSIC => &self.music,
            PHOTOS => &self.photos,
            Side::Usb => return None,
        };
        side.as_ref()?.picture(name)
    }
}

/// The first page of all servers with their names. An error only if there is nothing to show.
fn together(homes: Vec<(String, Result<Home>)>) -> Result<Home> {
    let mut all: Option<Home> = None;
    let mut silent: Option<(String, &'static str)> = None;
    for (name, home) in homes {
        match (home, &mut all) {
            (Ok(home), None) => all = Some(home),
            // Only Jellyfin has more than folders, and it is the first one.
            (Ok(home), Some(all)) => all.folders.extend(home.folders),
            (Err(why), _) => match &mut silent {
                None => silent = Some((name, why)),
                Some((names, _)) => *names += &format!(" and {name}"),
            },
        }
    }
    match (all, silent) {
        (Some(home), silent) => Ok(Home { silent, ..home }),
        (None, Some((_, why))) => Err(why),
        (None, None) => Ok(Home::default()),
    }
}

/// Two servers can have the same files. What looks the same in a list is there once, and the one of the
/// music server stays.
fn without_twins(main: Vec<Item>, music: Vec<Item>) -> Vec<Item> {
    let key = |item: &Item| {
        let small = |text: &Option<String>| text.as_ref().map(|text| text.to_lowercase());
        let name = item.name.to_lowercase();
        (
            item.kind as u8,
            name,
            small(&item.artist),
            small(&item.album),
        )
    };
    let known: HashSet<_> = music.iter().map(key).collect();
    let is_new = |item: &Item| !item.kind.is_music() || !known.contains(&key(item));
    let main = main.into_iter().filter(is_new);
    main.chain(music).collect()
}

fn is_there(account: &Account) -> bool {
    matches!(account, Account::SignedIn { .. })
}

fn server(account: Account) -> String {
    match account {
        Account::SignedIn { server, .. } | Account::Code { server, .. } => server,
        Account::Nobody => String::new(),
    }
}

/// Ask on another thread, so that all are asked at the same time.
fn aside<'scope, 'env, T: Send + 'scope>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    is_there: bool,
    ask: impl FnOnce() -> T + Send + 'scope,
) -> Option<std::thread::ScopedJoinHandle<'scope, T>> {
    is_there.then(|| scope.spawn(ask))
}

impl Servers {
    pub fn new(main: Jellyfin, music: Subsonic, photos: Immich) -> Self {
        Self {
            main,
            music,
            photos,
            usb: usb::Drive::default(),
            opened: Side::default(),
            playing: Side::default(),
        }
    }

    /// In the order of the first page.
    fn accounts(&self) -> [Account; 3] {
        [
            self.main.identity(),
            self.music.account(),
            self.photos.account(),
        ]
    }

    /// Ask everyone who is signed in, and return the answers with the names of the servers.
    fn all<T: Send>(
        &mut self,
        main: impl FnOnce(&mut Jellyfin) -> Result<T>,
        music: impl FnOnce(&mut Subsonic) -> Result<T> + Send,
        photos: impl FnOnce(&mut Immich) -> Result<T> + Send,
    ) -> Vec<(String, Result<T>)> {
        const PANIC: &str = "a server is asked without a panic";
        let accounts = self.accounts();
        let [has_main, has_music, has_photos] = accounts.each_ref().map(is_there);
        let (second, third) = (&mut self.music, &mut self.photos);
        let answers = std::thread::scope(|scope| {
            let music = aside(scope, has_music, move || music(second));
            let photos = aside(scope, has_photos, move || photos(third));
            let main = has_main.then(|| main(&mut self.main));
            [
                main,
                music.map(|answer| answer.join().expect(PANIC)),
                photos.map(|answer| answer.join().expect(PANIC)),
            ]
        });
        let all = accounts.into_iter().zip(answers);
        all.filter_map(|(account, answer)| Some((server(account), answer?)))
            .collect()
    }
}

impl Library for Servers {
    fn edition(&self) -> Option<Arc<crate::jellyfin::Edition>> {
        self.main.edition()
    }

    fn select_edition(&mut self, choice: Option<Arc<crate::jellyfin::Edition>>) {
        self.main.select_edition(choice);
    }

    fn usb_cursor(&self) -> Option<UsbCursor> {
        Some(UsbCursor(self.usb.clone()))
    }

    fn select_usb(&mut self, cursor: UsbCursor) -> Result<Home> {
        self.usb.select(cursor.0)
    }

    fn phone_reader(&self) -> Option<Box<dyn Library>> {
        let mut reader = Self::new(
            self.main.reader(true),
            self.music.reader(true),
            self.photos.reader(true),
        );
        reader.main.isolate();
        reader.music.isolate();
        reader.photos.isolate();
        reader.usb = self.usb.reader();
        Some(Box::new(reader))
    }

    fn catalog_reader(&self, source: Source) -> Option<Box<dyn Library>> {
        // Only this source's signed-in client can answer. In particular
        // the longer lived USB reader retains no network accounts.
        let mut reader = Self::new(
            self.main.reader(source == Source::Jellyfin),
            self.music.reader(source == Source::Music),
            self.photos.reader(source == Source::Immich),
        );
        if source == Source::Usb {
            reader.usb = self.usb.reader();
        }
        Some(Box::new(reader))
    }

    fn has_usb(&self) -> bool {
        true
    }

    fn same_usb(&mut self) -> bool {
        self.usb.attached()
    }

    fn release_usb(&mut self) {
        self.usb.release();
    }

    fn set_day(&mut self, today: Option<Day>) {
        self.photos.set_day(today);
    }

    fn identity(&self) -> Account {
        let accounts = self.accounts();
        let first = accounts.iter().find(|account| **account != Account::Nobody);
        first.cloned().unwrap_or(Account::Nobody)
    }

    fn main_account(&self) -> Account {
        self.main.identity()
    }

    fn special_account(&self, which: Special) -> Option<Account> {
        Some(match which {
            Special::Music => self.music.account(),
            Special::Photos => self.photos.account(),
        })
    }

    fn account(&mut self) -> Result<Account> {
        self.main.account()?;
        Ok(self.identity())
    }

    fn servers(&mut self) -> Result<Vec<Server>> {
        self.main.servers()
    }

    fn sign_in(&mut self, address: &str) -> Result<()> {
        self.main.sign_in(address)
    }

    fn sign_out(&mut self) -> Result<()> {
        self.main.sign_out()
    }

    fn special_nearby(&self, which: Special) -> Option<String> {
        let port = match which {
            Special::Music => subsonic::PORT,
            Special::Photos => immich::PORT,
        };
        wire::neighbor(&self.main.address()?, port)
    }

    fn sign_in_special(&mut self, which: Special, login: &Login) -> Result<()> {
        match which {
            Special::Music => self.music.sign_in(login),
            Special::Photos => self.photos.sign_in(login),
        }
    }

    fn sign_out_special(&mut self, which: Special) -> Result<()> {
        match which {
            Special::Music => self.music.sign_out(),
            Special::Photos => self.photos.sign_out(),
        }
    }

    fn source_home(&mut self, source: Source) -> Result<Home> {
        match source {
            Source::Jellyfin => self.main.home(),
            Source::Immich => self.photos.home(true),
            Source::Music => self.music.home(true),
            Source::Usb => self.usb.home(),
        }
    }

    fn source_search(&mut self, source: Source, query: &str) -> Result<Vec<Item>> {
        match source {
            Source::Jellyfin => self.main.search(query),
            Source::Immich => self.photos.search(query),
            Source::Music => self.music.search(query),
            Source::Usb => Err(usb::CHOOSE),
        }
    }

    fn home(&mut self) -> Result<Home> {
        let count = self.accounts().iter().filter(|one| is_there(one)).count();
        if count == 0 {
            // It knows why there is nothing.
            return self.main.home();
        }
        let is_alone = count == 1;
        together(self.all(
            |main| main.home(),
            |music| music.home(is_alone),
            |photos| photos.home(is_alone),
        ))
    }

    fn browse(&mut self, id: &str) -> Result<Vec<Item>> {
        if id == "sm-albums" || id.starts_with("sm-albums-in-") {
            self.music.browse(id)
        } else {
            self.list(id)
        }
    }

    fn reduced(&self, id: &str) -> bool {
        Side::of(id) == Side::Main && self.main.reduced(id)
    }

    fn sorted(&mut self, id: &str, shows: bool, sort: Sort) -> Result<Vec<Item>> {
        match Side::of(id) {
            Side::Main => self.main.sorted(id, shows, sort),
            _ => self.browse(id),
        }
    }

    fn leave_browse(&mut self) {
        self.music.leave_browse();
        self.main.leave_browse();
        self.photos.leave_browse();
    }

    fn list(&mut self, id: &str) -> Result<Vec<Item>> {
        match Side::of(id) {
            Side::Main => self.main.list(id),
            MUSIC => self.music.list(id),
            PHOTOS => self.photos.list(id),
            Side::Usb => self.usb.list(id),
        }
    }

    fn search(&mut self, words: &str) -> Result<Vec<Item>> {
        if self.accounts().iter().skip(1).all(|one| !is_there(one)) {
            return self.main.search(words);
        }
        let mut answers = self.all(
            |main| main.search(words),
            |music| music.search(words),
            |photos| photos.search(words),
        );
        // A part of an answer is better than none.
        let mut found = Vec::new();
        let mut failed = None;
        for (_, answer) in answers.drain(..) {
            match answer {
                Ok(items) => found = without_twins(found, items),
                Err(why) if failed.is_none() => failed = Some(why),
                Err(_) => {}
            }
        }
        match failed {
            Some(why) if found.is_empty() => Err(why),
            _ => Ok(search::ranked(words, found)),
        }
    }

    fn title(&mut self, id: &str) -> Result<Title> {
        match Side::of(id) {
            PHOTOS => self.photos.title(id),
            Side::Usb => self.usb.title(id),
            _ => self.main.title(id),
        }
    }

    fn video_info(&mut self, list: &str, offset: usize) -> Result<VideoInfo> {
        self.photos.video_info(list, offset)
    }

    fn open(&mut self, wish: &Wish) -> Result<Data> {
        self.opened = Side::of(&wish.id);
        match self.opened {
            PHOTOS => self.photos.open(wish),
            Side::Usb => self.usb.open(wish),
            _ => self.main.open(wish),
        }
    }

    fn alternate_picture(&mut self, wish: &Wish) -> Result<Option<Data>> {
        if self.opened == Side::Main && Side::of(&wish.id) == Side::Main {
            self.main.alternate_picture(wish)
        } else {
            Ok(None)
        }
    }

    fn convert(&mut self, wish: &Wish) -> Result<Data> {
        self.opened = Side::of(&wish.id);
        match self.opened {
            // It has sent the best that it has.
            PHOTOS => Err(immich::UNFIT),
            Side::Usb => Err(usb::UNFIT),
            _ => self.main.convert(wish),
        }
    }

    fn song(&mut self, id: &str, from: Duration) -> Result<Song> {
        self.opened = Side::of(id);
        match self.opened {
            Side::Main => self.main.song(id, from),
            MUSIC => self.music.song(id, from),
            Side::Usb => self.usb.song(id, from),
            PHOTOS => Err("There is no music on a photo server."),
        }
    }

    fn subtitles(&mut self, id: &str, number: u32) -> Result<String> {
        match Side::of(id) {
            Side::Main => self.main.subtitles(id, number),
            Side::Usb => self.usb.subtitles(id, number),
            PHOTOS | MUSIC => Err("No subtitles for this video."),
        }
    }

    fn report(&mut self, moment: Moment, position: Duration) -> Result<()> {
        if moment == Moment::Begins {
            self.playing = self.opened;
        }
        match self.playing {
            Side::Main => self.main.report(moment, position),
            MUSIC => self.music.report(moment, position),
            // It does not want to know.
            PHOTOS | Side::Usb => Ok(()),
        }
    }

    fn mark(&mut self, id: &str, is_seen: bool) -> Result<()> {
        match Side::of(id) {
            Side::Main => self.main.mark(id, is_seen),
            _ => Err(NO_MARKS),
        }
    }

    fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        if let Some(media) = self.usb.pictures() {
            return Some(media);
        }
        let (main, music, photos) = (
            self.main.pictures(),
            self.music.pictures(),
            self.photos.pictures(),
        );
        let is_there = [&main, &music, &photos].iter().any(|one| one.is_some());
        let covers = || Covers {
            main,
            music,
            photos,
        };
        is_there.then(|| Arc::new(covers()) as _)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: Kind, name: &str, artist: Option<&str>) -> Item {
        Item {
            artist: artist.map(Into::into),
            ..Item::new(id.into(), kind, name.into())
        }
    }

    #[test]
    fn servers_without_an_answer_do_not_hide_the_others() {
        let home = |name: &str| {
            Ok(Home {
                folders: vec![item(name, Kind::Folder, name, None)],
                ..Home::default()
            })
        };
        let all = |homes: [Result<Home>; 3]| {
            let names = ["Films", "Navidrome", "Immich"].map(String::from);
            let home = together(names.into_iter().zip(homes).collect())?;
            let folders = home.folders.into_iter().map(|folder| folder.id);
            Ok((folders.collect::<Vec<_>>().join(" "), home.silent))
        };
        let silent = |names: &str| Some((names.to_string(), "Why."));
        assert_eq!(
            all([home("a"), home("sm"), home("pm")]),
            Ok(("a sm pm".into(), None))
        );
        assert_eq!(
            all([home("a"), Err("Why."), home("pm")]),
            Ok(("a pm".into(), silent("Navidrome")))
        );
        assert_eq!(
            all([Err("Why."), home("sm"), Err("Other.")]),
            Ok(("sm".into(), silent("Films and Immich")))
        );
        assert_eq!(all([Err("One."), Err("Two."), Err("Three.")]), Err("One."));
    }

    #[test]
    fn a_name_says_whose_it_is() {
        let id = "0c9d1c70e0f34b5d831ba5725ef81b12";
        assert_eq!(Side::of(id), Side::Main);
        assert_eq!(Side::of("sm-albums"), MUSIC);
        assert_eq!(Side::of("pm-albums"), PHOTOS);
        assert_eq!(Side::of("u-4523af"), Side::Usb);
    }

    #[test]
    fn the_same_song_of_both_servers_is_found_once() {
        let main = vec![
            item("a", Kind::Song, "Tide", Some("The Lanterns")),
            item("b", Kind::Song, "Tide", Some("Nora Vale")),
            item("c", Kind::Film, "Tide", None),
            item("d", Kind::Folder, "Evening", None),
        ];
        let music = vec![
            item("st-1", Kind::Song, "tide", Some("the lanterns")),
            item("sp-1", Kind::Folder, "Evening", None),
        ];
        let found = without_twins(main, music);
        let ids: Vec<_> = found.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "d", "st-1", "sp-1"]);
    }
}
