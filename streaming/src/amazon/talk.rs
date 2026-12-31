// SPDX-License-Identifier: GPL-2.0-or-later
//! Which kinds of messages Prime Video's page and Amazon's server send each other, for the log.
//!
//! The door of `amazon` passes every byte on as it came and shows it to a `Talk` for each direction. That
//! follows the WebSocket's frames and has one line for a message: who sent it, how long after the
//! connection was made, the word in its `cmd` and its length. **Nothing else of a message gets into a
//! line**: they can have the TV's description, addresses of films and licences in them. A question without
//! an answer shows as a `..._request` with no line of the same name from the other side.
use std::time::Instant;

/// So much of a message is looked at. The time and `cmd` come first in all of them.
const BEGINNING: usize = 200;
/// A request for a WebSocket or its answer is shorter.
const LONGEST_HEAD: usize = 16 * 1024;
/// So many lines for each kind of one side. Some come every second.
const LINES: u32 = 3;

/// One direction of one connection.
pub struct Talk {
    who: &'static str,
    connection: u32,
    start: Instant,
    /// What has come and is not understood yet.
    held: Vec<u8>,
    /// Bytes of a message that are still to come and are not looked at.
    rest: u64,
    state: State,
    kinds: Vec<(String, u32)>,
}

#[derive(PartialEq)]
enum State {
    /// The request for a WebSocket, or its answer.
    Head,
    Messages,
    /// This is something else, and nothing more is said about it.
    Lost,
}

impl Talk {
    pub fn new(who: &'static str, connection: u32) -> Self {
        Self {
            who,
            connection,
            start: Instant::now(),
            held: Vec::new(),
            rest: 0,
            state: State::Head,
            kinds: Vec::new(),
        }
    }

    /// The next bytes of this direction. Each message that begins in them goes to `say`.
    pub fn take(&mut self, bytes: &[u8], mut say: impl FnMut(String)) {
        let known = usize::try_from(self.rest).map_or(bytes.len(), |rest| rest.min(bytes.len()));
        self.rest -= known as u64;
        if self.state != State::Lost {
            self.held.extend_from_slice(&bytes[known..]);
        }
        if self.state == State::Head {
            let end = self.held.windows(4).position(|it| it == b"\r\n\r\n");
            match end {
                Some(end) => {
                    self.held.drain(..end + 4);
                    self.state = State::Messages;
                }
                None if self.held.len() > LONGEST_HEAD => {
                    self.held = Vec::new();
                    self.state = State::Lost;
                }
                None => {}
            }
        }
        while self.state == State::Messages
            && let Some((kind, length, whole)) = message(&self.held)
        {
            let there = self
                .held
                .len()
                .min(usize::try_from(whole).unwrap_or(usize::MAX));
            self.held.drain(..there);
            self.rest = whole - there as u64;
            if self.is_worth_a_line(&kind) {
                say(format!(
                    "lumo-streaming: Prime Video {}, {:.2} s, {}: {kind}, {length} bytes",
                    self.connection,
                    self.start.elapsed().as_secs_f32(),
                    self.who
                ));
            }
        }
    }

    fn is_worth_a_line(&mut self, kind: &str) -> bool {
        let at = match self.kinds.iter().position(|(known, _)| known == kind) {
            Some(at) => at,
            None => {
                self.kinds.push((kind.into(), 0));
                self.kinds.len() - 1
            }
        };
        let count = &mut self.kinds[at].1;
        *count += 1;
        *count <= LINES
    }
}

/// The kind of the message at the beginning of `bytes`, how long it is, and how long with its frame, or
/// nothing if too little of it is there.
fn message(bytes: &[u8]) -> Option<(String, u64, u64)> {
    let (first, second) = (*bytes.first()?, *bytes.get(1)?);
    let (length, mut head) = match second & 0x7f {
        126 => {
            let length = bytes.get(2..4)?.try_into().ok()?;
            (u16::from_be_bytes(length).into(), 4)
        }
        127 => (u64::from_be_bytes(bytes.get(2..10)?.try_into().ok()?), 10),
        length => (length.into(), 2),
    };
    let mut mask = [0; 4];
    if second & 0x80 != 0 {
        mask = bytes.get(head..head + 4)?.try_into().ok()?;
        head += 4;
    }
    let looked = usize::try_from(length).map_or(BEGINNING, |length| length.min(BEGINNING));
    let text: Vec<u8> = bytes
        .get(head..head + looked)?
        .iter()
        .zip(mask.iter().cycle())
        .map(|(byte, mask)| byte ^ mask)
        .collect();
    let kind = match first & 0x0f {
        0 => "more of the same",
        8 => "the end",
        9 | 10 => "a sign of life",
        _ if first & 0x40 != 0 => "a packed message",
        _ => word(&text).unwrap_or("another message"),
    };
    Some((kind.into(), length, length.saturating_add(head as u64)))
}

/// The word in `cmd`, if it looks like one.
fn word(text: &[u8]) -> Option<&str> {
    let text = match std::str::from_utf8(text) {
        Ok(text) => text,
        // The beginning can end within a letter.
        Err(error) => std::str::from_utf8(&text[..error.valid_up_to()]).ok()?,
    };
    if text == "tick" {
        return Some(text);
    }
    let after = text
        .split_once("\"cmd\"")?
        .1
        .trim_start()
        .strip_prefix(':')?;
    let word = after.trim_start().strip_prefix('"')?.split_once('"')?.0;
    let is_word = word.len() < 40 && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    is_word.then_some(word)
}

/// A short message as a page sends it.
pub fn from_a_page(text: &str) -> Vec<u8> {
    let length = u16::try_from(text.len()).unwrap_or(u16::MAX);
    // A page has to mask its messages. A mask of zeros is one as well.
    let mut frame = vec![0x81, 0x80 | 126];
    frame.extend(length.to_be_bytes());
    frame.extend([0; 4]);
    frame.extend(&text.as_bytes()[..length.into()]);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(text: &str, mask: Option<[u8; 4]>) -> Vec<u8> {
        let mut frame = vec![0x81];
        let masked = if mask.is_some() { 0x80 } else { 0 };
        if text.len() < 126 {
            frame.push(masked | text.len() as u8);
        } else {
            frame.push(masked | 126);
            frame.extend((text.len() as u16).to_be_bytes());
        }
        frame.extend(mask.iter().flatten());
        let mask = mask.unwrap_or_default();
        frame.extend(text.bytes().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        frame
    }

    /// What is said about these bytes if they come in pieces of `size`.
    fn said(bytes: &[u8], size: usize) -> Vec<String> {
        let mut talk = Talk::new("page", 1);
        let mut lines = Vec::new();
        for piece in bytes.chunks(size) {
            talk.take(piece, |line| {
                lines.push(line.split_once("page: ").unwrap().1.to_owned());
            });
        }
        lines
    }

    #[test]
    fn a_line_has_the_kind_and_the_length_and_nothing_else_of_a_message() {
        let mut bytes = b"GET /?private=1 HTTP/1.1\r\nHost: a\r\n\r\n".to_vec();
        let long = format!(
            r#"{{"time_stamp":83,"cmd":"device_description","params":{{"udid":"private{}"}}}}"#,
            "x".repeat(70_000 - 81)
        );
        let long = &long[..60_000];
        bytes.extend(frame(
            r#"{"cmd":"device_description_request"}"#,
            Some([1, 2, 3, 4]),
        ));
        bytes.extend(frame("tick", Some([9, 9, 9, 9])));
        bytes.extend(frame(long, None));
        bytes.extend(frame(r#"{"cmd":"Private 17"}"#, None));
        bytes.extend(frame("private", None));
        for _ in 0..5 {
            bytes.extend(frame(r#"{"cmd": "device_update"}"#, None));
        }
        bytes.extend([0x88, 0]);
        let expected = [
            "device_description_request, 36 bytes",
            "tick, 4 bytes",
            "device_description, 60000 bytes",
            "another message, 20 bytes",
            "another message, 7 bytes",
            "device_update, 24 bytes",
            "device_update, 24 bytes",
            "device_update, 24 bytes",
            "the end, 0 bytes",
        ];
        for size in [1, 7, 1000, bytes.len()] {
            assert_eq!(said(&bytes, size), expected, "in pieces of {size}");
        }
    }

    #[test]
    fn what_is_no_websocket_is_left_alone() {
        assert!(said(&[b'a'; 40_000], 999).is_empty());
    }

    #[test]
    fn a_message_of_our_own_is_one_of_a_page() {
        let mut bytes = b"\r\n\r\n".to_vec();
        bytes.extend(from_a_page("tick"));
        assert_eq!(said(&bytes, 3), ["tick, 4 bytes"]);
    }
}
