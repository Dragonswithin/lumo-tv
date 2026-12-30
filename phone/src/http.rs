// SPDX-License-Identifier: GPL-2.0-or-later
//! Requests and answers in the form of HTTP/1.1.
//!
//! `take` cuts one whole request off the front of the bytes that have arrived, and
//! `answer` puts the answer into bytes. Both only know the form: what a request means is
//! up to `api`. A request that is too long or has no clear end is refused, because nobody
//! can tell where the next one would begin.
use crate::mcp;
use httparse::{EMPTY_HEADER, Header, Status};
use serde_json::Value;

/// The first line and the headers.
const LONGEST_HEAD: usize = 8192;
const MOST_HEADERS: usize = 64;
/// Longer than a change of a setting, or than the 16 keys that Lumo Remote sends at once.
const LONGEST_BODY: usize = 4096;
/// The same for an assistant, whose program can describe itself in each call.
const LONGEST_CALL: usize = 64 << 10;
/// Everything that can belong to one request.
pub const LONGEST: usize = LONGEST_HEAD + LONGEST_CALL;
/// The headers that `mcp` has to know.
const KEPT: [&str; 4] = ["Origin", "MCP-Protocol-Version", "Mcp-Method", "Mcp-Name"];

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// The path with everything behind it.
    pub uri: String,
    /// The key that a paired phone or an assistant sends along.
    pub key: Option<String>,
    /// Some more headers, each with its value.
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// Whether the connection ends after the answer.
    pub last: bool,
}

impl Request {
    /// The path without what is behind a question mark.
    pub fn path(&self) -> &str {
        path(&self.uri)
    }

    /// The value of one of the headers in `KEPT`.
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| value.as_str())
    }
}

fn path(uri: &str) -> &str {
    uri.split_once('?').map_or(uri, |(path, _)| path)
}

/// The HTTP code for bytes that are no request that the TV takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unclear(pub u16);

const WRONG: Unclear = Unclear(400);
const NO_LENGTH: Unclear = Unclear(411);
const TOO_LONG: Unclear = Unclear(413);
const LONG_HEAD: Unclear = Unclear(431);

/// Take the first request out of `input`. `None` means that a part of it is missing.
pub fn take(input: &mut Vec<u8>) -> Result<Option<Request>, Unclear> {
    let mut headers = [EMPTY_HEADER; MOST_HEADERS];
    let mut head = httparse::Request::new(&mut headers);
    let start = match head.parse(input) {
        Ok(Status::Complete(start)) if start <= LONGEST_HEAD => start,
        Ok(Status::Partial) if input.len() < LONGEST_HEAD => return Ok(None),
        Ok(_) | Err(httparse::Error::TooManyHeaders) => return Err(LONG_HEAD),
        Err(_) => return Err(WRONG),
    };
    let (method, uri) = (head.method.ok_or(WRONG)?, head.path.ok_or(WRONG)?);
    if !uri.starts_with('/') {
        return Err(WRONG);
    }
    let field = |name| field(head.headers, name);
    if field("Transfer-Encoding")?.is_some() {
        return Err(NO_LENGTH);
    }
    let length = match field("Content-Length")? {
        // `parse` would also take a sign.
        Some(digits) if digits.bytes().all(|digit| digit.is_ascii_digit()) => {
            digits.parse().map_err(|_| TOO_LONG)?
        }
        Some(_) => return Err(WRONG),
        None => 0,
    };
    let longest = match path(uri) {
        mcp::PATH => LONGEST_CALL,
        _ => LONGEST_BODY,
    };
    if length > longest {
        return Err(TOO_LONG);
    }
    let Some(body) = input.get(start..start + length) else {
        return Ok(None);
    };
    let asks = |word: &str| {
        let mut words = field("Connection").ok().flatten()?.split(',');
        words.find(|known| known.trim().eq_ignore_ascii_case(word))
    };
    let is_old = head.version != Some(1);
    let bearer = field("Authorization")?.and_then(|text| {
        let (kind, key) = text.split_once(' ')?;
        kind.eq_ignore_ascii_case("Bearer").then(|| key.trim())
    });
    let mut kept = Vec::new();
    for name in KEPT {
        kept.extend(field(name)?.map(|value| (name, value.into())));
    }
    let request = Request {
        method: method.into(),
        uri: uri.into(),
        key: field("AUTH")?
            .or(field("SESSION")?)
            .or(bearer)
            .map(Into::into),
        headers: kept,
        body: body.into(),
        last: asks("close").is_some() || is_old && asks("keep-alive").is_none(),
    };
    input.drain(..start + length);
    Ok(Some(request))
}

/// The text of a header, which can only be there once.
fn field<'a>(headers: &[Header<'a>], name: &str) -> Result<Option<&'a str>, Unclear> {
    let mut found = headers.iter().filter(|h| h.name.eq_ignore_ascii_case(name));
    let first = found.next();
    if found.next().is_some() {
        return Err(WRONG);
    }
    let text = first.map(|header| str::from_utf8(header.value)).transpose();
    Ok(text.map_err(|_| WRONG)?.map(str::trim))
}

/// The whole answer. `last` says that the connection ends with it. An answer can do without
/// a body, which is null then.
pub fn answer(code: u16, body: &Value, last: bool) -> Vec<u8> {
    response(code, body, last, false)
}

pub(crate) fn response(code: u16, body: &Value, last: bool, compact: bool) -> Vec<u8> {
    let reason = match code {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        _ => "",
    };
    let (kind, body) = match body {
        Value::Null => ("", String::new()),
        body if compact => ("", body.to_string()),
        body => ("Content-Type: application/json\r\n", body.to_string()),
    };
    // HTTP wants these with their codes, which only assistants get.
    let more = match code {
        401 => "WWW-Authenticate: Bearer\r\n",
        405 => "Allow: POST\r\n",
        _ => "",
    };
    let end = if last { "Connection: close\r\n" } else { "" };
    let cache = if compact {
        ""
    } else {
        "Cache-Control: no-store\r\n"
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\n{kind}\
         Content-Length: {}\r\n{cache}{more}{end}\r\n",
        body.len()
    );
    (head + &body).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(text: &str) -> Result<Option<Request>, Unclear> {
        take(&mut text.as_bytes().to_vec())
    }

    #[test]
    fn requests_come_one_after_the_other() {
        let first = "GET /state/device/deviceinfo?a=b HTTP/1.1\r\nHost: tv\r\n\r\n";
        let second = "PUT /key_command/ HTTP/1.1\r\nauth:  5e \r\nContent-Length: 2\r\n\r\n{}";
        let mut input = [first, second, "GET"].concat().into_bytes();
        let mut request = Request {
            method: "GET".into(),
            uri: "/state/device/deviceinfo?a=b".into(),
            key: None,
            headers: Vec::new(),
            body: Vec::new(),
            last: false,
        };
        assert_eq!(take(&mut input).unwrap().as_ref(), Some(&request));
        request.method = "PUT".into();
        request.uri = "/key_command/".into();
        request.key = Some("5e".into());
        request.body = b"{}".into();
        assert_eq!(take(&mut input).unwrap(), Some(request));
        assert_eq!(take(&mut input), Ok(None));
        assert_eq!(input, b"GET");
    }

    #[test]
    fn a_request_can_arrive_in_pieces() {
        let whole = b"PUT /x HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc";
        for length in 0..whole.len() {
            let mut part = whole[..length].to_vec();
            assert_eq!(take(&mut part), Ok(None), "{length}");
            assert_eq!(part, &whole[..length]);
        }
        let request = take(&mut whole.to_vec()).unwrap().unwrap();
        assert_eq!(request.body, b"abc");
    }

    #[test]
    fn the_phone_says_whether_it_goes_on() {
        for (text, last) in [
            ("HTTP/1.1\r\n", false),
            ("HTTP/1.1\r\nConnection: Keep-Alive\r\n", false),
            ("HTTP/1.1\r\nConnection: x, Close\r\n", true),
            ("HTTP/1.0\r\n", true),
            ("HTTP/1.0\r\nConnection: keep-alive\r\n", false),
        ] {
            let request = one(&format!("GET / {text}\r\n")).unwrap().unwrap();
            assert_eq!(request.last, last, "{text}");
        }
    }

    #[test]
    fn both_names_of_the_key_count() {
        let key = |headers: &str| {
            let request = one(&format!("GET / HTTP/1.1\r\n{headers}\r\n"));
            request.map(|request| request.unwrap().key)
        };
        assert_eq!(key("SESSION: a\r\n"), Ok(Some("a".into())));
        assert_eq!(key("Session: a\r\nAuth: b\r\n"), Ok(Some("b".into())));
        assert_eq!(key("AUTH: a\r\nAUTH: b\r\n"), Err(WRONG));
        assert_eq!(key("AUTH: \u{0}\r\n"), Err(WRONG));
        assert_eq!(key("Authorization: bearer  a\r\n"), Ok(Some("a".into())));
        assert_eq!(key("Authorization: Basic a\r\n"), Ok(None));
    }

    #[test]
    fn an_assistant_has_more_headers_and_longer_calls() {
        let head = "POST /mcp?x HTTP/1.1\r\nmcp-name: a b \r\nMCP-METHOD: tools/call\r\n";
        let ask = |length: usize| {
            let body = "x".repeat(length);
            one(&format!("{head}Content-Length: {length}\r\n\r\n{body}"))
        };
        let request = ask(LONGEST_CALL).unwrap().unwrap();
        assert_eq!(request.path(), "/mcp");
        assert_eq!(request.header("Mcp-Name"), Some("a b"));
        assert_eq!(request.header("Mcp-Method"), Some("tools/call"));
        assert_eq!(request.header("Origin"), None);
        assert_eq!(ask(LONGEST_CALL + 1), Err(TOO_LONG));
        assert_eq!(one(&format!("{head}Mcp-Name: c\r\n\r\n")), Err(WRONG));
    }

    #[test]
    fn unclear_requests_are_refused() {
        let long = "x".repeat(LONGEST_HEAD);
        let many = "a: b\r\n".repeat(65);
        for (text, why) in [
            ("\u{1}", WRONG),
            ("GET tv HTTP/1.1\r\n\r\n", WRONG),
            ("GET / HTTP/3.0\r\n\r\n", WRONG),
            ("PUT / HTTP/1.1\r\nContent-Length: +1\r\n\r\n1", WRONG),
            (
                "PUT / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\n1",
                WRONG,
            ),
            (
                "PUT / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
                NO_LENGTH,
            ),
            ("PUT / HTTP/1.1\r\nContent-Length: 4097\r\n\r\n", TOO_LONG),
            (
                "PUT / HTTP/1.1\r\nContent-Length: 99999999999999999999\r\n\r\n",
                TOO_LONG,
            ),
            (&format!("GET /{long}"), LONG_HEAD),
            (&format!("GET /{long} HTTP/1.1\r\n\r\n"), LONG_HEAD),
            (&format!("GET / HTTP/1.1\r\n{many}\r\n"), LONG_HEAD),
        ] {
            assert_eq!(one(text), Err(why), "{:.60}", text);
        }
    }

    #[test]
    fn the_longest_request_is_taken() {
        let start = "PUT / HTTP/1.1\r\nContent-Length: 4096\r\nA: ";
        let rest = "x".repeat(8192 - start.len() - 4);
        let body = "y".repeat(4096);
        let request = one(&format!("{start}{rest}\r\n\r\n{body}")).unwrap();
        assert_eq!(request.unwrap().body, body.as_bytes());
        assert_eq!(one(&format!("{start}x{rest}\r\n\r\n")), Err(LONG_HEAD));
        let many = "a: b\r\n".repeat(64);
        assert!(matches!(
            one(&format!("GET / HTTP/1.1\r\n{many}\r\n")),
            Ok(Some(_))
        ));
    }

    #[test]
    fn the_first_line_says_what_is_wrong() {
        for (code, line) in [
            (WRONG.0, "HTTP/1.1 400 Bad Request"),
            (401, "HTTP/1.1 401 Unauthorized"),
            (403, "HTTP/1.1 403 Forbidden"),
            (404, "HTTP/1.1 404 Not Found"),
            (405, "HTTP/1.1 405 Method Not Allowed"),
            (NO_LENGTH.0, "HTTP/1.1 411 Length Required"),
            (TOO_LONG.0, "HTTP/1.1 413 Content Too Large"),
            (LONG_HEAD.0, "HTTP/1.1 431 Request Header Fields Too Large"),
        ] {
            let text = String::from_utf8(answer(code, &json!({}), true)).unwrap();
            assert_eq!(text.lines().next(), Some(line));
        }
    }

    #[test]
    fn an_answer_has_its_length_in_bytes() {
        let text = String::from_utf8(answer(200, &json!({"A": "ü"}), false)).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
        assert!(head.contains("\r\nContent-Length: 10\r\n"), "{head}");
        assert!(!head.contains("close"), "{head}");
        assert_eq!(body, "{\"A\":\"ü\"}");
        let text = String::from_utf8(answer(403, &json!({}), true)).unwrap();
        assert!(text.contains("\r\nConnection: close\r\n\r\n{}"), "{text}");
        let text = String::from_utf8(answer(202, &Value::Null, false)).unwrap();
        let expected =
            "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nCache-Control: no-store\r\n\r\n";
        assert_eq!(text, expected);
        let text = String::from_utf8(answer(405, &json!({}), false)).unwrap();
        assert!(text.contains("\r\nAllow: POST\r\n"), "{text}");
    }
}
