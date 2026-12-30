// SPDX-License-Identifier: GPL-2.0-or-later
//! Stands in for the browser's window in a private ARM guest, to check real tabs with real
//! relays. Never for a TV. Everything behind the window is the present code: `Broker`, the
//! tab's child, the launcher, WebKit and `network::Keeper`. The other side of the cable has
//! the websites, see `tools/desktop_web.sh` in lumo-tv-vizio.
//!
//! `sites ENGINE` opens the installed image and takes the engine from the folder ENGINE in
//! it. Each line of standard input is an order, and the end of the input ends everything:
//!
//!     permit 0|1|3        nothing, the Internet, or also the home
//!     wants               whether a page has asked for it since the last time
//!     open SLOT           the start page. `SLOT LIVE` is the answer
//!     close SLOT
//!     go SLOT TEXT        what somebody types into the address field
//!     send SLOT TAG       BACK, FWRD, RELD or STOP
//!     click SLOT X Y
//!     pixel SLOT X Y      the color there in the last picture
//!     inside              every network of the tabs: interfaces, sockets and their owners
//!     raw HEX             these bytes for the relay, from inside the tab's network
//!     port NUMBER         whether anything listens there on the tab's loopback
//!     canary              how many connections came to `CANARY` of the TV, with one of its own
//!     clock SECONDS       moves the TV's clock by that much, and says the new time
//!
//! What the window hears from a page comes out as `SLOT TAG NUMBER TEXT`.
use lumo_desktop::browser::{self, Broker, NET_UID, Parts, UI_UID};
use lumo_desktop::network::{Access, Keeper};
use lumo_desktop::session::{self, BROWSER_SESSION_MIB, Folders, Session};
use lumo_desktop::store::{FOLDER, Store};
use lumo_desktop::{home, place::Place};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fs::{self, File};
use std::io::{self, Error, ErrorKind, Read, Result, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

const RELAY: u16 = 1080;
const CANARY: u16 = 8099;
const START: u8 = 5;
const SIZE: (u16, u16) = (640, 400);
const HEAD: usize = 24;

fn say(text: &str) {
    let _ = writeln!(io::stdout().lock(), "{text}");
}

fn wrong(text: impl ToString) -> Error {
    Error::other(text.to_string())
}

/// One message and the open file beside it. No bytes mean that the other side has ended.
fn receive(socket: &UnixStream, bytes: &mut [u8]) -> Result<(usize, Option<OwnedFd>)> {
    let mut data = libc::iovec {
        iov_base: bytes.as_mut_ptr().cast(),
        iov_len: bytes.len(),
    };
    let mut control = [0usize; 8];
    // SAFETY: both buffers live until recvmsg has returned, and `control` is aligned for a
    // cmsghdr. The kernel has just made the descriptor for this process.
    unsafe {
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &mut data;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = size_of_val(&control) as _;
        let flags = libc::MSG_CMSG_CLOEXEC | libc::MSG_DONTWAIT;
        let n = libc::recvmsg(socket.as_raw_fd(), &mut message, flags);
        if n < 0 {
            return Err(Error::last_os_error());
        }
        let head = libc::CMSG_FIRSTHDR(&message);
        let file = (!head.is_null() && (*head).cmsg_type == libc::SCM_RIGHTS).then(|| {
            OwnedFd::from_raw_fd(libc::CMSG_DATA(head).cast::<libc::c_int>().read_unaligned())
        });
        Ok((n as usize, file))
    }
}

/// `Header` of desktop-view.c.
fn message(tag: &str, places: [u16; 4], seq: u32, text: &str) -> Vec<u8> {
    let mut bytes = tag.as_bytes().to_vec();
    bytes.resize(4, b' ');
    bytes.extend(places.iter().flat_map(|n| n.to_ne_bytes()));
    for number in [seq, text.len() as u32, 0] {
        bytes.extend(number.to_ne_bytes());
    }
    bytes.extend(text.bytes());
    bytes
}

#[derive(Default)]
struct Tab {
    turn: u8,
    page: Option<UnixStream>,
    picture: Option<File>,
}

impl Tab {
    fn tell(&self, bytes: &[u8]) -> Result<()> {
        let page = self.page.as_ref().ok_or(ErrorKind::NotConnected)?;
        lumo_line::desktop::send_file(page, bytes, None)
    }

    /// False once the page has ended.
    fn hear(&mut self, slot: u8) -> Result<bool> {
        let mut bytes = vec![0; HEAD + 65536];
        let page = self.page.as_ref().ok_or(ErrorKind::NotConnected)?;
        let (n, file) = match receive(page, &mut bytes) {
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(true),
            Err(e) if e.kind() == ErrorKind::ConnectionReset => (0, None),
            other => other?,
        };
        if n == 0 {
            return Ok(false);
        }
        let (tag, number) = (&bytes[..4], |at: usize| {
            u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap())
        });
        match tag {
            b"FILE" if n == HEAD => self.picture = file.map(File::from),
            b"RECT" if n == HEAD => self.tell(&message("SEEN", [0; 4], number(12), ""))?,
            _ if n >= HEAD && number(16) as usize == n - HEAD => say(&format!(
                "{slot} {} {} {}",
                String::from_utf8_lossy(tag),
                number(20),
                String::from_utf8_lossy(&bytes[HEAD..n])
            )),
            // role-check.c of the emulator's repository writes lines of text.
            _ => say(String::from_utf8_lossy(&bytes[..n]).trim_end()),
        }
        Ok(true)
    }
}

struct Process {
    id: String,
    user: u32,
    name: String,
}

fn processes() -> Vec<Process> {
    let list = fs::read_dir("/proc").into_iter().flatten().flatten();
    let known = list.filter_map(|entry| {
        // `self` is one of them a second time.
        entry.file_name().to_str()?.parse::<u32>().ok()?;
        let status = fs::read_to_string(entry.path().join("status")).ok()?;
        let field = |name: &str| {
            let rest = status.lines().find_map(|line| line.strip_prefix(name))?;
            rest.split_whitespace().next()
        };
        Some(Process {
            id: entry.file_name().into_string().ok()?,
            user: field("Uid:")?.parse().ok()?,
            name: field("Name:")?.to_owned(),
        })
    });
    known.collect()
}

/// Runs `job` on a thread in the network of this process.
fn within<T: Send>(process: &str, job: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    let network = File::open(format!("/proc/{process}/ns/net"))?;
    thread::scope(|scope| {
        let there = scope.spawn(|| {
            // SAFETY: only this thread changes its network.
            match unsafe { libc::setns(network.as_raw_fd(), libc::CLONE_NEWNET) } {
                0 => job(),
                _ => Err(Error::last_os_error()),
            }
        });
        there.join().map_err(|_| wrong("a thread has ended"))?
    })
}

/// The network of the tab's network process, which is the tab's own.
fn in_tab<T: Send>(job: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    let all = processes();
    let net = all.iter().find(|process| process.user == NET_UID);
    within(&net.ok_or(ErrorKind::NotFound)?.id, job)
}

/// Each interface of this thread's network with its addresses, and whether it is up.
fn interfaces() -> Result<Vec<String>> {
    let mut found: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
    let mut first = std::ptr::null_mut();
    // SAFETY: the list is read before it is released, and each address has the family's size.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return Err(Error::last_os_error());
        }
        let mut next = first;
        while let Some(one) = next.as_ref() {
            let name = CStr::from_ptr(one.ifa_name).to_string_lossy().into_owned();
            let entry = found.entry(name).or_default();
            entry.0 |= one.ifa_flags & libc::IFF_UP as u32 != 0;
            match one.ifa_addr.as_ref().map(|a| i32::from(a.sa_family)) {
                Some(libc::AF_INET) => {
                    let address = &*one.ifa_addr.cast::<libc::sockaddr_in>();
                    let address = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
                    entry.1.push(address.to_string());
                }
                Some(libc::AF_INET6) => {
                    let address = &*one.ifa_addr.cast::<libc::sockaddr_in6>();
                    let address = Ipv6Addr::from(address.sin6_addr.s6_addr);
                    entry.1.push(address.to_string());
                }
                _ => {}
            }
            next = one.ifa_next;
        }
        libc::freeifaddrs(first);
    }
    let show = |(name, (up, addresses)): (String, (bool, Vec<String>))| {
        format!(
            "{name}:{}:{}",
            if up { "up" } else { "down" },
            addresses.join(",")
        )
    };
    Ok(found.into_iter().map(show).collect())
}

/// All processes that have this socket open, as users and names.
fn holders(all: &[Process], socket: &str) -> Vec<String> {
    let wanted = format!("socket:[{socket}]");
    let has = |process: &&Process| {
        let files = fs::read_dir(format!("/proc/{}/fd", process.id));
        let mut files = files.into_iter().flatten().flatten();
        files.any(|f| fs::read_link(f.path()).is_ok_and(|to| to.as_os_str() == wanted.as_str()))
    };
    let show = |process: &Process| format!("{}={}", process.user, process.name);
    all.iter().filter(has).map(show).collect()
}

fn inside() -> Result<()> {
    let all = processes();
    let mut networks: BTreeMap<_, Vec<&Process>> = BTreeMap::new();
    for process in all.iter().filter(|p| (UI_UID..=NET_UID).contains(&p.user)) {
        let network = fs::read_link(format!("/proc/{}/ns/net", process.id))?;
        networks.entry(network).or_default().push(process);
    }
    let own = fs::read_link("/proc/self/ns/net")?;
    for (network, members) in &networks {
        let mut users: Vec<_> = members
            .iter()
            .map(|p| format!("{}={}", p.user, p.name))
            .collect();
        users.sort();
        let (first, shared) = (&members[0].id, *network == own);
        let up = within(first, interfaces)?;
        say(&format!(
            "network {} shared {shared} interfaces {}",
            users.join(","),
            up.join(" ")
        ));
        let read = |file: &str| fs::read_to_string(format!("/proc/{first}/net/{file}"));
        say(&format!(
            "  routes {}",
            read("route")?.lines().skip(1).count()
        ));
        for kind in ["tcp", "tcp6", "udp", "udp6", "raw", "raw6"] {
            // A kernel without IPv6 has no such file.
            for line in read(kind).unwrap_or_default().lines().skip(1) {
                let words: Vec<_> = line.split_whitespace().collect();
                // 0A listens. Finished connections (06) belong to nobody any more.
                if !kind.starts_with("tcp") || words[3] == "0A" {
                    let (user, socket) = (words[7], words[9]);
                    let who = holders(&all, socket);
                    say(&format!(
                        "  {kind} {} made by {user} held by {who:?}",
                        words[1]
                    ));
                }
            }
        }
        for line in read("unix")?.lines().skip(1) {
            let words: Vec<_> = line.split_whitespace().collect();
            // The flag means that it listens. The names of files belong to a mount, those
            // with an @ to the network.
            if let Some(name) = words.get(7).filter(|name| name.starts_with('@')) {
                say(&format!(
                    "  unix {name} held by {:?}",
                    holders(&all, words[6])
                ));
            }
        }
    }
    say(&format!("inside {}", networks.len()));
    Ok(())
}

/// What the relay answers to these bytes, until it closes the connection.
fn raw(hex: &str) -> Result<String> {
    let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok())
        .collect();
    let bytes = bytes.ok_or(ErrorKind::InvalidInput)?;
    in_tab(move || {
        let begin = Instant::now();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, RELAY))?;
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        let sent = stream.write_all(&bytes);
        let mut answer = vec![];
        let end = match stream.read_to_end(&mut answer) {
            Ok(_) => "closed".to_owned(),
            Err(e) if e.kind() == ErrorKind::ConnectionReset => "closed".to_owned(),
            Err(e) => format!("{:?}", e.kind()),
        };
        let answer: String = answer.iter().map(|byte| format!("{byte:02x}")).collect();
        let time = begin.elapsed().as_millis();
        Ok(format!(
            "{end} sent {} answer {answer:?} ms {time}",
            sent.is_ok()
        ))
    })
}

/// The new time, in seconds since 1970.
fn clock(by: &str) -> Result<String> {
    // SAFETY: both calls use only this value.
    unsafe {
        let mut now: libc::timeval = std::mem::zeroed();
        libc::gettimeofday(&mut now, std::ptr::null_mut());
        let mut change = now;
        change.tv_sec = by.parse().map_err(wrong)?;
        now.tv_sec += change.tv_sec;
        match change.tv_sec == 0 || libc::settimeofday(&now, std::ptr::null()) == 0 {
            true => Ok(now.tv_sec.to_string()),
            false => Err(Error::last_os_error()),
        }
    }
}

struct Window<'a> {
    broker: Broker<'a>,
    network: &'a Keeper,
    /// The end that the real window has as its standard input.
    toolbar: UnixStream,
    tabs: BTreeMap<u8, Tab>,
    canary: TcpListener,
}

impl Window<'_> {
    fn order(&mut self, line: &str) -> Result<()> {
        let words: Vec<_> = line.split_whitespace().collect();
        let slot = || -> Result<u8> { words[1].parse().map_err(wrong) };
        let place = |at: usize| -> Result<u16> { words[at].parse().map_err(wrong) };
        match (words.first().copied().unwrap_or(""), words.len()) {
            ("permit", 2) => {
                self.network.allow(match words[1] {
                    "0" => Access::Nothing,
                    "1" => Access::Internet,
                    "3" => Access::InternetAndHome,
                    _ => return Err(ErrorKind::InvalidInput.into()),
                })?;
                say(line);
            }
            ("wants", 1) => say(&format!("wants {}", self.broker.wants_internet())),
            ("open", 2) => {
                let tab = self.tabs.entry(slot()?).or_default();
                tab.turn = tab.turn.wrapping_add(1);
                self.toolbar.write_all(&[b'O', slot()?, tab.turn, START])?;
            }
            ("close", 2) => {
                let tab = self.tabs.get_mut(&slot()?).ok_or(ErrorKind::NotFound)?;
                self.toolbar.write_all(&[b'C', slot()?, tab.turn, 0])?;
                (tab.page, tab.picture) = (None, None);
                say(line);
            }
            ("go", 3..) => {
                let text = line.splitn(3, ' ').nth(2).unwrap_or("");
                self.tab(slot()?)?.tell(&message("OPEN", [0; 4], 0, text))?;
            }
            ("send", 3) => self.tab(slot()?)?.tell(&message(words[2], [0; 4], 0, ""))?,
            ("click", 4) => {
                let at = [place(2)?, place(3)?, 0, 0];
                for tag in ["MOVE", "DOWN", "UP"] {
                    self.tab(slot()?)?.tell(&message(tag, at, 0, ""))?;
                }
            }
            ("pixel", 4) => {
                let picture = &self.tab(slot()?)?.picture;
                let at = (u64::from(place(3)?) * u64::from(SIZE.0) + u64::from(place(2)?)) * 4;
                let mut color = [0; 4];
                picture
                    .as_ref()
                    .ok_or(ErrorKind::NotFound)?
                    .read_exact_at(&mut color, at)?;
                say(&format!(
                    "pixel {:06x}",
                    u32::from_le_bytes(color) & 0xff_ffff
                ));
            }
            ("inside", 1) => inside()?,
            ("raw", 2) => say(&format!("raw {}", raw(words[1])?)),
            ("port", 2) => {
                let port = place(1)?;
                let found = in_tab(move || TcpStream::connect((Ipv4Addr::LOCALHOST, port)));
                say(&format!(
                    "port {port} {}",
                    if found.is_ok() { "open" } else { "nothing" }
                ));
            }
            ("canary", 1) => {
                let _own = TcpStream::connect((IpAddr::from(Ipv4Addr::LOCALHOST), CANARY))?;
                let mut count = 0;
                while self.canary.accept().is_ok() {
                    count += 1;
                }
                say(&format!("canary {count}"));
            }
            ("clock", 2) => say(&format!("clock {}", clock(words[1])?)),
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
        Ok(())
    }

    fn tab(&self, slot: u8) -> Result<&Tab> {
        self.tabs.get(&slot).ok_or(ErrorKind::NotFound.into())
    }

    /// A reply of `Broker`, see `toolbar`.
    fn reply(&mut self) -> Result<()> {
        let mut bytes = [0; 6];
        let (n, file) = receive(&self.toolbar, &mut bytes)?;
        let tab = self.tabs.get_mut(&bytes[0]).ok_or(ErrorKind::NotFound)?;
        if n != bytes.len() || tab.turn != bytes[1] {
            return Err(wrong(format!("an unknown reply {bytes:?}")));
        }
        tab.page = file.map(UnixStream::from);
        if tab.page.is_some() {
            tab.tell(&message("SIZE", [0, 0, SIZE.0, SIZE.1], 0, ""))?;
        }
        say(&format!(
            "{} {}",
            bytes[0],
            String::from_utf8_lossy(&bytes[2..])
        ));
        Ok(())
    }

    /// Until the standard input ends.
    fn run(&mut self) -> Result<()> {
        let watch = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut typed = vec![];
        loop {
            let mut list = vec![watch(0), watch(self.toolbar.as_raw_fd())];
            let open = |(slot, tab): (&u8, &Tab)| Some((*slot, tab.page.as_ref()?.as_raw_fd()));
            let pages: Vec<_> = self.tabs.iter().filter_map(open).collect();
            list.extend(pages.iter().map(|(_, fd)| watch(*fd)));
            self.broker.watch(&mut list);
            let left = |due: Instant| due.saturating_duration_since(Instant::now()).as_millis();
            let wait = self
                .broker
                .due()
                .map_or(200, |due| left(due).min(200) as i32 + 1);
            // SAFETY: poll writes only to this list.
            unsafe { libc::poll(list.as_mut_ptr(), list.len() as _, wait) };
            for (at, (slot, _)) in pages.iter().enumerate() {
                let tab = self.tabs.get_mut(slot).ok_or(ErrorKind::NotFound)?;
                if list[2 + at].revents != 0 && !tab.hear(*slot)? {
                    (tab.page, tab.picture) = (None, None);
                    say(&format!("{slot} over"));
                }
            }
            if list[1].revents != 0 {
                self.reply()?;
            }
            if list[0].revents != 0 {
                let mut bytes = [0; 4096];
                let n = io::stdin().read(&mut bytes)?;
                if n == 0 {
                    return Ok(());
                }
                typed.extend(&bytes[..n]);
                while let Some(end) = typed.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<_> = typed.drain(..=end).collect();
                    let line = String::from_utf8_lossy(&line).trim_end().to_owned();
                    if let Err(error) = self.order(&line) {
                        say(&format!("fault {line}: {error}"));
                    }
                }
            }
            self.broker.serve()?;
        }
    }
}

fn main() -> Result<()> {
    session::supervise()?;
    browser::supervise()?;
    let engine = std::env::args().nth(1).ok_or(ErrorKind::InvalidInput)?;
    let store = Store::open(Path::new(FOLDER)).map_err(wrong)?;
    let image = store.image().map_err(wrong)?;
    let home = home::open(store.folder()).map_err(wrong)?;
    let place = Place::make(&store, &image, home).map_err(wrong)?;
    let (root, disk) = (place.image(), place.disk());
    let folders = Folders {
        root: &root,
        disk: &disk,
    };
    // No desktop is needed, only its groups and its user.
    let idle = ["/bin/bash", "-c", "read -r line"];
    let mut session = Session::spawn(folders, BROWSER_SESSION_MIB, &idle)?;
    let canary = TcpListener::bind((Ipv6Addr::UNSPECIFIED, CANARY))?;
    canary.set_nonblocking(true)?;
    let (engine, keep) = (root.join(engine), disk.join("browser"));
    let result = {
        let network = Keeper::start()?;
        let (toolbar, theirs) = UnixStream::pair()?;
        let parts = Parts {
            engine: &engine,
            pages: &root.join("usr/share/lumo-browser"),
            keep: &keep,
            network: &network,
        };
        let mut window = Window {
            broker: Broker::new(&session, parts, theirs),
            network: &network,
            toolbar,
            tabs: BTreeMap::new(),
            canary,
        };
        say("ready");
        window.run()
    };
    let left = processes();
    let left = left.iter().filter(|p| (UI_UID..=NET_UID).contains(&p.user));
    say(&format!("left {}", left.count()));
    session.stop()?;
    drop(session);
    place.close()?;
    result
}
