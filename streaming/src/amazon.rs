// SPDX-License-Identifier: GPL-2.0-or-later
//! Amazon's server for Prime Video, `amazonHawaiiServer`, in a space of its own, and the door to it.
//!
//! The page of Prime Video asks a server on the TV at port 4567 and shows nothing without it. The
//! server is the TV's and unchanged, with its player, its media pipeline and the library that
//! describes the TV to it. For everything of the maker's that stands for hardware or a service of the
//! TV it gets `libamazon_lumo.so`, see `amazon/src/lib.rs`, which also says what it can learn.
//!
//! - It has **no network** but a loopback of its own and **no device** but `null` and `urandom`. It
//!   would listen on every interface it has, so it has none that leads anywhere. It has no file of
//!   the TV's owner and no identity, and what it prints goes nowhere.
//! - The door, `lumo-streaming amazon-door PID`, listens on the loopback of the TV for the browser
//!   and passes each connection into the server's space. Nothing else reaches the server.
//! - `lumo-streaming amazon-check [FOLDER]` starts both, asks for the page's WebSocket and says
//!   whether the server answered.
//!
//! Films are not there yet: the chip's decoder and PlayReady are refused.
use crate::cage::{self, check as done, mount};
use lumo_line::marks::MODEL;
use lumo_line::streaming::{self, FOLDER};
use std::fs::{self, DirBuilder, File};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

/// The words that ask for the check and for the door.
pub const CHECK: &str = "amazon-check";
pub const DOOR: &str = "amazon-door";
/// Where the page asks.
pub const PORT: u16 = 4567;
/// The users of the server and of the door. No network rule names them.
const SERVER_USER: u32 = 26212;
const DOOR_USER: u32 = 26213;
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
/// The size of the panel, as the TV's own start script gives it to the server.
const SCREEN: [(&str, &str); 2] = [
    ("AMAZON_DPI_VIDEOSCREENWIDTH", "3840"),
    ("AMAZON_DPI_VIDEOSCREENHEIGHT", "2160"),
];

/// The server and its door. Both end with this.
pub struct Amazon {
    server: Child,
    door: Child,
}

impl Amazon {
    pub fn end(mut self) -> Result<()> {
        self.door.kill()?;
        self.door.wait()?;
        self.server.kill()?;
        self.server.wait()?;
        Ok(())
    }
}

/// Start both, in the TV's own view of its files and its network. The port must be free.
/// `others` are the browser's files, which neither of the two may have. With `is_heard`, what the
/// server prints goes to this program's standard error, which only the check asks for.
pub fn start(folder: &str, others: &[libc::c_int], is_heard: bool) -> Result<Amazon> {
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
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if !is_heard {
        command.stderr(Stdio::null());
    }
    let others = others.to_vec();
    let close = others.clone();
    let space = move || {
        for file in &others {
            // SAFETY: nothing of this process uses these files.
            unsafe { libc::close(*file) };
        }
        shut_in(&files)?;
        cage::change_user(SERVER_USER)?;
        // Changing the user forgets this, so it comes last.
        cage::end_with_parent()
    };
    // SAFETY: this program has one thread, so no lock is taken at the time of the fork.
    unsafe { command.pre_exec(space) };
    let server = command.spawn()?;
    let [four, six] = doors.map(OwnedFd::from);
    let mut door = Command::new("/proc/self/exe");
    door.args([DOOR, &server.id().to_string()])
        .env_clear()
        .stdin(Stdio::from(four))
        .stdout(Stdio::from(six));
    // SAFETY: only system calls in the child.
    unsafe {
        door.pre_exec(move || {
            for file in &close {
                libc::close(*file);
            }
            Ok(())
        })
    };
    let door = door.spawn()?;
    Ok(Amazon { server, door })
}

/// Build what the server sees. It has all rights still.
fn shut_in(files: &[(PathBuf, String)]) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWIPC) })?;
    loopback()?;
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
        "/system/etc",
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

/// Bring up the loopback of a new network space. It is its only interface.
fn loopback() -> Result<()> {
    // SAFETY: a socket of this process, only to name the interface to the kernel.
    let any = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    done(any)?;
    // SAFETY: the number is a new one of this process.
    let any = unsafe { OwnedFd::from_raw_fd(any) };
    // SAFETY: all of the structure may be 0.
    let mut order: libc::ifreq = unsafe { std::mem::zeroed() };
    for (at, letter) in order.ifr_name.iter_mut().zip(b"lo") {
        *at = *letter as _;
    }
    // SAFETY: the kernel reads the name and writes the flags, then reads both.
    unsafe {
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
            // The end of one side is the end of the connection.
            let _ = reach().and_then(|server| pass(asked, server));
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
fn pass(page: TcpStream, server: TcpStream) -> Result<()> {
    let (from_page, to_server) = (page.try_clone()?, server.try_clone()?);
    let up = thread::spawn(move || copy(from_page, to_server));
    copy(server, page);
    let _ = up.join();
    Ok(())
}

fn copy(mut from: TcpStream, mut to: TcpStream) {
    let _ = std::io::copy(&mut from, &mut to);
    let _ = to.shutdown(Shutdown::Both);
    let _ = from.shutdown(Shutdown::Both);
}

/// Start both, ask for a WebSocket as the page does, and end them again.
pub fn check(folder: Option<&str>) -> Result<()> {
    // SAFETY: this program has one thread. The calls only change what it and its children see.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let mut amazon = start(folder.unwrap_or(FOLDER), &[], true)?;
    let answer = ask();
    if let Some(ended) = amazon.server.try_wait()? {
        println!("Amazon's server had ended: {ended}");
    }
    amazon.end()?;
    let answer = answer?;
    println!("Amazon's server answers: {answer}");
    if !answer.starts_with("HTTP/1.1 101") {
        return Err(Error::other("Amazon's server did not take the socket"));
    }
    Ok(())
}

/// The first line of the answer to a page's request. The server only takes one that says it comes
/// from a page of Amazon's, so this one says where Prime Video's page is from.
fn ask() -> Result<String> {
    let mut server = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)))?;
    server.set_read_timeout(Some(Duration::from_secs(20)))?;
    server.write_all(
        b"GET / HTTP/1.1\r\nHost: localhost:4567\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
          Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA==\r\n\
          Origin: https://atv-ext.amazon.com\r\n\r\n",
    )?;
    let mut answer = [0; 200];
    let count = server.read(&mut answer)?;
    let answer = String::from_utf8_lossy(&answer[..count]);
    Ok(answer.lines().next().unwrap_or("nothing").to_string())
}
