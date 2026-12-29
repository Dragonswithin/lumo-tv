// SPDX-License-Identifier: GPL-2.0-or-later
//! A Jellyfin library. A code is polled only while somebody visits
//! sign-in. The address and device stay the same through a login.
mod added;
mod art;
mod books;
mod catalog;
mod delivery;
mod discovery;
mod listing;
mod music;
mod skips;
mod storage;
use crate::failure::{ADDRESS, BAD, EXPIRED, GONE, SAVE, availability, error};
use crate::library::*;
use crate::logins::{Place, random_id};
use crate::wire::{Client, Denial, quote};
use crate::words;
use rustls::RootCertStore;
use serde_json::{Value, json};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

const FORGET: &str = "Could not clear the saved sign-in. Remove this device on the server.";
pub(super) const QUICK_OFF: &str =
    "Turn on Quick Connect in the Jellyfin server dashboard, then choose Try Again.";
pub(super) const CODE_EXPIRED: &str = "This code has expired. Get a new code for this server.";
pub(super) const CODE_REFUSED: &str =
    "The server refused this code. Get a new code for this server.";

// A pasted web client link can contain an item ID or a route.
// Neither belongs in server requests or in a retry field.
pub(super) fn server_address(input: &str) -> &str {
    let address = input.trim();
    let path = address.split_once('#').map_or(address, |(path, _)| path);
    for end in ["/web/index.html", "/web/"] {
        if let Some(base) = path.strip_suffix(end)
            && !base.is_empty()
            && !base.ends_with('/')
        {
            return base;
        }
    }
    address
}

fn end() -> Instant {
    Instant::now() + PATIENCE
}

fn id(s: &str) -> Result<&str> {
    (s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(s)
        .ok_or(BAD)
}

fn identifier(value: &Value) -> Result<&str> {
    id(value.as_str().ok_or(BAD)?)
}

fn text(value: &Value, limit: usize) -> Option<String> {
    words::clean(value.as_str()?, limit)
}

fn time(ticks: &Value) -> Duration {
    Duration::from_micros(ticks.as_u64().unwrap_or_default() / 10)
}

fn ticks(time: Duration) -> u64 {
    (time.as_nanos() / 100).min(i64::MAX as u128) as u64
}

struct Pending {
    server: String,
    name: String,
    code: String,
    secret: String,
    expires: Instant,
    client: Client,
}

struct Active {
    name: String,
    user: String,
    user_id: String,
    client: Client,
    // Recheck the public identity before using a saved token, even for logout.
    check: Option<(Client, String)>,
    /// What was opened last, until it begins. Then it plays, and the next one can be opened.
    opened: Option<Box<delivery::Playing>>,
    /// The most recent alternate source, in memory for this account only.
    /// Keep its ID for reopens and subtitle requests for the same item.
    edition: Option<(String, String)>,
    playing: Option<Box<delivery::Playing>>,
}

impl Active {
    fn logout(&mut self, until: Instant) -> Result<()> {
        self.check(until)?;
        self.client
            .json("/Sessions/Logout", Some(&json!({})), until)
            .map_err(error)?;
        Ok(())
    }

    fn check(&mut self, until: Instant) -> Result<()> {
        if let Some((client, id)) = &self.check {
            let info = client
                .json("/System/Info/Public", None, until)
                .map_err(|e| {
                    // This check sends no token. A denial cannot revoke it.
                    if e.kind() == io::ErrorKind::PermissionDenied {
                        "The server did not allow the identity check."
                    } else {
                        error(e)
                    }
                })?;
            if identifier(&info["Id"])? != id {
                return Err(EXPIRED);
            }
            self.check = None;
        }
        Ok(())
    }
}

#[derive(Default)]
enum Session {
    #[default]
    None,
    Pending(Pending),
    Active(Active),
}

/// The public roots come from the app package. Every installation
/// creates its own random device name, unrelated to the hardware.
pub struct Jellyfin {
    device: String,
    roots: Arc<RootCertStore>,
    session: Session,
    storage: Option<Place>,
}

impl Jellyfin {
    pub fn new(device: String, roots: Arc<RootCertStore>) -> Self {
        Self {
            device,
            roots,
            session: Session::None,
            storage: None,
        }
    }

    /// The address of the server that somebody has signed in to.
    pub(crate) fn address(&self) -> Option<String> {
        match &self.session {
            Session::Active(active) => Some(active.client.address()),
            _ => None,
        }
    }

    /// A refusal ends the code. After a missed answer it can still be confirmed.
    fn without_answer(&mut self, e: io::Error) -> &'static str {
        let is_refusal = matches!(
            Denial::of(&e),
            Some(Denial::Unauthorized | Denial::Forbidden)
        );
        let why = match e.kind() {
            io::ErrorKind::NotFound => CODE_EXPIRED,
            _ if is_refusal => CODE_REFUSED,
            _ => return error(e),
        };
        self.session = Session::None;
        why
    }

    fn poll(&mut self, until: Instant) -> Result<()> {
        let Session::Pending(p) = &self.session else {
            return Ok(());
        };
        if Instant::now() >= p.expires {
            self.session = Session::None;
            return Err(CODE_EXPIRED);
        }
        let path = format!("/QuickConnect/Connect?secret={}", p.secret);
        let status = match p.client.json(&path, None, until) {
            Ok(status) => status,
            Err(e) => return Err(self.without_answer(e)),
        };
        if !status["Authenticated"].as_bool().ok_or(BAD)? {
            return Ok(());
        }
        let login = match p.client.json(
            "/Users/AuthenticateWithQuickConnect",
            Some(&json!({"Secret":p.secret})),
            until,
        ) {
            Ok(login) => login,
            Err(e) => return Err(self.without_answer(e)),
        };
        if identifier(&login["ServerId"])? != p.server {
            return Err(BAD);
        }
        let user = &login["User"];
        let token = identifier(&login["AccessToken"])?;
        let mut active = Active {
            name: p.name.clone(),
            user: text(&user["Name"], 64).ok_or(BAD)?,
            user_id: identifier(&user["Id"])?.to_owned(),
            client: p.client.clone().signed(token).map_err(error)?,
            check: None,
            opened: None,
            edition: None,
            playing: None,
        };
        if let Some(storage) = &self.storage {
            let saved = storage::Saved {
                address: p.client.address(),
                server: p.server.clone(),
                name: p.name.clone(),
                device: self.device.clone(),
                user: active.user.clone(),
                user_id: active.user_id.clone(),
                token: token.to_owned(),
            };
            if storage.save(&saved).is_err() {
                self.session = Session::None;
                let _ = active.logout(until);
                return Err(SAVE);
            }
        }
        self.session = Session::Active(active);
        Ok(())
    }

    fn with<T>(&mut self, call: impl FnOnce(&mut Active, Instant) -> Result<T>) -> Result<T> {
        let Session::Active(session) = &mut self.session else {
            return Err(EXPIRED);
        };
        let until = end();
        let answer = session.check(until).and_then(|()| call(session, until));
        if matches!(&answer,Err(reason) if *reason==EXPIRED) {
            self.session = Session::None;
            if let Some(storage) = &self.storage {
                storage.clear().map_err(|_| FORGET)?;
            }
        }
        answer
    }
}

impl Library for Jellyfin {
    fn identity(&self) -> Account {
        match &self.session {
            Session::None => Account::Nobody,
            Session::Pending(p) => Account::Code {
                server: p.name.clone(),
                code: p.code.clone(),
            },
            Session::Active(a) => Account::SignedIn {
                server: a.name.clone(),
                user: a.user.clone(),
            },
        }
    }

    fn account(&mut self) -> Result<Account> {
        self.poll(end())?;
        Ok(self.identity())
    }

    fn servers(&mut self) -> Result<Vec<Server>> {
        discovery::servers()
    }

    fn sign_in(&mut self, address: &str) -> Result<()> {
        if matches!(self.session, Session::Active(_)) {
            return Err("Sign out before choosing another server.");
        }
        self.session = Session::None;
        let until = end();
        if self.storage.is_some() {
            self.device = random_id().map_err(|_| SAVE)?;
        }
        let client = Client::new(address, &self.device, self.roots.clone()).map_err(|_| ADDRESS)?;
        let info = client
            .json("/System/Info/Public", None, until)
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => "Check the port and any path after the server name.",
                io::ErrorKind::InvalidData if client.address().starts_with("https://") => {
                    "Check the server's HTTPS address and certificate."
                }
                io::ErrorKind::InvalidData => "Check that this address opens Jellyfin.",
                _ => availability(&e),
            })?;
        let server = identifier(&info["Id"])?.to_owned();
        let name = text(&info["ServerName"], 64).ok_or(BAD)?;
        if !client
            .json("/QuickConnect/Enabled", None, until)
            .map_err(error)?
            .as_bool()
            .ok_or(BAD)?
        {
            return Err(QUICK_OFF);
        }
        let request = client
            .json("/QuickConnect/Initiate", Some(&json!({})), until)
            .map_err(error)?;
        // Quick Connect secrets can be longer than item and user IDs.
        let secret = request["Secret"]
            .as_str()
            .filter(|s| matches!(s.len(), 32 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or(BAD)?
            .to_owned();
        let code = request["Code"]
            .as_str()
            .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()))
            .ok_or(BAD)?
            .to_owned();
        self.session = Session::Pending(Pending {
            server,
            name,
            code,
            secret,
            expires: Instant::now() + Duration::from_secs(300),
            client,
        });
        Ok(())
    }

    fn sign_out(&mut self) -> Result<()> {
        let session = std::mem::take(&mut self.session);
        let clear = self
            .storage
            .as_ref()
            .map_or(Ok(()), |store| store.clear().map_err(|_| FORGET));
        let logout = match session {
            Session::Active(mut user) => user.logout(end()),
            _ => Ok(()),
        };
        clear?;
        if logout.is_err() {
            return Err("Signed out here. The server could not confirm sign-out.");
        }
        Ok(())
    }
    fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        let Session::Active(active) = &self.session else {
            return None;
        };
        active.posters().map(|posters| Arc::new(posters) as _)
    }
    fn home(&mut self) -> Result<Home> {
        self.with(|s, t| s.home(t))
    }
    fn list(&mut self, id: &str) -> Result<Vec<Item>> {
        self.with(|s, t| s.list(id, t))
    }
    fn search(&mut self, words: &str) -> Result<Vec<Item>> {
        self.with(|s, t| s.search(words, t))
    }
    fn title(&mut self, id: &str) -> Result<Title> {
        self.with(|s, t| s.title(id, t))
    }
    fn open(&mut self, wish: &Wish) -> Result<Data> {
        self.with(|s, t| s.open(wish, t, false))
    }
    fn alternate_picture(&mut self, wish: &Wish) -> Result<Option<Data>> {
        self.with(|s, t| s.alternate_picture(wish, t))
    }
    fn convert(&mut self, wish: &Wish) -> Result<Data> {
        self.with(|s, t| s.open(wish, t, true))
    }
    fn song(&mut self, id: &str, from: Duration) -> Result<Song> {
        self.with(|s, t| s.song(id, from, t))
    }
    fn subtitles(&mut self, id: &str, number: u32) -> Result<String> {
        self.with(|s, t| s.subtitles(id, number, t))
    }
    fn report(&mut self, moment: Moment, position: Duration) -> Result<()> {
        self.with(|s, t| s.report(moment, position, t))
    }
    fn mark(&mut self, id: &str, is_seen: bool) -> Result<()> {
        self.with(|s, t| s.mark(id, is_seen, t))
    }
}
