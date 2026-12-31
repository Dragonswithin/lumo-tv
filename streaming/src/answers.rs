// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV answers the page of a service, outside the cage: a small server on the TV itself,
//! where the pages for this TV look for their helper script.
//!
//! - `answers.js`, Lumo's own script, with the few facts about the TV in it. The version comes from
//!   `lumo_line::marks` and is left empty if it cannot be read. The facts are never logged.
//! - An empty script for the maker's screen reader, which Lumo does not have.
//! - Nothing else. What was asked for is logged by its path alone, without what came after it, so
//!   that a missing answer is noticed.
//!
//! `lumo-web` runs this beside its engine too, see `web/src/service.rs`, so that both browsers of the
//! TV give the same answers.
//!
//! The serial number is not among the facts, nor is any address of the TV. The pages are old and may
//! be anybody's by now, so this reads no file for a request and never turns a path into one.
//!
//! For four services the script also has the number of this TV, which comes over the standard input,
//! see `lumo_line::streaming::device`. A page of theirs loads it as a plain script, and then it can run it
//! but not read it. Whoever could read it gets the script without the number: a request that names its
//! origin, or one that came here under another name than the TV's own. In the script itself only the
//! service's own hosts find the number. A program on the TV that isn't the browser of this visit gets none
//! either, which the kernel's table of connections shows. Of such a visit no line of the log has a word with a digit in
//! it, because the number always has some.
use lumo_line::marks::MODEL;
use lumo_line::streaming::device::{self, Given};
use std::fs;
use std::io::{Read, Result, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

/// The port of the helper script, and those where the pages for this TV ask questions.
const PORTS: [u16; 4] = [12345, 7346, 9001, UNSERVED];
/// Where a helper of Amazon's ran beside the original's browser. Only Prime Video gets it, see
/// `amazon`. Everywhere else a connection there is noted and closed.
const UNSERVED: u16 = 4567;
const SCRIPT: &str = "/scfs/cl/js/vizio-companion-lib.js";
const SCREEN_READER: &str = "/scfs/chromevox/js/chromevox.js";
/// The word for a visit with Amazon's server.
pub const AMAZON: &str = "amazon";
/// How much of a path a line of the log has.
const LONGEST_PATH: usize = 100;
/// The names under which the pages know this server.
const LOCAL: [&str; 2] = ["localhost", "127.0.0.1"];
/// The most of a request that is read.
const REQUEST: usize = 8192;
/// The year this TV came out.
const YEAR: u32 = 2016;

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

/// The script for everybody, and the one with the number for a service that may have it.
#[derive(Clone)]
struct Scripts {
    plain: String,
    numbered: Option<(u32, String)>,
}

impl Scripts {
    fn new(tv: &str, given: Option<&Given>) -> Self {
        let source = include_str!("answers.js").replace("__TV__", tv);
        let with = |device: &str| source.replace("__DEVICE__", device);
        // Neither a host nor the number has a sign that could end its text.
        let numbered = given.map(|given| {
            let (hosts, number) = (given.hosts.join("\",\""), given.number.as_str());
            let given_here = format!(r#"{{"hosts":["{hosts}"],"number":"{number}"}}"#);
            (given.user, with(&given_here))
        });
        Self {
            plain: with("null"),
            numbered,
        }
    }

    /// The whole answer to a request for the script. `asks` finds out whose program it comes from.
    fn answer(&self, request: &[u8], asks: impl Fn() -> Option<u32>) -> String {
        match &self.numbered {
            Some((user, script)) if is_plain_load(request) && asks() == Some(*user) => {
                found(script, "")
            }
            // Some pages only take a script that says who may read it. This one tells nothing secret.
            _ => found(&self.plain, "Access-Control-Allow-Origin: *\r\n"),
        }
    }
}

/// `lumo-streaming answers FIRMWARE [amazon] [device]`: answer on the loopback until somebody ends this
/// process. It is one of its own, because the launcher cannot start threads once the browser's namespace is
/// there. With `device`, the standard input has what `device::start` sends.
pub fn run(args: &[String]) -> Result<()> {
    let firmware = args.first().map_or("", String::as_str);
    let has = |word| args.iter().skip(1).any(|arg| arg == word);
    let is_amazon_there = has(AMAZON);
    let given = has(device::WORD)
        .then(|| Given::hear(std::io::stdin().lock()))
        .flatten();
    let network = network(&fs::read_to_string("/proc/net/route").unwrap_or_default());
    let tv = format!(
        r#"{{"model": "{MODEL}", "year": {YEAR}, "firmware": "{firmware}", "network": "{network}"}}"#
    );
    let scripts = Scripts::new(&tv, given.as_ref());
    drop(given);
    let mut servers = Vec::new();
    // Where Amazon's server is, its door has that port.
    for port in PORTS
        .into_iter()
        .filter(|port| !(is_amazon_there && *port == UNSERVED))
    {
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
            let scripts = scripts.clone();
            thread::spawn(move || {
                for asked in server.incoming().flatten() {
                    // A page that hangs up early is its own matter.
                    let _ = serve(asked, port, &scripts);
                }
            })
        })
        .collect();
    for thread in threads {
        let _ = thread.join();
    }
    Ok(())
}

fn serve(mut asked: TcpStream, port: u16, scripts: &Scripts) -> Result<()> {
    let patience = Some(Duration::from_secs(1));
    asked.set_read_timeout(patience)?;
    asked.set_write_timeout(patience)?;
    if port == UNSERVED {
        say(&format!("a page connected to port {port}"));
        return Ok(());
    }
    let request = read(&mut asked)?;
    let answer = match first_line(&request) {
        ("GET", SCRIPT) => scripts.answer(&request, || who_asks(&asked)),
        ("GET", SCREEN_READER) => found("", "Access-Control-Allow-Origin: *\r\n"),
        (method, path) => {
            say(&missing(port, method, path, scripts.numbered.is_some()));
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
        }
    };
    asked.write_all(answer.as_bytes())
}

fn found(script: &str, more: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\n\
         {more}Cache-Control: no-store\r\nConnection: close\r\n\r\n{script}",
        script.len()
    )
}

/// The head of a request, or as much of it as comes in time.
fn read(asked: &mut TcpStream) -> Result<Vec<u8>> {
    let mut request = vec![0; REQUEST];
    let mut count = asked.read(&mut request)?;
    while count < REQUEST && !request[..count].ends_with(b"\r\n\r\n") {
        match asked.read(&mut request[count..]) {
            Ok(more) if more > 0 => count += more,
            _ => break,
        }
    }
    request.truncate(count);
    Ok(request)
}

/// The user at the other end of a connection on this TV.
fn who_asks(asked: &TcpStream) -> Option<u32> {
    let (from, to) = (asked.peer_addr().ok()?, asked.local_addr().ok()?);
    let table = if to.is_ipv4() {
        "/proc/net/tcp"
    } else {
        "/proc/net/tcp6"
    };
    owner(&fs::read_to_string(table).ok()?, from, to)
}

/// The same in a table of the kernel, whose rows have both ends, as their owner sees them, and in the
/// eighth field the owner.
fn owner(table: &str, from: SocketAddr, to: SocketAddr) -> Option<u32> {
    let ends = [from, to].map(|end| {
        let word = |bytes: &[u8]| {
            let word = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            format!("{word:08X}")
        };
        let place: String = match end.ip() {
            IpAddr::V4(ip) => word(&ip.octets()),
            IpAddr::V6(ip) => ip.octets().chunks(4).map(word).collect(),
        };
        format!("{place}:{:04X}", end.port())
    });
    table.lines().find_map(|line| {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        (fields.get(1..3)? == ends).then(|| fields.get(7)?.parse().ok())?
    })
}

/// Whether the page that asks can run the answer but not read it. A browser names the origin in every
/// request whose answer a page wants to read, unless page and server have the same name. That
/// happens only if somebody's own name leads to this TV.
fn is_plain_load(request: &[u8]) -> bool {
    let Some(head) = std::str::from_utf8(request)
        .ok()
        .and_then(|text| text.strip_suffix("\r\n\r\n"))
    else {
        return false;
    };
    let mut hosts = Vec::new();
    for line in head.split("\r\n").skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "origin" => return false,
            "host" => hosts.push(value.trim().split(':').next().unwrap_or_default()),
            _ => (),
        }
    }
    matches!(hosts[..], [host] if LOCAL.contains(&host))
}

/// The line of the log for a question without an answer.
fn missing(port: u16, method: &str, path: &str, has_number: bool) -> String {
    let is_long = path.len() >= LONGEST_PATH;
    if has_number && (is_long || format!("{method}{path}").contains(|c: char| c.is_ascii_digit())) {
        return format!("a page asked port {port} for something that is not named here");
    }
    format!("a page asked port {port} for {method} {path}")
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
    (
        &method[..method.len().min(8)],
        &path[..path.len().min(LONGEST_PATH)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Made up for the tests, and no number of any TV.
    const EXAMPLE: &str = "00000000-1111-4222-8333-444444444444";

    fn given() -> Option<Given> {
        Given::hear(format!("7\ntv.example.test\n{EXAMPLE}\n").as_bytes())
    }

    #[test]
    fn only_a_script_that_nobody_can_read_has_the_number() {
        let request = |more: &str| format!("GET {SCRIPT} HTTP/1.1\r\n{more}\r\n");
        let scripts = Scripts::new("{}", given().as_ref());
        let answer = |more: &str| scripts.answer(request(more).as_bytes(), || Some(7));
        for own in [
            "Host: localhost:12345\r\n",
            "host: 127.0.0.1:12345\r\nAccept: */*\r\n",
        ] {
            let answer = answer(own);
            assert_eq!(answer.matches(EXAMPLE).count(), 1, "{own}");
            assert!(answer.contains(r#"{"hosts":["tv.example.test"],"number":"#));
            assert!(!answer.contains("Access-Control") && !answer.contains("__"));
        }
        for other in [
            "",
            "Host: other.example:12345\r\n",
            "Host: localhost.other.example\r\n",
            "Host: localhost\r\nHost: other.example\r\n",
            "Host: localhost\r\nOrigin: https://other.example\r\n",
            "Host: localhost\r\nORIGIN: null\r\n",
            "Host: localhost\r\nOrigin : https://tv.example.test\r\n",
            "Host: localhost\r\nno header\r\n",
        ] {
            let answer = answer(other);
            assert!(!answer.contains(EXAMPLE) && answer.contains("Allow-Origin: *"));
            assert!(answer.contains("}(null));"), "{other}");
        }
        // A request that was cut could have had its origin in the rest.
        let cut = request("Host: localhost\r\nAccept: */*\r\n");
        let cut = scripts.answer(&cut.as_bytes()[..cut.len() - 2], || Some(7));
        assert!(!cut.contains(EXAMPLE));
        // Other programs on the TV, root's among them, and one that cannot be found.
        for user in [Some(0), Some(8), None] {
            let other = scripts.answer(request("Host: localhost\r\n").as_bytes(), || user);
            assert!(!other.contains(EXAMPLE));
        }
        // Every other service.
        let none = Scripts::new("{}", None);
        let none = none.answer(request("Host: localhost\r\n").as_bytes(), || Some(7));
        assert!(!none.contains(EXAMPLE) && none.contains("}(null));"));
    }

    #[test]
    fn the_kernel_says_whose_program_asks() {
        let own = lumo_line::process::user();
        for place in ["127.0.0.1:0", "[::1]:0"] {
            // Not every computer that builds Lumo has the second one.
            let Ok(server) = TcpListener::bind(place) else {
                continue;
            };
            let there = TcpStream::connect(server.local_addr().unwrap()).unwrap();
            let asked = server.accept().unwrap().0;
            assert_eq!(who_asks(&asked), Some(own), "{place}");
            let (from, to) = (asked.peer_addr().unwrap(), asked.local_addr().unwrap());
            assert_eq!(owner("", from, to), None);
            drop(there);
        }
        let row = |local: &str, other: &str, user| {
            format!("   1: {local} {other} 01 00000000:00000000 00:00000000 00000000 {user} 0 9 1")
        };
        let (from, to) = (
            "127.0.0.1:4660".parse().unwrap(),
            "127.0.0.1:12345".parse().unwrap(),
        );
        let home = format!("{:08X}", u32::from_ne_bytes([127, 0, 0, 1]));
        let (near, far) = (format!("{home}:1234"), format!("{home}:3039"));
        // The server's own end, the same numbers at another address, and then the right one.
        let table = [
            row(&far, &near, 1),
            row(&near, "0A0A0A0A:3039", 2),
            row(&near, &far, 3),
        ];
        assert_eq!(owner(&table.join("\n"), from, to), Some(3));
        assert_eq!(owner(&table[..2].join("\n"), from, to), None);
    }

    #[test]
    fn a_line_of_the_log_never_has_the_number() {
        let bare = EXAMPLE.replace('-', "");
        let long = format!("/{}{EXAMPLE}", "a".repeat(110));
        for path in [format!("/a/{EXAMPLE}"), format!("/{bare}/b"), long] {
            let request = format!("GET {path} HTTP/1.1\r\n\r\n");
            let (method, path) = first_line(request.as_bytes());
            assert!(missing(1, method, path, true).ends_with("is not named here"));
        }
        assert!(!missing(1, &EXAMPLE[..8], "/", true).contains("0000"));
        let name = "/missing/getSomething";
        assert!(missing(1, "GET", name, true).ends_with(name));
        assert!(missing(1, "GET", "/a/7", false).ends_with("GET /a/7"));
    }

    #[test]
    fn the_script_gives_the_number_to_the_pages_of_the_service_alone() {
        let has_node = std::process::Command::new("node").arg("--version").output();
        if has_node.is_err() {
            return eprintln!("warning: the script was not run, without node");
        }
        let run = |given: Option<Given>| {
            let folder = std::env::temp_dir();
            let file = folder.join(format!(
                "lumo-answers-{}-{}.js",
                std::process::id(),
                given.is_some()
            ));
            let tv = r#"{"model":"M","year":1,"firmware":"","network":""}"#;
            let scripts = Scripts::new(tv, given.as_ref());
            let script = scripts.numbered.map_or(scripts.plain, |(_, script)| script);
            fs::write(&file, script).unwrap();
            let test = concat!(env!("CARGO_MANIFEST_DIR"), "/src/test_answers.js");
            let mut node = std::process::Command::new("node");
            let end = node.arg(test).arg(&file).output().unwrap();
            fs::remove_file(file).unwrap();
            assert!(
                end.status.success(),
                "{}",
                String::from_utf8_lossy(&end.stderr)
            );
            String::from_utf8(end.stdout).unwrap()
        };
        assert_eq!(run(given()), format!("own: {EXAMPLE}\nothers: \n"));
        assert_eq!(run(None), "own: \nothers: \n");
    }
}
