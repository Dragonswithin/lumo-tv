// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether the login behind this command began after a change was active.
//!
//! Keeping a change needs proof that root login still works with it. A shell
//! that was already open proves nothing, and neither does a new command over
//! a reused SSH connection. Both run below a server process that is older
//! than the change. So `fresh()` finds the nearest SSH server process above
//! the command and compares its start with the time the supervisor recorded.
//!
//! Two servers can carry an approval: the one the owner used before the
//! change, and Lumo's backup login (home/fallback). An approval through the
//! backup shows only that the backup works.
//!
//! This guards against a mistake, not an attacker: SSH has already
//! authenticated the owner, and root can bypass any check here.
//!
//! Times are hundredths of a second since boot, the unit of both
//! `/proc/uptime` and the start time in `/proc/PID/stat`. They do not move
//! when the TV sets its clock.

/// Linux stores at most 15 bytes of a program's name.
const NAME: usize = 15;
const SERVERS: usize = 2;
/// Shells and wrappers between the server and the command.
const DEPTH: usize = 16;

/// Written by the supervisor after the change became active.
pub struct After {
    time: u64,
    servers: Vec<String>,
}

impl After {
    /// Eight big-endian bytes of time, then one or two process names with a
    /// line feed between them. Each names the process that carries a login,
    /// which can differ from the server's listening process.
    pub const MAX: usize = 8 + SERVERS * (NAME + 1) - 1;

    pub fn parse(record: &[u8]) -> Option<Self> {
        let (time, names) = record.split_first_chunk::<8>()?;
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        let servers: Vec<_> = std::str::from_utf8(names)
            .ok()?
            .split('\n')
            .map(str::to_owned)
            .collect();
        let valid = |name: &String| (1..=NAME).contains(&name.len()) && name.bytes().all(plain);
        if servers.len() > SERVERS || !servers.iter().all(valid) {
            return None;
        }
        Some(Self {
            time: u64::from_be_bytes(*time),
            servers,
        })
    }
}

struct Process {
    name: String,
    parent: u32,
    start: u64,
}

/// The name can contain spaces and brackets, so fields count from the last one.
fn process(stat: &str) -> Option<Process> {
    let (head, tail) = stat.rsplit_once(')')?;
    let mut fields = tail.split_ascii_whitespace();
    Some(Process {
        name: head.split_once('(')?.1.to_owned(),
        parent: fields.nth(1)?.parse().ok()?,
        start: fields.nth(17)?.parse().ok()?,
    })
}

/// `stat` returns the text of `/proc/PID/stat`. Anything unreadable, an
/// unknown server or a start within the same hundredth counts as not fresh.
pub fn fresh(after: &After, mut pid: u32, stat: impl Fn(u32) -> Option<String>) -> bool {
    for _ in 0..DEPTH {
        let Some(found) = stat(pid).as_deref().and_then(process) else {
            return false;
        };
        if after.servers.contains(&found.name) {
            return found.start > after.time;
        }
        pid = found.parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: u32, name: &str, parent: u32, start: u64) -> String {
        format!("{pid} ({name}) S {parent} 1 1 0 -1 4194560 1 2 3 4 5 6 7 8 20 0 1 0 {start} 99 1\n")
    }

    fn after(time: u64, server: &str) -> After {
        After::parse(&[&time.to_be_bytes()[..], server.as_bytes()].concat()).unwrap()
    }

    /// Listener 10, connection 20, shell 30 and command 40.
    fn chain(connection: u64) -> impl Fn(u32) -> Option<String> {
        move |pid| match pid {
            10 => Some(row(10, "sshd", 1, 50)),
            20 => Some(row(20, "sshd", 10, connection)),
            30 => Some(row(30, "odd) (name", 20, 5000)),
            40 => Some(row(40, "timeout", 30, 5001)),
            _ => None,
        }
    }

    #[test]
    fn only_a_connection_newer_than_the_change_is_fresh() {
        let change = after(1000, "sshd");
        assert!(fresh(&change, 40, chain(1001)));
        // Reused connection, or a start too close to call.
        assert!(!fresh(&change, 40, chain(999)));
        assert!(!fresh(&change, 40, chain(1000)));
        // The old listener must not hide a new connection, or the reverse.
        assert!(!fresh(&change, 10, chain(1001)));
    }

    #[test]
    fn either_server_counts_and_the_nearest_one_decides() {
        let both = after(1000, "sshd\nlumo-fallback");
        assert!(fresh(&both, 40, chain(1001)));
        assert!(!fresh(&both, 40, chain(999)));
        // A backup login made inside an old shell is itself new.
        let nested = |pid| match pid {
            50 => Some(row(50, "sh", 45, 1002)),
            45 => Some(row(45, "lumo-fallback", 40, 1001)),
            _ => chain(500)(pid),
        };
        assert!(fresh(&both, 50, nested));
        assert!(!fresh(&after(1000, "sshd"), 50, nested));
    }

    #[test]
    fn unknown_or_unreadable_history_is_not_fresh() {
        assert!(!fresh(&after(1, "dropbear"), 40, chain(2000)));
        assert!(!fresh(&after(1, "sshd"), 41, chain(2000)));
        assert!(!fresh(&after(1, "sshd"), 40, |_| Some("40 (sshd) S 1".into())));
        assert!(!fresh(&after(1, "sshd"), 40, |_| Some(row(40, "loop", 40, 9))));
    }

    #[test]
    fn refuse_a_malformed_supervisor_record() {
        for bad in [
            b"".as_slice(),
            &[0; 7],
            &[0; 8],
            b"\0\0\0\0\0\0\0\x01ss hd",
            b"\0\0\0\0\0\0\0\x01sixteen-bytes-xx",
            b"\0\0\0\0\0\0\0\x01sshd\n",
            b"\0\0\0\0\0\0\0\x01sshd\n\ndropbear",
            b"\0\0\0\0\0\0\0\x01one\ntwo\nthree",
        ] {
            assert!(After::parse(bad).is_none());
        }
    }
}
