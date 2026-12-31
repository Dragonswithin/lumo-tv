// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV answers the page of a service, outside the cage: a small server on the TV itself,
//! where the pages for this TV look for their helper script.
//!
//! - `answers.js`, Lumo's own script, with the few facts about the TV in it. The facts are read from
//!   the TV's files when a page starts, and are never logged. Nothing is made up: a version that
//!   cannot be read is left empty.
//! - An empty script for the maker's screen reader, which Lumo does not have.
//! - Nothing else. What was asked for is logged by its path alone, without what came after it, so
//!   that a missing answer is noticed.
//!
//! The serial number is not among the facts, nor is any address of the TV. The pages are old and may
//! be anybody's by now, so this reads no file for a request and never turns a path into one.
use std::fs;
use std::io::{Read, Result, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::thread;
use std::time::Duration;

/// The port of the helper script, and those where the pages for this TV ask questions.
const PORTS: [u16; 4] = [12345, 7346, 9001, UNSERVED];
/// Where a helper of Amazon's ran beside the original's browser. Lumo has none: a connection there
/// is only noted and closed.
const UNSERVED: u16 = 4567;
const SCRIPT: &str = "/scfs/cl/js/vizio-companion-lib.js";
const SCREEN_READER: &str = "/scfs/chromevox/js/chromevox.js";
/// The only TV that Lumo is for, and the year it came out.
const MODEL: &str = "M60-D1";
const YEAR: u32 = 2016;
/// Where the TV's first system says its own version, and the browser's image its version.
/// The first file is on the original system partition, see `lumo_line::streaming::original`.
const FIRMWARE: (&str, &str) = ("build.prop", "ro.build.version.incremental");
const BROWSER: (&str, &str) = ("/data/Demo/apps/conjure.sx7.img.ver", "APP_VER");

/// The two versions, each empty if it cannot be read.
pub struct Versions {
    pub firmware: String,
    pub browser: String,
}

impl Versions {
    /// Call this before `shut_in` covers the folders.
    pub fn read() -> Self {
        let value = |(file, name): (&str, &str)| {
            // A whole path, such as that of `BROWSER`, stays as it is.
            let file = Path::new(lumo_line::streaming::original()).join(file);
            let text = fs::read(file).unwrap_or_default();
            version(&String::from_utf8_lossy(&text), name)
        };
        Self {
            firmware: value(FIRMWARE),
            browser: value(BROWSER),
        }
    }

    /// The words that the browser adds to the name it gives every website, as it did in the TV's
    /// first system, so that a service knows which browser and TV it has. None without both
    /// versions.
    pub fn user_agent(&self) -> Option<String> {
        let Self { firmware, browser } = self;
        (!firmware.is_empty() && !browser.is_empty())
            .then(|| format!(" VIZIO SmartCast(Conjure/{browser} FW/{firmware} Model/{MODEL})"))
    }
}

/// The value of a line `name=value`. Only the signs of a version, because it goes into a script.
fn version(text: &str, name: &str) -> String {
    let value = text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key == name).then(|| value.trim_matches(|sign: char| !sign.is_ascii_graphic()))
    });
    let fits = |sign: char| sign.is_ascii_alphanumeric() || ".-_".contains(sign);
    let value = value.filter(|it| it.len() <= 64 && it.chars().all(fits));
    value.unwrap_or_default().into()
}

/// How the TV is connected, in the words that the pages look for, or empty. `routes` is the kernel's
/// table, where the way out has only zeros for its destination.
fn network(routes: &str) -> &'static str {
    let mut out = routes.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let name = fields.next()?;
        (fields.next()? == "00000000").then_some(name)
    });
    match out.next() {
        Some(name) if name.starts_with("eth") => "Wired",
        Some(_) => "Wireless",
        None => "",
    }
}

/// `lumo-streaming answers FIRMWARE`: answer on the loopback until somebody ends this process. It is
/// one of its own, because the launcher cannot start threads once the browser's namespace is there.
pub fn run(firmware: &str) -> Result<()> {
    let network = network(&fs::read_to_string("/proc/net/route").unwrap_or_default());
    let tv = format!(
        r#"{{"model": "{MODEL}", "year": {YEAR}, "firmware": "{firmware}", "network": "{network}"}}"#
    );
    let script = include_str!("answers.js").replace("__TV__", &tv);
    let mut servers = Vec::new();
    for port in PORTS {
        let both: [SocketAddr; 2] = [
            (Ipv4Addr::LOCALHOST, port).into(),
            (Ipv6Addr::LOCALHOST, port).into(),
        ];
        for address in both {
            match TcpListener::bind(address) {
                Ok(server) => servers.push((server, port)),
                Err(error) => eprintln!("lumo-streaming: no answers at {address}: {error}"),
            }
        }
    }
    crate::cage::change_user(crate::cage::ANSWERING)?;
    crate::cage::end_with_parent()?;
    let threads: Vec<_> = servers
        .into_iter()
        .map(|(server, port)| {
            let script = script.clone();
            thread::spawn(move || {
                for asked in server.incoming().flatten() {
                    // A page that hangs up early is its own matter.
                    let _ = serve(asked, port, &script);
                }
            })
        })
        .collect();
    for thread in threads {
        let _ = thread.join();
    }
    Ok(())
}

fn serve(mut asked: TcpStream, port: u16, script: &str) -> Result<()> {
    let patience = Some(Duration::from_secs(1));
    asked.set_read_timeout(patience)?;
    asked.set_write_timeout(patience)?;
    if port == UNSERVED {
        say(&format!("a page connected to port {port}"));
        return Ok(());
    }
    let mut request = [0; 1024];
    let count = asked.read(&mut request)?;
    let (method, path) = first_line(&request[..count]);
    let body = match path {
        SCRIPT if method == "GET" => Some(script),
        SCREEN_READER if method == "GET" => Some(""),
        _ => None,
    };
    let Some(body) = body else {
        say(&format!("a page asked port {port} for {method} {path}"));
        return asked.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    write!(
        asked,
        // Some pages only take a script that says who may read it. This one tells nothing secret.
        "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// One line in one write, because the kernel's log takes each write as a message.
fn say(text: &str) {
    let line = format!("lumo-streaming: {text}\n");
    // Nobody can be told that telling failed.
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// The method and the path of a request, without what comes after `?`. Only visible signs, and not
/// more than a line of the log should have.
fn first_line(request: &[u8]) -> (&str, &str) {
    let end = request.iter().position(|sign| !(32..127).contains(sign));
    let line = std::str::from_utf8(&request[..end.unwrap_or(request.len())]).unwrap_or_default();
    let mut words = line.split(' ');
    let method = words.next().unwrap_or_default();
    let path = words.next().unwrap_or_default();
    let path = path.split(['?', '#']).next().unwrap_or_default();
    (&method[..method.len().min(8)], &path[..path.len().min(100)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_from_its_line_and_nothing_else_is_taken() {
        let text = "A=1\nAPP_VER=SX7A-4.6.419.12          \0\0\nB=2";
        assert_eq!(version(text, "APP_VER"), "SX7A-4.6.419.12");
        assert_eq!(version("APP_VER=\"};alert(1)", "APP_VER"), "");
        assert_eq!(version("", "APP_VER"), "");
    }

    #[test]
    fn the_kind_of_network_is_that_of_the_way_out() {
        let head = "Iface\tDestination\tGateway\n";
        let near = "eth0\t0001A8C0\t00000000\n";
        assert_eq!(network(head), "");
        assert_eq!(network(&format!("{head}{near}")), "");
        let out = |name| format!("{head}{near}{name}\t00000000\t0101A8C0\n");
        assert_eq!(network(&out("mlan0")), "Wireless");
        assert_eq!(network(&out("eth0")), "Wired");
    }

    #[test]
    fn the_log_gets_the_path_without_the_values() {
        let request = b"GET /app/store/get?key=secret HTTP/1.1\r\nHost: localhost\r\n\r\n";
        assert_eq!(first_line(request), ("GET", "/app/store/get"));
        assert_eq!(first_line(b"\x16\x03\x01"), ("", ""));
    }

    #[test]
    fn the_name_of_the_browser_needs_both_versions() {
        let mut versions = Versions {
            firmware: "1.2".into(),
            browser: String::new(),
        };
        assert_eq!(versions.user_agent(), None);
        versions.browser = "3.4".into();
        let expected = " VIZIO SmartCast(Conjure/3.4 FW/1.2 Model/M60-D1)";
        assert_eq!(versions.user_agent().as_deref(), Some(expected));
    }
}
