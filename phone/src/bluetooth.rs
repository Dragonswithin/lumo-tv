// SPDX-License-Identifier: GPL-2.0-or-later
//! One private byte stream from Base. The LE peer is unknown until the
//! ordinary HTTPS handler verifies an existing phone's right to control.
//! A change of transport cannot open pairing, create a token or retry a key.
//! The one exception is `setup`, which no release has: while a code is on the
//! screen, somebody unknown may prove here that they have read it, and a
//! paired phone hears that the TV is busy.
use crate::api::{Interface, pointer};
use crate::connection::Connection;
use crate::phones::{Phone, Rights};
use crate::reply::{Delivery, Fields, Refusal, Reply};
use crate::{about, http, keys, mcp, pairing};
use lumo_line::transport::Replies;
use rustls::{ServerConfig, ServerConnection};
use serde_json::{Value, json};
use std::fs;
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::{
    fs::{FileTypeExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FIRST: Duration = Duration::from_secs(5);

/// Never forward arbitrary fields from an internal control reply.
pub(super) fn item(lines: &[Value]) -> std::result::Result<Fields, Refusal> {
    let [line] = lines else {
        return Err(Refusal::FAILURE);
    };
    let info = match line.get("bluetooth-remote") {
        Some(Value::Null) => return Err(Refusal::URI_NOT_FOUND),
        Some(Value::Bool(false)) => json!({"ENABLED":false}),
        Some(Value::String(address)) if valid(address) => json!({
            "ENABLED":true,"ADDRESS":address,"ADDRESS_TYPE":"random","PSM":129,"VERSION":1
        }),
        _ => return Err(Refusal::FAILURE),
    };
    Ok(Fields::from_iter([("ITEM".into(), info)]))
}

fn valid(address: &str) -> bool {
    address.len() == 17
        && matches!(address.as_bytes()[0], b'C'..=b'F')
        && !matches!(address, "C0:00:00:00:00:00" | "FF:FF:FF:FF:FF:FF")
        && address.bytes().enumerate().all(|(i, b)| {
            if i % 3 == 2 {
                b == b':'
            } else {
                matches!(b, b'0'..=b'9' | b'A'..=b'F')
            }
        })
}

pub(super) struct Door {
    listener: UnixListener,
    owner: u32,
}

impl Door {
    pub fn bind(folder: &Path) -> Result<Self> {
        // The directory has already been made private by the menu listener.
        use std::os::unix::fs::MetadataExt;
        let parent = fs::symlink_metadata(folder)?;
        if !parent.is_dir() || parent.mode() & 0o077 != 0 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let path = folder.join("bluetooth");
        if let Ok(info) = fs::symlink_metadata(&path) {
            if !info.file_type().is_socket() || info.uid() != parent.uid() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            owner: parent.uid(),
        })
    }

    pub fn serve(self, config: Arc<ServerConfig>) -> Remote {
        Remote {
            door: self,
            config,
            current: None,
        }
    }
}

pub(super) struct Remote {
    door: Door,
    config: Arc<ServerConfig>,
    current: Option<Visit>,
}

// Base strips the private framing before forwarding any TLS bytes.
struct Pipe {
    socket: UnixStream,
    replies: Replies,
    recognized: Arc<AtomicBool>,
}

impl AsFd for Pipe {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.socket.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, data: &[u8]) -> Result<usize> {
        self.replies.send(
            &mut self.socket,
            data,
            self.recognized.load(Ordering::Relaxed),
        )
    }

    fn flush(&mut self) -> Result<()> {
        self.socket.flush()
    }
}

struct Visit {
    connection: Connection<Pipe>,
    recognized: Arc<AtomicBool>,
    // Saved identity contains the same digest as the pairing list. Never
    // retain the HTTP authorization field between requests.
    owner: Option<Phone>,
    #[cfg(feature = "bluetooth-setup")]
    setup: crate::setup::Visit,
    first: Instant,
    counts: Counts,
}

// One identity read, thirty status reads, one key and room for a
// status read if the client did not receive the key reply.
const TIMINGS: usize = 1 + 30 + 1 + 1;

// Count each complete HTTP request once, even when the answer needs a
// later confirmation from Base. No request or reply data is retained.
#[derive(Default)]
pub(crate) struct Counts {
    requests: u32,
    replies: u32,
    pairing: u32,
    invalid: u32,
    unsupported: u32,
    other: u32,
    longest: Duration,
    started: Option<Instant>,
    queued: bool,
    // Start on the client's time scale, duration on the monotonic clock.
    timing: Vec<(u128, Option<u128>)>,
}

impl Counts {
    pub fn start(&mut self) {
        self.requests = self.requests.saturating_add(1);
        self.started = Some(Instant::now());
        if self.timing.len() < TIMINGS {
            let utc = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            self.timing.push((utc.as_millis(), None));
        }
    }

    pub fn answer(&mut self, reply: &Reply, last: bool) -> Vec<u8> {
        let status = reply.body["STATUS"]["RESULT"].as_str().unwrap_or_default();
        let refused = match status {
            "SUCCESS" => None,
            "REQUIRES_PAIRING" => Some(&mut self.pairing),
            "URI_NOT_FOUND" | "NOT_SUPPORTED" | "READ_ONLY_ERROR" => Some(&mut self.unsupported),
            "INVALID_PARAMETER" | "VALUE_OUT_OF_RANGE" | "TYPE_ERROR" | "HASHVAL_ERROR" => {
                Some(&mut self.invalid)
            }
            _ => Some(&mut self.other),
        };
        if let Some(n) = refused {
            *n = n.saturating_add(1);
        }
        // Bluetooth clients expect length-delimited JSON on these paths.
        // The direct stream has no HTTP cache.
        let compact = reply.code == 200
            && status == "SUCCESS"
            && matches!(
                reply.body["URI"].as_str(),
                Some(about::POWER | keys::PATH | pointer::PATH)
            );
        let bytes = http::response(reply.code, &reply.body, last, compact);
        if let Some(start) = self.started.take() {
            let took = start.elapsed();
            self.longest = self.longest.max(took);
            if let Some((_, duration)) = self.timing.get_mut(self.requests as usize - 1) {
                *duration = Some(took.as_micros());
            }
        }
        self.queued = true;
        bytes
    }

    // Handing the complete TLS answer to Base is the last point we can
    // observe. A stalled or closed pipe must not count as a reply.
    pub fn flushed(&mut self, delivered: bool) {
        if std::mem::take(&mut self.queued) && delivered {
            self.replies = self.replies.saturating_add(1);
        }
    }

    // Base keeps at most 200 bytes per line. Batch the complete visit at
    // exit, with up to 33 start/duration pairs in request order. A dash
    // denotes an unfinished request. Number the first request on each line.
    fn summary(&self) -> String {
        let mut text = format!(
            "Bluetooth phone requests {} replies {} refused pairing {} invalid {} unsupported {} other {} unsent {} longest_us {}",
            self.requests,
            self.replies,
            self.pairing,
            self.invalid,
            self.unsupported,
            self.other,
            self.requests - self.replies,
            self.longest.as_micros()
        );
        let mut width = 0;
        for (i, (utc, duration)) in self.timing.iter().enumerate() {
            let pair = match duration {
                Some(us) => format!(" {utc}/{us}"),
                None => format!(" {utc}/-"),
            };
            if width == 0 || width + pair.len() > 200 {
                let label = format!("Bluetooth phone UTC_ms/us from {}", i + 1);
                text.push('\n');
                text.push_str(&label);
                width = label.len();
            }
            text.push_str(&pair);
            width += pair.len();
        }
        text.push('\n');
        text
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        let _ = std::io::stderr().write_all(self.counts.summary().as_bytes());
    }
}

impl Visit {
    /// Whether nobody knows yet who this is.
    fn is_stranger(&self) -> bool {
        #[cfg(feature = "bluetooth-setup")]
        if self.setup.proved {
            return false;
        }
        self.owner.is_none()
    }

    fn deadline(&self) -> Instant {
        let next = self.connection.next();
        if self.is_stranger() {
            next.min(self.first)
        } else {
            next
        }
    }

    fn live(&self, api: &Interface) -> bool {
        self.owner
            .as_ref()
            .is_none_or(|owner| api.phones.list().contains(owner))
    }

    fn advance(&mut self, now: Instant, api: &mut Interface) -> bool {
        if !self.live(api)
            || self.connection.deadline() <= now
            || (self.is_stranger() && now >= self.first)
        {
            return false;
        }
        // Its question or its key is gone, and it has not asked for that.
        #[cfg(feature = "bluetooth-setup")]
        if self.setup.proved && self.owner.is_none() && !api.setup.holds(&self.setup) {
            return false;
        }
        let owner = &mut self.owner;
        #[cfg(feature = "bluetooth-setup")]
        let setup = &mut self.setup;
        let mut answer = |request: &http::Request, pending, tls: &ServerConnection| {
            let path = request.uri.split('?').next().unwrap_or_default();
            #[cfg(feature = "bluetooth-setup")]
            if path == crate::setup::PATH {
                let channel = crate::setup::proof::channel(tls);
                let done = api.set_up(request, now, setup, channel);
                if done.paired.is_some() {
                    *owner = done.paired;
                    self.recognized.store(true, Ordering::Relaxed);
                }
                return if done.last {
                    Delivery::Last(done.reply)
                } else {
                    Delivery::Now(done.reply)
                };
            }
            #[cfg(not(feature = "bluetooth-setup"))]
            let _ = tls;
            let phone = request.key.as_deref().and_then(|key| api.phones.find(key));
            let blocked = matches!(
                path,
                mcp::PATH | pairing::START | pairing::PAIR | pairing::CANCEL
            );
            let Some(phone) = phone.filter(|p| {
                !blocked
                    && p.rights == Rights::Control
                    && owner.as_ref().is_none_or(|prior| prior == *p)
            }) else {
                return Delivery::Now(Reply::bare(403, Refusal::REQUIRES_PAIRING));
            };
            // It keeps its key, and nothing here counts against the code.
            #[cfg(feature = "bluetooth-setup")]
            if api.setup.is_open() {
                return Delivery::Last(Reply::bare(200, Refusal::BUSY));
            }
            owner.get_or_insert_with(|| phone.clone());
            self.recognized.store(true, Ordering::Relaxed);
            api.deliver_over(request, now, pending, true)
        };
        let result = self
            .connection
            .go_on(now, Some(&mut self.counts), &mut answer);
        result.is_ok() && self.live(api)
    }
}

impl Remote {
    pub fn files(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        std::iter::once((self.door.listener.as_fd(), false))
            .chain(self.current.iter().map(|v| v.connection.file()))
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.current.as_ref().map(Visit::deadline)
    }

    pub fn follow(&mut self, now: Instant, api: &mut Interface) {
        if self.current.as_mut().is_some_and(|v| !v.advance(now, api)) {
            #[cfg(feature = "bluetooth-setup")]
            if let Some(visit) = &self.current {
                api.leave_setup(&visit.setup);
            }
            self.current = None;
        }
        if let Ok((pipe, _)) = self.door.listener.accept()
            && self.current.is_none()
            && lumo_line::server::user_of(&pipe).ok() == Some(self.door.owner)
            && pipe.set_nonblocking(true).is_ok()
        {
            let recognized = Arc::new(AtomicBool::new(false));
            let pipe = Pipe {
                socket: pipe,
                replies: Replies::default(),
                recognized: recognized.clone(),
            };
            if let Ok(connection) = Connection::with_stream(pipe, self.config.clone(), now) {
                self.current = Some(Visit {
                    connection,
                    recognized,
                    first: now + FIRST,
                    owner: None,
                    #[cfg(feature = "bluetooth-setup")]
                    setup: api.setup.visit(),
                    counts: Counts::default(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::tests::Lab, identity::tests::pair, store::tests::Scratch};
    use rustls::{ClientConnection, Connection as Tls, StreamOwned, pki_types::ServerName};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::Ipv4Addr;
    use std::os::unix::fs::DirBuilderExt;

    #[derive(Default)]
    struct FromBase {
        reader: Replies,
        bytes: std::collections::VecDeque<u8>,
        recognized: bool,
    }

    struct Client(UnixStream, FromBase);
    impl Write for Client {
        fn write(&mut self, b: &[u8]) -> Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> Result<()> {
            self.0.flush()
        }
    }
    impl Read for Client {
        fn read(&mut self, b: &mut [u8]) -> Result<usize> {
            while self.1.bytes.is_empty() {
                let mut bytes = [0; lumo_line::transport::LIMIT];
                if let Some((n, known)) = self.1.reader.take(&mut self.0, &mut bytes)? {
                    self.1.recognized = known;
                    self.1.bytes.extend(&bytes[..n]);
                }
            }
            self.1.bytes.read(b)
        }
    }

    /// Drain handshake records, including session tickets, before measuring.
    fn exchange(from: &mut Tls, to: &mut Tls) {
        while from.wants_write() {
            let mut bytes = Vec::new();
            from.write_tls(&mut bytes).unwrap();
            let mut input = bytes.as_slice();
            while !input.is_empty() {
                assert!(to.read_tls(&mut input).unwrap() > 0);
                to.process_new_packets().unwrap();
            }
        }
    }

    #[test]
    fn power_and_key_save_radio_packets_and_use_one_tls_record() {
        let (config, client) = pair();
        let mut tv = Tls::Server(ServerConnection::new(config).unwrap());
        let mut phone = Tls::Client(
            ClientConnection::new(client, ServerName::from(Ipv4Addr::LOCALHOST)).unwrap(),
        );
        while phone.wants_write() || tv.wants_write() {
            exchange(&mut phone, &mut tv);
            exchange(&mut tv, &mut phone);
        }
        assert!(!tv.is_handshaking());
        let mut lab = Lab::new("bt-length");
        let press = r#"{"KEYLIST":[{"CODESET":3,"CODE":8,"ACTION":"KEYPRESS"}]}"#;
        let power = lab.ask("GET", about::POWER, "");
        let key = lab.ask("PUT", keys::PATH, press);
        let menu = r#"{"KEYLIST":[{"CODESET":4,"CODE":8,"ACTION":"KEYPRESS"}]}"#;
        lab.ask("PUT", keys::PATH, menu);
        let motion = r#"{"VERSION":1,"VISIT":1,"SEQ":1,"EVENTS":[{"T":"M","DX":1,"DY":0}]}"#;
        let mut counts = Counts::default();
        for (reply, expected) in [
            (power, [(261, 283, 12), (204, 226, 9)]),
            (key, [(166, 188, 8), (109, 131, 6)]),
            (
                lab.ask("GET", pointer::PATH, ""),
                [(205, 227, 9), (148, 170, 7)],
            ),
            (
                lab.ask("PUT", pointer::PATH, motion),
                [(166, 188, 8), (109, 131, 6)],
            ),
        ] {
            assert_eq!(reply.body["STATUS"]["RESULT"], "SUCCESS");
            let original = http::answer(reply.code, &reply.body, false);
            counts.start();
            let compact = counts.answer(&reply, false);
            assert_eq!(
                std::str::from_utf8(&original)
                    .unwrap()
                    .replace("Cache-Control: no-store\r\n", "")
                    .replace("Content-Type: application/json\r\n", "")
                    .as_bytes(),
                compact
            );
            for (answer, size) in [original, compact].into_iter().zip(expected) {
                tv.writer().write_all(&answer).unwrap();
                let mut record = Vec::new();
                while tv.wants_write() {
                    tv.write_tls(&mut record).unwrap();
                }
                let n = u16::from_be_bytes([record[3], record[4]]) as usize;
                assert_eq!(record.len(), n + 5);
                // At the worker's 245-byte limit, each SDU also needs
                // four bytes of L2CAP header and two for its length.
                let chunks: usize = record.chunks(245).map(|s| (s.len() + 6).div_ceil(27)).sum();
                println!(
                    "HTTP {} TLS {} packets_at_27 {chunks}",
                    answer.len(),
                    record.len()
                );
                assert_eq!((answer.len(), record.len(), chunks), size);
            }
            counts.flushed(true);
        }
        assert_eq!((counts.requests, counts.replies), (4, 4));
    }

    #[test]
    fn refusals_and_lost_answers_are_counted_without_changing_their_headers() {
        let mut counts = Counts::default();
        for (why, delivered) in [
            (Refusal::INVALID_PARAMETER, true),
            (Refusal::URI_NOT_FOUND, true),
            (Refusal::BUSY, false),
        ] {
            counts.start();
            // A confirmation wait may finish an earlier TLS flush.
            counts.flushed(true);
            let refusal = Reply::new(keys::PATH, Err(why), Fields::new());
            assert_eq!(
                counts.answer(&refusal, true),
                http::answer(200, &refusal.body, true)
            );
            counts.flushed(delivered);
            counts.flushed(true);
        }
        assert_eq!((counts.requests, counts.replies), (3, 2));
        assert_eq!(
            (counts.invalid, counts.unsupported, counts.other),
            (1, 1, 1)
        );
    }

    #[test]
    fn visit_times_are_bounded_and_never_contain_request_data() {
        let mut counts = Counts::default();
        let reply = Reply::new("/private", Ok(()), Fields::new());
        for _ in 0..40 {
            counts.start();
            counts.answer(&reply, false);
            counts.flushed(true);
        }
        counts.start();
        let summary = counts.summary();
        assert!(summary.starts_with("Bluetooth phone requests 41 replies 40"));
        assert!(summary.contains("unsent 1"));
        assert!(!summary.contains("private"));
        assert!(summary.lines().all(|line| line.len() <= 200));
        assert_eq!(counts.timing.len(), 33);
        let times = summary
            .lines()
            .skip(1)
            .flat_map(|line| line.split_whitespace().skip(5));
        assert!(
            times.eq(counts
                .timing
                .iter()
                .map(|(utc, us)| format!("{utc}/{}", us.unwrap())))
        );
    }

    #[test]
    fn only_an_existing_controller_can_read_the_endpoint() {
        let mut lab = Lab::new("bt-api");
        let path = "/lumo/bluetooth";
        let assistant = lab
            .interface
            .phones
            .add_assistant("local", "Reader")
            .unwrap();
        for key in [None, Some(assistant.as_str())] {
            assert_eq!(lab.ask_with(key, "GET", path, "").code, 403);
        }
        assert!(lab.base.borrow().orders.is_empty());
        assert_eq!(lab.get(path)["STATUS"]["RESULT"], "URI_NOT_FOUND");
        lab.base
            .borrow_mut()
            .tv
            .found(vec![&lumo_base::settings::general::BLUETOOTH]);
        assert_eq!(lab.get(path)["ITEM"], json!({"ENABLED":false}));
        assert_ne!(
            lab.ask("PUT", path, "{}").body["STATUS"]["RESULT"],
            "SUCCESS"
        );
        let sample = json!({"bluetooth-remote":"C2:00:00:00:00:01","other":"ignored"});
        assert_eq!(
            item(&[sample]).unwrap()["ITEM"],
            json!({
                "ENABLED":true,"VERSION":1,"ADDRESS":"C2:00:00:00:00:01","ADDRESS_TYPE":"random","PSM":129
            })
        );
        for bad in [
            "",
            "C2:01",
            "ff:ff:ff:ff:ff:ff",
            "AA:BB:CC:DD:EE:FF",
            "C0:00:00:00:00:00",
        ] {
            assert!(item(&[json!({"bluetooth-remote":bad})]).is_err());
        }
    }

    #[test]
    fn private_stream_uses_the_same_tls_and_token_and_revocation_ends_it() {
        let scratch = Scratch::new("bt-pipe");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(scratch.path())
            .unwrap();
        let (config, phone) = pair();
        let mut remote = Door::bind(scratch.path()).unwrap().serve(config);
        let mut lab = Lab::new("bt-phone");
        let path = scratch.path().join("bluetooth");
        let silent = UnixStream::connect(&path).unwrap();
        let start = Instant::now();
        remote.follow(start, &mut lab.interface);
        assert_eq!(remote.deadline(), Some(start + FIRST));
        remote.follow(start + FIRST, &mut lab.interface);
        assert!(remote.current.is_none());
        drop(silent);

        let token = lab.key().to_owned();
        let assistant = lab
            .interface
            .phones
            .add_assistant("local", "Reader")
            .unwrap();
        let pipe = UnixStream::connect(path).unwrap();
        pipe.set_read_timeout(Some(FIRST)).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let client = std::thread::spawn(move || {
            let tls = ClientConnection::new(phone, ServerName::from(Ipv4Addr::LOCALHOST)).unwrap();
            let mut s = BufReader::new(StreamOwned::new(tls, Client(pipe, FromBase::default())));
            let menu = r#"{"KEYLIST":[{"CODESET":4,"CODE":8,"ACTION":"KEYPRESS"}]}"#;
            let heartbeat = r#"{"VERSION":1,"VISIT":1,"SEQ":1,"EVENTS":[]}"#;
            for (path, key, body, status) in [
                ("/state/device/power_mode", "", "", 403),
                (pairing::START, token.as_str(), "", 403),
                ("/lumo/pointer", "", "", 403),
                ("/lumo/pointer", assistant.as_str(), heartbeat, 403),
                ("/state/device/power_mode", token.as_str(), "", 200),
                ("/lumo/player", token.as_str(), "", 200),
                (keys::PATH, token.as_str(), menu, 200),
                ("/lumo/pointer", token.as_str(), "", 200),
                ("/lumo/pointer", token.as_str(), heartbeat, 200),
            ] {
                let auth = if key.is_empty() {
                    String::new()
                } else {
                    format!("AUTH: {key}\r\n")
                };
                let method = if body.is_empty() { "GET" } else { "PUT" };
                let request = format!(
                    "{method} {path} HTTP/1.1\r\nHost: tv\r\n{auth}Content-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                for part in request.as_bytes().chunks(9) {
                    s.get_mut().write_all(part).unwrap();
                }
                let mut line = String::new();
                s.read_line(&mut line).unwrap();
                assert!(line.starts_with(&format!("HTTP/1.1 {status} ")));
                let mut length = None;
                loop {
                    line.clear();
                    assert!(s.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.strip_prefix("Content-Length: ") {
                        length = Some(n.trim().parse::<usize>().unwrap());
                    }
                }
                let mut body = vec![0; length.unwrap()];
                s.read_exact(&mut body).unwrap();
                assert_eq!(s.get_ref().sock.1.recognized, status == 200);
                if status == 200 {
                    assert_eq!(
                        serde_json::from_slice::<Value>(&body).unwrap()["STATUS"]["RESULT"],
                        "SUCCESS"
                    );
                }
            }
            tx.send(()).unwrap();
            assert!(!matches!(s.read(&mut [0]),Ok(n) if n>0));
        });
        while rx.try_recv().is_err() {
            if client.is_finished() {
                client.join().unwrap();
                panic!("early exit")
            }
            assert!(start.elapsed() < FIRST);
            crate::system::wait(
                &remote.files().collect::<Vec<_>>(),
                Duration::from_millis(10),
            )
            .unwrap();
            remote.follow(Instant::now(), &mut lab.interface);
        }
        assert!(remote.current.as_ref().unwrap().owner.is_some());
        let counts = &remote.current.as_ref().unwrap().counts;
        assert_eq!((counts.requests, counts.replies, counts.pairing), (9, 9, 4));
        assert!(lab.interface.phones.remove("phone-1").unwrap());
        remote.follow(Instant::now(), &mut lab.interface);
        assert!(remote.current.is_none());
        client.join().unwrap();
    }
}
