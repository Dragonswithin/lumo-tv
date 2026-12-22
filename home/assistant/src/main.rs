// SPDX-License-Identifier: GPL-2.0-or-later
//! The program behind Lumo's Home Assistant support. Lumo starts it only while
//! the owner has it turned on, and stops it at any time without warning.
//!
//! It opens no port and no file. Standard input and output carry one JSON value
//! per line:
//!
//! 1. Lumo sends a request of Home Assistant with `method`, `path` and `body`.
//! 2. The program may ask Lumo with `{"ask":REQUEST}`. It reads the reply as
//!    one line. It can do so again.
//! 3. It ends the request with `{"reply":ANSWER}` and says nothing until the next.
//!
//! home/src/extra.rs is the other end. It limits the time and the number of
//! questions. The end of the input or a broken line ends this program. Lumo
//! starts it again when it is needed. No request is written to a log.
#![forbid(unsafe_code)]
use lumo_assistant::{Request, answer};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::io::{self, BufRead, ErrorKind, Read, Write};

/// Longer than any request or reply of the phone API.
const LINE: u64 = 65536;

fn send(value: &Value) -> io::Result<()> {
    let mut output = io::stdout().lock();
    writeln!(output, "{value}")?;
    output.flush()
}

/// `None` is the end of the input.
fn receive<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = String::new();
    if input.by_ref().take(LINE).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&line)?))
}

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    while let Some(wanted) = receive::<Request>(&mut input)? {
        let reply = answer(wanted, &mut |question| {
            send(&json!({"ask":question})).ok()?;
            receive(&mut input).ok()?
        });
        let reply = reply.ok_or(ErrorKind::UnexpectedEof)?;
        send(&json!({"reply":reply}))?;
    }
    Ok(())
}
