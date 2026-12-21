// SPDX-License-Identifier: GPL-2.0-or-later
//! Bounded, single-request FastCGI responder codec. No network, logging,
//! authentication policy or dispatch. See FastCGI spec sections 3–6.
use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};

const BEGIN: u8 = 1;
const END: u8 = 3;
const PARAMS: u8 = 4;
const STDIN: u8 = 5;
const STDOUT: u8 = 6;
const PARAM_LIMIT: usize = 16384;
const BODY_LIMIT: usize = 4096;
const REPLY_LIMIT: usize = 32768;

pub struct Request {
    id: u16,
    fields: BTreeMap<String, Vec<u8>>,
    body: Vec<u8>,
}

fn valid(condition: bool) -> io::Result<()> {
    if !condition {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> io::Result<&'a [u8]> {
    let (head, tail) = input.split_at_checked(n).ok_or(ErrorKind::InvalidData)?;
    *input = tail;
    Ok(head)
}

fn length(input: &mut &[u8]) -> io::Result<usize> {
    let first = take(input, 1)?[0];
    if first < 128 {
        return Ok(usize::from(first));
    }
    let mut bytes = [first & 127, 0, 0, 0];
    bytes[1..].copy_from_slice(take(input, 3)?);
    Ok(u32::from_be_bytes(bytes) as usize)
}

fn record(
    reader: &mut impl Read,
    expected: u8,
    id: Option<u16>,
    dest: &mut Vec<u8>,
    limit: usize,
) -> io::Result<(u16, usize)> {
    let mut header = [0; 8];
    reader.read_exact(&mut header)?;
    let actual = u16::from_be_bytes([header[2], header[3]]);
    let size = usize::from(u16::from_be_bytes([header[4], header[5]]));
    valid(
        header[0] == 1 && header[1] == expected && actual != 0 && id.is_none_or(|i| i == actual),
    )?;
    valid(size <= limit - dest.len())?;
    let start = dest.len();
    dest.resize(start + size, 0);
    reader.read_exact(&mut dest[start..])?;
    let mut padding = [0; 255];
    reader.read_exact(&mut padding[..usize::from(header[6])])?;
    Ok((actual, size))
}

fn stream(reader: &mut impl Read, kind: u8, id: u16, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for _ in 0..64 {
        if record(reader, kind, Some(id), &mut bytes, limit)?.1 == 0 {
            return Ok(bytes);
        }
    }
    Err(ErrorKind::InvalidData.into())
}

impl Request {
    pub fn read(reader: &mut impl Read) -> io::Result<Self> {
        let mut start = Vec::new();
        let (id, size) = record(reader, BEGIN, None, &mut start, 8)?;
        valid(size == 8 && start[..2] == [0, 1])?;
        let buffer = stream(reader, PARAMS, id, PARAM_LIMIT)?;
        let mut params = buffer.as_slice();
        let mut fields = BTreeMap::new();
        while !params.is_empty() {
            let n = length(&mut params)?;
            let v = length(&mut params)?;
            let name =
                std::str::from_utf8(take(&mut params, n)?).map_err(|_| ErrorKind::InvalidData)?;
            valid(!name.is_empty() && fields.len() < 128)?;
            let value = take(&mut params, v)?;
            valid(fields.insert(name.to_owned(), value.to_vec()).is_none())?;
        }
        let body = stream(reader, STDIN, id, BODY_LIMIT)?;
        let request = Self { id, fields, body };
        if let Some(value) = request.fields.get("CONTENT_LENGTH") {
            valid(request.body.len().to_string().as_bytes() == value)?;
        } else {
            valid(request.body.is_empty())?;
        }
        Ok(request)
    }

    pub fn field(&self, name: &str) -> Option<&[u8]> {
        self.fields.get(name).map(Vec::as_slice)
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// One response, then close. Never echo parameters, request data or errors.
    pub fn reply(self, writer: &mut impl Write, status: Outcome) -> io::Result<()> {
        let (http, result) = match status {
            Outcome::Accepted => ("200 OK", "SUCCESS"),
            Outcome::Refused => ("403 Forbidden", "BLOCKED"),
            Outcome::Unsupported => ("400 Bad Request", "FAILURE"),
            Outcome::Unavailable => ("503 Service Unavailable", "BUSY"),
        };
        let body = format!(r#"{{"STATUS":{{"RESULT":"{result}"}}}}"#);
        self.respond(writer, http, &body)
    }

    /// Only an authenticated route may supply its own freshly generated
    /// readback. Do not forward a raw device response or request metadata.
    pub fn reply_readback(
        self,
        writer: &mut impl Write,
        reply: &serde_json::Value,
    ) -> io::Result<()> {
        if let Some(query) = self
            .field("REQUEST_URI")
            .and_then(|uri| std::str::from_utf8(uri).ok())
            .and_then(crate::audio::Query::get)
        {
            valid(
                self.field("REQUEST_METHOD") == Some(b"GET")
                    && self.body().is_empty()
                    && query.accepts(reply),
            )?;
            return self.respond(writer, "200 OK", &reply.to_string());
        }
        // The TV information query may have no recognized HDMI fields.
        // Other readbacks still require at least one complete item.
        let allow_empty = self.field("REQUEST_METHOD") == Some(b"GET")
            && self.field("REQUEST_URI") == Some(crate::remote::INFO.as_bytes())
            && self.body().is_empty();
        valid(
            reply.as_object().is_some_and(|obj| obj.len() == 2)
                && reply["STATUS"] == serde_json::json!({"RESULT":"SUCCESS"})
                && reply["ITEMS"].as_array().is_some_and(|items| {
                    (allow_empty || !items.is_empty())
                        && items.iter().all(|row| {
                            row["CNAME"].as_str().is_some_and(|s| !s.is_empty())
                                && row.get("VALUE").is_some()
                        })
                }),
        )?;
        self.respond(writer, "200 OK", &reply.to_string())
    }

    /// Send a local application identity from the trusted display owner.
    /// Never accept an arbitrary object or the contents of a launch PUT.
    pub fn reply_current(
        self,
        writer: &mut impl Write,
        visible: Option<&crate::launch::LocalApp>,
    ) -> io::Result<()> {
        valid(
            self.field("REQUEST_METHOD") == Some(b"GET")
                && self.field("REQUEST_URI") == Some(crate::remote::APP.as_bytes())
                && self.body().is_empty(),
        )?;
        self.respond(
            writer,
            "200 OK",
            &crate::launch::current_reply(visible).to_string(),
        )
    }

    fn respond(self, writer: &mut impl Write, http: &str, body: &str) -> io::Result<()> {
        valid(body.len() <= REPLY_LIMIT)?;
        let data = format!(
            "Status: {http}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\r\n{body}",
            body.len()
        );
        let [high, low] = self.id.to_be_bytes();
        for (kind, payload) in [
            (STDOUT, data.as_bytes()),
            (STDOUT, &[][..]),
            (END, &[0; 8][..]),
        ] {
            let [a, b] = u16::try_from(payload.len())
                .map_err(|_| ErrorKind::InvalidData)?
                .to_be_bytes();
            writer.write_all(&[1, kind, high, low, a, b, 0, 0])?;
            writer.write_all(payload)?;
        }
        writer.flush()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Refused,
    Unsupported,
    Unavailable,
}
