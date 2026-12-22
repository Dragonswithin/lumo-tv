// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the disposable guest address is served. Lumo Remote pins the
//! certificate it observes when it first inspects the device.
use crate::tv::Link;
use rustls::{
    ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::TcpListener,
    sync::Arc,
    time::Duration,
};

pub struct Request {
    pub link: Link,
    pub method: String,
    pub path: String,
    pub auth: Option<String>,
    pub body: Value,
}

/// A reply with its HTTP status. The stock web server also refuses with 403,
/// and some clients look at nothing else. Plain JSON goes out as 200.
pub struct Reply {
    pub status: &'static str,
    pub body: Value,
}

impl From<Value> for Reply {
    fn from(body: Value) -> Self {
        Self {
            status: "200 OK",
            body,
        }
    }
}

fn parse(stream: &mut impl Read, link: Link) -> Option<Request> {
    const HEAD: usize = 4096;
    const BODY: usize = 4096;
    let mut buf = [0; HEAD + BODY];
    let mut used = 0;
    let (method, path, start, length, auth) = loop {
        if used >= HEAD {
            return None;
        }
        let n = stream.read(&mut buf[used..HEAD]).ok()?;
        if n == 0 {
            return None;
        }
        used += n;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut req = httparse::Request::new(&mut headers);
        let httparse::Status::Complete(start) = req.parse(&buf[..used]).ok()? else {
            continue;
        };
        let method = req.method?;
        let path = req.path?;
        if req.version != Some(1)
            || !matches!(method, "GET" | "PUT")
            || !path.starts_with('/')
            || path.len() > 180
        {
            return None;
        }
        let mut len = None;
        let mut auth = None;
        for header in req.headers {
            if header.name.eq_ignore_ascii_case("Transfer-Encoding") {
                return None;
            }
            if header.name.eq_ignore_ascii_case("Content-Length") {
                if len.is_some() || !header.value.iter().all(u8::is_ascii_digit) {
                    return None;
                }
                len = Some(
                    std::str::from_utf8(header.value)
                        .ok()?
                        .parse::<usize>()
                        .ok()?,
                );
            }
            if header.name.eq_ignore_ascii_case("AUTH") {
                if auth.is_some() || header.value.len() > 128 {
                    return None;
                }
                auth = Some(std::str::from_utf8(header.value).ok()?.to_owned());
            }
        }
        break (
            method.to_owned(),
            path.to_owned(),
            start,
            len.unwrap_or(0),
            auth,
        );
    };
    if length > BODY || (method == "GET") != (length == 0) || used > start + length {
        return None;
    }
    stream.read_exact(&mut buf[used..start + length]).ok()?;
    let body = if length == 0 {
        Value::Null
    } else {
        serde_json::from_slice(&buf[start..start + length]).ok()?
    };
    Some(Request {
        link,
        method,
        path,
        auth,
        body,
    })
}

pub fn handle<R: Into<Reply>>(
    socket: impl Read + Write,
    link: Link,
    config: Arc<ServerConfig>,
    reply: &mut impl FnMut(Request) -> R,
) -> io::Result<()> {
    let conn = ServerConnection::new(config).map_err(io::Error::other)?;
    let mut tls = StreamOwned::new(conn, socket);
    let Reply { status, body } = match parse(&mut tls, link) {
        Some(request) => reply(request).into(),
        None => json!({"STATUS":{"RESULT":"INVALID_PARAMETER"}}).into(),
    };
    let body = body.to_string();
    let message = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    );
    tls.write_all(message.as_bytes())?;
    tls.conn.send_close_notify();
    tls.flush()
}

pub fn identity(certificate: &[u8], private: &[u8]) -> crate::Result<Arc<ServerConfig>> {
    let cert = CertificateDer::from(certificate.to_vec());
    let key = PrivatePkcs8KeyDer::from(private.to_vec());
    // ring is available on this 32-bit ARMv7 build. Use its published
    // provider defaults for this isolated client compatibility test.
    #[expect(deprecated, reason = "the ring provider targets this ARMv7 board")]
    let config = Arc::new(
        ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| "TLS protocol configuration failed")?
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())
            .map_err(|_| "TLS setup failed")?,
    );
    Ok(config)
}

pub fn serve(
    config: Arc<ServerConfig>,
    ready: impl FnOnce(),
    mut reply: impl FnMut(Request) -> Value,
) -> crate::Result<()> {
    let server = TcpListener::bind(("10.0.2.15", 7345)).map_err(|_| "remote bind failed")?;
    ready();
    for client in server.incoming() {
        let Ok(socket) = client else {
            return Err("remote listener stopped");
        };
        let timeout = Some(Duration::from_secs(3));
        if socket.set_read_timeout(timeout).is_ok()
            && socket.set_write_timeout(timeout).is_ok()
            && socket.set_nodelay(true).is_ok()
        {
            let _ = handle(socket, Link::Wifi, config.clone(), &mut reply);
        }
    }
    Ok(())
}
