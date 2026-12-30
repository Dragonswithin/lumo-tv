// SPDX-License-Identifier: GPL-2.0-or-later
//! Music from Navidrome, or from another server with the Subsonic protocol.
//!
//! The protocol has no code that somebody could confirm elsewhere. It wants a name and a password with
//! every question, in the form of a hash with a salt. Player makes that hash once, at the sign-in, and
//! forgets the password. The hash opens the server as well, so its file is as private as the one of
//! Jellyfin.
//!
//! `servers` puts this library beside Jellyfin's. So it is no `Library` itself: it has no films, and
//! it cannot find its servers in the network. `names` has the names of its entries and `catalog` its
//! lists. An answer that refuses the password ends nothing here. The person decides about that.
//!
//! What the server says is described at <https://opensubsonic.netlify.app>. Its answers here are those
//! of Navidrome 0.66.
mod albums;
mod answers;
mod catalog;
mod letters;
mod md5;
mod names;
#[cfg(test)]
mod tests;

use crate::audio::Music;
use crate::failure::{ADDRESS, BAD, FORBIDDEN, GONE, SAVE, availability, error};
use crate::library::{Account, Login, Moment, PATIENCE, Pictures, Result, Song};
use crate::logins::{Place, denied, random_id};
use crate::png;
use crate::wire::{Client, quote};
use crate::words;
use answers::{Answer, Reply};
use lumo_line::player::art::{Art, MOST};
use names::Name;
pub(crate) use names::is_own;
use rustls::RootCertStore;
use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where Navidrome is on a computer of its own.
pub(crate) const PORT: u16 = 4533;
/// The last version of the protocol that every server knows.
const VERSION: &str = "1.16.1";
/// What Jellyfin gets asked for, too. It is in thousands here.
const RATE: u32 = 320;
/// A cover that takes longer comes too late for the row that somebody looks at.
const SOON: Duration = Duration::from_secs(5);
/// A server begins with nothing if somebody jumps to the very end.
const TAIL: Duration = Duration::from_secs(2);
/// Whoever has heard so much of a song, or half of it, has heard it. That is the rule of Last.fm, to
/// which a server can pass it on.
const HEARD: Duration = Duration::from_secs(4 * 60);

const NAME: &str = "Music Server";
const PASSWORD: &str = "Sign in to the music server again. It refused the saved password.";
pub(crate) const WRONG: &str = "The server refused this name or password.";
const OTHER: &str = "Check that this address opens Navidrome or a similar music server.";
const FORGET: &str = "Could not clear the saved sign-in of the music server.";

struct Playing {
    id: String,
    length: Duration,
}

struct Active {
    server: String,
    user: String,
    client: Client,
    /// Who asks, at the beginning of every query.
    key: String,
    /// Whether the server can begin in the middle of a song. `None` before somebody wanted that.
    jumps: Option<bool>,
    index: letters::Index,
    display: Option<albums::Browser>,
    /// What was opened last, until it begins. Then it plays, and the next one can be opened.
    opened: Option<Playing>,
    playing: Option<Playing>,
}

/// What stays on the TV.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    address: String,
    server: String,
    user: String,
    salt: String,
    token: String,
}

impl Saved {
    fn open(&self, roots: Arc<RootCertStore>) -> io::Result<Active> {
        let is_hash = |s: &str| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit());
        let is_text = |s: &str| words::clean(s, 64).as_deref() == Some(s);
        if !is_hash(&self.salt) || !is_hash(&self.token) || !is_text(&self.server) {
            return Err(denied());
        }
        let client = Client::plain(&self.address, PORT, roots)?;
        if client.address() != self.address {
            return Err(denied());
        }
        let user = quote(&self.user);
        let key = format!(
            "u={user}&t={}&s={}&v={VERSION}&c=LumoPlayer&f=json",
            self.token, self.salt
        );
        Ok(Active {
            server: self.server.clone(),
            user: words::clean(&self.user, 64).ok_or_else(denied)?,
            client,
            key,
            jumps: None,
            index: letters::Index::default(),
            display: None,
            opened: None,
            playing: None,
        })
    }
}

/// The sentence for a code of the protocol.
fn refusal(code: i64) -> &'static str {
    match code {
        40..=44 => PASSWORD,
        50 => FORBIDDEN,
        70 => GONE,
        _ => BAD,
    }
}

impl Active {
    fn path(&self, call: &str, fields: &str) -> String {
        let more = if fields.is_empty() { "" } else { "&" };
        format!("/rest/{call}?{}{more}{fields}", self.key)
    }

    fn reply(&self, call: &str, fields: &str, until: Instant) -> io::Result<Reply> {
        let path = self.path(call, fields);
        let answer: Answer = if call == "scrobble" {
            self.client.report(&path, until)?
        } else {
            self.client.read(&path, until)?
        };
        Ok(answer.reply)
    }

    fn ask(&self, call: &str, fields: &str, until: Instant) -> Result<Reply> {
        let reply = self.reply(call, fields, until).map_err(error)?;
        match &reply.error {
            Some(refused) => Err(refusal(refused.code)),
            None if reply.status != "ok" => Err(BAD),
            None => Ok(reply),
        }
    }

    fn song(&mut self, name: &str, from: Duration, until: Instant) -> Result<Song> {
        let Some(Name::Song(id)) = Name::read(name) else {
            return Err(GONE);
        };
        let field = format!("id={}", quote(&id));
        // A server sends a refusal instead of the sound, and only this one can be read.
        let reply = self.ask("getSong", &field, until)?;
        let data = reply.song.ok_or(BAD)?;
        let length = data.length();
        if let Some(kind) = data.suffix.as_deref().and_then(Music::server)
            && data.channel_count.is_none_or(|c| c <= 2)
            && data.sampling_rate.is_none_or(|rate| rate <= 96_000)
        {
            let path = self.path("stream", &format!("{field}&format=raw"));
            if let Some(song) = kind
                .original(&self.client, &path, until, from)
                .map_err(error)?
            {
                self.opened = Some(Playing { id, length });
                return Ok(song);
            }
        }
        let mut from = match length.is_zero() {
            true => from,
            false => from.min(length.saturating_sub(TAIL)),
        };
        // It counts in whole seconds. What is before the wanted place is left out here.
        from = Duration::from_secs(from.as_secs());
        if !from.is_zero() && !self.jumps(until)? {
            from = Duration::ZERO;
        }
        let place = match from.as_secs() {
            0 => String::new(),
            seconds => format!("&timeOffset={seconds}"),
        };
        let path = self.path(
            "stream",
            &format!("{field}&format=aac&maxBitRate={RATE}{place}"),
        );
        let stream = Box::new(self.client.stream(&path, until).map_err(error)?);
        self.opened = Some(Playing { id, length });
        Ok(Song::converted(stream, from))
    }

    fn jumps(&mut self, until: Instant) -> Result<bool> {
        if let Some(known) = self.jumps {
            return Ok(known);
        }
        let more = self.ask("getOpenSubsonicExtensions", "", until);
        // An older server does not know this question.
        let more = more.map_or(Vec::new(), |reply| reply.extensions);
        let can = more.iter().any(|one| one.name == "transcodeOffset");
        self.jumps = Some(can);
        Ok(can)
    }

    /// The server only wants to know what plays now and what somebody has heard.
    fn report(&mut self, moment: Moment, position: Duration, until: Instant) -> Result<()> {
        if moment == Moment::Begins {
            self.playing = self.opened.take();
        }
        let playing = self.playing.as_ref().ok_or(GONE)?;
        let is_heard = position >= HEARD || position * 2 >= playing.length;
        let submission = match moment {
            Moment::Begins => false,
            Moment::Ends if is_heard => true,
            Moment::Plays | Moment::Paused | Moment::Ends => return Ok(()),
        };
        let fields = format!("id={}&submission={submission}", quote(&playing.id));
        if moment == Moment::Ends {
            self.playing = None;
        }
        self.ask("scrobble", &fields, until).map(|_| ())
    }
}

/// The covers, for another thread.
struct Covers {
    client: Client,
    /// The path up to the id.
    path: String,
}

impl Pictures for Covers {
    fn picture(&self, name: &str) -> Option<Art> {
        let Some(Name::Cover(id)) = Name::read(name) else {
            return None;
        };
        // Navidrome sends a square as PNG, whatever the file is. A server that sends another format has
        // no covers here, and neither has an album without one.
        let size = MOST[1];
        let path = format!("{}{}&size={size}&square=true", self.path, quote(&id));
        let file = self.client.data(&path, Instant::now() + SOON).ok()?;
        let png::Image { size, colors } = png::read(&file, MOST)?;
        Some(Art {
            name: name.into(),
            size,
            colors,
        })
    }
}

/// The public roots come from the app package.
pub struct Subsonic {
    roots: Arc<RootCertStore>,
    session: Option<Active>,
    place: Option<Place>,
}

impl Subsonic {
    pub(crate) fn isolate(&mut self) {
        if let Some(session) = &mut self.session {
            session.client.isolate();
        }
    }

    /// The library home resets the alphabet index. Keep it separate
    /// from the TV's current page and any album scan in progress.
    pub(crate) fn reader(&self, selected: bool) -> Self {
        let mut reader = Self::new(self.roots.clone());
        if selected && let Some(s) = &self.session {
            reader.session = Some(Active {
                server: s.server.clone(),
                user: s.user.clone(),
                client: s.client.clone(),
                key: s.key.clone(),
                jumps: None,
                index: Default::default(),
                display: None,
                opened: None,
                playing: None,
            });
        }
        reader
    }

    /// It forgets the login at the end of the program.
    pub fn new(roots: Arc<RootCertStore>) -> Self {
        Self {
            roots,
            session: None,
            place: None,
        }
    }

    /// With the login of this place, if there is one that can be read.
    pub(crate) fn saved(place: Place, roots: Arc<RootCertStore>) -> Self {
        let saved = place.read::<Saved>().ok().flatten();
        Self {
            session: saved.and_then(|saved| saved.open(roots.clone()).ok()),
            roots,
            place: Some(place),
        }
    }

    pub fn account(&self) -> Account {
        match &self.session {
            None => Account::Nobody,
            Some(active) => Account::SignedIn {
                server: active.server.clone(),
                user: active.user.clone(),
            },
        }
    }

    /// Only after the server has taken the password.
    pub fn sign_in(&mut self, login: &Login) -> Result<()> {
        if self.session.is_some() {
            return Err("Sign out before choosing another music server.");
        }
        let client =
            Client::plain(&login.address, PORT, self.roots.clone()).map_err(|_| ADDRESS)?;
        let salt = random_id().map_err(|_| SAVE)?;
        let mut saved = Saved {
            address: client.address(),
            server: NAME.into(),
            user: login.name.trim().into(),
            token: md5::md5(&(login.password.clone() + &salt)),
            salt,
        };
        let open = |saved: &Saved| saved.open(self.roots.clone()).map_err(|_| BAD);
        let mut active = open(&saved)?;
        let until = Instant::now() + PATIENCE;
        let reply = active
            .reply("ping", "", until)
            .map_err(|e| match e.kind() {
                // Something answers there, only not this protocol.
                ErrorKind::InvalidData | ErrorKind::NotFound | ErrorKind::PermissionDenied => OTHER,
                _ => availability(&e),
            })?;
        match reply.error {
            Some(refused) if refused.code == 40 => return Err(WRONG),
            // Such as an account that belongs to another service.
            Some(_) => return Err("The server does not take a name and password from this app."),
            None if reply.status != "ok" => return Err(OTHER),
            None => {}
        }
        // Not every server says what it is.
        if let Some(kind) = words::clean(&reply.server, 32) {
            let (first, rest) = kind.split_at(kind.chars().next().map_or(0, char::len_utf8));
            saved.server = first.to_uppercase() + rest;
            active = open(&saved)?;
        }
        if let Some(place) = &self.place {
            place.save(&saved).map_err(|_| SAVE)?;
        }
        self.session = Some(active);
        Ok(())
    }

    /// The server has nothing that could end there. The password stays valid.
    pub fn sign_out(&mut self) -> Result<()> {
        self.leave_browse();
        self.session = None;
        let place = self.place.as_ref();
        place.map_or(Ok(()), |place| place.clear().map_err(|_| FORGET))
    }

    fn with<T>(&mut self, call: impl FnOnce(&mut Active, Instant) -> Result<T>) -> Result<T> {
        let active = self.session.as_mut().ok_or(GONE)?;
        call(active, Instant::now() + PATIENCE)
    }

    /// The song with this name, from there on or from a place before.
    pub fn song(&mut self, name: &str, from: Duration) -> Result<Song> {
        self.with(|active, until| active.song(name, from, until))
    }

    pub fn report(&mut self, moment: Moment, position: Duration) -> Result<()> {
        self.with(|active, until| active.report(moment, position, until))
    }

    pub fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        let active = self.session.as_ref()?;
        Some(Arc::new(Covers {
            client: active.client.clone(),
            path: active.path("getCoverArt", "id="),
        }))
    }
}
