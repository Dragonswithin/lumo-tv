// SPDX-License-Identifier: GPL-2.0-or-later
//! The library of the program: Jellyfin, a music server, or both as one.
//!
//! Each has its own sign-in and neither knows of the other. The name of an entry says whose it is, see
//! `subsonic::is_own`. What concerns both, the first page and a search, is asked at the same time, so
//! that one server that does not answer costs no more than one `library::PATIENCE`. Its part is
//! missing then, and the first page says so.
//!
//! A song can follow one of the other server, for example in what a search has found. A report belongs
//! to the server of the song that plays, and that is not always the one that was opened last.
use crate::jellyfin::Jellyfin;
use crate::library::*;
use crate::subsonic::{self, Subsonic};
use lumo_line::player::art::Art;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Main,
    Music,
}

impl Side {
    fn of(name: &str) -> Self {
        match subsonic::is_own(name) {
            true => Self::Music,
            false => Self::Main,
        }
    }
}

pub struct Servers {
    main: Jellyfin,
    music: Subsonic,
    /// Of what was opened last, and of what plays.
    opened: Side,
    playing: Side,
}

/// The covers of both.
struct Covers {
    main: Option<Arc<dyn Pictures>>,
    music: Option<Arc<dyn Pictures>>,
}

impl Pictures for Covers {
    fn picture(&self, name: &str) -> Option<Art> {
        let side = match Side::of(name) {
            Side::Main => &self.main,
            Side::Music => &self.music,
        };
        side.as_ref()?.picture(name)
    }
}

/// The first page. An error only if there is nothing to show.
fn together(main: Result<Home>, music: Result<Home>, names: [String; 2]) -> Result<Home> {
    let [main_name, music_name] = names;
    match (main, music) {
        (Ok(mut home), Ok(music)) => {
            home.folders.extend(music.folders);
            Ok(home)
        }
        (Ok(home), Err(why)) => Ok(Home {
            silent: Some((music_name, why)),
            ..home
        }),
        (Err(why), Ok(home)) => Ok(Home {
            silent: Some((main_name, why)),
            ..home
        }),
        (Err(why), Err(_)) => Err(why),
    }
}

/// Both can have the same files. What looks the same in a list is there once, and the one of the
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

impl Servers {
    pub fn new(main: Jellyfin, music: Subsonic) -> Self {
        Self {
            main,
            music,
            opened: Side::default(),
            playing: Side::default(),
        }
    }

    /// Ask both at the same time. Only for two that are signed in.
    fn both<T: Send>(
        &mut self,
        main: impl FnOnce(&mut Jellyfin) -> Result<T>,
        music: impl FnOnce(&mut Subsonic) -> Result<T> + Send,
    ) -> [Result<T>; 2] {
        let other = &mut self.music;
        std::thread::scope(|scope| {
            let music = scope.spawn(move || music(other));
            let main = main(&mut self.main);
            [
                main,
                music.join().expect("a server is asked without a panic"),
            ]
        })
    }
}

impl Library for Servers {
    fn identity(&self) -> Account {
        match self.main.identity() {
            Account::Nobody => self.music.account(),
            main => main,
        }
    }

    fn main_account(&self) -> Account {
        self.main.identity()
    }

    fn music_account(&self) -> Option<Account> {
        Some(self.music.account())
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

    fn music_nearby(&self) -> Option<String> {
        subsonic::neighbor(&self.main.address()?)
    }

    fn sign_in_music(&mut self, login: &Login) -> Result<()> {
        self.music.sign_in(login)
    }

    fn sign_out_music(&mut self) -> Result<()> {
        self.music.sign_out()
    }

    fn home(&mut self) -> Result<Home> {
        let accounts = [self.main.identity(), self.music.account()];
        match [&accounts[0], &accounts[1]].map(is_there) {
            [_, false] => self.main.home(),
            [false, true] => self.music.home(true),
            [true, true] => {
                let [main, music] = self.both(|main| main.home(), |music| music.home(false));
                together(main, music, accounts.map(server))
            }
        }
    }

    fn list(&mut self, id: &str) -> Result<Vec<Item>> {
        match Side::of(id) {
            Side::Main => self.main.list(id),
            Side::Music => self.music.list(id),
        }
    }

    fn search(&mut self, words: &str) -> Result<Vec<Item>> {
        let accounts = [self.main.identity(), self.music.account()];
        let found = match accounts.each_ref().map(is_there) {
            [_, false] => return self.main.search(words),
            [false, true] => self.music.search(words)?,
            [true, true] => {
                let both = self.both(|main| main.search(words), |music| music.search(words));
                match both {
                    [Ok(main), Ok(music)] => without_twins(main, music),
                    // Half of an answer is better than none.
                    [Ok(found), Err(_)] | [Err(_), Ok(found)] => found,
                    [Err(why), Err(_)] => return Err(why),
                }
            }
        };
        Ok(search::ranked(words, found))
    }

    fn title(&mut self, id: &str) -> Result<Title> {
        self.main.title(id)
    }

    fn open(&mut self, wish: &Wish) -> Result<Data> {
        self.opened = Side::Main;
        self.main.open(wish)
    }

    fn convert(&mut self, wish: &Wish) -> Result<Data> {
        self.opened = Side::Main;
        self.main.convert(wish)
    }

    fn song(&mut self, id: &str, from: Duration) -> Result<Song> {
        self.opened = Side::of(id);
        match self.opened {
            Side::Main => self.main.song(id, from),
            Side::Music => self.music.song(id, from),
        }
    }

    fn subtitles(&mut self, id: &str, number: u32) -> Result<String> {
        self.main.subtitles(id, number)
    }

    fn report(&mut self, moment: Moment, position: Duration) -> Result<()> {
        if moment == Moment::Begins {
            self.playing = self.opened;
        }
        match self.playing {
            Side::Main => self.main.report(moment, position),
            Side::Music => self.music.report(moment, position),
        }
    }

    fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        let (main, music) = (self.main.pictures(), self.music.pictures());
        (main.is_some() || music.is_some()).then(|| Arc::new(Covers { main, music }) as _)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: Kind, name: &str, artist: Option<&str>) -> Item {
        Item {
            id: id.into(),
            kind,
            name: name.into(),
            show: None,
            season: None,
            episode: None,
            artist: artist.map(Into::into),
            album: None,
            year: None,
            length: Duration::ZERO,
            position: Duration::ZERO,
            is_seen: false,
            art: None,
        }
    }

    #[test]
    fn one_server_without_an_answer_does_not_hide_the_other() {
        let home = |name: &str| {
            Ok(Home {
                folders: vec![item(name, Kind::Folder, name, None)],
                ..Home::default()
            })
        };
        let names = || ["Films".to_string(), "Navidrome".to_string()];
        let folders = |home: &Home| -> Vec<_> {
            home.folders
                .iter()
                .map(|folder| folder.id.clone())
                .collect()
        };
        let all = together(home("a"), home("sm"), names()).unwrap();
        assert_eq!(
            (folders(&all), all.silent),
            (vec!["a".into(), "sm".into()], None)
        );
        let main = together(home("a"), Err("Why."), names()).unwrap();
        assert_eq!(folders(&main), ["a"]);
        assert_eq!(main.silent, Some(("Navidrome".into(), "Why.")));
        let music = together(Err("Why."), home("sm"), names()).unwrap();
        assert_eq!(music.silent, Some(("Films".into(), "Why.")));
        assert_eq!(together(Err("One."), Err("Two."), names()), Err("One."));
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
