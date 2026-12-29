// SPDX-License-Identifier: GPL-2.0-or-later
//! The socket over which other programs give orders and hear what has happened.
//!
//! Both sides send lines. This module only moves them. Only the owner of the program and
//! `GROUP` can open the socket. A client that does not read, or that sends too much, is
//! let go, so that nobody can hold the program up.
use crate::lines::Lines;
use std::fs::{Permissions, rename, set_permissions};
use std::io::{Error, Result};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// The group of those programs of Lumo that are not root and still give orders to others.
/// Nothing else on the TV has this number.
pub const GROUP: u32 = 7300;
const OWNER_ONLY: u32 = 0o600;
const WITH_GROUP: u32 = 0o660;
/// Everybody may look into the folder. Each file in it has rights of its own.
const FOLDER: u32 = 0o755;
const MOST_CLIENTS: usize = 16;
const LONGEST_LINE: usize = 4096;

/// The socket of the program with this folder.
pub fn socket(folder: &Path) -> PathBuf {
    folder.join("socket")
}

struct Client {
    number: u64,
    lines: Lines,
    /// Nobody if the kernel does not say it.
    user: Option<u32>,
}

pub struct Server {
    listener: UnixListener,
    clients: Vec<Client>,
    /// The number of the next client.
    next: u64,
}

/// What came in since the last call.
#[derive(Default)]
pub struct News {
    /// The numbers of the clients that are new.
    pub clients: Vec<u64>,
    /// Lines with the numbers of their clients.
    pub lines: Vec<(u64, String)>,
    /// The users of all clients that were there, also of those that have left at once.
    users: Vec<(u64, u32)>,
}

impl News {
    /// The number of the user that a client had when it connected. The kernel says that, so
    /// a client cannot pass for another one.
    pub fn user(&self, client: u64) -> Option<u32> {
        let mut users = self.users.iter();
        users
            .find(|(known, _)| *known == client)
            .map(|(_, user)| *user)
    }
}

impl Server {
    /// Open the socket in `folder` in place of an older one.
    pub fn open(folder: &Path) -> Result<Self> {
        Self::bind(folder, true)
    }

    /// Only the owner and the base may issue orders to this program.
    pub fn private(folder: &Path) -> Result<Self> {
        Self::bind(folder, false)
    }

    fn bind(folder: &Path, share: bool) -> Result<Self> {
        let new = folder.join("socket.new");
        let _ = std::fs::remove_file(&new);
        let listener = UnixListener::bind(&new)?;
        listener.set_nonblocking(true)?;
        // Only root can give it to the group.
        let is_given = share && chown(&new, None, Some(GROUP)).is_ok();
        let rights = if is_given { WITH_GROUP } else { OWNER_ONLY };
        set_permissions(&new, Permissions::from_mode(rights))?;
        // Nobody knows the socket before it has the right name.
        rename(&new, socket(folder))?;
        set_permissions(
            folder,
            Permissions::from_mode(if share { FOLDER } else { 0o700 }),
        )?;
        Ok(Self {
            listener,
            clients: Vec::new(),
            next: 0,
        })
    }

    /// The files to wait for.
    pub fn files(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        let clients = self.clients.iter().map(|client| client.lines.as_fd());
        clients.chain([self.listener.as_fd()])
    }

    pub fn news(&mut self) -> News {
        let mut news = News::default();
        while let Ok((stream, _)) = self.listener.accept() {
            let user = user_of(&stream).ok();
            if self.clients.len() < MOST_CLIENTS
                && let Ok(lines) = Lines::new(stream, LONGEST_LINE)
            {
                self.next += 1;
                news.clients.push(self.next);
                self.clients.push(Client {
                    number: self.next,
                    lines,
                    user,
                });
            }
        }
        for client in &mut self.clients {
            let lines = client.lines.take().into_iter();
            news.lines.extend(lines.map(|line| (client.number, line)));
            news.users
                .extend(client.user.map(|user| (client.number, user)));
        }
        self.clients.retain(|client| !client.lines.is_over());
        news
    }

    /// Whether a client is still there.
    pub fn has(&self, client: u64) -> bool {
        self.clients.iter().any(|c| c.number == client)
    }

    /// Drop one local connection. Its number is never reused.
    pub fn disconnect(&mut self, client: u64) {
        self.clients.retain(|c| c.number != client);
    }

    /// Say something to one client. It is lost if the client has left.
    pub fn say(&mut self, client: u64, line: &str) {
        let mut clients = self.clients.iter_mut();
        if let Some(client) = clients.find(|c| c.number == client) {
            client.lines.say(line);
        }
    }

    pub fn say_to_all(&mut self, line: &str) {
        self.clients
            .iter_mut()
            .for_each(|client| client.lines.say(line));
    }
}

/// The user of the program at the other end.
pub fn user_of(stream: &UnixStream) -> Result<u32> {
    let mut about = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut size = size_of_val(&about) as libc::socklen_t;
    // SAFETY: The kernel writes no more than `size` bytes, which is all of `about`.
    let done = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut about).cast(),
            &raw mut size,
        )
    };
    match done {
        0 => Ok(about.uid),
        _ => Err(Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    use std::os::unix::fs::MetadataExt;

    fn open(name: &str) -> (Server, std::path::PathBuf) {
        let name = format!("lumo-line-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        (Server::open(&folder).unwrap(), folder)
    }

    #[test]
    fn lines_go_in_both_directions() {
        let (_, folder) = open("lines");
        // A new server takes the place of an old one that did not clean up.
        let mut server = Server::open(&folder).unwrap();
        let path = socket(&folder);
        let rights = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(rights & 0o777, OWNER_ONLY);

        let mut one = UnixStream::connect(&path).unwrap();
        let other = UnixStream::connect(&path).unwrap();
        one.write_all(b"first\nsec").unwrap();
        let news = server.news();
        assert_eq!(news.clients, [1, 2]);
        assert_eq!(news.lines, [(1, "first".into())]);
        one.write_all(b"ond\n").unwrap();
        assert_eq!(server.news().lines, [(1, "second".into())]);

        server.say(1, "only you");
        server.say_to_all("all");
        let line = |stream: &UnixStream, count: usize| {
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            lines.take(count).map(Result::unwrap).collect::<Vec<_>>()
        };
        assert_eq!(line(&one, 2), ["only you", "all"]);
        assert_eq!(line(&other, 1), ["all"]);
        // Orders of a client that has left at once still count.
        one.write_all(b"last\n").unwrap();
        drop(one);
        assert!(server.has(1) && server.has(2));
        let news = server.news();
        assert_eq!(news.lines, [(1, "last".into())]);
        assert!(!server.has(1) && server.has(2));
        // Also for the one that is gone it is known who that was.
        let own = std::fs::metadata(&folder).unwrap().uid();
        assert_eq!(
            [1, 2, 3].map(|client| news.user(client)),
            [Some(own), Some(own), None]
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_client_cannot_hold_the_program_up() {
        let (mut server, folder) = open("greedy");
        let _deaf = UnixStream::connect(socket(&folder)).unwrap();
        let mut loud = UnixStream::connect(socket(&folder)).unwrap();
        loud.write_all(&[b'x'; LONGEST_LINE + 10]).unwrap();
        server.news();
        assert_eq!(server.clients.len(), 1);
        let mut busy = UnixStream::connect(socket(&folder)).unwrap();
        server.news();
        for _ in 0..10_000 {
            server.say_to_all(&"x".repeat(1000));
        }
        // It has missed something, even if it goes on with orders.
        busy.write_all(b"order\n").unwrap();
        assert_eq!(server.news().lines, [(3, "order".into())]);
        assert_eq!(server.clients.len(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
