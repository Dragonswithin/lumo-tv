// SPDX-License-Identifier: GPL-2.0-or-later
//! What the player wants from a server with films, music and audiobooks.
//!
//! A library can also have two of them: one with everything, and beside it or alone one with nothing
//! but music. The lists and the songs of both come from the same functions, and only the sign-in
//! tells them apart.
//!
//! The pages, the film, the music and the assistants know only the `Library`. It has one owner at a
//! time and takes one call after the other. Each can last as long as the network does, but not
//! longer than `PATIENCE`, so the owner is a thread that nobody else has to wait for. Only its
//! `Pictures` work beside it.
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

use lumo_line::player::art::Art;
use std::io::{Read, Seek};
use std::sync::Arc;
use std::time::Duration;

/// How long a call may take. After that it fails.
pub const PATIENCE: Duration = Duration::from_secs(8);
/// More entries of a folder are left out.
pub const MOST_ITEMS: usize = 5000;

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

/// What a music server wants to know. It has no `Debug`, so nothing can write down the password.
#[derive(Clone, Default)]
pub struct Login {
    /// Somebody can have typed it, without the scheme.
    pub address: String,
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
}

impl Kind {
    /// Whether it is something to look at or to listen to. Everything else has a list.
    pub fn plays(self) -> bool {
        self.is_heard() || matches!(self, Self::Film | Self::Episode)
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
    /// Zero for everything that does not play, and if the server does not know it.
    pub length: Duration,
    /// Where somebody has stopped. Zero before the first time and after the end.
    pub position: Duration,
    /// Somebody has seen or heard all of it.
    pub is_seen: bool,
    /// The name of its poster or cover, for `Pictures`.
    pub art: Option<String>,
}

/// What the first page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Home {
    /// The films and books that somebody has begun, the last one first.
    pub begun: Vec<Item>,
    /// The next episodes of the shows that somebody follows.
    pub next: Vec<Item>,
    pub folders: Vec<Item>,
    /// If one of two servers does not answer: its name and why. The rest is of the other one.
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

/// Everything about one film or episode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub item: Item,
    /// What it is about. May be empty.
    pub about: String,
    pub picture: Picture,
    pub tracks: Vec<Track>,
    /// How it goes on, if it is a film in several files. This one is the first of them, and each
    /// other one also has a `title` and can be opened. Lists have only the first one.
    pub parts: Vec<Item>,
    /// The episode after this one, also if it is in the next season.
    pub next: Option<Item>,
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
    },
}

impl Data {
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

/// The sound of a song as frames of AAC with their own heads, one after the other.
pub struct Song {
    pub stream: Box<dyn Read + Send>,
    /// The place in the file of the first frame. It can be before the one that somebody wanted.
    pub from: Duration,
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

/// The posters and covers of a library. It works beside it, from another thread.
pub trait Pictures: Send + Sync {
    /// `None` if there is none, or none that anybody can read. It is no larger than `art::MOST`.
    fn picture(&self, name: &str) -> Option<Art>;
}

pub trait Library: Send {
    /// Local status. Never sends a request, including when a code is visible. While a music server is
    /// all there is, it is the one of that.
    fn identity(&self) -> Account;
    /// The same of the server with everything alone.
    fn main_account(&self) -> Account {
        self.identity()
    }
    /// The same of the music server. `None` if this library cannot have one.
    fn music_account(&self) -> Option<Account> {
        None
    }
    /// While a code waits for somebody, this also asks the server whether it was confirmed. So
    /// that happens only as long as somebody looks at it.
    fn account(&mut self) -> Result<Account>;
    /// The servers that answer in the home network.
    fn servers(&mut self) -> Result<Vec<Server>>;
    /// Ask the server at this address for a code. Somebody can have typed it, without the scheme.
    fn sign_in(&mut self, address: &str) -> Result<()>;
    /// Forget the server and the key. The key ends there, too, if the server answers. A music server
    /// stays.
    fn sign_out(&mut self) -> Result<()>;
    /// Where the music server could be. A guess for the person.
    fn music_nearby(&self) -> Option<String> {
        None
    }
    fn sign_in_music(&mut self, _login: &Login) -> Result<()> {
        Err("This library has no place for a music server.")
    }
    fn sign_out_music(&mut self) -> Result<()> {
        Ok(())
    }

    fn home(&mut self) -> Result<Home>;
    /// What is in a folder, a show, a season, an album, a book or what an artist has made, in the order of
    /// the server.
    fn list(&mut self, id: &str) -> Result<Vec<Item>>;
    fn search(&mut self, words: &str) -> Result<Vec<Item>>;
    /// Only for a film and an episode. All that is known of a song or a chapter is in its `Item`.
    fn title(&mut self, id: &str) -> Result<Title>;

    fn open(&mut self, wish: &Wish) -> Result<Data>;
    /// One retry after the real codec headers ruled out direct playback.
    fn convert(&mut self, _wish: &Wish) -> Result<Data> {
        Err("This server cannot convert the picture.")
    }
    /// The song or the chapter with this name. Its file begins at this place, which is not before
    /// the chapter. The one before may still play.
    fn song(&mut self, id: &str, from: Duration) -> Result<Song>;
    /// The whole text of a track with subtitles, as SubRip. The film goes on meanwhile.
    fn subtitles(&mut self, id: &str, number: u32) -> Result<String>;
    fn report(&mut self, moment: Moment, position: Duration) -> Result<()>;
    /// For the account that is signed in now. It ends with the account.
    fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        None
    }
}
