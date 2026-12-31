// SPDX-License-Identifier: GPL-2.0-or-later
//! One HTTP/1 response. Only a fully framed reply can release its socket for reuse.
//! `streaming/programs/src/certificate.rs` reads its one answer with this file too.
use super::bad;
use std::io::{BufRead, ErrorKind, Read, Result};

const HEAD: usize = 16 * 1024;

/// An HTTP refusal. A local I/O permission failure carries no status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Denial {
    /// The server does not take the question itself.
    Rejected,
    Unauthorized,
    Forbidden,
    Server,
}

impl Denial {
    pub fn of(error: &std::io::Error) -> Option<Self> {
        error.get_ref()?.downcast_ref().copied()
    }
}

impl std::fmt::Display for Denial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Rejected => "HTTP 400",
            Self::Unauthorized => "HTTP 401",
            Self::Forbidden => "HTTP 403",
            Self::Server => "HTTP 5xx",
        })
    }
}
impl std::error::Error for Denial {}

/// The answer names another address. Only `fetch` goes there. For every other client it is a
/// bad answer, because a library has one server.
#[derive(Debug)]
pub(crate) struct Moved(String);

impl Moved {
    pub fn of(error: &std::io::Error) -> Option<String> {
        let moved: &Self = error.get_ref()?.downcast_ref()?;
        Some(moved.0.clone())
    }
}

impl std::fmt::Display for Moved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the server names another address")
    }
}
impl std::error::Error for Moved {}

enum Size {
    Left(u64),
    Chunks { left: u64, separator: bool },
    Close,
}

pub(super) struct Body<R> {
    pub reader: R,
    size: Size,
    pub total: Option<u64>,
    pub tag: Option<Vec<u8>>,
    pub persistent: bool,
}

fn line(r: &mut impl BufRead, bytes: &mut Vec<u8>, max: usize) -> Result<()> {
    let limit = max.saturating_sub(bytes.len());
    let start = bytes.len();
    let count = r.take(limit as u64).read_until(b'\n', bytes)?;
    // A connection can end between two chunks, even in the middle of
    // the next size. An overlong or malformed complete line stays invalid.
    if count < limit && !bytes[start..].ends_with(b"\n") {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    if count < 2 || !bytes[start..].ends_with(b"\r\n") {
        return Err(bad());
    }
    Ok(())
}

fn number(s: &str) -> Result<u64> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    s.parse().map_err(|_| bad())
}

fn range(s: &str, at: u64) -> Result<(u64, u64)> {
    let (part, total) = s
        .strip_prefix("bytes ")
        .and_then(|v| v.split_once('/'))
        .ok_or_else(bad)?;
    let (start, end) = part.split_once('-').ok_or_else(bad)?;
    let total = number(total)?;
    // We only ask for an open-ended range. Disallow partial answers
    // so an omitted tail never looks like the end of the film.
    if number(start)? != at || number(end)?.checked_add(1) != Some(total) || at >= total {
        return Err(bad());
    }
    Ok((total - at, total))
}

pub(super) fn response<R: BufRead>(mut reader: R, at: Option<u64>) -> Result<Body<R>> {
    let mut head = vec![];
    for _ in 0..66 {
        let start = head.len();
        line(&mut reader, &mut head, HEAD)?;
        if head.len() == start + 2 {
            break;
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Response::new(&mut headers);
    if !parsed.parse(&head).map_err(|_| bad())?.is_complete() {
        return Err(bad());
    }
    let status = parsed.code.ok_or_else(bad)?;
    match (status, at) {
        (200 | 201 | 204, None) | (206, Some(_)) => {}
        (400, _) => {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                Denial::Rejected,
            ));
        }
        (401 | 403, _) => {
            let reason = if status == 401 {
                Denial::Unauthorized
            } else {
                Denial::Forbidden
            };
            return Err(std::io::Error::new(ErrorKind::PermissionDenied, reason));
        }
        (404, _) => return Err(ErrorKind::NotFound.into()),
        // Preserve the existing retry class. The UI also needs to
        // distinguish a server reply from a dropped connection.
        (500..=599, _) => {
            return Err(std::io::Error::new(
                ErrorKind::ConnectionAborted,
                Denial::Server,
            ));
        }
        (301 | 302 | 303 | 307 | 308, None) => {
            let mut fields = parsed.headers.iter();
            let field = fields.find(|h| h.name.eq_ignore_ascii_case("Location"));
            let address = field.and_then(|h| std::str::from_utf8(h.value).ok());
            let moved = Moved(address.ok_or_else(bad)?.into());
            return Err(std::io::Error::new(ErrorKind::InvalidData, moved));
        }
        _ => return Err(bad()),
    }
    let header = |name: &str| {
        let mut found = parsed
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case(name));
        let value = found
            .next()
            .map(|h| std::str::from_utf8(h.value).map_err(|_| bad()))
            .transpose()?;
        if found.next().is_some() {
            return Err(bad());
        }
        Ok(value)
    };
    let length = header("Content-Length")?.map(number).transpose()?;
    let chunks = header("Transfer-Encoding")?;
    let tag = header("ETag")?.map(|s| s.as_bytes().to_vec());
    if header("Content-Encoding")?.is_some_and(|s| !s.eq_ignore_ascii_case("identity"))
        || chunks.is_some_and(|s| !s.eq_ignore_ascii_case("chunked") || length.is_some())
        || (status == 204 && (chunks.is_some() || length.unwrap_or(0) != 0))
    {
        return Err(bad());
    }
    let total = match (at, header("Content-Range")?) {
        (Some(at), Some(s)) => {
            let (count, total) = range(s, at)?;
            if length != Some(count) {
                return Err(bad());
            }
            Some(total)
        }
        (None, None) => None,
        _ => return Err(bad()),
    };
    let size = match (status, length, chunks) {
        (204, _, _) => Size::Left(0),
        (_, Some(n), _) => Size::Left(n),
        (_, _, Some(_)) => Size::Chunks {
            left: 0,
            separator: false,
        },
        _ => Size::Close,
    };
    // Only a framed HTTP/1.1 reply may share its socket with another GET.
    let persistent = parsed.version == Some(1)
        && status == 200
        && !matches!(size, Size::Close)
        && parsed
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("Connection"))
            .all(|h| h.value.eq_ignore_ascii_case(b"keep-alive"));
    Ok(Body {
        reader,
        persistent,
        size,
        total,
        tag,
    })
}

impl<R: BufRead> Body<R> {
    fn chunk(&mut self, separator: bool) -> Result<u64> {
        if separator {
            let mut end = [0; 2];
            self.reader.read_exact(&mut end)?;
            if end != *b"\r\n" {
                return Err(bad());
            }
        }
        let mut head = Vec::new();
        line(&mut self.reader, &mut head, 1024)?;
        let chunk = head[..head.len() - 2]
            .split(|b| *b == b';')
            .next()
            .ok_or_else(bad)?;
        if chunk.len() > 16 || !chunk.iter().all(u8::is_ascii_hexdigit) {
            return Err(bad());
        }
        let n = u64::from_str_radix(std::str::from_utf8(chunk).map_err(|_| bad())?, 16)
            .map_err(|_| bad())?;
        if n == 0 {
            loop {
                let start = head.len();
                line(&mut self.reader, &mut head, HEAD)?;
                if head.len() == start + 2 {
                    break;
                }
            }
        }
        Ok(n)
    }
}

impl<R: BufRead> Read for Body<R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Size::Chunks { left: 0, separator } = self.size {
            let n = self.chunk(separator)?;
            self.size = if n == 0 {
                Size::Left(0)
            } else {
                Size::Chunks {
                    left: n,
                    separator: true,
                }
            };
        }
        let left = match &mut self.size {
            Size::Close => return self.reader.read(buf),
            Size::Left(0) => return Ok(0),
            Size::Left(n) | Size::Chunks { left: n, .. } => n,
        };
        let len = (*left).min(buf.len() as u64) as usize;
        let n = self.reader.read(&mut buf[..len])?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        *left -= n as u64;
        Ok(n)
    }
}
