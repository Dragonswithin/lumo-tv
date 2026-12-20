// SPDX-License-Identifier: GPL-2.0-or-later
//! Bounded requests to the fixed, private lab server.
use super::{AUTH, BAD_REPLY, CANCELLED, OFFLINE, UNSUPPORTED};
use crate::{Event, Result};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::TcpStream,
    ops::Range,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::SyncSender,
    },
    time::{Duration, Instant},
};

pub(super) struct Request<'a> {
    pub(super) id: u32,
    pub(super) current: Option<&'a AtomicU32>,
    pub(super) events: &'a SyncSender<Event>,
}

impl Request<'_> {
    pub(super) fn active(&self) -> bool {
        self.current
            .is_none_or(|rev| rev.load(Ordering::Relaxed) == self.id)
    }

    pub(super) fn json(&self, token: &str, path: &str, request: Option<Value>) -> Result<Value> {
        let body = self.http(token, path, request, 128 * 1024)?;
        serde_json::from_slice(&body).map_err(|_| BAD_REPLY)
    }

    // The fixed local service accepts HTTP/1.0 with close-delimited JSON.
    // Bound both the buffer and the time on each request. No redirects.
    pub(super) fn http(
        &self,
        token: &str,
        path: &str,
        request: Option<Value>,
        max: usize,
    ) -> Result<Vec<u8>> {
        self.transfer(token, path, request, max, None)
    }

    pub(super) fn range(
        &self,
        token: &str,
        path: &str,
        bytes: u64,
        span: Range<u64>,
    ) -> Result<Vec<u8>> {
        if span.is_empty() || span.end > bytes || span.end - span.start > 1024 * 1024 {
            return Err(UNSUPPORTED);
        }
        self.transfer(
            token,
            path,
            None,
            (span.end - span.start) as usize,
            Some((span, bytes)),
        )
    }

    fn transfer(
        &self,
        token: &str,
        path: &str,
        request: Option<Value>,
        max: usize,
        portion: Option<(Range<u64>, u64)>,
    ) -> Result<Vec<u8>> {
        if !self.active() {
            return Err(CANCELLED);
        }
        let timeout = Duration::from_secs(4);
        let mut socket = TcpStream::connect_timeout(&([10, 0, 2, 100], 8096).into(), timeout)
            .map_err(|_| OFFLINE)?;
        // A first HLS segment can wait on the server's video encoder.
        // Keep checking for Home or input changes while it starts.
        let segment = path.starts_with("/videos/") && path.contains("/hls1/");
        socket
            .set_read_timeout(Some(if segment {
                Duration::from_millis(350)
            } else {
                timeout
            }))
            .map_err(|_| OFFLINE)?;
        socket
            .set_write_timeout(Some(timeout))
            .map_err(|_| OFFLINE)?;
        let method = if request.is_some() { "POST" } else { "GET" };
        let body = request.map_or_else(String::new, |v| v.to_string());
        let auth = if token.is_empty() {
            AUTH.to_owned()
        } else {
            format!("{AUTH}, Token=\"{token}\"")
        };
        let extra = portion.as_ref().map_or_else(String::new, |(span, _)| {
            format!("Range: bytes={}-{}\r\n", span.start, span.end - 1)
        });
        let head = format!(
            "{method} {path} HTTP/1.0\r\nHost: 10.0.2.100:8096\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(head.as_bytes()).map_err(|_| OFFLINE)?;
        let end = Instant::now() + Duration::from_secs(20);
        let mut result = Vec::with_capacity(if portion.is_some() {
            max + 8192
        } else {
            max.min(8192)
        });
        let mut piece = [0u8; 16384];
        loop {
            if !self.active() {
                return Err(CANCELLED);
            }
            if Instant::now() > end {
                return Err(OFFLINE);
            }
            let n = match socket.read(&mut piece) {
                Ok(n) => n,
                Err(e)
                    if segment
                        && matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                {
                    continue;
                }
                Err(_) => return Err(OFFLINE),
            };
            if n == 0 {
                break;
            }
            if result.len() + n > max + 8192 {
                return Err(BAD_REPLY);
            }
            result.extend_from_slice(&piece[..n]);
        }
        response(result, max, portion)
    }
}

fn response(mut data: Vec<u8>, max: usize, portion: Option<(Range<u64>, u64)>) -> Result<Vec<u8>> {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut response = httparse::Response::new(&mut headers);
    let httparse::Status::Complete(head) = response.parse(&data).map_err(|_| BAD_REPLY)? else {
        return Err(BAD_REPLY);
    };
    let size = data.len() - head;
    if let Some((span, total)) = portion {
        let expected = format!("bytes {}-{}/{total}", span.start, span.end - 1);
        let mut ranges = response
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("Content-Range"));
        if response.code != Some(206)
            || size as u64 != span.end - span.start
            || ranges.next().map(|h| h.value) != Some(expected.as_bytes())
            || ranges.next().is_some()
        {
            return Err(BAD_REPLY);
        }
    } else if !matches!(response.code, Some(200 | 204)) {
        return Err(BAD_REPLY);
    }
    if head > 8192 || size > max {
        return Err(BAD_REPLY);
    }
    for field in response.headers {
        if field.name.eq_ignore_ascii_case("Transfer-Encoding")
            || (field.name.eq_ignore_ascii_case("Content-Length")
                && field.value != size.to_string().as_bytes())
        {
            return Err(BAD_REPLY);
        }
    }
    data.drain(..head);
    Ok(data)
}

#[test]
fn require_complete_bounded_responses() {
    let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc";
    assert_eq!(response(raw.to_vec(), 3, None).unwrap(), b"abc");
    assert!(response(raw.to_vec(), 2, None).is_err());
    assert!(response(raw[..raw.len() - 1].to_vec(), 3, None).is_err());
    assert!(response(b"HTTP/1.1 302 Found\r\n\r\n".to_vec(), 12, None).is_err());
    assert!(
        response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
            12,
            None
        )
        .is_err()
    );
    let partial = b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/9\r\n\r\ndef";
    assert_eq!(
        response(partial.to_vec(), 3, Some((3..6, 9))).unwrap(),
        b"def"
    );
    assert!(response(partial.to_vec(), 3, Some((4..7, 9))).is_err());
    assert!(response(partial.to_vec(), 3, Some((3..6, 10))).is_err());
    assert!(response(raw.to_vec(), 3, Some((0..3, 3))).is_err());
    let large = b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4294967295-4294967297/5130000000\r\n\r\nxyz";
    assert_eq!(
        response(
            large.to_vec(),
            3,
            Some((4_294_967_295..4_294_967_298, 5_130_000_000))
        )
        .unwrap(),
        b"xyz"
    );
    assert!(
        response(
            partial.to_vec(),
            3,
            Some((4_294_967_299..4_294_967_302, 4_294_967_305))
        )
        .is_err()
    );
}
