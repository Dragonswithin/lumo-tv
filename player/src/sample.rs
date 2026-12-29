// SPDX-License-Identifier: GPL-2.0-or-later
//! A library without a server: made-up films, shows and songs for tests, drawn pictures and
//! assistants that nobody has let in yet.
//!
//! It has one of everything that a page has to cope with: a film that somebody has begun, one that
//! the server has to convert, one in three files, a long name, a folder with many entries, shows
//! with seasons, an album with a guest and a song without one.
//! It keeps what it hears about a film, so a second look finds the new place. There are no films
//! behind the names. `Sample::open` gives an empty file, and whoever wants more puts files beside it,
//! as the stand-in server does (`tests/support/server.rs`). A song is as long as it says, and silent.
use crate::library::{
    Account, Data, Home, Item, Kind, Library, Medium, Moment, Picture, Range, Result, Server, Song,
    Title, Track, Wish, music::Part,
};
use std::io::Cursor;
use std::time::Duration;

pub const SERVER: &str = "Sample Server";
pub const ADDRESS: &str = "http://192.0.2.7:8096";
pub const USER: &str = "Viewer";
pub const CODE: &str = "482915";
/// So often somebody has to look at the code before it is confirmed.
pub const LOOKS: u32 = 3;
const GONE: &str = "The server does not have this any more.";
const MINUTE: Duration = Duration::from_secs(60);
/// Three for each letter make a folder that nobody wants to go through with the arrows.
const WORDS: [&str; 26] = [
    "Amber", "Birch", "Copper", "Dune", "Ember", "Fern", "Granite", "Harbor", "Indigo", "Juniper",
    "Kelp", "Lantern", "Maple", "North", "Orchard", "Pebble", "Quartz", "Ripple", "Silver",
    "Timber", "Umber", "Valley", "Willow", "Xenon", "Yarrow", "Zinc",
];
const KINDS: [&str; 3] = ["Reel", "Study", "Walk"];
/// A frame of stereo in AAC at 48 kHz with nothing to hear, and how many samples it lasts.
const SILENCE: [u8; 13] = [
    0xff, 0xf1, 0x4c, 0x80, 0x01, 0xbf, 0xfc, 0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c,
];
const SAMPLES: u128 = 1024;
const BAND: &str = "The Lanterns";
const SINGER: &str = "Nora Vale";

/// A track as a file has it. `Track` is what the player makes of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub medium: Medium,
    /// As FFmpeg calls it, and so does Jellyfin.
    pub codec: &'static str,
    pub language: &'static str,
    pub name: Option<&'static str>,
    pub channels: u32,
}

/// The tracks of a film after its pictures.
type Streams = &'static [Stream];

const fn sound(codec: &'static str, language: &'static str, channels: u32) -> Stream {
    Stream {
        medium: Medium::Sound,
        codec,
        language,
        name: None,
        channels,
    }
}

const fn subtitles(language: &'static str) -> Stream {
    Stream {
        medium: Medium::Subtitles,
        codec: "subrip",
        language,
        name: None,
        channels: 0,
    }
}

/// Subtitles as a disc has them. They are pictures, and the file says that they are on.
pub const DISC: &str = "PGSSUB";
const COMMENTARY: Stream = Stream {
    name: Some("Commentary"),
    ..sound("aac", "eng", 2)
};
const RICH: Streams = &[
    sound("eac3", "eng", 6),
    COMMENTARY,
    subtitles("eng"),
    subtitles("deu"),
    Stream {
        codec: DISC,
        ..subtitles("eng")
    },
];
const CONVERTED: Streams = &[sound("dts", "eng", 6), subtitles("eng")];
const PLAIN: Streams = &[sound("aac", "eng", 2)];
const SHOW: Streams = &[sound("ac3", "eng", 6), subtitles("eng"), subtitles("spa")];

#[derive(Clone, Debug)]
struct Entry {
    item: Item,
    /// The entry that has it in its list, or the first file of its film.
    parent: usize,
    about: &'static str,
    picture: Picture,
    streams: Streams,
}

pub struct Sample {
    account: Account,
    looks: u32,
    /// The number of an entry is its place here. The first one is the server itself.
    entries: Vec<Entry>,
    /// What somebody has begun, the last one first.
    begun: Vec<usize>,
    /// The next episode of a show.
    next: Vec<usize>,
    /// What was opened last, and what plays. The next song is open before the last one ends.
    opened: Option<usize>,
    playing: Option<usize>,
}

/// As a server names its entries: 32 digits.
fn id(number: usize) -> String {
    format!("{number:032x}")
}

fn picture(height: u32, range: Range) -> Picture {
    Picture {
        width: height * 16 / 9,
        height,
        range,
        is_original: true,
    }
}

impl Default for Sample {
    /// Somebody is signed in and has begun a few things.
    fn default() -> Self {
        let mut sample = Self {
            account: Account::SignedIn {
                server: SERVER.into(),
                user: USER.into(),
            },
            looks: 0,
            entries: Vec::new(),
            begun: Vec::new(),
            next: Vec::new(),
            opened: None,
            playing: None,
        };
        let root = sample.add(0, Kind::Folder, SERVER);
        let films = sample.add(root, Kind::Folder, "Films");
        let shows = sample.add(root, Kind::Folder, "Shows");

        let blue = sample.film(films, "Blue Hour", 2026, 92, RICH);
        sample.entries[blue].picture = picture(2160, Range::Hdr10);
        sample.entries[blue].about = "The last ferry has left, and the island has one evening \
            to find out who is still on it.";
        let first = sample.film(films, "First Light", 2025, 8, PLAIN);
        sample.entries[first].item.is_seen = true;
        let night = sample.film(films, "Night Flight", 2024, 118, CONVERTED);
        sample.entries[night].about = "A mail plane, a storm over the pass and a radio that \
            answers in the wrong voice.";
        let long = "The Slow and Careful Repair of Every Clock in the Town";
        let clocks = sample.film(films, long, 2023, 47, PLAIN);
        sample.film(films, "Überfahrt nach Süden", 2022, 87, PLAIN);
        for (at, word) in WORDS.iter().enumerate() {
            for kind in KINDS {
                let minutes = 60 + at as u32;
                sample.film(films, &format!("{word} {kind}"), 2021, minutes, PLAIN);
            }
        }

        let radio = sample.show(shows, "Low Tide Radio", 2025, &[8, 6]);
        let planets = sample.show(shows, "Paper Planets", 2026, &[4]);
        // As a server sorts them. Nothing below needs the old order.
        let fourth = sample.episode(radio, 2, 4);
        sample.stop_at(blue, 43 * MINUTE);
        sample.stop_at(fourth, 25 * MINUTE);
        sample.begun = vec![blue, fourth];
        let seen = sample.episode(planets, 1, 1);
        sample.entries[seen].item.is_seen = true;
        sample.next = vec![sample.episode(planets, 1, 2)];
        for minutes in [52, 42] {
            sample.film(clocks, long, 2023, minutes, PLAIN);
        }
        sample.music(root);
        sample
    }
}

impl Sample {
    /// The same library, but nobody is signed in.
    pub fn without_account() -> Self {
        Self {
            account: Account::Nobody,
            ..Self::default()
        }
    }

    fn add(&mut self, parent: usize, kind: Kind, name: &str) -> usize {
        self.entries.push(Entry {
            item: Item {
                id: id(self.entries.len()),
                kind,
                name: name.into(),
                show: None,
                season: None,
                episode: None,
                artist: None,
                album: None,
                year: None,
                length: Duration::ZERO,
                position: Duration::ZERO,
                is_seen: false,
            },
            parent,
            about: "",
            picture: picture(1080, Range::Sdr),
            streams: &[],
        });
        self.entries.len() - 1
    }

    fn film(
        &mut self,
        parent: usize,
        name: &str,
        year: u32,
        minutes: u32,
        streams: Streams,
    ) -> usize {
        let film = self.add(parent, Kind::Film, name);
        let entry = &mut self.entries[film];
        entry.item.year = Some(year);
        entry.item.length = minutes * MINUTE;
        entry.streams = streams;
        film
    }

    /// A show with so many episodes in each season.
    fn show(&mut self, parent: usize, name: &str, year: u32, seasons: &[u32]) -> usize {
        let show = self.add(parent, Kind::Show, name);
        self.entries[show].item.year = Some(year);
        for (season, episodes) in (1..).zip(seasons) {
            let list = self.add(show, Kind::Season, &format!("Season {season}"));
            let of_show = |item: &mut Item| {
                item.show = Some(name.into());
                item.season = Some(season);
            };
            of_show(&mut self.entries[list].item);
            for episode in 1..=*episodes {
                let part = self.film(list, &format!("Part {episode}"), year, 48, SHOW);
                let entry = &mut self.entries[part];
                entry.item.kind = Kind::Episode;
                entry.item.episode = Some(episode);
                of_show(&mut entry.item);
            }
        }
        show
    }

    /// Two artists, one with two albums, and a song that nobody has given a tag.
    fn music(&mut self, root: usize) {
        let music = self.add(root, Kind::Folder, "Music");
        let guest = format!("{SINGER}, {BAND}");
        let band = self.add(music, Kind::Artist, BAND);
        let singer = self.add(music, Kind::Artist, SINGER);
        for (artist, name, year, songs) in [
            (
                band,
                "Low Water",
                2023,
                &[
                    ("Morning Ferry", BAND, 221),
                    ("Harbor Wall", BAND, 252),
                    ("Tide Table", BAND, 178),
                    ("The Long Way Round", BAND, 320),
                ][..],
            ),
            (
                band,
                "Second Wind",
                2025,
                &[("Kite Season", BAND, 205), ("Upstairs", BAND, 187)],
            ),
            (
                singer,
                "Paper Maps",
                2024,
                &[("Unfolded", SINGER, 233), ("North of Here", &guest, 264)],
            ),
        ] {
            let album = self.add(artist, Kind::Album, name);
            let owner = self.entries[artist].item.name.clone();
            let item = &mut self.entries[album].item;
            (item.artist, item.year) = (Some(owner), Some(year));
            for (song, artist, seconds) in songs {
                let song = self.song_of(album, song, *seconds);
                let item = &mut self.entries[song].item;
                (item.artist, item.year) = (Some((*artist).into()), Some(year));
                item.album = Some(name.into());
            }
        }
        self.song_of(music, "Street Recording", 95);
    }

    fn song_of(&mut self, parent: usize, name: &str, seconds: u64) -> usize {
        let song = self.add(parent, Kind::Song, name);
        self.entries[song].item.length = Duration::from_secs(seconds);
        song
    }

    /// One of the lists that a server makes from the tags.
    fn part(&self, of: usize, part: Part) -> Result<Vec<Item>> {
        let owner = &self.entries[of].item;
        let kind = match part {
            Part::Artists => Kind::Artist,
            Part::Albums => Kind::Album,
            Part::Songs => Kind::Song,
        };
        let plays_in = |item: &Item| {
            let artists = item.artist.as_deref().unwrap_or_default();
            artists.split(", ").any(|name| name == owner.name)
        };
        let items = self.entries.iter().skip(1).map(|entry| &entry.item);
        let items = items.filter(|item| item.kind == kind);
        Ok(match owner.kind {
            Kind::Folder if self.is_music(of) => {
                let mut items: Vec<_> = items.cloned().collect();
                items.sort_by_key(|item| sorted_as(&item.name));
                items
            }
            Kind::Artist if part == Part::Songs => {
                let mut items: Vec<_> = items.filter(|item| plays_in(item)).cloned().collect();
                items.sort_by_key(|item| item.album.clone());
                items
            }
            _ => return Err(GONE),
        })
    }

    fn is_music(&self, number: usize) -> bool {
        let entry = &self.entries[number];
        entry.item.kind == Kind::Folder && entry.item.name == "Music"
    }

    fn episode(&self, show: usize, season: u32, episode: u32) -> usize {
        let is_it = |entry: &Entry| {
            entry.item.show.as_ref() == Some(&self.entries[show].item.name)
                && (entry.item.season, entry.item.episode) == (Some(season), Some(episode))
        };
        self.entries.iter().position(is_it).unwrap_or_default()
    }

    fn find(&self, id: &str) -> Result<usize> {
        let number = usize::from_str_radix(id, 16).map_err(|_| GONE)?;
        let is_there = (1..self.entries.len()).contains(&number);
        is_there.then_some(number).ok_or(GONE)
    }

    fn items(&self, numbers: &[usize]) -> Vec<Item> {
        let item = |number: &usize| self.entries[*number].item.clone();
        numbers.iter().map(item).collect()
    }

    /// Keep the place. Near the end somebody has seen it, as a server also says.
    fn stop_at(&mut self, number: usize, position: Duration) {
        let item = &mut self.entries[number].item;
        // Nobody goes on in the middle of a song.
        let is_over = item.kind == Kind::Song || position >= item.length.mul_f32(0.9);
        item.is_seen |= is_over;
        item.position = if is_over { Duration::ZERO } else { position };
        self.begun.retain(|begun| *begun != number);
        if !item.position.is_zero() {
            self.begun.insert(0, number);
        }
    }

    /// The tracks of a film as its file has them, in their order after the pictures.
    pub fn streams(&self, id: &str) -> Result<&'static [Stream]> {
        self.find(id).map(|number| self.entries[number].streams)
    }

    /// The entry with this name.
    pub fn item(&self, id: &str) -> Result<Item> {
        self.find(id)
            .map(|number| self.entries[number].item.clone())
    }

    /// The entry that has this one in its list. `None` at the top.
    pub fn parent(&self, id: &str) -> Result<Option<Item>> {
        let parent = self.entries[self.find(id)?].parent;
        Ok((parent != 0).then(|| self.entries[parent].item.clone()))
    }
}

/// What the player makes of a stream. The pictures are track 0.
fn track(number: usize, stream: &Stream, all: &[Stream]) -> Track {
    let first = all.iter().position(|other| other.medium == stream.medium);
    Track {
        number: number as u32 + 1,
        medium: stream.medium,
        language: Some(stream.language.into()),
        name: stream.name.map(Into::into),
        channels: stream.channels,
        is_original: !["dts", DISC].contains(&stream.codec),
        is_usual: stream.codec == DISC || stream.medium == Medium::Sound && first == Some(number),
        is_drawn: stream.codec == DISC,
    }
}

impl Library for Sample {
    fn identity(&self) -> Account {
        self.account.clone()
    }

    fn account(&mut self) -> Result<Account> {
        if let Account::Code { server, .. } = &self.account {
            self.looks += 1;
            if self.looks > LOOKS {
                self.account = Account::SignedIn {
                    server: server.clone(),
                    user: USER.into(),
                };
            }
        }
        Ok(self.account.clone())
    }

    fn servers(&mut self) -> Result<Vec<Server>> {
        Ok(vec![Server {
            name: SERVER.into(),
            address: ADDRESS.into(),
        }])
    }

    fn sign_in(&mut self, address: &str) -> Result<()> {
        if !ADDRESS.ends_with(address) {
            return Err("No server answers at this address.");
        }
        self.looks = 0;
        self.account = Account::Code {
            server: SERVER.into(),
            code: CODE.into(),
        };
        Ok(())
    }

    fn sign_out(&mut self) -> Result<()> {
        self.account = Account::Nobody;
        Ok(())
    }

    fn home(&mut self) -> Result<Home> {
        Ok(Home {
            begun: self.items(&self.begun),
            next: self.items(&self.next),
            folders: self.list(&id(0))?,
        })
    }

    fn list(&mut self, id: &str) -> Result<Vec<Item>> {
        let (id, part) = Part::read(id);
        // The top has no page of its own, and it is its own parent.
        let parent = match usize::from_str_radix(id, 16) {
            Ok(0) => 0,
            _ => self.find(id)?,
        };
        if let Some(part) = part {
            return self.part(parent, part);
        }
        if self.is_music(parent) {
            return Ok(Part::all(id));
        }
        let entries = self.entries.iter().skip(1);
        let children = entries.filter(|entry| entry.parent == parent);
        let mut items: Vec<_> = children.map(|entry| entry.item.clone()).collect();
        if items.first().is_some_and(|item| item.kind == Kind::Film) {
            items.sort_by_key(|item| sorted_as(&item.name));
        }
        if self.entries[parent].item.kind == Kind::Artist {
            items.push(Part::Songs.item(id));
        }
        Ok(items)
    }

    fn search(&mut self, words: &str) -> Result<Vec<Item>> {
        let words = words.to_lowercase();
        let is_part = |entry: &&Entry| self.entries[entry.parent].item.kind.plays();
        let entries = self.entries.iter().skip(1);
        let items = entries
            .filter(|entry| !is_part(entry))
            .map(|entry| &entry.item);
        let found = items.filter(|item| {
            !matches!(item.kind, Kind::Folder | Kind::Season | Kind::Episode)
                && item.name.to_lowercase().contains(&words)
        });
        Ok(found.cloned().collect())
    }

    fn title(&mut self, id: &str) -> Result<Title> {
        let parts = self.list(id)?;
        let number = self.find(id)?;
        let entry = &self.entries[number];
        // The seasons of a show and their episodes are in order.
        let mut later = self.entries[number..].iter().map(|entry| &entry.item);
        let is_next = |item: &&Item| item.kind == Kind::Episode && item.show == entry.item.show;
        let next = later.by_ref().filter(is_next).nth(1).cloned();
        if !matches!(entry.item.kind, Kind::Film | Kind::Episode) {
            return Err(GONE);
        }
        let streams = entry.streams.iter().enumerate();
        Ok(Title {
            item: entry.item.clone(),
            about: entry.about.into(),
            picture: entry.picture.clone(),
            tracks: streams
                .map(|(number, stream)| track(number, stream, entry.streams))
                .collect(),
            parts,
            next: next.filter(|_| entry.item.kind == Kind::Episode),
        })
    }

    fn open(&mut self, wish: &Wish) -> Result<Data> {
        let title = self.title(&wish.id)?;
        self.opened = Some(self.find(&wish.id)?);
        let sound = title.tracks.iter().find(|track| match wish.sound {
            Some(number) => track.number == number,
            None => track.is_usual,
        });
        Ok(Data::File {
            file: Box::new(Cursor::new(Vec::new())),
            sound: sound.map(|track| track.number as usize),
        })
    }

    fn song(&mut self, id: &str, from: Duration) -> Result<Song> {
        let number = self.find(id)?;
        let item = &self.entries[number].item;
        if item.kind != Kind::Song {
            return Err(GONE);
        }
        let frames = |time: Duration| time.as_millis() * 48 / SAMPLES;
        let first = frames(from.min(item.length));
        let count = usize::try_from(frames(item.length) - first).map_err(|_| GONE)?;
        self.opened = Some(number);
        Ok(Song {
            stream: Box::new(Cursor::new(SILENCE.repeat(count))),
            from: Duration::from_micros((first * SAMPLES * 1000 / 48) as u64),
        })
    }

    /// Every ten seconds there is the time, for four seconds, so that a picture of the screen shows
    /// whether it came when it should.
    fn subtitles(&mut self, id: &str, number: u32) -> Result<String> {
        let title = self.title(id)?;
        let mut tracks = title.tracks.iter();
        let is_it = |track: &Track| {
            track.number == number && track.medium == Medium::Subtitles && !track.is_drawn
        };
        tracks.find(|track| is_it(track)).ok_or(GONE)?;
        let tens = 0..title.item.length.as_secs() / 10;
        let line = |ten: u64| {
            let time = |seconds: u64| {
                let (minutes, hours) = (seconds / 60 % 60, seconds / 3600);
                format!("{hours:02}:{minutes:02}:{:02}", seconds % 60)
            };
            let (from, to) = (time(10 * ten), time(10 * ten + 4));
            let number = ten + 1;
            format!("{number}\r\n{from},000 --> {to},000\r\nFrom {from}\r\nuntil {to}\r\n\r\n")
        };
        Ok(tens.map(line).collect())
    }

    fn report(&mut self, moment: Moment, position: Duration) -> Result<()> {
        if moment == Moment::Begins {
            self.playing = self.opened.take();
        }
        self.stop_at(self.playing.ok_or(GONE)?, position);
        if moment == Moment::Ends {
            self.playing = None;
        }
        Ok(())
    }
}

/// How a server puts a name among the others: without the article, and an umlaut like its letter.
fn sorted_as(name: &str) -> String {
    let name = name.strip_prefix("The ").unwrap_or(name).to_lowercase();
    name.replace('ü', "u")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_everything_that_a_page_has_to_cope_with() {
        let mut sample = Sample::default();
        let home = sample.home().unwrap();
        let names = |items: &[Item]| -> Vec<String> {
            items.iter().map(|item| item.name.clone()).collect()
        };
        assert_eq!(names(&home.begun), ["Blue Hour", "Part 4"]);
        assert_eq!(names(&home.next), ["Part 2"]);
        assert_eq!(names(&home.folders), ["Films", "Shows", "Music"]);
        let films = sample.list(&home.folders[0].id).unwrap();
        assert_eq!(films.len(), 5 + 3 * 26);
        let is_sorted = |pair: &[Item]| sorted_as(&pair[0].name) <= sorted_as(&pair[1].name);
        assert!(films.windows(2).all(is_sorted));
        let shows = sample.list(&home.folders[1].id).unwrap();
        let seasons = sample.list(&shows[0].id).unwrap();
        assert_eq!(names(&seasons), ["Season 1", "Season 2"]);
        let episodes = sample.list(&seasons[1].id).unwrap();
        assert_eq!(episodes.len(), 6);
        assert_eq!(episodes[3], home.begun[1]);
        assert_eq!(episodes[3].show.as_deref(), Some("Low Tide Radio"));
        assert_eq!(names(&sample.search("night").unwrap()), ["Night Flight"]);
        let clocks = sample.search("clock").unwrap();
        let parts = sample.title(&clocks[0].id).unwrap().parts;
        assert_eq!((clocks.len(), parts.len()), (1, 2));
        assert!(sample.title(&parts[1].id).unwrap().parts.is_empty());
        for wrong in ["", "x", "-1", &id(0), &id(9999)] {
            assert_eq!(sample.title(wrong), Err(GONE), "{wrong}");
        }
        for item in films.iter().chain(&episodes) {
            assert!(lumo_line::hub::valid(&item.id));
            assert_eq!(sample.title(&item.id).unwrap().item, *item);
        }
    }

    #[test]
    fn a_film_goes_on_where_somebody_has_stopped() {
        let mut sample = Sample::default();
        let night = sample.search("Night").unwrap().remove(0);
        let wish = Wish {
            id: night.id.clone(),
            from: Duration::ZERO,
            sound: None,
            drawn: None,
        };
        assert!(sample.report(Moment::Begins, Duration::ZERO).is_err());
        sample.open(&wish).unwrap();
        sample.report(Moment::Begins, Duration::ZERO).unwrap();
        assert_eq!(sample.home().unwrap().begun.len(), 2);
        sample.report(Moment::Paused, 9 * MINUTE).unwrap();
        sample.report(Moment::Ends, 10 * MINUTE).unwrap();
        assert!(sample.report(Moment::Ends, Duration::ZERO).is_err());
        let begun = sample.home().unwrap().begun;
        assert_eq!((begun[0].id.as_str(), begun.len()), (&*night.id, 3));
        assert_eq!(begun[0].position, 10 * MINUTE);
        sample.open(&wish).unwrap();
        sample.report(Moment::Begins, Duration::ZERO).unwrap();
        sample.report(Moment::Ends, night.length).unwrap();
        assert_eq!(sample.home().unwrap().begun.len(), 2);
        assert!(sample.title(&night.id).unwrap().item.is_seen);
    }

    #[test]
    fn music_has_lists_of_artists_albums_and_songs() {
        let mut sample = Sample::default();
        let mut list = |id: &str| sample.list(id).unwrap();
        let names = |items: &[Item]| -> Vec<String> {
            items.iter().map(|item| item.name.clone()).collect()
        };
        let music = list(&id(0)).remove(2);
        let lists = list(&music.id);
        assert_eq!(names(&lists), ["Artists", "Albums", "Songs"]);
        let [artists, albums, songs] = [0, 1, 2].map(|at| list(&lists[at].id));
        assert_eq!(names(&artists), ["The Lanterns", "Nora Vale"]);
        assert_eq!(names(&albums), ["Low Water", "Paper Maps", "Second Wind"]);
        assert_eq!(songs.len(), 9);
        let of_band = list(&artists[0].id);
        assert_eq!(names(&of_band), ["Low Water", "Second Wind", "Songs"]);
        assert_eq!(list(&of_band[0].id)[1].name, "Harbor Wall");
        // The song on the album of somebody else counts too.
        let all = list(&of_band[2].id);
        assert_eq!((all.len(), &*all[4].name), (7, "North of Here"));
        assert_eq!(sample.title(&all[0].id), Err(GONE));
        assert_eq!(sample.list(&format!("{}-songs", all[0].id)), Err(GONE));
    }

    #[test]
    fn the_next_song_is_open_while_the_last_one_plays() {
        let mut sample = Sample::default();
        let mut find = |name| sample.search(name).unwrap().remove(0).id;
        let [first, second] = ["Morning Ferry", "Harbor Wall"].map(&mut find);
        assert!(sample.song(&second[..31], Duration::ZERO).is_err());
        sample.song(&first, Duration::ZERO).unwrap();
        sample.report(Moment::Begins, Duration::ZERO).unwrap();
        let mut late = sample.song(&second, Duration::from_secs(250)).unwrap();
        assert!(late.from <= Duration::from_secs(250));
        let mut data = Vec::new();
        late.stream.read_to_end(&mut data).unwrap();
        // Two seconds of 47 frames.
        assert_eq!(data.len() / SILENCE.len(), 94);
        sample.report(Moment::Ends, MINUTE).unwrap();
        let is_seen = |id: &str| sample.item(id).unwrap().is_seen;
        assert_eq!([&first, &second].map(|id| is_seen(id)), [true, false]);
        assert_eq!(sample.begun.len(), 2);
        sample.report(Moment::Begins, Duration::ZERO).unwrap();
        assert!(sample.item(&second).unwrap().is_seen);
    }

    #[test]
    fn a_code_waits_for_somebody() {
        let mut sample = Sample::without_account();
        assert_eq!(sample.account(), Ok(Account::Nobody));
        assert!(sample.sign_in("192.0.2.8").is_err());
        let server = sample.servers().unwrap().remove(0);
        sample.sign_in(&server.address).unwrap();
        for _ in 0..LOOKS {
            assert!(matches!(sample.account(), Ok(Account::Code { code, .. }) if code == CODE));
        }
        assert!(matches!(sample.account(), Ok(Account::SignedIn { .. })));
        sample.sign_out().unwrap();
        assert_eq!(sample.account(), Ok(Account::Nobody));
    }
}
