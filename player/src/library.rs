// SPDX-License-Identifier: GPL-2.0-or-later
//! What the player wants from a server with films, music, audiobooks and photos.
//!
//! A library can also have several of them: one with everything, and beside it or alone those that are
//! `Special`, with nothing but music or photos. The lists of all come from the same functions, and only
//! the sign-in tells them apart.
//!
//! The pages, the film, the music and the assistants know only the `Library`. It has one owner at a
//! time and takes one call after the other. Each can last as long as the network does, but not
//! longer than `PATIENCE`. Pictures and the album page's read-only requests may work beside it.
//!
//! A library tells facts, such as a language and a number of channels. The words for the screen
//! come from the pages. Only a failure is a sentence, and always one of our own: what a server
//! writes about it never comes on the screen.
//!
//! Everything from a server is a guess of a stranger. A library cuts texts, leaves out what has no
//! name or no form, and never takes an `Item::id` that `lumo_line::hub::valid` refuses, because it
//! becomes a part of the name of a page.
pub mod books;
pub mod music;
pub mod search;
pub mod skips;
pub mod sort;

use crate::pace::Pace;
use lumo_line::player::{art::Art, day::Day, skip::Skip};
use std::io::{Read, Seek};
use std::sync::Arc;
use std::time::Duration;

/// How long a call may take. After that it fails.
pub const PATIENCE: Duration = Duration::from_secs(8);
/// More entries of a folder are left out.
pub const MOST_ITEMS: usize = 5000;

/// For everything that a server has no such mark for.
pub(crate) const NO_MARKS: &str = "This server does not remember what somebody has seen.";

/// A failure is a sentence for the person, of at most 80 letters.
pub type Result<T> = std::result::Result<T, &'static str>;

/// Whom the player speaks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Account {
    /// Nobody has chosen a server.
    Nobody,
    /// Somebody has to confirm this code on the server, in an app that is signed in there.
    Code {
        server: String,
        code: String,
    },
    SignedIn {
        server: String,
        user: String,
    },
}

pub use lumo_line::player::browse::Source;

/// A server with one kind of thing. Jellyfin has all the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Music,
    Photos,
}

impl Special {
    pub const ALL: [Self; 2] = [Self::Music, Self::Photos];
}

/// What a `Special` server wants to know. It has no `Debug`, so nothing can write down the password.
#[derive(Clone, Default)]
pub struct Login {
    /// Somebody can have typed it, without the scheme.
    pub address: String,
    /// An e-mail address for a photo server.
    pub name: String,
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    /// Only the sender's own address, including scheme, port and any base path.
    pub address: String,
    /// The advertised host differed. Open the address editor before any request.
    pub review: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Show,
    Season,
    Film,
    Episode,
    Artist,
    /// Its list has the songs in the order of the record.
    Album,
    Song,
    /// An audiobook. Its list has the chapters, see `books`.
    Book,
    Chapter,
    /// Its `Item::id` is also the name of its picture for the whole screen.
    Photo,
    /// Somebody has taken it, so it is among the photos and its name is a time.
    Video,
}

impl Kind {
    /// Whether it is a film or something to listen to. Everything else has a list, except for a photo.
    pub fn plays(self) -> bool {
        self.is_heard() || matches!(self, Self::Film | Self::Episode | Self::Video)
    }

    /// Whether it plays without pictures.
    pub fn is_heard(self) -> bool {
        matches!(self, Self::Song | Self::Chapter)
    }

    pub fn is_music(self) -> bool {
        matches!(self, Self::Artist | Self::Album | Self::Song)
    }
}

/// One entry of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// The name of the show, for a season and an episode.
    pub show: Option<String>,
    /// The number of a season, also for its episodes.
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// Who made it, for an album, a song and a book.
    pub artist: Option<String>,
    /// The name of the album or the book, for a song and a chapter.
    pub album: Option<String>,
    pub year: Option<u32>,
    /// The description of a photo or a video and the place where it was taken.
    pub note: Option<String>,
    /// Zero for everything that does not play, and if the server does not know it.
    pub length: Duration,
    /// Where somebody has stopped. Zero before the first time and after the end.
    pub position: Duration,
    /// Somebody has seen or heard all of it.
    pub is_seen: bool,
    /// The name of its poster or cover, for `Pictures`.
    pub art: Option<String>,
}

impl Item {
    pub(crate) fn resumable(&self) -> bool {
        self.kind.plays()
            && !self.is_seen
            && self.position.as_millis() > 0
            && self.position < self.length
    }

    /// Something of which only this is known.
    pub fn new(id: String, kind: Kind, name: String) -> Self {
        Self {
            id,
            kind,
            name,
            show: None,
            season: None,
            episode: None,
            artist: None,
            album: None,
            year: None,
            note: None,
            length: Duration::ZERO,
            position: Duration::ZERO,
            is_seen: false,
            art: None,
        }
    }
}

/// What the first page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Home {
    /// The films and books that somebody has begun, the last one first.
    pub begun: Vec<Item>,
    /// The next episodes of the shows that somebody follows.
    pub next: Vec<Item>,
    /// The films and shows that came into the library last, the newest one first.
    pub added: Vec<Item>,
    pub folders: Vec<Item>,
    /// If some of several servers do not answer: their names and why. The rest is of the others.
    pub silent: Option<(String, &'static str)>,
}

/// What a picture is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Sdr,
    Hdr10,
    Hlg,
    DolbyVision,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub range: Range,
    /// The TV gets the pictures of the file. If not, the server makes others from them.
    pub is_original: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    Sound,
    Subtitles,
}

/// Sound or subtitles in a film. Only what the player can use is in a list of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// How the server counts it, for `Wish`.
    pub number: u32,
    pub medium: Medium,
    /// Three letters of ISO 639-2, such as `eng`.
    pub language: Option<String>,
    /// What the maker of the file calls it, such as "Commentary".
    pub name: Option<String>,
    /// Zero for subtitles.
    pub channels: u32,
    /// The TV gets the sound of the file. If not, the server makes another form of it.
    pub is_original: bool,
    /// It is on if nobody chooses anything else.
    pub is_usual: bool,
    /// Subtitles that are pictures, as on a disc. The server draws them into the film and has to
    /// convert it for that, so they are never on before somebody has chosen some.
    pub is_drawn: bool,
}

/// Where a chapter begins, and what the maker of the file calls it.
pub type Mark = (Duration, Option<String>);

/// Everything about one film or episode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub item: Item,
    /// A home video with unsupported sound. The only offered playback
    /// uses a fresh, picture-only index, also after a jump.
    pub only_picture: bool,
    /// What it is about. May be empty.
    pub about: String,
    pub picture: Picture,
    pub tracks: Vec<Track>,
    /// How it goes on, if it is a film in several files. This one is the first of them, and each
    /// other one also has a `title` and can be opened. Lists have only the first one.
    pub parts: Vec<Item>,
    /// The episode after this one, also if it is in the next season.
    pub next: Option<Item>,
    /// Its chapters in their order. All begin before its end, and no two at the same place.
    pub marks: Vec<Mark>,
    /// The parts that somebody may want to jump over, in their order.
    pub skips: Vec<Skip>,
}

impl Title {
    /// These subtitles, if the server has to draw them.
    pub fn drawn(&self, subtitles: Option<u32>) -> Option<u32> {
        let is_it = |t: &&Track| t.medium == Medium::Subtitles && Some(t.number) == subtitles;
        let track = self.tracks.iter().find(is_it)?;
        track.is_drawn.then_some(track.number)
    }
}

/// What somebody wants to see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    /// For a home video opened with Play Without Sound. No fallback
    /// to a stream that might carry audio, even after a seek or retry.
    pub video_only: bool,
    pub id: String,
    pub from: Duration,
    /// The number of a track. `None` leaves it to the library.
    pub sound: Option<u32>,
    /// Subtitles that the server draws into the pictures. All others come as text.
    pub drawn: Option<u32>,
}

/// All of a file, at any place.
pub trait File: Read + Seek + Send {}
impl<T: Read + Seek + Send> File for T {}

/// A direct file or a prepared stream. Another sound needs another open.
pub enum Data {
    /// A self-contained file whose sample index has already been
    /// checked while the server can still offer another container.
    Mp4(Box<crate::mp4::Movie>),
    /// A seekable home video with its first sound track or just its
    /// picture. Checked on the same range that will supply the packets.
    Matroska(Box<crate::matroska::Movie>),
    /// The original Matroska file with all its tracks, at any place.
    File {
        file: Box<dyn File>,
        /// Which of its tracks is the wanted sound, counted from zero over all of them. `None` if
        /// the film has no sound.
        sound: Option<usize>,
    },
    /// The server makes this while it runs, with the pictures and the wanted sound alone. Another
    /// place needs another `open`.
    Stream {
        stream: Box<dyn Read + Send>,
        /// True if this request already asked for new video pixels.
        /// A container or sound change alone leaves one video retry.
        video_converted: bool,
        /// The place in the film where the time of the stream is zero.
        zero: Duration,
        /// Set for a new picture in 4K. The server may be too slow for that one.
        pace: Option<Pace>,
    },
}

impl Data {
    pub(crate) fn pace(&self) -> Option<Pace> {
        match self {
            Self::Stream { pace, .. } => pace.clone(),
            _ => None,
        }
    }

    pub(crate) fn video_converted(&self) -> bool {
        matches!(
            self,
            Self::Stream {
                video_converted: true,
                ..
            }
        )
    }
}

/// A song from a server or a local file. Only our sample converter
/// supplies decoded stereo. Never guess PCM from unknown file bytes.
pub struct Song {
    pub stream: Box<dyn Read + Send>,
    /// The place in the file of the first frame. It can be before the one that somebody wanted.
    pub from: Duration,
    pub(crate) decoded: bool,
}

impl Song {
    /// Complete AAC frames with their own transport headers.
    pub fn aac(stream: Box<dyn Read + Send>, from: Duration) -> Self {
        Self {
            stream,
            from,
            decoded: false,
        }
    }
}

/// What the server hears about a film or a song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The one that was opened last can be seen or heard now. All that follows is about this one,
    /// up to its end, also if the next song is open by then.
    Begins,
    /// It still plays.
    Plays,
    Paused,
    /// Over, at this place. The same film needs another `open`.
    Ends,
}

/// The posters, covers and photos of a library. It works beside it, from another thread.
pub trait Pictures: Send + Sync {
    /// `None` if there is none, or none that anybody can read. It is no larger than `art::MOST`, or than
    /// `art::WHOLE` for the name of a photo.
    fn picture(&self, name: &str) -> Option<Art>;
}

/// Technical properties of the video the server actually delivers.
/// No item name, address, identifier or media bytes leave the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct VideoInfo {
    pub codec: &'static str,
    pub coded: [u16; 2],
    pub references: Option<u32>,
    pub milli_fps: u32,
    pub turned: bool,
}

/// A checked folder for an explicit USB selection. No paths or keys
/// cross the page boundary. The underlying mount stays pinned.
pub struct UsbCursor(pub(crate) crate::usb::Drive);

pub trait Library: Send {
    /// Keep the server's choice of cut with a prepared title. A separate
    /// browse reader must never change the edition of the playing film.
    fn edition(&self) -> Option<Arc<crate::jellyfin::Edition>> {
        None
    }
    fn select_edition(&mut self, _choice: Option<Arc<crate::jellyfin::Edition>>) {}

    fn usb_cursor(&self) -> Option<UsbCursor> {
        None
    }
    fn select_usb(&mut self, _cursor: UsbCursor) -> Result<Home> {
        Err(crate::usb::CHANGED)
    }

    /// An isolated view of the current sign-ins for one TV visit. This
    /// copies no playback state, writable login files or live USB mount.
    fn phone_reader(&self) -> Option<Box<dyn Library>> {
        None
    }

    /// An independent reader for the paired phone. Network readers are
    /// short-lived and cannot change saved sign-ins or the TV's selection.
    /// A stateless sample may serve the same reads directly.
    fn catalog_reader(&self, _source: Source) -> Option<Box<dyn Library>> {
        None
    }
    /// The day at the place of the TV, at the start of each visit. `None` if the TV does not know it.
    fn set_day(&mut self, _today: Option<Day>) {}
    /// A local source. It has no account, server or saved connection.
    fn has_usb(&self) -> bool {
        false
    }
    fn release_usb(&mut self) {}
    fn same_usb(&mut self) -> bool {
        false
    }
    /// Local status. Never sends a request, including when a code is visible. Without the server with
    /// everything, it is the one of the first `Special` server that somebody has signed in to.
    fn identity(&self) -> Account;
    /// The same of the server with everything alone.
    fn main_account(&self) -> Account {
        self.identity()
    }
    /// The same of such a server. `None` if this library cannot have one.
    fn special_account(&self, _which: Special) -> Option<Account> {
        None
    }
    /// While a code waits for somebody, this also asks the server whether it was confirmed. So
    /// that happens only as long as somebody looks at it.
    fn account(&mut self) -> Result<Account>;
    /// The servers that answer in the home network.
    fn servers(&mut self) -> Result<Vec<Server>>;
    /// Ask the server at this address for a code. Somebody can have typed it, without the scheme.
    fn sign_in(&mut self, address: &str) -> Result<()>;
    /// Forget the server and the key. The key ends there, too, if the server answers. The `Special`
    /// ones stay.
    fn sign_out(&mut self) -> Result<()>;
    /// Where such a server could be. A guess for the person.
    fn special_nearby(&self, _which: Special) -> Option<String> {
        None
    }
    fn sign_in_special(&mut self, _which: Special, _login: &Login) -> Result<()> {
        Err("This library has no place for such a server.")
    }
    fn sign_out_special(&mut self, _which: Special) -> Result<()> {
        Ok(())
    }

    /// Only the selected server. Single-server libraries keep their normal
    /// home. The aggregate still serves explicit whole-library reads.
    fn source_home(&mut self, source: Source) -> Result<Home> {
        match source {
            Source::Jellyfin => self.home(),
            _ => Err("Choose an available server."),
        }
    }
    fn source_search(&mut self, source: Source, query: &str) -> Result<Vec<Item>> {
        match source {
            Source::Jellyfin => self.search(query),
            _ => Err("Choose an available server."),
        }
    }
    fn home(&mut self) -> Result<Home>;
    /// What is in a folder, a show, a season, an album, a book or what an artist has made, in the order of
    /// the server.
    fn list(&mut self, id: &str) -> Result<Vec<Item>>;
    /// A TV page may expose a short first group while the rest arrives.
    /// Explicit library reads still see the complete, stable list.
    fn browse(&mut self, id: &str) -> Result<Vec<Item>> {
        self.list(id)
    }
    fn leave_browse(&mut self) {}
    /// Whether a new picture of this film now comes in 1080p, because the server cannot make it in
    /// 4K or not fast enough.
    fn reduced(&self, _id: &str) -> bool {
        false
    }
    /// A library of films or shows in another order than by name. The server sorts it. Another
    /// library keeps its own order.
    fn sorted(&mut self, id: &str, _shows: bool, _sort: sort::Sort) -> Result<Vec<Item>> {
        self.browse(id)
    }
    fn search(&mut self, words: &str) -> Result<Vec<Item>>;
    /// Only for a film, an episode and a video. All that is known of a song or a chapter is in its `Item`.
    fn title(&mut self, id: &str) -> Result<Title>;

    /// Inspect one video by its position, including a file the TV cannot play.
    fn video_info(&mut self, _list: &str, _offset: usize) -> Result<VideoInfo> {
        Err(crate::failure::GONE)
    }

    fn open(&mut self, wish: &Wish) -> Result<Data>;
    /// A different file for this title when the first one's color
    /// metadata cannot be used. Never convert the misidentified file.
    fn alternate_picture(&mut self, _wish: &Wish) -> Result<Option<Data>> {
        Ok(None)
    }
    /// One retry with other pictures, after the file's own headers or the TV ruled out direct
    /// playback. A drive or Immich has only the file itself.
    fn convert(&mut self, _wish: &Wish) -> Result<Data> {
        Err("This TV cannot show this video. Use another copy of it.")
    }
    /// The song or the chapter with this name. Its file begins at this place, which is not before
    /// the chapter. The one before may still play.
    fn song(&mut self, id: &str, from: Duration) -> Result<Song>;
    /// The whole text of a track with subtitles, as SubRip. The film goes on meanwhile.
    fn subtitles(&mut self, id: &str, number: u32) -> Result<String>;
    fn report(&mut self, moment: Moment, position: Duration) -> Result<()>;
    /// Somebody says of a film or an episode whether it is seen. Either way it has no place any more, so it
    /// also leaves `Home::begun`.
    fn mark(&mut self, _id: &str, _is_seen: bool) -> Result<()> {
        Err(NO_MARKS)
    }
    /// For the account that is signed in now. It ends with the account.
    fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        None
    }
}
