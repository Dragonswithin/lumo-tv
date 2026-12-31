// SPDX-License-Identifier: GPL-2.0-or-later
//! The HTTP client of all servers. The same origin supplies lists, remuxed
//! streams, subtitle text, pictures and seekable files. No cookies or redirects. Only `fetch`, which
//! is for other programs of the TV, follows a redirect, with a new client.
//! Jellyfin and Immich want to know in a field of each request who asks. A
//! music server finds that in the path, so its client has no such field.
mod cipher;
mod endpoint;
mod http;
mod pool;
#[cfg(test)]
mod tests;
use crate::library::PATIENCE;
use cipher::{Speed, provider};
pub(crate) use endpoint::{Origin, neighbor, quote};
use http::{Body, response};
pub(crate) use http::{Denial, Moved};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, pki_types::ServerName};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::io::{self, BufReader, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_JSON: u64 = 2 * 1024 * 1024;
/// A list that a server gives only as a whole. All artists of a large library are one.
const MAX_LIST: u64 = 8 * 1024 * 1024;
/// Where Jellyfin is on a computer of its own.
pub(crate) const JELLYFIN: u16 = 8096;

fn bad() -> Error {
    ErrorKind::InvalidData.into()
}
fn remaining(until: Instant) -> Result<Duration> {
    until
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| ErrorKind::TimedOut.into())
}

// Apply deadlines below TLS. A slow trickle must not extend the
// allowance to fill one screen or complete the handshake indefinitely.
struct Socket {
    net: TcpStream,
    until: Instant,
    /// Only for a film, and only until its line is in the log.
    speed: Option<Speed>,
}
impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.net.set_read_timeout(Some(remaining(self.until)?))?;
        self.net.read(buf)
    }
}
impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.net.set_write_timeout(Some(remaining(self.until)?))?;
        self.net.write(buf)
    }
    fn flush(&mut self) -> Result<()> {
        self.net.flush()
    }
}

enum Channel {
    Home(Socket),
    Tls(Box<StreamOwned<ClientConnection, Socket>>),
}
impl Channel {
    fn socket(&mut self) -> &mut Socket {
        match self {
            Self::Home(s) => s,
            Self::Tls(s) => s.get_mut(),
        }
    }
    fn request(&mut self, head: &[u8], body: &[u8]) -> Result<()> {
        let write: &mut dyn Write = match self {
            Self::Home(s) => s,
            Self::Tls(s) => s,
        };
        write.write_all(head)?;
        write.write_all(body)?;
        write.flush()
    }
    /// What both sides have agreed on.
    fn suite(&self) -> String {
        match self {
            Self::Tls(s) => s
                .conn
                .negotiated_cipher_suite()
                .map_or_else(String::new, |suite| format!("{:?}", suite.suite())),
            Self::Home(_) => "no encryption".into(),
        }
    }
}
impl Read for Channel {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let start = Instant::now();
        let count = match self {
            Self::Home(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }?;
        let speed = &mut self.socket().speed;
        if let Some(rate) = speed
            .as_mut()
            .and_then(|speed| speed.count(count, start.elapsed()))
        {
            *speed = None;
            eprintln!("film data: {}, {rate} Mbit/s", self.suite());
        }
        Ok(count)
    }
}

/// Only a lost HTTP body can request a new server delivery. A damaged
/// container can also return UnexpectedEof, but replaying it cannot help.
#[derive(Debug)]
pub(crate) struct StreamLost;

impl std::fmt::Display for StreamLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Jellyfin stream interrupted")
    }
}
impl std::error::Error for StreamLost {}

/// Each film read gets a fresh deadline. Reading through buffered
/// bytes needs no timeout on the socket.
pub struct Stream(Body<BufReader<Channel>>);
impl Stream {
    fn new(mut body: Body<BufReader<Channel>>) -> Self {
        body.reader.get_mut().socket().speed = Some(Speed::default());
        Self(body)
    }
}
impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.0.reader.get_mut().socket().until = Instant::now() + PATIENCE;
        self.0.read(buf).map_err(|error| match error.kind() {
            ErrorKind::UnexpectedEof
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::NotConnected
            | ErrorKind::BrokenPipe
            | ErrorKind::WouldBlock
            | ErrorKind::TimedOut => Error::new(error.kind(), StreamLost),
            _ => error,
        })
    }
}

#[derive(Clone)]
pub struct Client {
    origin: Origin,
    pool: pool::Pool,
    tls: Option<Arc<ClientConfig>>,
    /// Who asks, for Jellyfin and Immich.
    auth: Option<String>,
}

/// What a request does at its path.
enum Ask<'a> {
    Get,
    Post(&'a Value),
    Delete,
}

fn safe(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

impl Client {
    /// A slow phone search must not occupy the TV's three connections.
    pub(crate) fn isolate(&mut self) {
        self.pool = pool::Pool::default();
    }

    /// Create a session for one owner-selected server. The caller
    /// provides the public trust store and a local application ID.
    pub fn new(address: &str, device: &str, roots: Arc<RootCertStore>) -> Result<Self> {
        if !safe(device) {
            return Err(bad());
        }
        let auth = format!(
            "MediaBrowser Client=\"Lumo Player\", Device=\"Lumo TV\", DeviceId=\"{device}\", Version=\"{}\"",
            env!("CARGO_PKG_VERSION")
        );
        let plain = Self::plain(address, JELLYFIN, roots)?;
        Ok(Self {
            auth: Some(auth),
            ..plain
        })
    }

    /// The same without a word about who asks.
    pub(crate) fn plain(address: &str, port: u16, roots: Arc<RootCertStore>) -> Result<Self> {
        let origin = Origin::read(address, port)?;
        let tls = if origin.tls {
            if roots.is_empty() {
                return Err(ErrorKind::PermissionDenied.into());
            }
            let config = ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .map_err(|_| bad())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Some(Arc::new(config))
        } else {
            None
        };
        Ok(Self {
            origin,
            pool: Default::default(),
            tls,
            auth: None,
        })
    }

    pub fn address(&self) -> String {
        self.origin.address()
    }

    pub fn signed(mut self, token: &str) -> Result<Self> {
        let auth = self.auth.as_mut().ok_or_else(bad)?;
        if !safe(token) || auth.contains("Token=") {
            return Err(bad());
        }
        self.pool = Default::default();
        *auth += &format!(", Token=\"{token}\"");
        Ok(self)
    }

    /// With a key that the server has made.
    pub(crate) fn bearer(self, key: &str) -> Result<Self> {
        if !safe(key) {
            return Err(bad());
        }
        Ok(Self {
            auth: Some(format!("Bearer {key}")),
            pool: Default::default(),
            ..self
        })
    }

    fn request(
        &self,
        path: &str,
        ask: Ask,
        at: Option<u64>,
        until: Instant,
    ) -> Result<Body<BufReader<Channel>>> {
        let target = self.origin.path(path)?;
        let (method, post) = match ask {
            Ask::Get => ("GET", None),
            Ask::Post(value) => ("POST", Some(value)),
            Ask::Delete => ("DELETE", None),
        };
        let mut head = format!(
            "{method} {target} HTTP/1.1\r\nHost: {}\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
            self.origin.authority
        );
        if let Some(auth) = &self.auth {
            head += &format!("Authorization: {auth}\r\n");
        }
        let body = if let Some(value) = post {
            let body = serde_json::to_vec(value).map_err(|_| bad())?;
            head += &format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            );
            body
        } else {
            Vec::new()
        };
        if let Some(at) = at {
            head += &format!("Range: bytes={at}-\r\n");
        }
        head += "\r\n";
        let mut channel = self.connect(until)?;
        channel.request(head.as_bytes(), &body)?;
        response(BufReader::with_capacity(32 * 1024, channel), at)
    }

    fn connect(&self, until: Instant) -> Result<Channel> {
        remaining(until)?;
        let net = self.origin.connect(until)?;
        let socket = Socket {
            net,
            until,
            speed: None,
        };
        Ok(if let Some(config) = &self.tls {
            let name = ServerName::try_from(self.origin.host.clone()).map_err(|_| bad())?;
            let tls = ClientConnection::new(config.clone(), name).map_err(|_| bad())?;
            Channel::Tls(Box::new(StreamOwned::new(tls, socket)))
        } else {
            Channel::Home(socket)
        })
    }

    pub(crate) fn close_idle(&self) {
        self.pool.close();
    }

    fn bytes(&self, path: &str, ask: Ask, most: u64, until: Instant) -> Result<Vec<u8>> {
        if matches!(ask, Ask::Get) {
            return self.pool.get(self, path, most, until);
        }
        self.once(path, ask, most, until)
    }

    /// Subsonic scrobbles change listening history despite using GET.
    pub(crate) fn report<T: DeserializeOwned>(&self, path: &str, until: Instant) -> Result<T> {
        let data = self.once(path, Ask::Get, MAX_LIST, until)?;
        serde_json::from_slice(&data).map_err(|_| bad())
    }

    /// A file for `fetch`, over a connection of its own.
    pub(crate) fn whole(&self, path: &str, most: u64, until: Instant) -> Result<Vec<u8>> {
        self.once(path, Ask::Get, most, until)
    }

    fn once(&self, path: &str, ask: Ask, most: u64, until: Instant) -> Result<Vec<u8>> {
        let response = self.request(path, ask, None, until)?;
        let mut data = Vec::new();
        response.take(most + 1).read_to_end(&mut data)?;
        if data.len() as u64 > most {
            return Err(bad());
        }
        remaining(until)?;
        Ok(data)
    }

    pub fn json(&self, path: &str, post: Option<&Value>, until: Instant) -> Result<Value> {
        let data = self.bytes(path, post.map_or(Ask::Get, Ask::Post), MAX_JSON, until)?;
        if data.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&data).map_err(|_| bad())
    }

    /// Take back what a `POST` to the same path has set. The answer does not matter.
    pub(crate) fn delete(&self, path: &str, until: Instant) -> Result<()> {
        self.bytes(path, Ask::Delete, MAX_JSON, until).map(drop)
    }

    /// Only what `T` has a field for. The rest of a long list takes no memory.
    pub(crate) fn read<T: DeserializeOwned>(&self, path: &str, until: Instant) -> Result<T> {
        let data = self.bytes(path, Ask::Get, MAX_LIST, until)?;
        serde_json::from_slice(&data).map_err(|_| bad())
    }

    /// The same for a question that does not fit into a path.
    pub(crate) fn find<T: DeserializeOwned>(
        &self,
        path: &str,
        wish: &Value,
        until: Instant,
    ) -> Result<T> {
        let data = self.bytes(path, Ask::Post(wish), MAX_LIST, until)?;
        serde_json::from_slice(&data).map_err(|_| bad())
    }

    /// Subtitles inside a film arrive as they are. Bytes in another encoding
    /// become replacement characters, and the other lines stay readable.
    pub fn text(&self, path: &str, until: Instant) -> Result<String> {
        let bytes = self.bytes(path, Ask::Get, MAX_JSON, until)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A small file, no longer than the longest answer.
    pub fn data(&self, path: &str, until: Instant) -> Result<Vec<u8>> {
        self.bytes(path, Ask::Get, MAX_JSON, until)
    }

    /// A photo of many millions of points takes more.
    pub(crate) fn photo(&self, path: &str, until: Instant) -> Result<Vec<u8>> {
        self.bytes(path, Ask::Get, MAX_LIST, until)
    }

    pub fn stream(&self, path: &str, until: Instant) -> Result<Stream> {
        self.request(path, Ask::Get, None, until).map(Stream::new)
    }

    pub fn file(&self, path: &str, until: Instant) -> Result<File> {
        let first = self.request(path, Ask::Get, Some(0), until)?;
        let length = first.total.ok_or_else(bad)?;
        let tag = first.tag.clone();
        Ok(File {
            client: self.clone(),
            path: path.into(),
            length,
            at: 0,
            tag,
            stream: Some(Stream::new(first)),
            reading_index: std::sync::Weak::new(),
        })
    }
}

/// Follow a long response for sequential reads. An actual seek
/// reopens the range, checking that it still belongs to the same file.
pub struct File {
    client: Client,
    path: String,
    length: u64,
    at: u64,
    tag: Option<Vec<u8>>,
    stream: Option<Stream>,
    reading_index: std::sync::Weak<Instant>,
}

impl File {
    /// Several ranges can be necessary just to open one index.
    /// Only this call owns the deadline. The retained file goes
    /// back to ordinary per-read film deadlines on return.
    pub(crate) fn index<T>(
        mut self,
        until: Instant,
        read: impl FnOnce(Self, u64) -> Result<T>,
    ) -> Result<T> {
        let limit = Arc::new(until);
        self.reading_index = Arc::downgrade(&limit);
        let length = self.length;
        let result = read(self, length);
        remaining(*limit)?;
        result
    }
}

impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if self.at >= self.length || buf.is_empty() {
            return Ok(0);
        }
        let until = self
            .reading_index
            .upgrade()
            .map_or_else(|| Instant::now() + PATIENCE, |time| *time);
        let mut retry = true;
        loop {
            remaining(until)?;
            if self.stream.is_none() {
                // Both an explicit seek and a reconnect must match the
                // original range, length and entity tag. Never retry a
                // rejected request or restart a converted stream here.
                let next = self
                    .client
                    .request(&self.path, Ask::Get, Some(self.at), until)?;
                if next.total != Some(self.length) || next.tag != self.tag {
                    return Err(bad());
                }
                self.stream = Some(Stream::new(next));
            }
            let stream = self.stream.as_mut().ok_or_else(bad)?;
            stream.0.reader.get_mut().socket().until = until;
            let error = match stream.0.read(buf) {
                Ok(0) => ErrorKind::UnexpectedEof.into(),
                Ok(count) => {
                    self.at += count as u64;
                    return Ok(count);
                }
                Err(error) => error,
            };
            self.stream = None;
            if !retry
                || !matches!(
                    error.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::BrokenPipe
                        | ErrorKind::NotConnected
                )
            {
                return Err(error);
            }
            // At most one fresh connection without progress. Keep the
            // deadline and count only bytes actually returned to the reader.
            retry = false;
        }
    }
}

impl Seek for File {
    fn seek(&mut self, how: SeekFrom) -> io::Result<u64> {
        let next = match how {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.length.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        }
        .ok_or(ErrorKind::InvalidInput)?;
        if self.at != next {
            self.stream = None;
            self.at = next;
        }
        Ok(next)
    }
}
