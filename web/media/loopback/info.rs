// SPDX-License-Identifier: GPL-2.0-or-later
//! One bounded application/json POST for Sample 01 in the disposable guest.
//! The exact request is public synthetic data. Only the start time varies.
use super::{HOST, Reply, request};
use std::io::{ErrorKind, Read, Result, Write};

const ORIGIN: &str = "lumo-app://app-litefin";
const PATH: &str = "/Items/00000000000000000000000000000101/PlaybackInfo";
const PROFILE: &[u8] = include_bytes!("profile.json");
const SOURCE: &[u8] = include_bytes!("source.json");

fn allowed(body: &[u8]) -> bool {
    let Some(prefix) = PROFILE.strip_suffix(b"0}\n") else {
        return false;
    };
    let Some(ticks) = body.strip_prefix(prefix).and_then(|b| b.strip_suffix(b"}")) else {
        return false;
    };
    (1..=9).contains(&ticks.len())
        && (ticks.len() == 1 || ticks[0] != b'0')
        && ticks.iter().all(u8::is_ascii_digit)
        && (ticks.len() < 9 || ticks <= b"120000000")
}

// OPTIONS has no body. POST must specify the exact, bounded length.
// Duplicate or unfamiliar fields cannot change method, authority or scope.
fn policy(head: &httparse::Request<'_, '_>) -> Option<usize> {
    if head.version != Some(1) || head.path != Some(PATH) {
        return None;
    }
    let preflight = match head.method? {
        "OPTIONS" => true,
        "POST" => false,
        _ => return None,
    };
    let (mut host, mut origin, mut kind, mut method) = (false, false, false, false);
    let mut length = None;
    for h in head.headers.iter() {
        match h.name.to_ascii_lowercase().as_str() {
            "host" if !host && h.value == HOST.as_bytes() => host = true,
            "origin" if !origin && h.value == ORIGIN.as_bytes() => origin = true,
            "content-length" if length.is_none() && h.value.iter().all(u8::is_ascii_digit) => {
                length = Some(std::str::from_utf8(h.value).ok()?.parse::<usize>().ok()?);
            }
            "content-type" if !preflight && !kind && h.value == b"application/json" => kind = true,
            "access-control-request-method" if preflight && !method && h.value == b"POST" => {
                method = true
            }
            "access-control-request-headers"
                if preflight && !kind && h.value.eq_ignore_ascii_case(b"content-type") =>
            {
                kind = true
            }
            "accept" | "accept-encoding" | "accept-language" | "user-agent" | "connection"
            | "sec-fetch-mode" | "sec-fetch-site" | "sec-fetch-dest" | "priority"
            | "cache-control" | "pragma" | "dnt" => (),
            _ => return None,
        }
    }
    let len = length.unwrap_or(0);
    // The wire omits the final newline and replaces one digit with 1..=9.
    let valid = if preflight {
        method && len == 0
    } else {
        (PROFILE.len() - 1..=PROFILE.len() + 7).contains(&len)
    };
    (host && origin && kind && valid).then_some(len)
}

fn answer(io: &mut impl Write, length: Option<usize>) -> Result<()> {
    let (status, headers, body, marker) = match length {
        None => ("400 Bad Request", "", &[][..], "rejected"),
        Some(0) => (
            "204 No Content",
            "Access-Control-Allow-Methods: POST\r\nAccess-Control-Allow-Headers: Content-Type\r\nAccess-Control-Max-Age: 0\r\n",
            &[][..],
            "preflight",
        ),
        Some(_) => (
            "200 OK",
            "Content-Type: application/json\r\n",
            SOURCE,
            "post",
        ),
    };
    let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\n");
    if length.is_some() {
        head.push_str(&format!(
            "Access-Control-Allow-Origin: {ORIGIN}\r\nVary: Origin\r\n{headers}"
        ));
    }
    if length != Some(0) {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    io.write_all(head.as_bytes())?;
    io.write_all(body)?;
    io.flush()?;
    super::marker(format!("lab info {marker}\n"));
    Ok(())
}

pub(super) fn dispatch(io: &mut (impl Read + Write), size: usize) -> Result<Option<Reply>> {
    let mut raw = [0; 8192];
    let mut n = io.read(&mut raw)?;
    if n == 0 {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    if !matches!(raw[0], b'O' | b'P') {
        return request(&mut (&raw[..n]).chain(io), size).map(Some);
    }

    // Share the original TLS deadline and input limits with the clip.
    let mut reply = None;
    loop {
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut head = httparse::Request::new(&mut headers);
        match head.parse(&raw[..n]) {
            Ok(httparse::Status::Partial) if n < raw.len() => {
                let read = io.read(&mut raw[n..])?;
                if read == 0 {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
                n += read;
            }
            Ok(httparse::Status::Complete(end)) => {
                let Some(len) = policy(&head) else { break };
                if !(n..=raw.len()).contains(&(end + len)) {
                    break;
                }
                io.read_exact(&mut raw[n..end + len])?;
                if len == 0 || allowed(&raw[end..end + len]) {
                    reply = Some(len);
                }
                break;
            }
            _ => break,
        }
    }
    answer(io, reply)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[derive(Default)]
    struct Wire {
        data: Cursor<Vec<u8>>,
        out: Vec<u8>,
        closed: bool,
    }
    impl Read for Wire {
        fn read(&mut self, dst: &mut [u8]) -> Result<usize> {
            let n = dst.len().min(19);
            self.data.read(&mut dst[..n])
        }
    }
    impl Write for Wire {
        fn write(&mut self, src: &[u8]) -> Result<usize> {
            if self.closed {
                return Err(ErrorKind::BrokenPipe.into());
            }
            self.out.write(src)
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    fn wire(text: String) -> Wire {
        Wire {
            data: Cursor::new(text.into_bytes()),
            ..Default::default()
        }
    }
    fn post(body: &str) -> String {
        format!(
            "POST {PATH} HTTP/1.1\r\nHost: {HOST}\r\nOrigin: {ORIGIN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }
    fn exchange(text: String) -> String {
        let mut io = wire(text);
        assert!(dispatch(&mut io, 10).unwrap().is_none());
        String::from_utf8(io.out).unwrap()
    }

    #[test]
    fn single_origin_profile_only() {
        let pre = format!(
            "OPTIONS {PATH} HTTP/1.1\r\nHost: {HOST}\r\nOrigin: {ORIGIN}\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: content-type\r\n\r\n"
        );
        let flight = exchange(pre.clone());
        assert!(flight.starts_with("HTTP/1.1 204"));
        assert!(flight.contains("Access-Control-Allow-Headers: Content-Type\r\n"));
        let zero = std::str::from_utf8(PROFILE).unwrap().trim();
        for ticks in [0, 40000000, 120000000] {
            let result = exchange(post(&zero.replace(":0}", &format!(":{ticks}}}"))));
            assert!(result.starts_with("HTTP/1.1 200"));
            assert!(result.contains(&format!("Access-Control-Allow-Origin: {ORIGIN}\r\n")));
            assert!(!result.contains("Allow-Credentials"));
            assert_eq!(result.split_once("\r\n\r\n").unwrap().1.as_bytes(), SOURCE);
        }
        for invalid in [
            pre.replace(ORIGIN, "null"),
            pre.replace("content-type", "content-type, x-extra"),
            pre.replace("POST", "GET"),
            post(zero).replace(PATH, &format!("{PATH}?x=1")),
            post(zero).replace(ORIGIN, "lumo-app://app-other"),
            post(zero).replace(ORIGIN, &format!("{ORIGIN}\r\nOrigin: {ORIGIN}")),
            post(zero).replace(HOST, "localhost"),
            post(zero).replace(HOST, &format!("{HOST}\r\nCookie: fake")),
            post(zero).replace(HOST, &format!("{HOST}\r\nAuthorization: fake")),
            post(zero).replace(HOST, &format!("{HOST}\r\nContent-Length: 0")),
            post(zero).replace(HOST, &format!("{HOST}\r\nTransfer-Encoding: chunked")),
            post(&zero.replace("h264", "vp09")),
            post(&zero.replace(":0}", ":120000001}")),
            post(&zero.replace(":0}", ":01}")),
        ] {
            let out = exchange(invalid);
            assert!(out.starts_with("HTTP/1.1 400"));
            assert!(!out.contains("Access-Control-Allow-"));
            assert!(!out.contains("PlaySessionId"));
        }
    }

    #[test]
    fn disconnect_then_retry_and_seek() {
        let msg = post(std::str::from_utf8(PROFILE).unwrap().trim());
        let mut cut = wire(msg[..msg.len() - 3].to_owned());
        assert_eq!(
            dispatch(&mut cut, 10).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
        assert!(cut.out.is_empty());
        let mut gone = wire(msg.clone());
        gone.closed = true;
        assert_eq!(
            dispatch(&mut gone, 10).unwrap_err().kind(),
            ErrorKind::BrokenPipe
        );
        assert!(exchange(msg).starts_with("HTTP/1.1 200"));
        let mut seek = wire(format!(
            "GET /clip.mp4 HTTP/1.1\r\nHost: {HOST}\r\nRange: bytes=3-\r\n\r\n"
        ));
        let r = dispatch(&mut seek, 10).unwrap().unwrap();
        assert_eq!((r.code, r.start, r.count), (206, 3, 7));
        assert!(seek.out.is_empty());
    }
}
