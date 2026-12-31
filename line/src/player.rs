// SPDX-License-Identifier: GPL-2.0-or-later
//! The words between the base and Lumo Player, which plays films from the owner's own server.
//!
//! The player is an optional program like the `hub`. The base draws everything and knows the keys,
//! and the player knows the server. It brings pages along, see `page`, for two places:
//!
//! - its settings under System. The first of them has an empty name.
//! - the whole screen, while somebody visits the player. There, a page has an `address` with the
//!   number of the visit, so a late answer never belongs to the next one. `ROOT` comes first.
//!
//! A film needs more than pages. So the base opens one more connection for each visit and keeps it.
//! It gives its orders there, see `Order`:
//!
//! - `{"order":"visit","ticket":7,"today":"2026-12-29"}` comes first and names the visit. The day is
//!   missing as long as the TV does not know the time, see `day`.
//! - `{"order":"play"}`, `{"order":"pause"}` and `{"order":"stop"}` are for the film.
//! - `{"order":"seek","to":83000}` names a place in the film, in milliseconds from its beginning.
//!
//! None of them has an answer of its own. The player says how the film goes, see `News`:
//!
//! - `{"film":"plays","title":"Blue Hour","about":"2026","position":83000,"length":5520000,"taken":3}`,
//!   with one of the words of `State`. It comes after every change, and at least every ten seconds
//!   while the film plays. In between, the base counts on by itself. `taken` is how many orders the
//!   player has carried out until then, without the visit. A line from before the last order says
//!   nothing any more, so the base can already show what will come of that.
//! - `{"film":"none"}` means that there is no film, or not any more. It is also the first answer to a
//!   visit. If the film did not end as it should, `"why"` is a sentence for the person.
//! - An optional boolean `captions` on a film offers the track switch.
//!   True reports readable loaded text, including gaps between cues.
//!   Without it the base never sends `{"order":"captions","on":true}`.
//! - `{"subtitle":"One line\nand another"}` has the words over the film from now on, or none.
//!
//! - `"kind":"song"` on a film says that it has no pictures, and so does `"kind":"chapter"` for a
//!   book that somebody reads out. The base then shows a page of its own with the title, and
//!   `"next"` is the title after it, if there is one. They follow each other by themselves: the next
//!   film just has another title and begins at its own zero. Only for a song the base sends
//!   `{"order":"next"}` and `{"order":"previous"}`. In a book the arrows go back and forth as in
//!   a film, and a jump to zero from the first ten seconds leads into the chapter before.
//!
//! - `"art":"NAME"` on a song or a chapter is its picture, as on a row of a page. See `art`.
//!
//! - `"skips":"intro 48000 110000"` on a film names the parts that somebody may want to jump over,
//!   see `skip`.
//!
//! - `"format":"1920x1080 sdr hevc 24/s aac 2ch converted"` on a film is what the decoder really gets, see
//!   `format`.
//!
//! A notice is a short message with the TV's ordinary timeout. Unlike
//! a subtitle, it does not wait for another cue in order to disappear.
//!
//! A row of a page opens the film, so there is no order for that. Chapters, sound and subtitles are the
//! page `TRACKS`. For a song that is the list of all that play. The pictures and the sound go through the socket `DOOR`, in the form of `cast::media`,
//! and their time is the place in the film. The base takes them only during a visit. It leaves the
//! page on the screen until the pictures really move, so nobody ever looks at a film that stands.
//!
//! The connection is the visit. When it ends on either side, the film ends, too, and the player
//! tells the server where that was.
pub mod art;
pub mod browse;
pub mod day;
pub mod format;
pub mod skip;
use crate::cast::media::{Kind, Message};
use crate::hub::valid;
use crate::json::Value as Json;
use crate::page::{self, Fields, LONGEST_TITLE, LONGEST_WHY, clean};
use day::Day;
use format::Format;
use skip::Skip;
use std::time::Duration;

/// Stable identity for a foreground visit, independent of its library.
pub const ID: &str = "lumoplayer";
pub const NAME: &str = "Lumo Player";
pub const READY: &str = "Lumo Player ready";
/// Separate from the phone, Hub and browser processes.
pub const USER: u32 = 7348;
/// The first page of a visit.
pub const ROOT: &str = "home";
/// The page with the chapters, the sound and the subtitles of the film. It can come over the film.
pub const TRACKS: &str = "tracks";
/// Where an answer leads that is over with these choices, back to the film itself. A page with this
/// name is the same as `TRACKS`, for a base that does not know it.
pub const FILM: &str = "film";
/// Rows that open the next part of a long list of photos and the one before it. The base also follows
/// them from the last photo of a page and from the first one.
pub const NEXT: &str = "photos.next";
pub const BEFORE: &str = "photos.before";
/// A temporary phone menu entry backed by this movie's text tracks.
pub const CAPTIONS: &str = "closed_captions/closed_captions_enabled";
pub const CHOOSE_CAPTIONS: &str = "closed_captions/choose";
/// The socket of the base for the film. It is there only during a visit.
/// The four digits version the private media and visit protocols.
/// The release readers match the two binaries by this actual socket name.
/// Version 3 adds photo rows and starting playback from a chapter list.
pub const DOOR: &str = "/tmp/lumo-base/player-0003.sock";

/// Only Player can ask for read-only volumes here. One connection
/// owns the mounts. Base returns their count and one format per volume.
/// On each subsequent zero byte, one byte says if these drives remain.
/// REFRESH asks for the count and formats again on a fresh home read.
/// New drives follow all existing slots, whose numbers never change.
/// An unsupported drive has a count of 255. No paths cross the socket.
pub mod usb {
    pub const REFRESH: u8 = 1;
    pub const DOOR: &str = "/tmp/lumo-base/volumes.sock";
    pub const FOLDER: &str = "/dev/lumo-player-media";
    pub const MOST: usize = 4;
    pub const UNREADABLE: u8 = u8::MAX;
    pub const FAT: u8 = 1;
    pub const EXFAT: u8 = 2;
    pub const NTFS: u8 = 3;
    pub const EXT: u8 = 4;
}

/// A direct AVC file can declare a default duration. It is a hint,
/// never a decoder limit. 23.976 and 24 use the same display line.
/// At most two parts per thousand allow the fractional rate and
/// integer rounding without accepting a rate between 24 and 25.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum FilmRate {
    Cinema = 24,
    Pal = 25,
}

impl FilmRate {
    pub fn from_ns(ns: u64) -> Option<Self> {
        [Self::Cinema, Self::Pal]
            .into_iter()
            .find(|rate| ns.saturating_mul(*rate as u64).abs_diff(1_000_000_000) <= 2_000_000)
    }

    /// Version two of the private Player link uses the otherwise
    /// empty high word of the first dimensions message. The code
    /// message has no dimensions and still carries the seek identity.
    pub fn shape(self, number: u32, size: [u16; 2]) -> Message {
        let mut message = Message::of_shape(number, size);
        message.pts |= (self as i64) << 32;
        message
    }

    pub fn read(message: &Message) -> Option<(Self, [u16; 2])> {
        if message.kind != Kind::VideoShape {
            return None;
        }
        let rate = match message.pts >> 32 {
            24 => Self::Cinema,
            25 => Self::Pal,
            _ => return None,
        };
        let low = Message::new(message.number, message.kind, i64::from(message.pts as u32));
        Some((rate, low.shape()?))
    }
}

const PREFIX: &str = "player/";
/// Subtitles have two lines nearly always. The base has room for these, each of so many letters.
pub const LINES: usize = 3;
pub const LETTERS: usize = 80;

/// How a page is asked for in the visit with this number.
pub fn address(ticket: u64, page: &str) -> String {
    format!("{PREFIX}{ticket}/{page}")
}

/// The visit and the page. `None` for a page of the settings, and for anything that is no name.
pub fn read_address(address: &str) -> Option<(u64, &str)> {
    let (ticket, page) = address.strip_prefix(PREFIX)?.split_once('/')?;
    valid(page).then_some((ticket.parse().ok()?, page))
}

/// What the base says during a visit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// The first one, with the number of the visit and the day on which it begins.
    Visit(u64, Option<Day>),
    /// A visit without permission to contact a server.
    Local(u64),
    /// Go on after a pause. It changes nothing in a film that plays.
    Play,
    Pause,
    /// End the film. The visit goes on.
    Stop,
    /// Go to this place. A paused film stays paused and shows the picture there.
    Seek(Duration),
    /// An absolute position in this chapter. At zero, unlike a rewind
    /// key near the beginning, stay in the current chapter.
    SeekHere(Duration),
    /// Sent only for a film that has advertised the caption control.
    Captions(bool),
    /// The next song or chapter.
    Next,
    /// The beginning of this song, or the one before it if this one has just begun.
    Previous,
}

impl Order {
    pub fn target(self) -> Option<Duration> {
        match self {
            Self::Seek(to) | Self::SeekHere(to) => Some(to),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Visit(..) => "visit",
            Self::Local(_) => "local",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Stop => "stop",
            Self::Seek(_) => "seek",
            Self::SeekHere(_) => "seek_here",
            Self::Captions(_) => "captions",
            Self::Next => "next",
            Self::Previous => "previous",
        }
    }

    pub fn line(self) -> String {
        let mut fields = vec![("order", self.word().into())];
        match self {
            Self::Visit(ticket, today) => {
                fields.push(("ticket", Json::Number(ticket as i64)));
                fields.extend(today.map(|day| ("today", day.to_string().into())));
            }
            Self::Local(ticket) => fields.push(("ticket", Json::Number(ticket as i64))),
            Self::Seek(to) | Self::SeekHere(to) => fields.push(("to", milliseconds(to))),
            Self::Captions(on) => fields.push(("on", on.into())),
            _ => {}
        }
        Json::Object(fields).to_string()
    }

    /// `None` if the line is something else, such as an order about a page.
    pub fn read(line: &str) -> Option<Self> {
        let fields = Fields::read(line)?;
        match fields.text("order")? {
            "visit" => {
                let today = fields.text("today").and_then(Day::read);
                number(&fields, "ticket").map(|ticket| Self::Visit(ticket, today))
            }
            "local" => number(&fields, "ticket").map(Self::Local),
            "play" => Some(Self::Play),
            "pause" => Some(Self::Pause),
            "stop" => Some(Self::Stop),
            "next" => Some(Self::Next),
            "previous" => Some(Self::Previous),
            "seek" => time(&fields, "to").map(Self::Seek),
            "seek_here" => time(&fields, "to").map(Self::SeekHere),
            "captions" => match fields.get("on")? {
                Json::Flag(on) => Some(Self::Captions(*on)),
                _ => None,
            },
            _ => None,
        }
    }
}

/// How a film goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Somebody has chosen it, and its first pictures are on their way.
    Opening,
    Plays,
    /// Until the order to play.
    Paused,
    /// The server is slower than the film at the moment. It goes on by itself.
    Waits,
}

impl State {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Opening, "opening"),
        (Self::Plays, "plays"),
        (Self::Paused, "paused"),
        (Self::Waits, "waits"),
    ];

    pub fn word(self) -> &'static str {
        Self::ALL
            .into_iter()
            .find(|(state, _)| *state == self)
            .unwrap()
            .1
    }
}

/// What a film really is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Content {
    #[default]
    Film,
    Song,
    /// A part of an audiobook.
    Chapter,
}

impl Content {
    const SOUNDS: [(Self, &'static str); 2] = [(Self::Song, "song"), (Self::Chapter, "chapter")];
}

/// How far a jump goes with one key.
pub const SKIP: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Film {
    pub state: State,
    pub title: String,
    /// The year, the season and the episode, or whose song or book it is. May be empty.
    pub about: String,
    /// Where it was when the player said this.
    pub position: Duration,
    /// `None` if nobody knows.
    pub length: Option<Duration>,
    /// How many orders of the visit the player had carried out by then.
    pub taken: u64,
    /// A counter local to this playback link. Even consecutive songs with
    /// the same name have different numbers. Never a library identifier.
    pub item: u64,
    /// A home video rather than a film or episode.
    pub video: bool,
    /// Whether Player can go to a requested time in this item.
    pub seekable: bool,
    /// No usable track, still loading or an earlier Player.
    /// A gap between words does not switch off the chosen track.
    pub captions: Option<bool>,
    pub kind: Content,
    /// What comes after a song or a chapter.
    pub next: Option<String>,
    /// The name of the picture of a song or a book, or nothing.
    pub art: String,
    /// Only a film has these.
    pub skips: Vec<Skip>,
    /// What the decoder gets of a film. `None` while nobody knows anything about it.
    pub format: Option<Format>,
}

impl Film {
    pub fn has_pictures(&self) -> bool {
        self.kind == Content::Film
    }

    /// Where it is so long after the player has said this.
    pub fn position_after(&self, time: Duration) -> Duration {
        let position = match self.state {
            State::Plays => self.position + time,
            _ => self.position,
        };
        self.length.map_or(position, |length| position.min(length))
    }
}

/// What the player says during a visit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Discard the paired browsers' references without disturbing playback.
    LibraryChanged,
    /// Invalidate only selections and answers from the disconnected USB mount.
    UsbRemoved,
    /// No film. The sentence says why it ended if that is not clear by itself.
    Nothing(Option<String>),
    Film(Film),
    /// The lines over the film from now on.
    Subtitle(Vec<String>),
    Notice(String),
}

impl News {
    pub fn line(&self) -> String {
        let fields = match self {
            Self::LibraryChanged => vec![("library", "changed".into())],
            Self::UsbRemoved => vec![("library", "usb-removed".into())],
            Self::Nothing(why) => {
                let mut fields = vec![("film", "none".into())];
                fields.extend(why.as_deref().map(|why| ("why", why.into())));
                fields
            }
            Self::Film(film) => {
                let mut fields = vec![
                    ("film", film.state.word().into()),
                    ("title", film.title.as_str().into()),
                    ("about", film.about.as_str().into()),
                    ("position", milliseconds(film.position)),
                    ("length", film.length.map_or(Json::Nothing, milliseconds)),
                    ("taken", Json::Number(film.taken as i64)),
                ];
                if film.item != 0 {
                    fields.push(("item", Json::Number(film.item as i64)));
                }
                if film.video {
                    fields.push(("video", true.into()));
                }
                if film.seekable {
                    fields.push(("seekable", true.into()));
                }
                if let Some(on) = film.captions {
                    fields.push(("captions", on.into()));
                }
                if !film.skips.is_empty() {
                    fields.push(("skips", skip::write(&film.skips).into()));
                }
                if let Some(format) = &film.format {
                    fields.push(("format", format.write().into()));
                }
                let mut sounds = Content::SOUNDS.into_iter();
                if let Some((_, word)) = sounds.find(|(kind, _)| *kind == film.kind) {
                    fields.push(("kind", word.into()));
                    fields.extend(film.next.as_deref().map(|next| ("next", next.into())));
                    if !film.art.is_empty() {
                        fields.push(("art", film.art.as_str().into()));
                    }
                }
                fields
            }
            Self::Notice(text) => vec![("notice", text.as_str().into())],
            Self::Subtitle(lines) => vec![("subtitle", lines.join("\n").into())],
        };
        Json::Object(fields).to_string()
    }

    /// The base trusts nothing: texts are cut to what there is room for.
    pub fn read(line: &str) -> Option<Self> {
        let fields = Fields::read(line)?;
        match fields.text("library") {
            Some("changed") => return Some(Self::LibraryChanged),
            Some("usb-removed") => return Some(Self::UsbRemoved),
            _ => {}
        }
        if let Some(text) = fields.text("notice") {
            let text = clean(text, LONGEST_WHY);
            return (!text.is_empty()).then_some(Self::Notice(text));
        }
        if let Some(words) = fields.text("subtitle") {
            let lines = words.lines().map(|line| clean(line.trim(), LETTERS));
            let lines = lines.filter(|line| !line.is_empty()).take(LINES);
            return Some(Self::Subtitle(lines.collect()));
        }
        let word = fields.text("film")?;
        if word == "none" {
            let why = fields.text("why").map(|why| clean(why, LONGEST_WHY));
            return Some(Self::Nothing(why));
        }
        let (state, _) = State::ALL.into_iter().find(|(_, known)| *known == word)?;
        let word = fields.text("kind");
        let mut sounds = Content::SOUNDS.into_iter();
        let kind = sounds.find(|(_, known)| Some(*known) == word);
        let kind = kind.map_or(Content::Film, |(kind, _)| kind);
        let next = fields.text("next").filter(|_| kind != Content::Film);
        Some(Self::Film(Film {
            state,
            title: fields.clean("title", LONGEST_TITLE),
            about: fields.clean("about", LONGEST_TITLE),
            position: time(&fields, "position")?,
            length: time(&fields, "length"),
            taken: number(&fields, "taken").unwrap_or(0),
            item: number(&fields, "item").unwrap_or(0),
            video: matches!(fields.get("video"), Some(Json::Flag(true))),
            seekable: matches!(fields.get("seekable"), Some(Json::Flag(true))),
            captions: match fields.get("captions") {
                Some(Json::Flag(on)) => Some(*on),
                _ => None,
            },
            kind,
            next: next
                .map(|next| clean(next, LONGEST_TITLE))
                .filter(|next| !next.is_empty()),
            art: match kind {
                Content::Film => String::new(),
                _ => page::art(&fields),
            },
            skips: match kind {
                Content::Film => fields.text("skips").map(skip::read).unwrap_or_default(),
                _ => Vec::new(),
            },
            format: fields
                .text("format")
                .filter(|_| kind == Content::Film)
                .map(Format::read)
                .filter(|format| *format != Format::default()),
        }))
    }
}

fn milliseconds(time: Duration) -> Json {
    Json::Number(time.as_millis() as i64)
}

fn number(fields: &Fields, name: &str) -> Option<u64> {
    match fields.get(name)? {
        Json::Number(number) => u64::try_from(*number).ok(),
        _ => None,
    }
}

fn time(fields: &Fields, name: &str) -> Option<Duration> {
    number(fields, name).map(Duration::from_millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    fn film(state: State) -> Film {
        Film {
            state,
            title: "Blue \"Hour\"".into(),
            about: "2026".into(),
            position: 43 * MINUTE,
            length: Some(92 * MINUTE),
            taken: 3,
            item: 0,
            video: false,
            seekable: false,
            captions: None,
            kind: Content::Film,
            next: None,
            art: String::new(),
            skips: Vec::new(),
            format: None,
        }
    }

    #[test]
    fn film_shape_is_private_and_never_a_movie_identity() {
        use crate::cast::video::Code;
        let size = [1920, 1080];
        for (ns, rate) in [
            (41_708_333, FilmRate::Cinema),
            (41_666_667, FilmRate::Cinema),
            (40_000_000, FilmRate::Pal),
        ] {
            assert_eq!(FilmRate::from_ns(ns), Some(rate));
            let mut record = rate.shape(6, size);
            assert!(record.shape().is_none() && record.code().is_none());
            assert_eq!(FilmRate::read(&record), Some((rate, size)));
            record.kind = Kind::Clock;
            assert!(FilmRate::read(&record).is_none());
            let seek = Message::of_code_since(7, rate as u32, Code::H264);
            assert!(FilmRate::read(&seek).is_none());
            assert_eq!(seek.first(), Some(rate as u32));
            assert!(FilmRate::read(&rate.shape(6, [15, 1080])).is_none());
        }
        for ns in [0, 16_666_667, 33_333_333, 40_810_000, 42_200_000, u64::MAX] {
            assert_eq!(FilmRate::from_ns(ns), None);
        }
        let mut plain = Message::of_shape(3, size);
        for upper in [0i64, 1, 23, 26, 60, 280, -1] {
            plain.pts = (upper << 32) | i64::from(plain.pts as u32);
            assert!(FilmRate::read(&plain).is_none());
        }
    }

    #[test]
    fn a_page_belongs_to_one_visit() {
        assert_eq!(address(7, ROOT), "player/7/home");
        let id = "title.0123456789abcdef0123456789abcdef";
        assert_eq!(read_address(&address(7, id)), Some((7, id)));
        for wrong in [
            "",
            "home",
            "hub/7/5/31/watch",
            "player/home",
            "player//home",
            "player/x/home",
            "player/-1/home",
            "player/7/",
            "player/7/a/b",
            "player/7/Home",
        ] {
            assert_eq!(read_address(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn only_an_explicit_caption_offer_enables_the_control() {
        let mut now = film(State::Paused);
        let old = News::Film(now.clone()).line();
        assert!(!old.contains("captions"));
        for on in [true, false] {
            let command = Order::Captions(on);
            assert_eq!(Order::read(&command.line()), Some(command));
            now.captions = Some(on);
            let report = News::Film(now.clone());
            assert_eq!(News::read(&report.line()), Some(report));
        }
        for wrong in [
            r#"{"order":"captions"}"#,
            r#"{"order":"captions","on":1}"#,
            r#"{"order":"captions","on":"off"}"#,
        ] {
            assert_eq!(Order::read(wrong), None);
        }
        let invalid = old.replacen('{', r#"{"captions":"off","#, 1);
        assert_eq!(News::read(&invalid), News::read(&old));
    }

    #[test]
    fn orders_arrive_as_they_were() {
        let place = Duration::from_millis(83_004);
        for order in [
            Order::Visit(7, None),
            Order::Local(7),
            Order::Visit(7, Day::new(2026, 12, 29)),
            Order::Play,
            Order::Pause,
            Order::Stop,
            Order::Seek(Duration::ZERO),
            Order::Seek(place),
            Order::SeekHere(Duration::ZERO),
            Order::Next,
            Order::Previous,
        ] {
            assert_eq!(Order::read(&order.line()), Some(order));
        }
        let line = "{\"order\":\"seek\",\"to\":83004}";
        assert_eq!(Order::Seek(place).line(), line);
        // A visit is worth more than its day.
        let strange = "{\"order\":\"visit\",\"ticket\":7,\"today\":\"soon\"}";
        assert_eq!(Order::read(strange), Some(Order::Visit(7, None)));
        for wrong in [
            "",
            "seek",
            "{\"order\":\"page\",\"page\":\"\"}",
            "{\"order\":\"visit\"}",
            "{\"order\":\"visit\",\"ticket\":-1}",
            "{\"order\":\"seek\"}",
            "{\"order\":\"seek\",\"to\":-1}",
            "{\"order\":\"seek\",\"to\":\"1\"}",
        ] {
            assert_eq!(Order::read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn news_arrive_as_they_were() {
        let endless = Film {
            length: None,
            about: String::new(),
            ..film(State::Waits)
        };
        let states = [State::Opening, State::Plays, State::Paused].map(film);
        let series = Film {
            skips: vec![Skip {
                part: skip::Part::Intro,
                from: MINUTE,
                to: 2 * MINUTE,
            }],
            format: Some(Format::read("1920x1080 sdr hevc 24/s eac3 6ch converted")),
            ..film(State::Plays)
        };
        let mut news: Vec<_> = states
            .into_iter()
            .chain([endless, series])
            .map(News::Film)
            .collect();
        news.extend([
            News::Nothing(None),
            News::Nothing(Some("The server does not answer.".into())),
            News::Subtitle(vec!["Where were you?".into(), "At the harbor.".into()]),
            News::Subtitle(Vec::new()),
            News::Notice("Subtitles are unavailable.".into()),
            News::LibraryChanged,
            News::UsbRemoved,
        ]);
        for news in news {
            assert_eq!(News::read(&news.line()), Some(news));
        }
        for wrong in [
            "",
            "{}",
            "{\"film\":\"plays\"}",
            "{\"film\":\"flies\",\"position\":0}",
        ] {
            assert_eq!(News::read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn transport_hints_are_optional_and_stay_with_the_item() {
        let old = film(State::Plays);
        let old_line = News::Film(old.clone()).line();
        assert!(!old_line.contains("seekable"));
        assert_eq!(News::read(&old_line), Some(News::Film(old.clone())));
        let new = News::Film(Film {
            item: 21,
            video: true,
            seekable: true,
            ..old
        });
        assert_eq!(News::read(&new.line()), Some(new));
    }

    #[test]
    fn only_what_has_no_pictures_has_another_one_after_it() {
        let mut song = Film {
            kind: Content::Song,
            next: Some("Noon".into()),
            art: "0a1b".into(),
            ..film(State::Plays)
        };
        let line = News::Film(song.clone()).line();
        assert!(line.contains("\"kind\":\"song\",\"next\":\"Noon\",\"art\":\"0a1b\""));
        assert_eq!(News::read(&line), Some(News::Film(song.clone())));
        song.next = None;
        song.kind = Content::Chapter;
        let last = News::Film(song.clone());
        assert_eq!(News::read(&last.line()), Some(last));
        // An earlier base does not know the word, and an earlier player never says it.
        let old = line.replace("\"kind\":\"song\",", "");
        assert_eq!(News::read(&old), Some(News::Film(film(State::Plays))));
    }

    #[test]
    fn words_without_room_are_cut() {
        let Some(News::Notice(text)) = News::read(&News::Notice("a".repeat(1000)).line()) else {
            panic!()
        };
        assert_eq!(text.len(), LONGEST_WHY);
        let line = "x".repeat(300);
        let lines = format!("  a \\n\\n{line}\\nb\\u0007\\nmore");
        let Some(News::Subtitle(lines)) = News::read(&format!("{{\"subtitle\":\"{lines}\"}}"))
        else {
            panic!()
        };
        assert_eq!(lines, ["a", &line[..LETTERS], "b"]);
        let long = Film {
            title: line.clone(),
            ..film(State::Plays)
        };
        let Some(News::Film(read)) = News::read(&News::Film(long).line()) else {
            panic!()
        };
        assert_eq!(read.title.len(), LONGEST_TITLE);
    }

    #[test]
    fn only_a_film_that_plays_moves_on() {
        for (state, position) in [
            (State::Opening, 43),
            (State::Plays, 45),
            (State::Paused, 43),
            (State::Waits, 43),
        ] {
            assert_eq!(film(state).position_after(2 * MINUTE), position * MINUTE);
        }
        assert_eq!(film(State::Plays).position_after(60 * MINUTE), 92 * MINUTE);
    }
}
