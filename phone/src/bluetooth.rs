// SPDX-License-Identifier: GPL-2.0-or-later
//! One private byte stream from Base. The LE peer is unknown until the
//! ordinary HTTPS handler verifies an existing phone's right to control.
//! A change of transport cannot open pairing, create a token or retry a key.
use crate::api::Interface;
use crate::connection::Connection;
use crate::phones::{Phone, Rights};
use crate::reply::{Delivery, Fields, Refusal, Reply};
use crate::{mcp, pairing};
use lumo_line::transport::Replies;
use rustls::ServerConfig;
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
use std::time::{Duration, Instant};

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
    first: Instant,
}

impl Visit {
    fn deadline(&self) -> Instant {
        let next = self.connection.next();
        if self.owner.is_none() {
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
            || (self.owner.is_none() && now >= self.first)
        {
            return false;
        }
        let owner = &mut self.owner;
        let result = self.connection.go_on(now, &mut |request, pending| {
            let path = request.uri.split('?').next().unwrap_or_default();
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
            owner.get_or_insert_with(|| phone.clone());
            self.recognized.store(true, Ordering::Relaxed);
            api.deliver(request, now, pending)
        });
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
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::tests::Lab, identity::tests::pair, store::tests::Scratch};
    use rustls::{ClientConnection, StreamOwned, pki_types::ServerName};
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
        let pipe = UnixStream::connect(path).unwrap();
        pipe.set_read_timeout(Some(FIRST)).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let client = std::thread::spawn(move || {
            let tls = ClientConnection::new(phone, ServerName::from(Ipv4Addr::LOCALHOST)).unwrap();
            let mut s = BufReader::new(StreamOwned::new(tls, Client(pipe, FromBase::default())));
            for (path, key, status) in [
                ("/state/device/power_mode", "", 403),
                (pairing::START, token.as_str(), 403),
                ("/state/device/power_mode", token.as_str(), 200),
                ("/lumo/player", token.as_str(), 200),
            ] {
                let auth = if key.is_empty() {
                    String::new()
                } else {
                    format!("AUTH: {key}\r\n")
                };
                let request = format!("GET {path} HTTP/1.1\r\nHost: tv\r\n{auth}\r\n");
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
        assert!(lab.interface.phones.remove("phone-1").unwrap());
        remote.follow(Instant::now(), &mut lab.interface);
        assert!(remote.current.is_none());
        client.join().unwrap();
    }
}
