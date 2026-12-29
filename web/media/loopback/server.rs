// SPDX-License-Identifier: GPL-2.0-or-later
//! Disposable ARM guest fixture. The launcher supplies an isolated network
//! namespace, a chroot, dropped privileges, a readiness pipe and a watchdog.
#[cfg(feature = "playback-info")]
mod info;

use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, Stream};
use std::ffi::CStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Error, ErrorKind, Read, Result, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::sync::Arc;
use std::time::{Duration, Instant};

const OWNER: u32 = 26186;
const HOST: &str = "127.0.0.1:18443";
const CLIP: usize = 163987;
// The complete synthetic cue card from web/gpu/tests/gst/cues.sh.
const SHA256: [u8; 32] = [
    0xd7, 0xc8, 0xec, 0x84, 0x78, 0x0e, 0x2d, 0xbc, 0x6e, 0xed, 0x46, 0x98, 0x37, 0x84, 0x38, 0xf1,
    0xd0, 0x61, 0xdf, 0x88, 0xdb, 0x41, 0xd9, 0x58, 0x8e, 0xf2, 0x1d, 0x4e, 0x54, 0xab, 0x43, 0xd5,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hold {
    cut: usize,
    delay: Duration,
}

// Byte offsets of keyframes 48 and 120 in the pinned MP4. Each prefix
// ends in silence, with 2.005333 s or 5.013333 s of complete AAC.
const EARLY: Hold = Hold {
    cut: 34_668,
    delay: Duration::from_secs(4),
};
const MIDPOINT: Hold = Hold {
    cut: 73_217,
    delay: Duration::from_secs(6),
};

fn configured(mode: Option<&str>) -> Option<Hold> {
    match mode {
        Some("once") => Some(EARLY),
        Some("midpoint") => Some(MIDPOINT),
        _ => None,
    }
}

fn expected_link(name: &CStr, flags: u32, family: i32, kind: u16) -> bool {
    if name == c"lo" {
        let active = (libc::IFF_LOOPBACK | libc::IFF_UP) as u32;
        return flags & active == active
            && match family {
                libc::AF_PACKET => kind == libc::ARPHRD_LOOPBACK,
                libc::AF_INET | libc::AF_INET6 => true,
                _ => false,
            };
    }
    // A newly created M60 network namespace can contain the kernel's
    // unconfigured sit0. Permit its link record only, never an address,
    // an active tunnel, an extra interface or another link type.
    name == c"sit0"
        && flags == libc::IFF_NOARP as u32
        && family == libc::AF_PACKET
        && kind == libc::ARPHRD_SIT
}

fn isolated() -> Result<File> {
    if !cfg!(target_arch = "arm") {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let (mut u, mut e, mut s) = (0, 0, 0);
    let (mut g, mut h, mut t) = (0, 0, 0);
    let mut signal: libc::c_int = 0;
    let z: libc::c_ulong = 0;
    // SAFETY: all output arguments point to live native integers. No
    // process state changes. musl reads all four unsigned long arguments
    // to prctl and the fcntl argument even for commands that ignore them.
    let ok = unsafe {
        libc::getresuid(&mut u, &mut e, &mut s) == 0
            && libc::getresgid(&mut g, &mut h, &mut t) == 0
            && [u, e, s, g, h, t] == [OWNER; 6]
            && libc::getgroups(0, std::ptr::null_mut()) == 0
            && libc::prctl(libc::PR_GET_NO_NEW_PRIVS, z, z, z, z) == 1
            && libc::prctl(
                libc::PR_GET_PDEATHSIG,
                &raw mut signal as libc::c_ulong,
                z,
                z,
                z,
            ) == 0
            && signal == libc::SIGKILL
            && libc::fcntl(3, libc::F_GETFL, z) & libc::O_ACCMODE == libc::O_WRONLY
    };
    if !ok {
        return Err(ErrorKind::PermissionDenied.into());
    }
    // SAFETY: the launcher transfers ownership of this open descriptor.
    let ready = unsafe { File::from_raw_fd(3) };
    if !ready.metadata()?.file_type().is_fifo() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut list = std::ptr::null_mut();
    // SAFETY: getifaddrs supplies a linked list and NUL-terminated names
    // valid until the matching freeifaddrs. Check even down interfaces.
    let only_lo = unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            eprintln!("lab helper no interfaces");
            return Err(Error::last_os_error());
        }
        let mut next = list;
        let mut ipv4 = false;
        let mut ok = true;
        while let Some(link) = next.as_ref() {
            if link.ifa_name.is_null() || link.ifa_addr.is_null() {
                ok = false;
                break;
            }
            let name = CStr::from_ptr(link.ifa_name);
            let family = i32::from((*link.ifa_addr).sa_family);
            // For AF_PACKET getifaddrs returns a sockaddr_ll.
            let kind = if family == libc::AF_PACKET {
                (*link.ifa_addr.cast::<libc::sockaddr_ll>()).sll_hatype
            } else {
                0
            };
            if !expected_link(name, link.ifa_flags, family, kind) {
                eprintln!("lab helper refused interface {family} {kind}");
                ok = false;
                break;
            }
            ipv4 |= family == libc::AF_INET;
            next = link.ifa_next;
        }
        libc::freeifaddrs(list);
        ok && ipv4
    };
    if !only_lo {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(ready)
}

fn asset(path: &str, limit: usize) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let m = file.metadata()?;
    if !m.is_file() || !(1..=limit as u64).contains(&m.len()) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut data = Vec::with_capacity(m.len() as usize);
    file.take(m.len() + 1).read_to_end(&mut data)?;
    if data.len() as u64 != m.len() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(data)
}

fn config() -> Result<Arc<ServerConfig>> {
    let cert = CertificateDer::from(asset("/server.der", 16384)?);
    let key = PrivatePkcs8KeyDer::from(asset("/server-key.der", 16384)?);
    #[expect(deprecated, reason = "the ARM guest uses the phone's ring provider")]
    let provider = rustls::crypto::ring::default_provider();
    // Also detect missing random devices on Linux 3.10 before readiness.
    provider
        .secure_random
        .fill(&mut [0])
        .map_err(|_| ErrorKind::Other)?;
    let mut tls = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(Error::other)?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key.into())
        .map_err(Error::other)?;
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(tls))
}

// Match range.h. Only a missing Range selects 200. Parse both endpoints
// before clipping and never add one to an unbounded inclusive endpoint.
fn span(field: &[u8], size: usize) -> Option<(usize, usize)> {
    let number = |s: &str| {
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<usize>().ok()
    };
    let (unit, value) = str::from_utf8(field).ok()?.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") || size == 0 {
        return None;
    }
    let (left, right) = value.split_once('-')?;
    if left.is_empty() {
        let count = number(right)?.min(size);
        return (count > 0).then_some((size - count, count));
    }
    let first = number(left)?;
    let last = if right.is_empty() {
        size - 1
    } else {
        number(right)?.min(size - 1)
    };
    Some((first, last.checked_sub(first)? + 1))
}

#[derive(Debug, PartialEq)]
struct Reply {
    get: bool,
    code: u16,
    start: usize,
    count: usize,
}

fn request(input: &mut impl Read, size: usize) -> Result<Reply> {
    let mut bytes = [0; 8192];
    let mut used = 0;
    loop {
        let n = input.read(&mut bytes[used..])?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        used += n;
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut head = httparse::Request::new(&mut headers);
        let parsed = head.parse(&bytes[..used]);
        let get = head.method == Some("GET");
        let empty = |code| {
            Ok(Reply {
                get,
                code,
                start: 0,
                count: 0,
            })
        };
        match parsed {
            Ok(httparse::Status::Partial) if used < bytes.len() => continue,
            Ok(httparse::Status::Partial) | Err(httparse::Error::TooManyHeaders) => {
                return empty(431);
            }
            Ok(httparse::Status::Complete(end)) if end == used && head.version == Some(1) => (),
            _ => return empty(400),
        }
        if !get && head.method != Some("HEAD") {
            return empty(405);
        }
        if head.path != Some("/clip.mp4") {
            return empty(404);
        }
        let (mut host, mut length, mut range) = (false, false, None);
        for h in head.headers.iter() {
            match h.name.to_ascii_lowercase().as_str() {
                "host" if !host && h.value == HOST.as_bytes() => host = true,
                "content-length" if !length && h.value == b"0" => length = true,
                "range" if range.is_none() => range = Some(h.value),
                "range" => return empty(416),
                "host"
                | "content-length"
                | "transfer-encoding"
                | "expect"
                | "upgrade"
                | "authorization"
                | "proxy-authorization"
                | "cookie"
                | "cookie2" => return empty(400),
                _ => (),
            }
        }
        if !host {
            return empty(400);
        }
        let (code, start, count) = match range {
            None => (200, 0, size),
            Some(field) => match span(field, size) {
                Some((start, count)) => (206, start, count),
                None => return empty(416),
            },
        };
        return Ok(Reply {
            get,
            code,
            start,
            count,
        });
    }
}

fn respond<W: Write>(
    out: &mut W,
    clip: &[u8],
    r: Reply,
    armed: &mut Option<Hold>,
    hold: impl FnOnce(&W, Hold) -> Result<()>,
) -> Result<()> {
    let Reply {
        get,
        code,
        start,
        count,
    } = r;
    let reason = match code {
        200 => "OK",
        206 => "Partial Content",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        _ => "Bad Request",
    };
    let extra = match code {
        206 => format!(
            "Content-Range: bytes {start}-{}/{}\r\n",
            start + count - 1,
            clip.len()
        ),
        416 => format!("Content-Range: bytes */{}\r\n", clip.len()),
        405 => "Allow: GET, HEAD\r\n".to_owned(),
        _ => String::new(),
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nConnection: close\r\nCache-Control: no-store\r\n\
                        Content-Type: video/mp4\r\nAccept-Ranges: bytes\r\n\
                        {extra}Content-Length: {count}\r\n\r\n"
    );
    out.write_all(head.as_bytes())?;
    if get {
        let end = start + count;
        // Only delay a GET containing the first withheld byte. Flush the
        // prefix through TLS first. A failed prefix leaves the trial armed,
        // but a disconnect during the hold must not delay a second request.
        let mut next = start;
        if let Some(pause) = *armed
            && (start..end).contains(&pause.cut)
        {
            out.write_all(&clip[start..pause.cut])?;
            out.flush()?;
            *armed = None;
            hold(out, pause)?;
            next = pause.cut;
        }
        out.write_all(&clip[next..end])?;
    }
    Ok(())
}

// Let a client that closes on Back or seek free this single-threaded
// helper immediately. No new socket, reader thread or control channel.
fn wait_for_release(peer: &impl AsRawFd, release: Instant, end: Instant) -> Result<()> {
    let mut event = libc::pollfd {
        fd: peer.as_raw_fd(),
        events: libc::POLLRDHUP,
        revents: 0,
    };
    loop {
        let now = Instant::now();
        if now >= end {
            return Err(ErrorKind::TimedOut.into());
        }
        if now >= release {
            return Ok(());
        }
        let ms = (release.min(end) - now).as_nanos().div_ceil(1_000_000);
        // SAFETY: one live descriptor. The delay is at most 6000 ms.
        match unsafe { libc::poll(&mut event, 1, ms as i32) } {
            0 => (),
            -1 if Error::last_os_error().kind() == ErrorKind::Interrupted => (),
            -1 => return Err(Error::last_os_error()),
            _ => return Err(ErrorKind::ConnectionAborted.into()),
        }
    }
}

// Bound wall time and encrypted input even inside rustls handshake loops.
struct Wire {
    stream: TcpStream,
    end: Instant,
    left: usize,
}

// The guest browser and the server share the console. Format first
// so that another writer cannot split a marker at a numeric field.
fn marker(line: String) {
    let _ = io::stderr().write_all(line.as_bytes());
}

impl Wire {
    fn hold(&self, Hold { cut, delay }: Hold) -> Result<()> {
        let start = Instant::now();
        marker(format!(
            "lab https hold start {cut} {}\n",
            delay.as_millis()
        ));
        let result = wait_for_release(&self.stream, start + delay, self.end);
        let status = match &result {
            Ok(()) => "complete",
            Err(e) if e.kind() == ErrorKind::TimedOut => "timeout",
            Err(e) if e.kind() == ErrorKind::ConnectionAborted => "closed",
            Err(_) => "error",
        };
        marker(format!(
            "lab https hold end {} {status}\n",
            start.elapsed().as_millis()
        ));
        result
    }

    fn timeout(&self) -> Result<Option<Duration>> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(Some(left.min(Duration::from_secs(3))))
    }
}

impl Read for Wire {
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize> {
        let limit = self.left.min(bytes.len());
        self.stream.set_read_timeout(self.timeout()?)?;
        let read = self.stream.read(&mut bytes[..limit])?;
        self.left -= read;
        Ok(read)
    }
}

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.stream.set_write_timeout(self.timeout()?)?;
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> Result<()> {
        self.stream.flush()
    }
}

fn serve(
    stream: TcpStream,
    config: Arc<ServerConfig>,
    clip: &[u8],
    end: Instant,
    armed: &mut Option<Hold>,
) -> Result<()> {
    // A negative control needs proof of an attempted connection even
    // when the browser tears down TLS before any HTTP request.
    let _ = writeln!(io::stderr(), "lab https connected");
    let mut wire = Wire {
        stream,
        end: end.min(Instant::now() + Duration::from_secs(8)),
        left: 65536,
    };
    let mut tls = ServerConnection::new(config).map_err(Error::other)?;
    if let Err(error) = tls.complete_io(&mut wire) {
        if error.kind() == ErrorKind::InvalidData {
            let _ = writeln!(io::stderr(), "lab tls failed");
        }
        return Err(error);
    }
    let mut https = Stream::new(&mut tls, &mut wire);
    #[cfg(not(feature = "playback-info"))]
    let reply = request(&mut https, clip.len())?;
    #[cfg(feature = "playback-info")]
    let Some(reply) = info::dispatch(&mut https, clip.len())? else {
        https.conn.send_close_notify();
        return https.flush();
    };
    if reply.get {
        marker(format!(
            "lab https {} {} {}\n",
            reply.code, reply.start, reply.count
        ));
    }
    respond(&mut https, clip, reply, armed, |out, pause| {
        out.sock.hold(pause)
    })?;
    https.conn.send_close_notify();
    https.flush()
}

fn run() -> Result<()> {
    let mut ready = isolated()?;
    let clip = asset("/clip.mp4", CLIP)?;
    if clip.len() != CLIP || ring::digest::digest(&ring::digest::SHA256, &clip).as_ref() != SHA256 {
        return Err(ErrorKind::InvalidData.into());
    }
    let tls = config()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 18443))?;
    listener.set_nonblocking(true)?;
    ready.write_all(b"R")?;
    drop(ready);
    let end = Instant::now() + Duration::from_secs(240);
    let mut poll = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let mut accepted = 0;
    // Build-time opt-in only. Never controlled by the app or request.
    let mut armed = configured(option_env!("LUMO_LAB_HTTPS_STALL"));
    while accepted < 256 {
        let ms = end.saturating_duration_since(Instant::now()).as_millis() as i32;
        // SAFETY: one pollfd, with a live descriptor and bounded timeout.
        match unsafe { libc::poll(&mut poll, 1, ms) } {
            0 => break,
            -1 if Error::last_os_error().kind() == ErrorKind::Interrupted => continue,
            -1 => return Err(Error::last_os_error()),
            _ if ms == 0 => break,
            _ => (),
        }
        let (client, peer) = match listener.accept() {
            Ok(pair) => pair,
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::ConnectionAborted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        accepted += 1;
        if peer.ip() == Ipv4Addr::LOCALHOST {
            // Media clients may close mid-body before reconnecting to seek.
            let _ = serve(client, tls.clone(), &clip, end, &mut armed);
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        let _ = writeln!(io::stderr(), "lab helper stopped {:?}", error.kind());
        std::process::exit(1);
    }
}

// No listener, certificate, entropy source or device in these host tests.
#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Trace {
        bytes: Vec<u8>,
        flushed: Option<usize>,
        fail: bool,
    }

    impl Write for Trace {
        fn write(&mut self, input: &[u8]) -> Result<usize> {
            self.bytes.write(input)
        }

        fn flush(&mut self) -> Result<()> {
            if self.fail {
                return Err(ErrorKind::BrokenPipe.into());
            }
            self.flushed = Some(self.bytes.len());
            Ok(())
        }
    }

    fn reply(method: &str, extra: &str) -> Reply {
        let line = format!("{method} /clip.mp4 HTTP/1.1\r\nHost: {HOST}\r\n{extra}\r\n");
        request(&mut line.as_bytes(), CLIP).unwrap()
    }

    #[test]
    fn only_the_two_named_build_modes_delay_delivery() {
        assert_eq!(configured(None), None);
        assert_eq!(configured(Some("6000")), None);
        assert_eq!(configured(Some("once")), Some(EARLY));
        assert_eq!(configured(Some("midpoint")), Some(MIDPOINT));
        assert_eq!((EARLY.cut, EARLY.delay.as_millis()), (34_668, 4000));
        assert_eq!((MIDPOINT.cut, MIDPOINT.delay.as_millis()), (73_217, 6000));
    }

    #[test]
    fn hold_once_at_the_absolute_media_offset() -> Result<()> {
        check_hold(EARLY)?;
        check_hold(MIDPOINT)
    }

    fn check_hold(pause: Hold) -> Result<()> {
        let clip = (0..CLIP).map(|n| (n % 251) as u8).collect::<Vec<_>>();
        let cut = pause.cut;
        let before = format!("Range: bytes=0-{}\r\n", cut - 1);
        let after = format!("Range: bytes={}-\r\n", cut + 1);
        let last = format!("Range: bytes=100-{cut}\r\n");
        let first = format!("Range: bytes={cut}-\r\n");
        let suffix = format!("Range: bytes=-{}\r\n", CLIP - cut);
        for range in ["", &last, &first, &suffix] {
            let mut armed = Some(pause);
            for (method, field) in [
                ("HEAD", ""),
                ("GET", &before),
                ("GET", &after),
                ("GET", "Range: bytes=3-1\r\n"),
            ] {
                respond(
                    &mut io::sink(),
                    &clip,
                    reply(method, field),
                    &mut armed,
                    |_, _| unreachable!(),
                )?;
                assert_eq!(armed, Some(pause));
            }
            let mut normal = Vec::new();
            let r = reply("GET", range);
            let remaining = r.start + r.count - cut;
            respond(&mut normal, &clip, r, &mut None, |_, _| unreachable!())?;
            let mut trial = Trace::default();
            let mut called = false;
            respond(
                &mut trial,
                &clip,
                reply("GET", range),
                &mut armed,
                |out, actual| {
                    called = true;
                    assert_eq!(actual, pause);
                    assert_eq!(out.flushed, Some(normal.len() - remaining));
                    assert_eq!(out.bytes, normal[..normal.len() - remaining]);
                    Ok(())
                },
            )?;
            assert!(called && armed.is_none() && trial.flushed.is_some());
            assert_eq!(trial.bytes, normal);
            let mut retry = Vec::new();
            respond(
                &mut retry,
                &clip,
                reply("GET", range),
                &mut armed,
                |_, _| unreachable!(),
            )?;
            assert_eq!(retry, normal);
        }
        Ok(())
    }

    #[test]
    fn litefin_resume_range_crosses_only_the_later_cut() -> Result<()> {
        let clip = vec![0; CLIP];
        let resume = || reply("GET", "Range: bytes=53828-\r\n");
        let mut early = Some(EARLY);
        let mut normal = Vec::new();
        respond(
            &mut normal,
            &clip,
            resume(),
            &mut early,
            |_, _| unreachable!(),
        )?;
        assert_eq!(early, Some(EARLY));
        let mut later = Some(MIDPOINT);
        let mut out = Trace::default();
        respond(&mut out, &clip, resume(), &mut later, |before, pause| {
            assert_eq!(pause, MIDPOINT);
            let headers = normal.len() - 110_159;
            assert_eq!(before.flushed, Some(headers + 19_389));
            Ok(())
        })?;
        assert!(later.is_none() && out.flushed.is_some());
        assert_eq!(out.bytes, normal);
        Ok(())
    }

    #[test]
    fn disconnects_before_and_during_hold() -> Result<()> {
        check_disconnect(EARLY)?;
        check_disconnect(MIDPOINT)
    }

    fn check_disconnect(pause: Hold) -> Result<()> {
        let clip = vec![0; CLIP];
        let mut armed = Some(pause);
        let mut broken = Trace {
            fail: true,
            ..Trace::default()
        };
        let err = respond(
            &mut broken,
            &clip,
            reply("GET", ""),
            &mut armed,
            |_, _| unreachable!(),
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::BrokenPipe);
        assert_eq!(armed, Some(pause));
        let (read, write) = io::pipe()?;
        drop(write);
        let mut stopped = Trace::default();
        let err = respond(&mut stopped, &clip, reply("GET", ""), &mut armed, |_, _| {
            let deadline = Instant::now() + Duration::from_secs(1);
            wait_for_release(&read, deadline, deadline)
        })
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ConnectionAborted);
        assert_eq!(stopped.bytes, broken.bytes);
        assert!(armed.is_none());
        respond(
            &mut io::sink(),
            &clip,
            reply("GET", ""),
            &mut armed,
            |_, _| unreachable!(),
        )?;
        Ok(())
    }

    #[test]
    fn hold_obeys_the_existing_connection_deadline() -> Result<()> {
        let (read, _write) = io::pipe()?;
        let now = Instant::now();
        for pause in [EARLY, MIDPOINT] {
            assert_eq!(
                wait_for_release(&read, now + pause.delay, now)
                    .unwrap_err()
                    .kind(),
                ErrorKind::TimedOut
            );
            wait_for_release(&read, now, now + pause.delay)?;
        }
        Ok(())
    }

    #[test]
    fn only_loopback_can_have_an_address() {
        let down = libc::IFF_NOARP as u32;
        let active = (libc::IFF_LOOPBACK | libc::IFF_UP) as u32;
        assert!(expected_link(c"lo", active, libc::AF_INET, 0));
        assert!(expected_link(c"lo", active, libc::AF_INET6, 0));
        assert!(!expected_link(c"lo", 0, libc::AF_INET, 0));
        assert!(!expected_link(c"eth0", active, libc::AF_INET, 0));
        let sit = libc::ARPHRD_SIT;
        assert!(expected_link(c"sit0", down, libc::AF_PACKET, sit));
        assert!(!expected_link(c"sit0", down, libc::AF_INET, sit));
        assert!(!expected_link(c"sit0", down, libc::AF_INET6, sit));
        assert!(!expected_link(
            c"sit0",
            down,
            libc::AF_PACKET,
            libc::ARPHRD_ETHER
        ));
        assert!(!expected_link(c"eth0", down, libc::AF_PACKET, sit));
        assert!(!expected_link(
            c"sit0",
            down | libc::IFF_UP as u32,
            libc::AF_PACKET,
            sit
        ));
    }

    #[cfg(not(target_arch = "arm"))]
    #[test]
    fn host_cannot_enter_guest_setup() {
        assert_eq!(isolated().unwrap_err().kind(), ErrorKind::PermissionDenied);
    }

    fn exchange(method: &str, extra: &str) -> String {
        let line = format!("{method} /clip.mp4 HTTP/1.1\r\nHost: {HOST}\r\n{extra}\r\n");
        let clip = b"0123456789";
        // Split the first header across two reads.
        let (one, two) = line.as_bytes().split_at(26);
        let r = request(&mut one.chain(two), clip.len()).unwrap();
        assert_eq!(r.get, method == "GET");
        let mut bytes = vec![];
        respond(&mut bytes, clip, r, &mut None, |_, _| unreachable!()).unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn full_partial_and_head_responses() {
        for (field, status, body, range) in [
            ("", 200, "0123456789", ""),
            ("range: ByTeS=002-0007\r\n", 206, "234567", "2-7"),
            ("Range: bytes=9-99\r\n", 206, "9", "9-9"),
            ("Range: bytes=2-\r\n", 206, "23456789", "2-9"),
            ("Range: bytes=-2\r\n", 206, "89", "8-9"),
            ("Range: bytes=-11\r\n", 206, "0123456789", "0-9"),
            ("Range: bytes=0-\r\n", 206, "0123456789", "0-9"),
            ("Range: bytes=10-\r\n", 416, "", "*"),
            ("Range: bytes=0-2,4-\r\n", 416, "", "*"),
            ("Range: bytes=0-\r\nrange: bytes=-1\r\n", 416, "", "*"),
        ] {
            let get = exchange("GET", field);
            let head = exchange("HEAD", field);
            assert_eq!(get, format!("{head}{body}"));
            assert!(head.starts_with(&format!("HTTP/1.1 {status} ")));
            assert!(head.ends_with(&format!("Content-Length: {}\r\n\r\n", body.len())));
            assert!(head.contains("\r\nConnection: close\r\n"));
            assert!(head.contains("\r\nAccept-Ranges: bytes\r\n"));
            assert!(!head.contains("Set-Cookie"));
            if range.is_empty() {
                assert!(!head.contains("Content-Range"));
            } else {
                assert!(head.contains(&format!("Content-Range: bytes {range}/10\r\n")));
            }
        }
    }

    #[test]
    fn bounded_inclusive_ranges() {
        assert_eq!(span(b"bytes=0-0", 1), Some((0, 1)));
        assert_eq!(span(b"bytes=0-", 0), None);
        assert_eq!(span(b"bytes=163986-", CLIP), Some((CLIP - 1, 1)));
        let max = usize::MAX;
        assert_eq!(span(format!("bytes=1-{max}").as_bytes(), 10), Some((1, 9)));
        assert_eq!(span(format!("bytes=-{max}").as_bytes(), 10), Some((0, 10)));
        for bad in [
            "",
            "bytes",
            "bytes=",
            "x=1-3",
            "bytes=-",
            "bytes=0",
            "bytes=+1-3",
            "bytes=1-+2",
            "bytes=-00",
            "bytes=--2",
            "bytes=1--2",
            "bytes=3-2",
            "bytes=10-10",
            "bytes=1-2,3-4",
            "bytes=1-,",
            "bytes=-1x",
            " bytes=0-",
            "bytes =0-",
            "bytes= 0-",
            "bytes=0 -",
            "bytes=0- 2",
            "bytes=0-2 ",
            "bytes=\t0-",
            "bytes=0-2\r\n",
            "bytes=0x1-2",
            "bytes=18446744073709551616-",
            "bytes=0-18446744073709551616",
            "bytes=-18446744073709551617",
        ] {
            assert_eq!(span(bad.as_bytes(), 10), None, "{bad:?}");
        }
    }

    #[test]
    fn no_other_resource_host_credentials_or_body() {
        for line in [
            "GET /clip.mp4 HTTP/1.1\r\n\r\n",
            "GET /clip.mp4 HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "GET /clip.mp4 HTTP/1.0\r\nHost: 127.0.0.1:18443\r\n\r\n",
            "GET /clip.mp4 HTTP/1.1\r\nHost: 127.0.0.1:18443\r\n\r\nx",
        ] {
            assert_eq!(request(&mut line.as_bytes(), CLIP).unwrap().code, 400);
        }
        for extra in [
            "Host: 127.0.0.1:18443",
            "Cookie: x",
            "Authorization: x",
            "Proxy-Authorization: x",
            "Transfer-Encoding: chunked",
            "Expect: 100-continue",
            "Content-Length: 1",
            "Content-Length: 0\r\nContent-Length: 0",
            "Upgrade: x",
        ] {
            assert!(exchange("GET", &format!("{extra}\r\n")).starts_with("HTTP/1.1 400 "));
        }
        for path in [
            "/",
            "/clip.mp4?x",
            "/server.der",
            "/server-key.der",
            "//clip.mp4",
        ] {
            let line = format!("GET {path} HTTP/1.1\r\nHost: {HOST}\r\n\r\n");
            assert_eq!(request(&mut line.as_bytes(), CLIP).unwrap().code, 404);
        }
        assert!(exchange("POST", "").starts_with("HTTP/1.1 405 "));
    }

    #[test]
    fn input_limits_and_early_disconnect() {
        for extra in [
            "X: x\r\n".repeat(64),
            format!("X: {}\r\n", "x".repeat(8192)),
        ] {
            assert!(exchange("GET", &extra).starts_with("HTTP/1.1 431 "));
        }
        assert_eq!(
            request(&mut &b"GET /clip.mp4 "[..], CLIP)
                .unwrap_err()
                .kind(),
            ErrorKind::UnexpectedEof
        );
        let mut short = [0; 16];
        let reply = request(
            &mut &b"GET /clip.mp4 HTTP/1.1\r\nHost: 127.0.0.1:18443\r\n\r\n"[..],
            1,
        )
        .unwrap();
        assert!(
            respond(
                &mut &mut short[..],
                b"x",
                reply,
                &mut None,
                |_, _| unreachable!()
            )
            .is_err()
        );
        assert!(exchange("GET", "").ends_with("\r\n\r\n0123456789"));
    }
}
