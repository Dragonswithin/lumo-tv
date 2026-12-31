// SPDX-License-Identifier: GPL-2.0-or-later
//! Amazon's server for Prime Video, `amazonHawaiiServer`, in a space of its own, and the two doors of it.
//!
//! The page of Prime Video asks a server on the TV at port 4567 and shows nothing without it. The
//! server is the TV's and unchanged, with its player, its media pipeline and the library that
//! describes the TV to it. For everything of the maker's that stands for hardware or a service of the
//! TV it gets `libamazon_lumo.so`, see `amazon/src/lib.rs`, which also says what it can learn.
//!
//! - It has **no network** but a loopback of its own and **no device** but `null` and `urandom`. It
//!   would listen on every interface it has, so it has none that leads anywhere. Without a second one
//!   that is up it never answers its first question, so an empty tunnel has an address, see
//!   `interfaces`. It has no file of the TV's owner and no identity, and what it prints goes nowhere.
//! - The door, `lumo-streaming amazon-door PID`, listens on the loopback of the TV for the browser
//!   and passes each connection into the server's space. Nothing else reaches the server. `talk` has a
//!   line in the log for the kinds of messages that go through it.
//! - `way` is the other door, through which the server's player fetches a film from the internet.
//! - `lumo-streaming amazon-check [FOLDER]` starts all three, asks twice what the page asks first, and says
//!   whether the server answered and kept the TV's ID empty, and whether `way` is there.
//!
//! The server plays the films of the page, not the browser, so it gets what the browser has otherwise:
//! the connection to Base, and the one to `lumo-playready` for the licences. Packets leave it as sealed
//! as they came, see `amazon/src/cast.rs`.
use crate::cage::{self, check as done, mount};
use crate::prseal;
use lumo_line::marks::MODEL;
use lumo_line::streaming::{self, AMAZON_LOG, FOLDER};
use std::fs::{self, DirBuilder, File};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};
use talk::Talk;

#[path = "amazon/talk.rs"]
mod talk;
#[path = "amazon/way.rs"]
pub mod way;

/// The words that ask for the check and for the door.
pub const CHECK: &str = "amazon-check";
pub const DOOR: &str = "amazon-door";
/// Where the page asks.
pub const PORT: u16 = 4567;
/// The users of the server and of the door. No network rule names them. That of `way` has one.
const SERVER_USER: u32 = 26212;
const DOOR_USER: u32 = 26213;
/// So many connections of the page get a line. It makes two or three.
const NOTED: u32 = 20;
/// The word for a trial of the browser that has the server too.
pub const TRIAL: &str = "amazon";
pub const PROGRAM: &str = "bin/amazon/amazonHawaiiServer";
/// What the server's library reads about this kind of TV.
pub const DESCRIPTION: &str = "misc/atsc_system.xml";
/// The TV's libraries that run as they are.
pub const LIBRARIES: [&str; 13] = [
    "libamazon_player.so",
    "libSigmaMediaPipeline.so",
    "libwebsockets.so.10",
    "libAmazonPlatform.so",
    "libTridXMLParser.so",
    "libUtility.so",
    "libcutils.so",
    "libcurl.so.4",
    "libcares.so.2",
    "libssl.so.1.0.0",
    "libcrypto.so.1.0.0",
    "libnghttp2.so.14",
    "libz.so.1",
];
/// The maker's libraries that Lumo's one library stands in for.
const STOOD_FOR: [&str; 22] = [
    "libcast_media_1.0.so",
    "libtplfconmgrClient.so",
    "libtplfavctrlClient.so",
    "libtplfsetupClient.so",
    "libtplfavClient.so",
    "libtplfTdpClient.so",
    "libtplfmuteClient.so",
    "libtplfnetClient.so",
    "libtplfcommon.so",
    "amazon_playready.so",
    "libplayready2tee.so",
    "libplatformdrm.so",
    "libarmorgate.so",
    "libarmorutil.so",
    "libllad.so",
    "librmchannel.so",
    "libgbus.so",
    "libCodecUtil.so",
    "libDslSysClient.so",
    "libdirect-1.4.so.0",
    "libfusion-1.4.so.0",
    "libfusiondale-0.1.so.2",
];
/// DirectFB itself, apart from its helpers above.
const DIRECTFB: &str = "libdirectfb-1.4.so.0";
const OURS: &str = "oem/libamazon_lumo.so";
const CHIP: &str = "/system/chip";
/// The tunnel that the kernel puts into every new network space. It has no hardware address that the
/// server could read, and nothing is at its other end.
const TUNNEL: &str = "sit0";
/// Addresses of this kind are only for examples and belong to nobody (RFC 5737).
const EXAMPLE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
/// The size of the panel, as the TV's own start script gives it to the server.
const SCREEN: [(&str, &str); 2] = [
    ("AMAZON_DPI_VIDEOSCREENWIDTH", "3840"),
    ("AMAZON_DPI_VIDEOSCREENHEIGHT", "2160"),
];
/// The TV's list of who may vouch for a server, and the folder for it.
const ROOTS: &str = "ca-certificates.crt";
const ROOTS_FOLDER: &str = "/system/etc/ssl/certs/";
/// The pieces of a film wait in the server's own memory, still sealed. Its player takes 200 MB if nobody
/// says how much, and half of the TV's 1.25 GB are free at best. This is half a minute in 4K.
const PIECES_MB: &str = "64";

/// The server and its doors. All end with this.
pub struct Amazon {
    server: Child,
    doors: [Child; 2],
}

/// Where Lumo's library looks for Base's connection for films and for the memory of their pictures. They
/// are the browser's `MEDIA` and `PICTURES`.
pub const FILMS: [libc::c_int; 2] = [5, 6];

/// What the server gets of the launcher's files.
#[derive(Default)]
pub struct Given {
    /// `FILMS`, which keep their numbers.
    pub has_films: bool,
    /// The connection to `lumo-playready`.
    pub playready: Option<OwnedFd>,
}

impl Amazon {
    pub fn end(mut self) -> Result<()> {
        for door in &mut self.doors {
            door.kill()?;
            door.wait()?;
        }
        if let Some(ended) = self.server.try_wait()? {
            eprintln!("lumo-streaming: Amazon's server had ended by itself: {ended}");
        }
        self.server.kill()?;
        self.server.wait()?;
        Ok(())
    }
}

/// Start all three, in the TV's own view of its files and its network. The port must be free.
/// `others` are the numbers of the launcher's files, which none of them may have, apart from what the
/// server is `given`. With `is_heard`, what the server prints goes to this program's standard error,
/// which only the check asks for.
pub fn start(folder: &str, given: Given, others: &[libc::c_int], is_heard: bool) -> Result<Amazon> {
    let original = Path::new(streaming::original());
    let mut files: Vec<(PathBuf, String)> = LIBRARIES
        .iter()
        .map(|name| {
            (
                original.join("lib").join(name),
                format!("/system/lib/{name}"),
            )
        })
        .collect();
    files.push((original.join(PROGRAM), format!("/system/{PROGRAM}")));
    files.push((original.join(DESCRIPTION), format!("/system/{DESCRIPTION}")));
    files.push((
        Path::new(folder).join(OURS),
        format!("{CHIP}/libamazon_lumo.so"),
    ));
    if let Some((file, _)) = files.iter().find(|(file, _)| !file.is_file()) {
        let why = format!("{} is not there", file.display());
        return Err(Error::new(ErrorKind::NotFound, why));
    }
    let mut vouched = original.join("etc/ssl/certs").join(ROOTS);
    if vouched.is_file() {
        files.push((
            std::mem::take(&mut vouched),
            format!("{ROOTS_FOLDER}{ROOTS}"),
        ));
    }
    let doors = [
        TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)))?,
        TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, PORT)))?,
    ];
    let mut command = Command::new(format!("/system/{PROGRAM}"));
    command
        .env_clear()
        .env("LD_LIBRARY_PATH", format!("{CHIP}:/system/lib:/lib"))
        .env("LUMO_MODEL", MODEL)
        .envs(SCREEN)
        .env("HTTP_PROXY", way::PROXY)
        .env("CA_BUNDLE_PATH", ROOTS_FOLDER)
        .env("CA_BUNDLE_FILENAME", ROOTS)
        .env("AMAZON_CACHE_SIZE", PIECES_MB)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if !is_heard {
        command.stderr(Stdio::null());
    }
    let Given {
        has_films,
        playready,
    } = given;
    let close = others.to_vec();
    let not_given: Vec<_> = others
        .iter()
        .copied()
        .filter(|file| !(has_films && FILMS.contains(file)))
        .collect();
    // Lumo's library speaks on these numbers. What is not given is a connection that nobody answers, or
    // the server would have a connection of the page there, and the library would write into that.
    let mut nobody = OwnedFd::from(UnixStream::pair()?.0);
    // Until the server is there, nothing else of this process may have one of the numbers. The copy that
    // is taken in the end lies above them.
    let mut taken = Vec::new();
    while nobody.as_raw_fd() <= AMAZON_LOG {
        let next = nobody.try_clone()?;
        taken.push(std::mem::replace(&mut nobody, next));
    }
    let log = std::io::stderr().as_fd().try_clone_to_owned()?;
    let space = move || {
        // SAFETY: nothing of this process uses these files.
        unsafe {
            for file in &not_given {
                libc::close(*file);
            }
            for file in FILMS.iter().filter(|_| !has_films) {
                done(libc::dup2(nobody.as_raw_fd(), *file))?;
            }
            let playready = playready.as_ref().unwrap_or(&nobody);
            done(libc::dup2(playready.as_raw_fd(), prseal::PROGRAM_FILE))?;
            done(libc::dup2(log.as_raw_fd(), AMAZON_LOG))?;
        }
        shut_in(&files)?;
        cage::change_user(SERVER_USER)?;
        // Changing the user forgets this, so it comes last.
        cage::end_with_parent()
    };
    // SAFETY: this program has one thread, so no lock is taken at the time of the fork.
    unsafe { command.pre_exec(space) };
    let server = command.spawn()?;
    drop(taken);
    let door = |word: &str, [input, output]: [Stdio; 2]| {
        let mut door = Command::new("/proc/self/exe");
        door.args([word, &server.id().to_string()])
            .env_clear()
            .stdin(input)
            .stdout(output);
        let close = close.clone();
        // SAFETY: only system calls in the child.
        unsafe {
            door.pre_exec(move || {
                for file in &close {
                    libc::close(*file);
                }
                Ok(())
            })
        };
        door.spawn()
    };
    let doors = [
        door(DOOR, doors.map(OwnedFd::from).map(Stdio::from))?,
        door(way::WAY, [Stdio::null(), Stdio::null()])?,
    ];
    Ok(Amazon { server, doors })
}

/// Build what the server sees. It has all rights still.
fn shut_in(files: &[(PathBuf, String)]) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWIPC) })?;
    interfaces()?;
    // The files are taken hold of here, before the folders that they are in get covered.
    let held = files
        .iter()
        .map(|(path, _)| File::open(path))
        .collect::<Result<Vec<_>>>()?;
    let numbers = ["null", "urandom"].map(|name| {
        let number = fs::metadata(format!("/dev/{name}")).map(|it| it.rdev());
        (name, number)
    });
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    let own = quiet | libc::MS_NODEV;
    let seen = libc::MS_NOSUID | libc::MS_NODEV;
    mount("tmpfs", "/system", "tmpfs", seen, "size=64k,mode=755")?;
    for folder in [
        CHIP,
        "/system/lib",
        "/system/bin/amazon",
        "/system/misc",
        ROOTS_FOLDER,
    ] {
        fs::create_dir_all(folder)?;
    }
    for ((_, at), file) in files.iter().zip(&held) {
        File::create(at)?;
        cage::read_only(&format!("/proc/self/fd/{}", file.as_raw_fd()), at)?;
    }
    for name in STOOD_FOR.iter().chain([&DIRECTFB]) {
        symlink("libamazon_lumo.so", format!("{CHIP}/{name}"))?;
    }
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    for (name, number) in numbers {
        cage::device(&format!("/dev/{name}"), number?, SERVER_USER)?;
    }
    mount("tmpfs", "/tmp", "tmpfs", own, "size=1m,mode=1777")?;
    // The store of its PlayReady, gone with the visit.
    mount("tmpfs", "/data", "tmpfs", own, "size=1m,mode=755")?;
    let store = "/data/tv/amazon/playready/nvram";
    DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(store)?;
    chown(store, Some(SERVER_USER), Some(SERVER_USER))?;
    // Every other folder of the TV, `/protected` among them.
    cage::cover_the_rest()
}

/// Bring up the loopback of a new network space, and the tunnel with an address. The server looks for an
/// interface with an address that is up and is no loopback, or its player does not start.
fn interfaces() -> Result<()> {
    switch_on("lo", None)?;
    if let Err(error) = switch_on(TUNNEL, Some(EXAMPLE)) {
        eprintln!("lumo-streaming: Amazon's server has no {TUNNEL}: {error}");
    }
    Ok(())
}

fn switch_on(name: &str, address: Option<Ipv4Addr>) -> Result<()> {
    // SAFETY: a socket of this process, only to name the interface to the kernel.
    let any = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    done(any)?;
    // SAFETY: the number is a new one of this process.
    let any = unsafe { OwnedFd::from_raw_fd(any) };
    // SAFETY: all of the structure may be 0.
    let mut order: libc::ifreq = unsafe { std::mem::zeroed() };
    for (at, letter) in order.ifr_name.iter_mut().zip(name.bytes()) {
        *at = letter as _;
    }
    // SAFETY: the kernel reads the name and the address. Then it reads the name and writes the flags, and
    // reads both. All of these are plain numbers, and an address of the Internet fits into any address.
    unsafe {
        if let Some(address) = address {
            let mut place: libc::sockaddr_in = std::mem::zeroed();
            place.sin_family = libc::AF_INET as _;
            place.sin_addr.s_addr = u32::from(address).to_be();
            (&raw mut order.ifr_ifru.ifru_addr)
                .cast::<libc::sockaddr_in>()
                .write_unaligned(place);
            done(libc::ioctl(
                any.as_raw_fd(),
                libc::SIOCSIFADDR as _,
                &raw const order,
            ))?;
        }
        done(libc::ioctl(
            any.as_raw_fd(),
            libc::SIOCGIFFLAGS as _,
            &raw mut order,
        ))?;
        order.ifr_ifru.ifru_flags |= libc::IFF_UP as libc::c_short;
        done(libc::ioctl(
            any.as_raw_fd(),
            libc::SIOCSIFFLAGS as _,
            &raw const order,
        ))
    }
}

/// `lumo-streaming amazon-door PID`: take connections from the two listeners that are standard input
/// and output, and pass each into the network space of the process PID.
pub fn door(server: &str) -> Result<()> {
    // SAFETY: the launcher made both numbers listeners for this process.
    let listeners = [0, 1].map(|number| unsafe { TcpListener::from_raw_fd(number) });
    let server: u32 = server.parse().map_err(|_| ErrorKind::InvalidInput)?;
    let space = File::open(format!("/proc/{server}/ns/net"))?;
    // New sockets of this process are in the server's space from here on. The listeners stay where
    // they are.
    // SAFETY: the call changes only what this process sees.
    done(unsafe { libc::setns(space.as_raw_fd(), libc::CLONE_NEWNET) })?;
    drop(space);
    cage::change_user(DOOR_USER)?;
    cage::end_with_parent()?;
    let [four, six] = listeners;
    thread::spawn(move || serve(six));
    serve(four);
    Ok(())
}

fn serve(listener: TcpListener) {
    for asked in listener.incoming().flatten() {
        thread::spawn(move || {
            static CONNECTIONS: AtomicU32 = AtomicU32::new(0);
            let number = CONNECTIONS.fetch_add(1, Relaxed) + 1;
            // The end of one side is the end of the connection.
            let passed = reach().and_then(|server| pass(asked, server, number));
            if let Err(error) = passed {
                eprintln!("lumo-streaming: Prime Video {number}, no way to the server: {error}");
            }
        });
    }
}

/// The server takes a moment to listen after its start.
fn reach() -> Result<TcpStream> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
    for _ in 0..100 {
        if let Ok(server) = TcpStream::connect(address) {
            return Ok(server);
        }
        thread::sleep(Duration::from_millis(100));
    }
    TcpStream::connect(address)
}

/// Copy both ways until either side ends.
fn pass(page: TcpStream, server: TcpStream, number: u32) -> Result<()> {
    if number <= NOTED {
        eprintln!("lumo-streaming: Prime Video {number}, connected");
    }
    let (from_page, to_server) = (page.try_clone()?, server.try_clone()?);
    let up = thread::spawn(move || copy(from_page, to_server, Talk::new("page", number)));
    copy(server, page, Talk::new("server", number));
    let _ = up.join();
    Ok(())
}

fn copy(from: TcpStream, to: TcpStream, mut talk: Talk) {
    carry(from, to, |piece| {
        talk.take(piece, |line| eprintln!("{line}"))
    });
}

/// Copy one way until either side ends. `see` gets each piece.
fn carry(mut from: TcpStream, mut to: TcpStream, mut see: impl FnMut(&[u8])) {
    let mut room = [0; 16 * 1024];
    while let Ok(length @ 1..) = from.read(&mut room) {
        if to.write_all(&room[..length]).is_err() {
            break;
        }
        see(&room[..length]);
    }
    let _ = to.shutdown(Shutdown::Both);
    let _ = from.shutdown(Shutdown::Both);
}

/// Start all, ask twice what the page asks first, and end them again.
#[allow(
    clippy::print_stdout,
    reason = "somebody at a login asks, not the base"
)]
pub fn check(folder: Option<&str>) -> Result<()> {
    // SAFETY: this program has one thread. The calls only change what it and its children see.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let amazon = start(folder.unwrap_or(FOLDER), Given::default(), &[], true)?;
    // The page hangs up after its first answer, starts anew and asks once more.
    let answer = ask().and_then(|_| ask());
    let way = way::check(amazon.server.id());
    amazon.end()?;
    let answer = answer?;
    println!("Amazon's server answers: {}", answer.first_line);
    if !answer.first_line.starts_with("HTTP/1.1 101") {
        return Err(Error::other("Amazon's server did not take the socket"));
    }
    match answer.is_id_empty {
        Some(true) => println!("Amazon's server describes the TV, with an empty ID"),
        Some(false) => {
            return Err(Error::other(
                "Amazon's server has an ID that nobody gave it",
            ));
        }
        None => return Err(Error::other("Amazon's server does not describe the TV")),
    }
    way?;
    println!("The way out for films is there, and refuses the TV itself");
    Ok(())
}

struct Answer {
    first_line: String,
    /// Nothing if the TV was not described.
    is_id_empty: Option<bool>,
}

/// Ask for the description of the TV, as Prime Video's page does before anything else. The server only
/// takes a request that says it comes from a page of Amazon's, so this one says where that page is from.
/// The server sends what it has when the page sends `tick`, which it does every second.
fn ask() -> Result<Answer> {
    let mut server = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)))?;
    server.set_read_timeout(Some(Duration::from_secs(20)))?;
    server.write_all(
        b"GET / HTTP/1.1\r\nHost: localhost:4567\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
          Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA==\r\n\
          Sec-WebSocket-Protocol: json\r\nOrigin: https://atv-ext.amazon.com\r\n\r\n",
    )?;
    let mut room = [0; 4096];
    let count = server.read(&mut room)?;
    let first_line = String::from_utf8_lossy(&room[..count]);
    let mut answer = Answer {
        first_line: first_line.lines().next().unwrap_or("nothing").to_string(),
        is_id_empty: None,
    };
    server.write_all(&talk::from_a_page(
        r#"{"cmd":"device_description_request","params":{}}"#,
    ))?;
    server.set_read_timeout(Some(Duration::from_secs(1)))?;
    let start = Instant::now();
    let mut said = Vec::new();
    while answer.is_id_empty.is_none() && start.elapsed() < Duration::from_secs(10) {
        match server.read(&mut room) {
            Ok(0) => break,
            Ok(count) => said.extend_from_slice(&room[..count]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                server.write_all(&talk::from_a_page("tick"))?;
            }
            Err(error) => return Err(error),
        }
        answer.is_id_empty = is_id_empty(&String::from_utf8_lossy(&said));
    }
    Ok(answer)
}

/// Whether the description of the TV in `said` has an empty ID, or nothing if it is not there yet.
fn is_id_empty(said: &str) -> Option<bool> {
    let description = said.split_once(r#""cmd":"device_description","#)?.1;
    let id = description.split_once(r#""udid":""#)?.1;
    (!id.is_empty()).then(|| id.starts_with('"'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_that_nobody_gave_is_found() {
        let said = |id| {
            format!(r#"..{{"time_stamp":8,"cmd":"device_description","params":{{"udid":"{id}"#)
        };
        assert_eq!(is_id_empty(&said("\",\"manufacturer")), Some(true));
        assert_eq!(is_id_empty(&said("@\"")), Some(false));
        assert_eq!(is_id_empty(&said("")), None, "not all of it is there");
        assert_eq!(is_id_empty(r#"{"cmd":"device_update"}"#), None);
    }
}
