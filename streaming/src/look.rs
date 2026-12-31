// SPDX-License-Identifier: GPL-2.0-or-later
//! A view for somebody who cannot see the TV: what the page says, and what it shows.
//!
//! Only if a file `look` is in the extra's folder, which only root can put there:
//!
//! - `messages` gets what the browser writes, its pages' console among it, from a process of its
//!   own. Each opening of an app starts it again, and it ends at `MOST` bytes. Addresses
//!   end at their `?`, long codes are cut, and lines that then speak of cookies, tokens or numbers of
//!   this TV are left out.
//! - `picture` gets the page on the screen each time `look` is renewed, see `cast/src/screen/picture.rs`.
//!
//! Both are for root alone, because the browser can see the folder. Without `look` nothing of this
//! happens.
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{BufRead, BufReader, Read, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::time::SystemTime;

const ASKED: &str = "look";
const PICTURE: &str = "picture";
const MESSAGES: &str = "messages";
/// The most that `messages` gets, in bytes.
const MOST: usize = 1 << 20;
/// A longer line is cut there.
const LINE: u64 = 4096;
/// A line with one of these words, in small or large letters, is left out.
const PRIVATE: [&str; 13] = [
    "cookie",
    "token",
    "authorization",
    "bearer",
    "password",
    "secret",
    "credential",
    "serial",
    "deviceid",
    "device_id",
    "device id",
    "mac address",
    "esn",
];
/// The browser writes every one of its settings there, many times over.
const NOISE: &str = "chromium_platform_client";

pub struct Look {
    /// The extra's folder, held from before the browser's cage hides it.
    folder: File,
    renewed: Option<SystemTime>,
    pub picture: File,
    pub messages: File,
}

impl Look {
    /// Nothing without the file `look`, and nothing if the two files cannot be made.
    pub fn find(folder: &str) -> Option<Self> {
        let folder = File::open(folder).ok()?;
        let renewed = renewed(&folder)?;
        let make = |name| {
            let at = format!("/proc/self/fd/{}/{name}", folder.as_raw_fd());
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true).mode(0o600);
            let file = options.open(at)?;
            file.set_permissions(Permissions::from_mode(0o600))?;
            Ok::<_, std::io::Error>(file)
        };
        match (make(PICTURE), make(MESSAGES)) {
            (Ok(picture), Ok(messages)) => Some(Self {
                folder,
                renewed: Some(renewed),
                picture,
                messages,
            }),
            (Err(error), _) | (_, Err(error)) => {
                eprintln!("lumo-streaming: no view of the page: {error}");
                None
            }
        }
    }

    /// Whether `look` has been renewed since the last time.
    pub fn is_asked(&mut self) -> bool {
        let now = renewed(&self.folder);
        let is_new = now.is_some() && now != self.renewed;
        self.renewed = now;
        is_new
    }
}

/// When `look` in this folder was written last, or nothing if there is none.
fn renewed(folder: &File) -> Option<SystemTime> {
    let at = format!("/proc/self/fd/{}/{ASKED}", folder.as_raw_fd());
    let about = fs::metadata(at).ok()?;
    about.is_file().then(|| about.modified().ok())?
}

/// The process of `messages`: the browser's words come over the standard input, and go to the
/// standard output. It reads on until the end, so that the browser never waits for it.
pub fn keep_messages() -> Result<()> {
    keep(
        BufReader::new(std::io::stdin().lock()),
        std::io::stdout().lock(),
    )
}

fn keep(mut from: impl BufRead, mut to: impl Write) -> Result<()> {
    let mut room = MOST;
    let mut line = Vec::new();
    // Whether what comes next belongs to a line that was cut.
    let mut rest = false;
    loop {
        line.clear();
        if (&mut from).take(LINE).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let was_rest = std::mem::replace(&mut rest, !line.ends_with(b"\n"));
        if was_rest || room == 0 {
            continue;
        }
        let Some(text) = clean(&String::from_utf8_lossy(&line)) else {
            continue;
        };
        if text.len() < room {
            room -= text.len() + 1;
            writeln!(to, "{text}")?;
        } else {
            room = 0;
            writeln!(to, "(no more room)")?;
        }
        to.flush()?;
    }
}

/// The line as it may be kept, or nothing.
fn clean(line: &str) -> Option<String> {
    let line = line.trim_end();
    if line.is_empty() || line.contains(NOISE) {
        return None;
    }
    // An address first: a page that has a private word in its own would lose every line otherwise.
    let line = cut_questions(line);
    let small = line.to_ascii_lowercase();
    let words = |word: &str| {
        // A short word counts only on its own, or "esn" would be found in "doesn't".
        word.len() > 3 && small.contains(word)
            || small
                .split(|c: char| !c.is_ascii_alphabetic())
                .any(|w| w == word)
    };
    if let Some(word) = PRIVATE.iter().find(|word| words(word)) {
        return Some(format!("(a line about {word} is left out)"));
    }
    Some(cut_codes(&line))
}

/// What stands behind the `?` or `#` of an address says who asks, so it goes.
fn cut_questions(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find("://") {
        let (before, address) = rest.split_at(start + 3);
        out.push_str(before);
        let end = address
            .find(|c: char| c.is_whitespace() || "\"'<>),".contains(c))
            .unwrap_or(address.len());
        let (address, after) = address.split_at(end);
        match address.find(['?', '#']) {
            Some(cut) => {
                out.push_str(&address[..=cut]);
                out.push('…');
            }
            None => out.push_str(address),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Cut what can name a TV, a person or a visit: long runs of letters and digits with a digit in
/// them, and numbers with dots or colons as network addresses have.
fn cut_codes(line: &str) -> String {
    let in_code = |c: char| c.is_ascii_alphanumeric() || "+_=-.:".contains(c);
    let mut out = String::new();
    let mut rest = line;
    while !rest.is_empty() {
        let start = rest.find(in_code).unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !in_code(c)).unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        out.push_str(if names_something(run) { "…" } else { run });
        rest = after;
    }
    out
}

fn names_something(run: &str) -> bool {
    // Four numbers up to 255 are an address, whatever they are written with. The parts of a
    // browser's version go higher.
    let is_address = run
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .any(|numbers| {
            let numbers = numbers.trim_matches('.');
            numbers.split('.').count() == 4 && numbers.split('.').all(|n| n.parse::<u8>().is_ok())
        });
    // A part between dots or colons, so that names of files and hosts stay.
    let is_code = run.split(['.', ':']).any(|part| {
        let digits = part.bytes().filter(u8::is_ascii_digit).count();
        part.len() >= 16 && digits > 0 || digits >= 10
    });
    is_code || is_address || is_network(run)
}

/// Whether these are the groups of an address with colons, as the chips of a network have them.
fn is_network(run: &str) -> bool {
    let groups: Vec<_> = run.trim_end_matches(':').split(':').collect();
    let is_group = |g: &&str| g.len() <= 4 && g.bytes().all(|b| b.is_ascii_hexdigit());
    groups.len() >= 4 && groups.iter().all(is_group) && run.bytes().any(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_about_private_things_are_left_out() {
        for line in [
            "Set-Cookie: a=b",
            "got an access TOKEN here",
            "the ESN is here",
            "deviceId=17",
        ] {
            assert!(clean(line).unwrap().ends_with("is left out)"), "{line}");
        }
        assert_eq!(clean("it doesn't load").unwrap(), "it doesn't load");
        assert_eq!(clean("[1:2:INFO:chromium_platform_client.cc] x"), None);
        assert_eq!(clean("  \n"), None);
    }

    #[test]
    fn addresses_lose_their_questions_and_codes_go() {
        let line = r#"load "https://a.example/tv/index.html?who=me&x=1" done"#;
        assert_eq!(
            clean(line).unwrap(),
            r#"load "https://a.example/tv/index.html?…" done"#
        );
        for code in [
            "4b1d8c0e9f2a47d3b6a1c5e8f0d29a7b",
            "550e8400-e29b-41d4-a716-446655440000",
            "00:11:22:aa:bb:cc",
            "192.168.2.17",
            "10.0.0.5:8060",
            "address=10.0.0.5",
            "123456789012",
        ] {
            assert_eq!(clean(&format!("id {code} end")).unwrap(), "id … end");
        }
        let source =
            r#"CONSOLE(5)] "started", source: https://a.example/x.html?deviceID=17&model=2 (5)"#;
        assert_eq!(
            clean(source).unwrap(),
            r#"CONSOLE(5)] "started", source: https://a.example/x.html?… (5)"#
        );
        let plain = "Chrome/72.0.3626.121 CONSOLE(52) error 7036 at player.min.js:120 https://atv-ext.amazon.com/a-b/index.html";
        assert_eq!(clean(plain).unwrap(), plain);
    }

    #[test]
    fn the_file_ends_at_its_size_and_the_browser_is_read_on() {
        let long = "x ".repeat(3000);
        let mut input = format!("{long}tail\nnext\n");
        input.push_str(&"line of words\n".repeat(MOST / 10));
        let mut output = Vec::new();
        keep(input.as_bytes(), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(!text.contains("tail") && text.contains("\nnext\n"));
        assert!(text.ends_with("(no more room)\n") && text.len() <= MOST + 16);
    }
}
