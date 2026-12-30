// SPDX-License-Identifier: GPL-2.0-or-later
//! What network the TV is in: its own addresses, the networks that it reaches without a
//! router, whether there is a way to everybody else, and the servers that know names.
//! `keeper` reads it and ends every relay as soon as it is different. A relay gets a copy as
//! `text` and works with the same one until it ends.
//!
//! The networks come from `lumo_net::nearby`, the same source as for the firewall rules of
//! the relays' users (`net/src/going.rs`). So both mean the same by "home". The servers come
//! from the file that `lumo-net` writes for all programs of the TV.
//!
//! `Watch` hears of every change. Begin it before the first `read`, or a change in between
//! gets lost.
use super::{address::Routes, dns::Pinned};
use lumo_net::nearby::{self, Network};
use lumo_net::netlink::{DUMP, Message, Netlink, Request, find, long};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::net::IpAddr;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// Where `lumo-net` has its socket and the file with the servers.
pub const FOLDER: &str = "/tmp/lumo-net";
const NAMES: &str = "resolv.conf";
/// Both the file with the servers and a `text` are far smaller.
const MOST: u64 = 64 * 1024;

/// A mark on a route that the kernel has only for itself, for a single receiver. IPv6 makes
/// one for each device that the TV talks to.
const COPIED: u32 = 0x200;
const EVENTS: [u32; 6] = [
    libc::RTNLGRP_LINK,
    libc::RTNLGRP_IPV4_IFADDR,
    libc::RTNLGRP_IPV4_ROUTE,
    libc::RTNLGRP_IPV6_IFADDR,
    libc::RTNLGRP_IPV6_ROUTE,
    libc::RTNLGRP_IPV6_PREFIX,
];

/// All lists are sorted, so two of these are equal if nothing has changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    own: Vec<IpAddr>,
    near: Vec<Network>,
    /// Whether there is a router, for IPv4 and for IPv6.
    ways: [bool; 2],
    /// In the order in which `lumo-net` prefers them.
    names: Vec<IpAddr>,
}

impl Around {
    /// Ask the kernel, and read the servers from `folder`. One of `users` has to own that file.
    pub fn read(kernel: &mut Netlink, folder: &Path, users: &[u32]) -> Result<Self> {
        let request = Request::new(libc::RTM_GETADDR, DUMP, &[0; 8]);
        let own = kernel.ask(request)?.iter().filter_map(own).collect();
        // Groups have a route of their own in IPv6. No relay may reach one, see `address`.
        let mut near = nearby::networks(kernel)?;
        near.extend(nearby::reached(kernel)?);
        near.retain(|(address, _)| !address.is_multicast());
        let request = Request::new(libc::RTM_GETROUTE, DUMP, &[0; 12]);
        let mut ways = [false; 2];
        for is_v6 in kernel.ask(request)?.iter().filter_map(way) {
            ways[usize::from(is_v6)] = true;
        }
        let names = names(&trusted(&folder.join(NAMES), users)?);
        Ok(Self {
            own,
            near,
            ways,
            names,
        }
        .sorted())
    }

    fn sorted(mut self) -> Self {
        self.own.sort_unstable();
        self.own.dedup();
        self.near.sort_unstable();
        self.near.dedup();
        self
    }

    /// An error means that there is no connection that a relay could use.
    pub fn routes(&self) -> Result<Routes> {
        if self.ways == [false; 2] {
            return Err(ErrorKind::NetworkUnreachable.into());
        }
        Routes::new(&self.own, &self.near, self.ways)
    }

    /// The first server that a relay may use.
    pub fn pinned(&self) -> Result<Pinned> {
        let routes = self.routes()?;
        let mut servers = self.names.iter();
        servers
            .find_map(|server| Pinned::new(&routes, *server).ok())
            .ok_or_else(|| ErrorKind::HostUnreachable.into())
    }

    /// For the relay, without the servers, because it never speaks with one.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for address in &self.own {
            let _ = writeln!(text, "own {address}");
        }
        for (address, prefix) in &self.near {
            let _ = writeln!(text, "near {address}/{prefix}");
        }
        for (there, name) in self.ways.iter().zip(["v4", "v6"]) {
            if *there {
                let _ = writeln!(text, "way {name}");
            }
        }
        text + "end\n"
    }

    /// The end has to be there, so a text that was cut off is an error.
    pub fn from_text(text: &str) -> Result<Self> {
        let mut around = Self::default();
        let lines = text.strip_suffix("end\n").ok_or(ErrorKind::InvalidData)?;
        for line in lines.lines() {
            around.add(line).ok_or(ErrorKind::InvalidData)?;
        }
        Ok(around)
    }

    fn add(&mut self, line: &str) -> Option<()> {
        match line.split_once(' ')? {
            ("own", address) => self.own.push(address.parse().ok()?),
            ("near", network) => {
                let (address, prefix) = network.split_once('/')?;
                self.near
                    .push((address.parse().ok()?, prefix.parse().ok()?));
            }
            ("way", "v4") => self.ways[0] = true,
            ("way", "v6") => self.ways[1] = true,
            _ => return None,
        }
        Some(())
    }
}

/// An address of the TV. The kernel names the other end instead for a line between two.
fn own(message: &Message) -> Option<IpAddr> {
    let (family, list) = (*message.content.first()?, message.content.get(8..)?);
    let bytes = find(list, libc::IFA_LOCAL).or_else(|| find(list, libc::IFA_ADDRESS))?;
    let address: IpAddr = match i32::from(family) {
        libc::AF_INET => <[u8; 4]>::try_from(bytes).ok()?.into(),
        libc::AF_INET6 => <[u8; 16]>::try_from(bytes).ok()?.into(),
        _ => return None,
    };
    (!address.is_loopback()).then_some(address)
}

/// Whether this route is the one to everybody else, and then whether it is for IPv6.
fn way(message: &Message) -> Option<bool> {
    let content = &message.content;
    let is_way = message.kind == libc::RTM_NEWROUTE
        && *content.get(1)? == 0
        && *content.get(7)? == libc::RTN_UNICAST
        && long(content, 8)? & COPIED == 0
        && find(content.get(12..)?, libc::RTA_OIF).is_some();
    let is_v6 = match i32::from(*content.first()?) {
        libc::AF_INET => false,
        libc::AF_INET6 => true,
        _ => return None,
    };
    is_way.then_some(is_v6)
}

/// The text of a file that only one of these users can have written.
fn trusted(path: &Path, users: &[u32]) -> Result<String> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || !users.contains(&about.uid()) || about.mode() & 0o022 != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut text = String::new();
    file.take(MOST).read_to_string(&mut text)?;
    Ok(text)
}

fn names(text: &str) -> Vec<IpAddr> {
    let servers = text.lines().filter_map(|l| l.strip_prefix("nameserver "));
    servers.filter_map(|s| s.trim().parse().ok()).collect()
}

/// Hears of every change of the network and of the servers.
pub struct Watch {
    kernel: Netlink,
    files: OwnedFd,
}

impl Watch {
    pub fn begin(folder: &Path) -> Result<Self> {
        let kernel = Netlink::open(libc::NETLINK_ROUTE)?;
        for group in EVENTS {
            kernel.join(group)?;
        }
        let path = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
        let kinds = libc::IN_MOVED_TO
            | libc::IN_CLOSE_WRITE
            | libc::IN_DELETE
            | libc::IN_ATTRIB
            | libc::IN_DELETE_SELF
            | libc::IN_MOVE_SELF
            | libc::IN_ONLYDIR;
        // SAFETY: the new descriptor belongs to nobody else, and the path is a live C string.
        let files = unsafe {
            let files = libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK);
            if files < 0 {
                return Err(Error::last_os_error());
            }
            let files = OwnedFd::from_raw_fd(files);
            if libc::inotify_add_watch(files.as_raw_fd(), path.as_ptr(), kinds) < 0 {
                return Err(Error::last_os_error());
            }
            files
        };
        Ok(Self { kernel, files })
    }

    /// Readable as soon as `changed` has something to say.
    pub fn waits(&self) -> [RawFd; 2] {
        [self.kernel.as_fd().as_raw_fd(), self.files.as_raw_fd()]
    }

    /// Take everything that has arrived. If it says yes, `read` again. After an error this
    /// can't hear any more, or has missed something, so begin a new one.
    pub fn changed(&self) -> Result<bool> {
        let events = self.kernel.events()?;
        Ok(self.files_changed()? | events.iter().any(matters))
    }

    fn files_changed(&self) -> Result<bool> {
        const HEAD: usize = size_of::<libc::inotify_event>();
        let (mut buffer, mut changed) = ([0u8; 4096], false);
        loop {
            // SAFETY: the kernel writes whole events, at most the length of this buffer.
            let count = unsafe {
                libc::read(
                    self.files.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            if count < 0 {
                let error = Error::last_os_error();
                return match error.kind() {
                    ErrorKind::WouldBlock => Ok(changed),
                    ErrorKind::Interrupted => continue,
                    _ => Err(error),
                };
            }
            let mut rest = &buffer[..count as usize];
            while let Some((head, after)) = rest.split_at_checked(HEAD) {
                let word = |at: usize| u32::from_ne_bytes(head[at..at + 4].try_into().unwrap());
                let (what, length) = (word(4), word(12) as usize);
                let gone = libc::IN_IGNORED
                    | libc::IN_DELETE_SELF
                    | libc::IN_MOVE_SELF
                    | libc::IN_Q_OVERFLOW;
                if what & gone != 0 {
                    return Err(ErrorKind::NotFound.into());
                }
                let (name, next) = after
                    .split_at_checked(length)
                    .ok_or(ErrorKind::InvalidData)?;
                changed |= name.split(|b| *b == 0).next() == Some(NAMES.as_bytes());
                rest = next;
            }
        }
    }
}

fn matters(event: &Message) -> bool {
    let is_route = [libc::RTM_NEWROUTE, libc::RTM_DELROUTE].contains(&event.kind);
    !is_route || long(&event.content, 8).is_none_or(|flags| flags & COPIED == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_net::link::{self, Address, INSIDE};
    use std::fs;
    use std::net::Ipv4Addr;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::Command;

    /// Run the test with this name once more in an empty network of its own, where it has all
    /// rights and reaches nobody. Whether this is that run.
    fn is_alone(name: &str) -> bool {
        const MARK: &str = "LUMO_TEST_IS_ALONE";
        if std::env::var_os(MARK).is_some() {
            return true;
        }
        let output = Command::new("unshare")
            .args(["--user", "--map-root-user", "--net"])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(MARK, "")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains(" 1 passed"), "{said}");
        false
    }

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("lumo-around-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    /// As `lumo-net` does it, so that a reader never sees half of it.
    fn publish(folder: &Path, text: &str) {
        let new = folder.join("resolv.conf.new");
        fs::write(&new, text).unwrap();
        fs::set_permissions(&new, PermissionsExt::from_mode(0o644)).unwrap();
        fs::rename(new, folder.join(NAMES)).unwrap();
    }

    fn me() -> u32 {
        // SAFETY: this only reads the calling identity.
        unsafe { libc::geteuid() }
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn example() -> Around {
        Around {
            own: vec![ip("192.168.2.5"), ip("2a00:1:2:3::5"), ip("fe80::5")],
            near: vec![
                (ip("192.168.2.0"), 24),
                (ip("192.168.2.5"), 24),
                (ip("2a00:1:2:3::"), 64),
                (ip("fe80::"), 64),
            ],
            ways: [true, false],
            names: vec![ip("192.168.2.5"), ip("192.168.2.1")],
        }
    }

    #[test]
    fn a_relay_reads_what_was_written_for_it() {
        let around = example();
        let text = around.text();
        let read = Around::from_text(&text).unwrap();
        assert!(read.names.is_empty(), "a relay needs no server");
        assert_eq!(
            Around {
                names: around.names.clone(),
                ..read
            },
            around
        );
        assert!(around.routes().unwrap().check(ip("192.168.2.9"), true));
        for bad in [
            "",
            &text[..text.len() - 1],
            &text[4..],
            "own 1.2.3\nend\n",
            "near 1.2.3.4\nend\n",
            "near 1.2.3.4/256\nend\n",
            "way v5\nend\n",
            "\nend\n",
        ] {
            assert!(Around::from_text(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_relay_needs_a_router_and_a_server() {
        // The first server here is the TV itself, which no lookup may reach.
        let around = example();
        assert!(around.pinned().is_ok());
        let only = |names: &[&str]| Around {
            names: names.iter().map(|name| ip(name)).collect(),
            ..example()
        };
        assert!(only(&["192.168.2.5", "127.0.0.1"]).pinned().is_err());
        assert!(only(&[]).pinned().is_err());
        let alone = Around {
            ways: [false; 2],
            ..example()
        };
        assert!(alone.routes().is_err() && alone.pinned().is_err());
        assert!(Around::default().routes().is_err());
    }

    #[test]
    fn the_servers_come_only_from_the_right_owner() {
        let folder = folder("names");
        let path = folder.join(NAMES);
        assert!(trusted(&path, &[me()]).is_err());
        publish(
            &folder,
            "# Written by lumo-net.\nsearch lan\nnameserver 192.168.2.1\nnameserver x\n\
             nameserver 9.9.9.9\noptions attempts:5\n",
        );
        let text = trusted(&path, &[me()]).unwrap();
        assert_eq!(names(&text), [ip("192.168.2.1"), ip("9.9.9.9")]);
        assert!(trusted(&path, &[me() + 1]).is_err());
        fs::set_permissions(&path, PermissionsExt::from_mode(0o666)).unwrap();
        assert!(trusted(&path, &[me()]).is_err());
        fs::rename(&path, folder.join("other")).unwrap();
        std::os::unix::fs::symlink(folder.join("other"), &path).unwrap();
        assert!(trusted(&path, &[me()]).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_change_is_heard_and_read() {
        if !is_alone("network::around::tests::a_change_is_heard_and_read") {
            return;
        }
        let folder = folder("change");
        publish(&folder, "nameserver 203.0.113.1\n");
        let watch = Watch::begin(&folder).unwrap();
        let mut kernel = Netlink::open(libc::NETLINK_ROUTE).unwrap();
        let mut read = || Around::read(&mut kernel, &folder, &[me()]).unwrap();
        assert!(!watch.changed().unwrap());
        let nothing = read();
        assert!(nothing.routes().is_err());

        // The loopback stands in for the cable.
        let mut hand = Netlink::open(libc::NETLINK_ROUTE).unwrap();
        let home = Address {
            address: Ipv4Addr::new(192, 168, 2, 5),
            prefix: 24,
        };
        link::switch(&mut hand, INSIDE, true).unwrap();
        link::set_address(&mut hand, INSIDE, home, 100).unwrap();
        let router = Ipv4Addr::new(192, 168, 2, 1);
        link::set_router(&mut hand, INSIDE, home, router, 100).unwrap();
        assert!(watch.changed().unwrap());
        let first = read();
        assert_eq!(first.ways, [true, false]);
        assert!(first.own.contains(&ip("192.168.2.5")));
        assert!(first.near.contains(&(ip("192.168.2.0"), 24)));
        let routes = first.routes().unwrap();
        assert!(routes.check(ip("8.8.4.4"), false));

        // An outside network becomes a part of the home.
        assert!(!watch.changed().unwrap());
        let more = Address {
            address: Ipv4Addr::new(8, 8, 4, 9),
            prefix: 24,
        };
        link::set_address(&mut hand, INSIDE, more, 100).unwrap();
        assert!(watch.changed().unwrap());
        let second = read();
        assert_ne!(first, second);
        assert!(!second.routes().unwrap().check(ip("8.8.4.4"), false));

        // Another server, a file that is nothing to us, and the end of the folder.
        publish(&folder, "nameserver 203.0.113.2\n");
        assert!(watch.changed().unwrap());
        assert_eq!(read().names, [ip("203.0.113.2")]);
        fs::write(folder.join("lease"), "").unwrap();
        assert!(!watch.changed().unwrap());
        fs::remove_dir_all(&folder).unwrap();
        assert!(watch.changed().is_err());
    }
}
