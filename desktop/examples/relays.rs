// SPDX-License-Identifier: GPL-2.0-or-later
//! Stands in for the browser's tabs in a private ARM guest, to check when `network::Keeper`
//! starts and ends their relays. Never for a TV. The other side of the cable counts what
//! really arrives, see `tools/desktop_relays.sh` in lumo-tv-vizio.
//!
//! A tab here is a thread in a network of its own, in which only the loopback is up. Its page
//! speaks SOCKS5 with 127.0.0.1:1080, like WebKit. Each line of standard input is an order,
//! and the end of the input ends everything:
//!
//!     permit 0|1|3          nothing, the Internet, or also the home
//!     open TAB              a new tab with this number
//!     close TAB
//!     get TAB HOST PORT     one request. `get TAB ok|no MS TEXT` is the answer
//!     stream TAB HOST PORT  sends 64 bytes each 5 ms, until that fails
//!     fill TAB HOST PORT    sends until nothing more fits, and stays connected
//!     who                   the processes of the relays' users, and what they may do
//!     add ADDRESS PREFIX    gives the TV's cable one more address
//!     remove ADDRESS PREFIX
use lumo_desktop::network::{self, Access, HOME_UID, INTERNET_UID, Keeper, Line, dns};
use lumo_net::link::{self, Address};
use lumo_net::netlink::Netlink;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, Error, ErrorKind, Read, Result, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

const PROXY: (Ipv4Addr, u16) = (Ipv4Addr::LOCALHOST, 1080);
const PATIENCE: Duration = Duration::from_secs(30);

type Job = Box<dyn FnOnce() + Send>;

struct Tab {
    jobs: Sender<Job>,
    _line: Line,
}

/// Whoever reads this may be gone, and then nothing here matters any more.
fn say(text: &str) {
    let _ = writeln!(io::stdout().lock(), "{text}");
}

/// The threads that a job starts are in the same network as the tab.
fn open(keeper: &Keeper) -> Result<Tab> {
    let (jobs, received) = mpsc::channel::<Job>();
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        // SAFETY: only this thread changes its network.
        let alone = match unsafe { libc::unshare(libc::CLONE_NEWNET) } {
            0 => Ok(()),
            _ => Err(Error::last_os_error()),
        };
        let listener = alone.and_then(|()| {
            let mut kernel = Netlink::open(libc::NETLINK_ROUTE)?;
            link::switch(&mut kernel, link::INSIDE, true)?;
            TcpListener::bind(PROXY)
        });
        let _ = tell.send(listener);
        for job in received {
            thread::spawn(job);
        }
    });
    let listener = told.recv().map_err(|_| ErrorKind::BrokenPipe)??;
    let _line = keeper.opener().open(listener)?;
    Ok(Tab { jobs, _line })
}

/// A connection through the relay, as WebKit asks for it.
fn connect(host: &str, port: u16) -> Result<TcpStream> {
    let mut stream = TcpStream::connect(PROXY)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.write_all(&[5, 1, 0])?;
    let mut method = [0; 2];
    stream.read_exact(&mut method)?;
    let mut request = vec![5, 1, 0];
    match host.parse() {
        Ok(IpAddr::V4(address)) => {
            request.push(1);
            request.extend(address.octets());
        }
        Ok(IpAddr::V6(address)) => {
            request.push(4);
            request.extend(address.octets());
        }
        Err(_) => {
            request.extend([3, host.len() as u8]);
            request.extend(host.bytes());
        }
    }
    request.extend(port.to_be_bytes());
    stream.write_all(&request)?;
    let mut reply = [0; 10];
    stream.read_exact(&mut reply)?;
    match reply[1] {
        0 => Ok(stream),
        code => Err(Error::other(format!("the relay says {code}"))),
    }
}

fn get(host: &str, port: u16) -> Result<String> {
    let mut stream = connect(host, port)?;
    stream.write_all(b"get\n")?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

fn stream(host: &str, port: u16) -> Result<()> {
    let mut stream = connect(host, port)?;
    say("stream begins");
    stream.write_all(b"stream\n")?;
    loop {
        stream.write_all(&[b'x'; 64])?;
        thread::sleep(Duration::from_millis(5));
    }
}

fn fill(host: &str, port: u16) -> Result<()> {
    let mut stream = connect(host, port)?;
    stream.write_all(b"fill\n")?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut bytes = 0;
    while let Ok(more) = stream.write(&[b'x'; 4096]) {
        bytes += more;
    }
    say(&format!("fill has {bytes} bytes on their way"));
    // The other end never sends anything, so this waits for the end of the connection.
    stream.set_read_timeout(None)?;
    stream.read_exact(&mut [0])
}

fn who() -> Result<()> {
    let mut count = 0;
    for entry in fs::read_dir("/proc")?.flatten() {
        let path = entry.path();
        // Everything that ends in the meantime is left out.
        let read = |file: &str| fs::read_to_string(path.join(file)).unwrap_or_default();
        let status = read("status");
        let field = |name: &str| {
            let value = status.lines().find_map(|line| line.strip_prefix(name));
            value.unwrap_or("?").split_whitespace().collect::<Vec<_>>()
        };
        let users = field("Uid:");
        let known = [INTERNET_UID, HOME_UID, dns::UID].map(|user| user.to_string());
        if !known.iter().any(|user| users.contains(&user.as_str())) {
            continue;
        }
        count += 1;
        let groups: Vec<_> = read("cgroup")
            .lines()
            .filter(|line| line.contains("lumo-desktop"))
            .map(str::to_owned)
            .collect();
        let limits = read("limits");
        let files = limits
            .lines()
            .find(|line| line.starts_with("Max open files"));
        say(&format!(
            "process {} users {} groups {} {} rights {} threads {} KiB {} own {groups:?} files {} score {} words {:?}",
            entry.file_name().to_string_lossy(),
            users.join("/"),
            field("Gid:").join("/"),
            field("Groups:").join("/"),
            field("CapEff:").join(""),
            field("Threads:").join(""),
            field("VmRSS:").first().unwrap_or(&"?"),
            files
                .and_then(|line| line.split_whitespace().nth(3))
                .unwrap_or("?"),
            read("oom_score_adj").trim(),
            read("cmdline").split('\0').nth(1).unwrap_or(""),
        ));
    }
    say(&format!("who {count}"));
    Ok(())
}

/// One more address for the cable, or one less.
fn address(there: bool, address: &str, prefix: &str) -> Result<()> {
    let bad = |_| Error::from(ErrorKind::InvalidInput);
    let address = Address {
        address: address.parse().map_err(bad)?,
        prefix: prefix.parse().map_err(|_| ErrorKind::InvalidInput)?,
    };
    let mut kernel = Netlink::open(libc::NETLINK_ROUTE)?;
    let cable = link::links(&mut kernel)?
        .into_iter()
        .find(|link| link.name == "eth0");
    let index = cable.ok_or(ErrorKind::NotFound)?.index;
    if there {
        link::set_address(&mut kernel, index, address, 0)
    } else {
        link::remove_address(&mut kernel, index, address)
    }
}

fn order(words: &[&str], keeper: &Keeper, tabs: &mut BTreeMap<String, Tab>) -> Result<()> {
    match words {
        ["permit", number] => {
            keeper.allow(match *number {
                "0" => Access::Nothing,
                "1" => Access::Internet,
                "3" => Access::InternetAndHome,
                _ => return Err(ErrorKind::InvalidInput.into()),
            })?;
            say(&format!("permit {number}"));
        }
        ["open", tab] => {
            tabs.insert((*tab).into(), open(keeper)?);
            say("open");
        }
        ["close", tab] => {
            tabs.remove(*tab);
            say("close");
        }
        [what @ ("get" | "stream" | "fill"), tab, host, port] => {
            let (what, host) = ((*what).to_owned(), (*host).to_owned());
            let port = port.parse().map_err(|_| ErrorKind::InvalidInput)?;
            let name = (*tab).to_owned();
            let job = move || {
                let begin = Instant::now();
                let done = match what.as_str() {
                    "get" => get(&host, port),
                    "stream" => stream(&host, port).map(|()| String::new()),
                    _ => fill(&host, port).map(|()| String::new()),
                };
                let (good, text) = match done {
                    Ok(text) => ("ok", text),
                    Err(error) => ("no", format!("{error}")),
                };
                let time = begin.elapsed().as_millis();
                say(&format!("{what} {name} {good} {time} {text}"));
            };
            let tab = tabs.get(*tab).ok_or(ErrorKind::NotFound)?;
            tab.jobs
                .send(Box::new(job))
                .map_err(|_| ErrorKind::BrokenPipe)?;
        }
        ["who"] => who()?,
        [what @ ("add" | "remove"), new, prefix] => {
            address(*what == "add", new, prefix)?;
            say(what);
        }
        _ => return Err(ErrorKind::InvalidInput.into()),
    }
    Ok(())
}

fn main() -> Result<()> {
    network::supervise()?;
    let keeper = Keeper::start()?;
    let mut tabs = BTreeMap::new();
    say("ready");
    for line in io::stdin().lock().lines() {
        let line = line?;
        let words: Vec<_> = line.split_whitespace().collect();
        if let Err(error) = order(&words, &keeper, &mut tabs) {
            say(&format!("fault {line}: {error}"));
        }
    }
    Ok(())
}
