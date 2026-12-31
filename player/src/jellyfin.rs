// SPDX-License-Identifier: GPL-2.0-or-later
//! A Jellyfin library. A code is polled only while somebody visits
//! sign-in. The address and device stay the same through a login.
mod added;
mod art;
mod books;
mod catalog;
mod delivery;
mod discovery;
mod letters;
mod listing;
mod music;
mod profile;
mod skips;
mod sorting;
mod storage;
use crate::failure::{ADDRESS, BAD, EXPIRED, GONE, SAVE, availability, error};
use crate::library::sort::Sort;
use crate::library::*;
use crate::logins::{Place, random_id};
use crate::pace::Latest;
use crate::wire::{Client, Denial, quote};
use crate::words;
pub(crate) use delivery::is_large;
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

/// The MCP checks the entry ID separately. Only artist and album lists
/// can carry a letter, using the same names as the pages on the TV.
pub(crate) fn list_entry(name: &str) -> Option<&str> {
    use crate::library::music::Part;
    let (list, letter) = letters::Letter::read(name);
    let (entry, part) = Part::read(list);
    (letter.is_none() || matches!(part, Some(Part::Artists | Part::Albums))).then_some(entry)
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

// Jellyfin 10.11 reports progress against ItemId even if a
// different MediaSourceId supplied the pictures. Ask again after
// restoring a login, so a server upgrade needs no local migration.
fn progress_on_listing(info: &Value) -> bool {
    info["Version"]
        .as_str()
        .is_some_and(|version| version == "10.11" || version.starts_with("10.11."))
}

struct Pending {
    server: String,
    progress_on_listing: bool,
    name: String,
    code: String,
    secret: String,
    expires: Instant,
    client: Client,
}

pub struct Edition {
    item: String,
    source: String,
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
    /// The current page binds Open, subtitles and Mark to one version.
    edition: Option<Arc<Edition>>,
    /// Only a confirmed playback can influence a later visit.
    played_edition: Option<Arc<Edition>>,
    progress_on_listing: bool,
    playing: Option<Box<delivery::Playing>>,
    /// Whether the server can make this film in 4K while it plays.
    pace: Latest,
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
            self.progress_on_listing = progress_on_listing(&info);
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
    pub(crate) fn isolate(&mut self) {
        if let Session::Active(session) = &mut self.session {
            session.client.isolate();
        }
    }

    /// A title can choose a different edition. Never use it to change
    /// the TV's current choice, or expire its stored login on a read.
    pub(crate) fn reader(&self, selected: bool) -> Self {
        let mut reader = Self::new(self.device.clone(), self.roots.clone());
        if selected && let Session::Active(s) = &self.session {
            reader.session = Session::Active(Active {
                name: s.name.clone(),
                user: s.user.clone(),
                user_id: s.user_id.clone(),
                client: s.client.clone(),
                check: s.check.clone(),
                opened: None,
                edition: None,
                played_edition: s.played_edition.clone(),
                progress_on_listing: s.progress_on_listing,
                playing: None,
                pace: Latest::default(),
            });
        }
        reader
    }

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
            played_edition: None,
            progress_on_listing: p.progress_on_listing,
            playing: None,
            pace: Latest::default(),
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
    fn edition(&self) -> Option<Arc<Edition>> {
        match &self.session {
            Session::Active(session) => session.edition.clone(),
            _ => None,
        }
    }

    fn select_edition(&mut self, choice: Option<Arc<Edition>>) {
        if let Session::Active(session) = &mut self.session {
            session.edition = choice;
        }
    }

    fn phone_reader(&self) -> Option<Box<dyn Library>> {
        let mut reader = self.reader(true);
        reader.isolate();
        Some(Box::new(reader))
    }

    fn catalog_reader(&self, source: Source) -> Option<Box<dyn Library>> {
        Some(Box::new(self.reader(source == Source::Jellyfin)))
    }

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
            progress_on_listing: progress_on_listing(&info),
            name,
            code,
            secret,
            expires: Instant::now() + Duration::from_secs(300),
            client,
        });
        Ok(())
    }

    fn leave_browse(&mut self) {
        match &self.session {
            Session::Active(active) => active.client.close_idle(),
            Session::Pending(pending) => pending.client.close_idle(),
            Session::None => (),
        }
    }

    fn sign_out(&mut self) -> Result<()> {
        self.leave_browse();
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
    fn reduced(&self, id: &str) -> bool {
        matches!(&self.session, Session::Active(active) if active.pace.gave_up(id))
    }
    fn sorted(&mut self, id: &str, shows: bool, sort: Sort) -> Result<Vec<Item>> {
        self.with(|s, t| s.sorted(id, shows, sort, t))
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

#[cfg(test)]
mod checks {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::os::fd::AsFd;

    // Each connection owns one reply. Keep just the method and path,
    // so a test can assert exactly which item a write would reach.
    fn replies(answers: &[(u16, Value)], check: impl FnOnce(&str)) -> Vec<String> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        std::thread::scope(|scope| {
            let host = scope.spawn(move || {
                let mut paths = Vec::new();
                listener.set_nonblocking(true).unwrap();
                for (status, reply) in answers {
                    lumo_line::wait(&[listener.as_fd()], Duration::from_secs(3)).unwrap();
                    let (mut socket, _) = listener.accept().unwrap();
                    let mut request = BufReader::new(&socket);
                    let mut line = String::new();
                    request.read_line(&mut line).unwrap();
                    paths.push(line.split(['?', ' ']).take(2).collect::<Vec<_>>().join(" "));
                    let mut length = 0;
                    loop {
                        line.clear();
                        assert_ne!(request.read_line(&mut line).unwrap(), 0);
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(size) = line.strip_prefix("Content-Length: ") {
                            length = size.trim().parse().unwrap();
                        }
                    }
                    std::io::copy(&mut request.take(length), &mut std::io::sink()).unwrap();
                    let body = reply.to_string();
                    write!(
                        socket,
                        "HTTP/1.1 {status} Reply\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
                paths
            });
            check(&address);
            host.join().unwrap()
        })
    }

    /// A server that makes each reply from the path, with its question, for as long as `check` runs.
    /// Returns what was asked.
    pub(super) fn serve(
        answer: impl Fn(&str) -> Value + Sync,
        check: impl FnOnce(&str),
    ) -> Vec<String> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (done, over) = std::io::pipe().unwrap();
        std::thread::scope(|scope| {
            let host = scope.spawn(|| {
                let mut asked = Vec::new();
                loop {
                    let ready =
                        lumo_line::wait(&[listener.as_fd(), done.as_fd()], PATIENCE).unwrap();
                    if !ready[0] {
                        return asked;
                    }
                    let (mut socket, _) = listener.accept().unwrap();
                    let mut head = BufReader::new(&socket).lines().map_while(|line| line.ok());
                    let path = head.next().unwrap();
                    head.find(|line| line.is_empty()).unwrap();
                    let body = answer(&path).to_string();
                    let length = body.len();
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
                    )
                    .unwrap();
                    asked.push(path);
                }
            });
            check(&address);
            drop(over);
            host.join().unwrap()
        })
    }

    #[test]
    fn the_first_server_check_distinguishes_a_refusal_from_an_outage() {
        for (status, why) in [
            (401, "The server refused the connection check."),
            (403, "The server refused the connection check."),
            (404, "Check the port"),
            (503, "The server could not complete this request."),
        ] {
            let calls = replies(&[(status, json!({}))], |address| {
                let mut tv = Jellyfin::new("id".into(), Arc::new(RootCertStore::empty()));
                let error = tv.sign_in(address).unwrap_err();
                assert!(error.starts_with(why), "HTTP {status} gave {error}");
                assert_eq!(tv.account().unwrap(), Account::Nobody);
            });
            assert_eq!(calls, ["GET /System/Info/Public"]);
        }
    }

    const LISTED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const CHOSEN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const LENGTH: u64 = 72_000_000_000;
    const PLACE: u64 = 27_000_000_000;

    fn versions(name: &str, saved: u64, seen: bool, ticks: u64) -> Value {
        let copy = |id: &str, width: u32, length: u64| {
            json!({"Id":id,"RunTimeTicks":length,
            "MediaStreams":[{"Type":"Video","Codec":"h264","Width":width,"Height":360,
                "BitDepth":8,"AverageFrameRate":24}]})
        };
        json!({"Id":name,"Name":"Harbor","Type":"Movie",
            "RunTimeTicks":if name==LISTED {LENGTH} else {ticks},
            "UserData":{"Played":seen,"PlaybackPositionTicks":saved},
            "MediaSources":[copy(LISTED,640,LENGTH),copy(CHOSEN,1280,ticks)]})
    }

    pub(super) fn library(address: &str, version: &str) -> Active {
        Active {
            name: "Library".into(),
            user: "Viewer".into(),
            user_id: "c".repeat(32),
            client: Client::new(address, "id", Arc::new(RootCertStore::empty())).unwrap(),
            check: None,
            opened: None,
            playing: None,
            edition: None,
            played_edition: None,
            progress_on_listing: progress_on_listing(&json!({"Version":version})),
            pace: Latest::default(),
        }
    }

    #[test]
    fn phone_prepares_a_film_before_back_and_hands_over_the_checked_edition_without_another_read() {
        use lumo_line::{page::Order, player};
        let reads = replies(
            &[
                (200, versions(LISTED, 0, false, LENGTH)),
                (200, versions(CHOSEN, 0, false, LENGTH)),
                (200, json!({"Items":[]})),
            ],
            |address| {
                let mut tv = Jellyfin::new("id".into(), Arc::new(RootCertStore::empty()));
                tv.session = Session::Active(library(address, "12.4.0"));
                let mut reader = tv.reader(true);
                let mut visit = crate::pages::Visit::new(8);
                let item = Item::new(LISTED.into(), Kind::Film, "Harbor".into());
                let (name, _, _) = visit
                    .prepare_phone(&mut reader, Source::Jellyfin, vec![item], 0, false)
                    .unwrap();
                assert!(tv.edition().is_none());
                assert_eq!(reader.edition().unwrap().source, CHOSEN);
                drop(reader);
                visit
                    .request(&mut tv, &Order::Page(player::address(8, &name)), false)
                    .unwrap();
                assert_eq!(tv.edition().unwrap().source, CHOSEN);
            },
        );
        assert_eq!(reads.len(), 3);
    }

    #[test]
    fn just_visiting_a_film_does_not_pin_the_larger_version() {
        let first = versions(LISTED, 0, false, LENGTH);
        let alt = versions(CHOSEN, 0, false, LENGTH);
        let later = versions(LISTED, PLACE, false, LENGTH);
        let parts = (200, json!({"Items":[]}));
        replies(
            &[(200, first), (200, alt), parts.clone(), (200, later), parts],
            |address| {
                let mut active = library(address, "12.4.0");
                assert_eq!(active.title(LISTED, end()).unwrap().picture.width, 1280);
                let refreshed = active.title(LISTED, end()).unwrap();
                assert_eq!(refreshed.picture.width, 640);
                assert_eq!(refreshed.item.position, Duration::from_secs(2700));
            },
        );
    }

    #[test]
    fn a_played_version_can_inherit_only_the_same_unfinished_cut() {
        for (length, seen, saved, expect) in [
            (LENGTH, false, 0, 2700),
            (LENGTH - 1, false, 0, 0),
            (LENGTH, true, 0, 0),
            (LENGTH, false, 240_000_000, 24),
        ] {
            let listed = versions(LISTED, PLACE, false, length);
            let other = versions(CHOSEN, saved, seen, length);
            replies(
                &[(200, listed), (200, other), (200, json!({"Items":[]}))],
                |address| {
                    let mut active = library(address, "12.4.0");
                    active.played_edition = Some(Arc::new(Edition {
                        item: LISTED.into(),
                        source: CHOSEN.into(),
                    }));
                    let title = active.title(LISTED, end()).unwrap();
                    assert_eq!(title.picture.width, 1280);
                    assert_eq!(title.item.position, Duration::from_secs(expect));
                    assert_eq!(title.item.is_seen, seen);
                },
            );
        }
    }

    #[test]
    fn mark_rechecks_the_group_and_changes_just_the_item_with_progress() {
        for (version, place, expected) in [
            ("10.11.6", 0, LISTED),
            ("12.4.0", 0, CHOSEN),
            ("12.4.0", PLACE, LISTED),
        ] {
            let listed = versions(LISTED, place, false, LENGTH);
            let other = versions(CHOSEN, 0, false, LENGTH);
            let paths = replies(
                &[(200, listed), (200, other), (200, json!({}))],
                |address| {
                    let mut active = library(address, version);
                    active.edition = Some(Arc::new(Edition {
                        item: LISTED.into(),
                        source: CHOSEN.into(),
                    }));
                    active.mark(LISTED, true, end()).unwrap();
                },
            );
            assert_eq!(
                paths,
                [
                    format!("GET /Items/{LISTED}"),
                    format!("GET /Items/{CHOSEN}"),
                    format!("POST /UserPlayedItems/{expected}")
                ]
            );
        }
        for (status, expected) in [(503, crate::failure::SERVER), (401, EXPIRED), (404, GONE)] {
            let paths = replies(
                &[
                    (200, versions(LISTED, 0, false, LENGTH)),
                    (status, json!({})),
                ],
                |address| {
                    let mut active = library(address, "12.4.0");
                    active.edition = Some(Arc::new(Edition {
                        item: LISTED.into(),
                        source: CHOSEN.into(),
                    }));
                    assert_eq!(active.mark(LISTED, false, end()), Err(expected));
                },
            );
            assert!(paths.iter().all(|path| path.starts_with("GET ")));
        }
    }
}
