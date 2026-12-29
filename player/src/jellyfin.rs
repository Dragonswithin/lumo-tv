// SPDX-License-Identifier: GPL-2.0-or-later
//! A Jellyfin library. A code is polled only while somebody visits
//! sign-in. The address and device stay the same through a login.
mod art;
mod books;
mod catalog;
mod delivery;
mod discovery;
mod listing;
mod music;
mod storage;
use crate::library::*;
use crate::wire::{Client, Denial};
use rustls::RootCertStore;
use serde_json::{Value, json};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};
pub use storage::Allowed;

const BAD: &str = "The server sent an unreadable reply.";
const GONE: &str = "This item is no longer available.";
const EXPIRED: &str = "Sign in again to see this library.";
const OFFLINE: &str = "The server is not answering. Check the connection and try again.";
const ADDRESS: &str = "Use a local name or IP, or enter the full HTTPS address.";
const SAVE: &str = "Could not save the sign-in on this TV.";
const FORGET: &str = "Could not clear the saved sign-in. Remove this device on the server.";
const CODE: &str = "This code has expired. Ask for another one.";
const REFUSED: &str = "The server refused this code. Ask for another one.";

fn error(e: io::Error) -> &'static str {
    match e.get_ref().and_then(|cause| cause.downcast_ref::<Denial>()) {
        Some(Denial::Unauthorized) => return EXPIRED,
        Some(Denial::Forbidden) => return "This account cannot access that item.",
        None => {}
    }
    match e.kind() {
        io::ErrorKind::NotFound => GONE,
        io::ErrorKind::InvalidData => BAD,
        _ => OFFLINE,
    }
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
    let visible = |ch: &char| {
        !ch.is_control()
            && !matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    // A second time changes nothing. The saved sign-in is checked that way.
    let s: String = value
        .as_str()?
        .chars()
        .filter(visible)
        .skip_while(|ch| ch.is_whitespace())
        .take(limit)
        .collect();
    let s = s.trim_end();
    (!s.is_empty()).then(|| s.to_owned())
}

fn quote(s: &str) -> String {
    let mut encoded = String::new();
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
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
    storage: Option<storage::Storage>,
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

    /// A refusal ends the code. After a missed answer it can still be confirmed.
    fn without_answer(&mut self, e: io::Error) -> &'static str {
        let is_refusal = e.get_ref().is_some_and(|cause| cause.is::<Denial>());
        let why = match e.kind() {
            io::ErrorKind::NotFound => CODE,
            _ if is_refusal => REFUSED,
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
            return Err(CODE);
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
            self.device = storage::random_id().map_err(|_| SAVE)?;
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
                _ => OFFLINE,
            })?;
        let server = identifier(&info["Id"])?.to_owned();
        let name = text(&info["ServerName"], 64).ok_or(BAD)?;
        if client
            .json("/QuickConnect/Enabled", None, until)
            .map_err(error)?
            != true
        {
            return Err("Turn on Quick Connect in the Jellyfin server dashboard, then try again.");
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_permissions_never_revoke_the_login() {
        assert_ne!(error(io::ErrorKind::PermissionDenied.into()), EXPIRED);
        assert_ne!(error(io::Error::from_raw_os_error(libc::EACCES)), EXPIRED);
    }
}
