// SPDX-License-Identifier: GPL-2.0-or-later
//! Asks `lumo-net` whether its rules for the users of the desktop are in force
//! (`net/src/going.rs`). Without a yes no relay and no search for names may start, and the
//! desktop stays offline. The kernel gets all rules once more for each question, so ask
//! before every start and after every change of the network, never only once.
//!
//! Only root gets an answer. So `lumo-desktop` asks, not the relay, which has its own user
//! by then. `in_force` takes at most `PATIENCE`, also if `lumo-net` hangs. Never call it on
//! the thread that carries pictures and input.
use super::NET_USERS;
use super::around::FOLDER;
use lumo_line::json::{self, Value};
use std::io::{self, Error, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// In `FOLDER`.
const SOCKET: &str = "socket";
/// Longer than `lumo-net` needs, also while it looks for radio networks.
pub const PATIENCE: Duration = Duration::from_secs(5);
/// `lumo-net` also sends its state and the list of radio networks. That is far below this.
const MOST: usize = 256 * 1024;
const ORDER: &str = "users";

/// Like `UnixStream::connect`, which waits without an end while the queue of the program at
/// the other end is full. Here that is `WouldBlock` at once.
fn connect(path: &Path) -> io::Result<UnixStream> {
    // SAFETY: sockaddr_un has no pointers, and zero is valid in every field.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as _;
    let path = path.as_os_str().as_bytes();
    // The zero after the path has to fit, too.
    if path.len() >= address.sun_path.len() || path.contains(&0) {
        return Err(ErrorKind::InvalidInput.into());
    }
    for (to, &from) in address.sun_path.iter_mut().zip(path) {
        *to = from as _;
    }
    let kind = libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
    // SAFETY: this only makes a new descriptor.
    let fd = unsafe { libc::socket(libc::AF_UNIX, kind, 0) };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: the descriptor is new, and nothing else owns it.
    let stream = unsafe { UnixStream::from_raw_fd(fd) };
    // SAFETY: the kernel reads one whole address, which lives through the call.
    let rc = unsafe { libc::connect(fd, (&raw const address).cast(), size_of_val(&address) as _) };
    if rc != 0 {
        return Err(Error::last_os_error());
    }
    // From here on each call has a time limit of its own.
    stream.set_nonblocking(false)?;
    Ok(stream)
}

/// The user of the program at the other end.
fn peer(stream: &UnixStream) -> io::Result<u32> {
    let mut who = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut size = size_of_val(&who) as libc::socklen_t;
    // SAFETY: the kernel fills one `ucred` for this option of a connected Unix socket.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut who).cast(),
            &raw mut size,
        )
    };
    if rc != 0 {
        return Err(Error::last_os_error());
    }
    Ok(who.uid)
}

/// The answer to our order in this line. None if it is about something else.
fn answer(line: &str) -> Option<io::Result<()>> {
    let fields = json::read(line)?;
    let text = |name: &str| {
        fields.iter().find_map(|(key, value)| match value {
            Value::Text(text) if key == name => Some(text.as_str()),
            _ => None,
        })
    };
    if text("failed") == Some(ORDER) {
        return Some(Err(Error::other(
            text("why").unwrap_or("no reason").to_owned(),
        )));
    }
    (text("done") == Some(ORDER)).then_some(Ok(()))
}

/// Ok only if `lumo-net` has said yes in time. It must run as one of these users.
fn ask(socket: &Path, users: &[u32], patience: Duration) -> io::Result<()> {
    let until = Instant::now() + patience;
    let left = || match until.saturating_duration_since(Instant::now()) {
        Duration::ZERO => Err(Error::from(ErrorKind::TimedOut)),
        left => Ok(left),
    };
    let mut stream = connect(socket)?;
    if !users.contains(&peer(&stream)?) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    stream.set_write_timeout(Some(left()?))?;
    stream.write_all(format!("{{\"order\":\"{ORDER}\"}}\n").as_bytes())?;
    let (mut line, mut buffer, mut total) = (Vec::new(), [0; 4096], 0);
    loop {
        stream.set_read_timeout(Some(left()?))?;
        let count = match stream.read(&mut buffer) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(count) => count,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Err(ErrorKind::TimedOut.into()),
            Err(e) => return Err(e),
        };
        total += count;
        if total > MOST {
            return Err(ErrorKind::InvalidData.into());
        }
        for &byte in &buffer[..count] {
            if byte != b'\n' {
                line.push(byte);
                continue;
            }
            if let Some(answer) = std::str::from_utf8(&line).ok().and_then(answer) {
                return answer;
            }
            line.clear();
        }
    }
}

/// Ok if the rules are in force now. Anything else means that the desktop is offline.
pub fn in_force() -> io::Result<()> {
    ask(&Path::new(FOLDER).join(SOCKET), &NET_USERS, PATIENCE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    /// What `ask` makes of a `lumo-net` that hears the order and then says this.
    fn heard(says: &'static str, stays: bool) -> io::Result<()> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("lumo-permit-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let listener = UnixListener::bind(&path)?;
        let server = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut order = [0; 18];
            client.read_exact(&mut order).unwrap();
            assert_eq!(&order, b"{\"order\":\"users\"}\n");
            client.write_all(says.as_bytes()).unwrap();
            // An answer that never comes. The client gives up and closes.
            while stays && client.read(&mut order).is_ok_and(|n| n > 0) {}
        });
        // SAFETY: this only reads the calling identity.
        let me = unsafe { libc::geteuid() };
        let result = ask(&path, &[0, me], Duration::from_millis(300));
        server.join().unwrap();
        std::fs::remove_file(path)?;
        result
    }

    #[test]
    fn only_done_for_our_order_is_a_yes() {
        let state = "{\"state\":{\"radio\":true}}\n{\"networks\":[]}\n{\"done\":\"scan\"}\n";
        let yes = "{\"done\":\"users\"}\n";
        let both: &'static str = Box::leak(format!("{state}{yes}").into_boxed_str());
        assert!(heard(both, true).is_ok());
        let no = heard("{\"failed\":\"users\",\"why\":\"only root\"}\n", true).unwrap_err();
        assert_eq!(no.to_string(), "only root");
        for (says, stays, kind) in [
            ("", true, ErrorKind::TimedOut),
            ("{\"done\":\"users\"}", true, ErrorKind::TimedOut),
            ("{\"done\":\"test\"}\n", true, ErrorKind::TimedOut),
            ("{\"done\":\"scan\"}\n", false, ErrorKind::UnexpectedEof),
        ] {
            assert_eq!(heard(says, stays).unwrap_err().kind(), kind, "{says}");
        }
    }

    #[test]
    fn nobody_there_or_somebody_else_is_a_no() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("lumo-permit-{}-other", std::process::id()));
        assert!(ask(&path, &[0], PATIENCE).is_err());
        let _listener = UnixListener::bind(&path)?;
        // SAFETY: this only reads the calling identity.
        let another = unsafe { libc::geteuid() } + 1;
        let error = ask(&path, &[another], PATIENCE).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        std::fs::remove_file(path)
    }

    #[test]
    fn a_full_queue_is_a_no_at_once() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("lumo-permit-{}-full", std::process::id()));
        let listener = UnixListener::bind(&path)?;
        // SAFETY: this only makes the queue of our own socket as short as it can be.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
        let mut waiting = Vec::new();
        let full = loop {
            match connect(&path) {
                Ok(stream) => waiting.push(stream),
                Err(error) => break error,
            }
        };
        assert!(!waiting.is_empty() && full.kind() == ErrorKind::WouldBlock);
        let begin = Instant::now();
        let error = ask(&path, &[0], PATIENCE).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert!(begin.elapsed() < Duration::from_secs(1));
        std::fs::remove_file(path)
    }
}
