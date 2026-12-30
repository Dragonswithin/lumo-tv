// SPDX-License-Identifier: GPL-2.0-or-later
//! Photos and videos from Immich.
//!
//! Somebody signs in once with an e-mail address and a password. The server makes a key for this TV, and
//! Player forgets the password. The key is in a private file, and it ends on the server when somebody
//! signs out. In Immich it is one of the devices of the account, where it can be ended, too.
//!
//! `servers` puts this library beside the others, so it is no `Library` itself. `names` has the names of
//! its entries, `catalog` its lists, `prints` the pictures and `videos` what plays. An answer that
//! refuses the key ends nothing here. The person decides about that.
//!
//! The search with `filter` came with Immich 3.2, so an older server is refused at the sign-in. The
//! answers here are those of 3.4.3 and 4.0.1.
mod answers;
mod catalog;
mod names;
mod prints;
#[cfg(test)]
mod tests;
mod videos;

use crate::failure::{self, ADDRESS, BAD, GONE, SAVE};
use crate::library::{Account, Login, PATIENCE, Pictures, Result};
use crate::logins::{Place, denied};
use crate::wire::{Client, Denial};
use crate::words;
use answers::{Entry, Exif, Features, Version};
use lumo_line::player::day::Day;
pub(crate) use names::is_own;
use prints::Prints;
use rustls::RootCertStore;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::io::{self, ErrorKind};
use std::sync::Arc;
use std::time::{Duration, Instant};
pub(crate) use videos::UNFIT;

/// Where Immich is on a computer of its own.
pub(crate) const PORT: u16 = 2283;

/// The asset filter accepts a person ID even after somebody hides the
/// person. Recheck the visible People list before following an old link.
pub(crate) fn visible_parent(name: &str) -> Option<String> {
    match names::Name::read(name)? {
        names::Name::Person(_) => names::Name::Top(names::Top::People).write(),
        _ => None,
    }
}

const OLDEST: (u32, u32) = (3, 2);
const NAME: &str = "Immich";

const PASSWORD: &str = "Sign in to Immich again. It refused the saved sign-in of this TV.";
pub(crate) const WRONG: &str = "The server refused this e-mail address or password.";
const OTHER: &str = "Check that this address opens Immich.";
const OLD: &str = "Player needs Immich 3.2 or newer. Update the server first.";
const CLOSED: &str = "This server takes no passwords. Turn on password login in its settings.";
const FORGET: &str = "Could not clear the saved sign-in of Immich.";
const HERE: &str = "Signed out here. The server could not confirm sign-out.";

#[derive(Clone)]
struct Active {
    user: String,
    client: Client,
    prints: Arc<Prints>,
}

/// What stays on the TV.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    address: String,
    user: String,
    key: String,
}

impl Saved {
    fn open(&self, roots: Arc<RootCertStore>) -> io::Result<Active> {
        let client = Client::plain(&self.address, PORT, roots)?;
        if client.address() != self.address {
            return Err(denied());
        }
        let client = client.bearer(&self.key)?;
        Ok(Active {
            user: words::clean(&self.user, 64).ok_or_else(denied)?,
            prints: Arc::new(Prints::new(client.clone())),
            client,
        })
    }
}

fn error(e: io::Error) -> &'static str {
    match Denial::of(&e) {
        Some(Denial::Unauthorized) => PASSWORD,
        // It says the same about an album that is gone and about one that belongs to somebody else.
        Some(Denial::Rejected) => GONE,
        _ => failure::error(e),
    }
}

impl Active {
    fn ask<T: DeserializeOwned>(&self, path: &str, until: Instant) -> Result<T> {
        self.client
            .read(&format!("/api{path}"), until)
            .map_err(error)
    }

    fn find<T: DeserializeOwned>(&self, path: &str, wish: &Value, until: Instant) -> Result<T> {
        self.client
            .find(&format!("/api{path}"), wish, until)
            .map_err(error)
    }
}

/// The public roots come from the app package.
pub struct Immich {
    roots: Arc<RootCertStore>,
    session: Option<Active>,
    place: Option<Place>,
    today: Option<Day>,
}

impl Immich {
    pub(crate) fn isolate(&mut self) {
        if let Some(session) = &mut self.session {
            session.client.isolate();
            session.prints = Arc::new(Prints::uncached(session.client.clone()));
        }
    }

    pub(crate) fn reader(&self, selected: bool) -> Self {
        let mut reader = Self::new(self.roots.clone());
        if selected {
            reader.session = self.session.clone();
            reader.today = self.today;
        }
        reader
    }

    /// It forgets the login at the end of the program.
    pub fn new(roots: Arc<RootCertStore>) -> Self {
        Self {
            roots,
            session: None,
            place: None,
            today: None,
        }
    }

    /// With the login of this place, if there is one that can be read.
    pub(crate) fn saved(place: Place, roots: Arc<RootCertStore>) -> Self {
        let saved = place.read::<Saved>().ok().flatten();
        Self {
            session: saved.and_then(|saved| saved.open(roots.clone()).ok()),
            roots,
            place: Some(place),
            today: None,
        }
    }

    pub fn set_day(&mut self, today: Option<Day>) {
        self.today = today;
    }

    pub fn account(&self) -> Account {
        match &self.session {
            None => Account::Nobody,
            Some(active) => Account::SignedIn {
                server: NAME.into(),
                user: active.user.clone(),
            },
        }
    }

    /// Only after the server has taken the password. `Login::name` is the e-mail address.
    pub fn sign_in(&mut self, login: &Login) -> Result<()> {
        if self.session.is_some() {
            return Err("Sign out before choosing another photo server.");
        }
        let client =
            Client::plain(&login.address, PORT, self.roots.clone()).map_err(|_| ADDRESS)?;
        let until = Instant::now() + PATIENCE;
        let version = client.read("/api/server/version", until);
        let Version { major, minor } = version.map_err(|e| match e.kind() {
            // Something answers there, only not Immich.
            ErrorKind::InvalidData | ErrorKind::NotFound | ErrorKind::PermissionDenied => OTHER,
            _ => failure::availability(&e),
        })?;
        if (major, minor) < OLDEST {
            return Err(OLD);
        }
        let words = json!({"email":login.name.trim(),"password":login.password});
        let entry: io::Result<Entry> = client.find("/api/auth/login", &words, until);
        let entry = entry.map_err(|e| match Denial::of(&e) {
            // It rejects what is no address at all.
            Some(Denial::Unauthorized | Denial::Rejected) => {
                let features = client.read::<Features>("/api/server/features", until);
                let is_closed = features.is_ok_and(|it| it.password_login == Some(false));
                if is_closed { CLOSED } else { WRONG }
            }
            _ => failure::error(e),
        })?;
        let names = [&entry.name, &entry.user_email];
        let saved = Saved {
            address: client.address(),
            user: names
                .into_iter()
                .find_map(|name| words::clean(name, 64))
                .unwrap_or_else(|| NAME.into()),
            key: entry.access_token,
        };
        let active = saved.open(self.roots.clone()).map_err(|_| BAD)?;
        if let Some(place) = &self.place
            && place.save(&saved).is_err()
        {
            // Nobody would find this key again.
            let _ = active.leave();
            return Err(SAVE);
        }
        self.session = Some(active);
        Ok(())
    }

    pub(crate) fn leave_browse(&self) {
        if let Some(active) = &self.session {
            active.client.close_idle();
        }
    }

    /// The key also ends on the server, if that answers.
    pub fn sign_out(&mut self) -> Result<()> {
        self.leave_browse();
        let session = self.session.take();
        let place = self.place.as_ref();
        let clear = place.map_or(Ok(()), |place| place.clear().map_err(|_| FORGET));
        let left = session.map_or(Ok(()), |active| active.leave());
        clear?;
        left.map_err(|_| HERE)
    }

    fn with<T>(&mut self, call: impl FnOnce(&mut Active, Instant) -> Result<T>) -> Result<T> {
        let active = self.session.as_mut().ok_or(GONE)?;
        call(active, Instant::now() + PATIENCE)
    }

    pub fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        let active = self.session.as_ref()?;
        Some(active.prints.clone())
    }
}

impl Active {
    fn leave(&self) -> io::Result<()> {
        let until = Instant::now() + PATIENCE;
        let left = self
            .client
            .json("/api/auth/logout", Some(&json!({})), until);
        match left {
            // It has ended before.
            Err(e) if matches!(Denial::of(&e), Some(Denial::Unauthorized)) => Ok(()),
            left => left.map(|_| ()),
        }
    }
}
