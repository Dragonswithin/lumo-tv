// SPDX-License-Identifier: GPL-2.0-or-later
//! One line in the log for each web app that opens: how long its first picture took, and which part
//! of the start took it. It names no app and no address.
//!
//! The parts come from the processes that the start leaves behind, because the kernel keeps the
//! moment at which each one began. The engine takes no part in this and does not change for it:
//!
//! - **checks**: `lumo-web` looks at the installed files, until the launcher's first sandbox.
//! - **sandboxes**: the ones of the network and page processes, until the one of the viewer.
//! - **viewer**: it loads the engine and asks for the process of the page.
//! - **page**: the app loads and is drawn. The engine is there already, see `web/runtime/worker.c`.
//!
//! The kernel counts in steps of 10 ms. What was read from storage meanwhile belongs to the whole TV.
use lumo_base::note;
use std::fs;
use std::time::{Duration, Instant};

/// The viewer starts this small program when it wants the process of the page (`web/runtime/relay.c`).
const PAGE: &str = "WPEWebProcess";
/// `USER_HZ`, in ms.
const TICK: u64 = 10;

pub(super) struct Start {
    begun: Instant,
    read: u64,
}

pub(super) struct First {
    time: Duration,
    read: u64,
}

struct Process {
    pid: u32,
    parent: u32,
    name: String,
    /// In ms since the TV started.
    begun: u64,
}

impl Start {
    pub(super) fn now() -> Self {
        Self {
            begun: Instant::now(),
            read: read_from_storage(),
        }
    }

    /// The first picture is here.
    pub(super) fn ends(self) -> First {
        First {
            time: self.begun.elapsed(),
            read: read_from_storage().saturating_sub(self.read),
        }
    }
}

impl First {
    /// Looks at all processes, so call this when nobody waits for it.
    pub(super) fn tell(self, launcher: u32) {
        let total = self.time.as_millis() as u64;
        let parts = match parts(&processes(), launcher, total) {
            Some([checks, sandboxes, viewer, page]) => {
                format!("checks {checks}, sandboxes {sandboxes}, viewer {viewer}, page {page}")
            }
            None => "parts unknown".into(),
        };
        let read = self.read >> 10;
        note!("Web app: first picture after {total} ms ({parts}), {read} MiB from storage");
    }
}

/// Checks, sandboxes, viewer and page, in ms.
fn parts(all: &[Process], launcher: u32, total: u64) -> Option<[u64; 4]> {
    let find = |pid| all.iter().find(|process| process.pid == pid);
    let begun = find(launcher)?.begun;
    let mut rooms: Vec<_> = all.iter().filter(|p| p.parent == launcher).collect();
    rooms.sort_by_key(|room| (room.begun, room.pid));
    let [first, _, viewer] = rooms[..] else {
        return None;
    };
    let is_below = |mut pid| {
        // Deeper than any process of a visit, and an end if the list was read while it changed.
        for _ in 0..16 {
            match find(pid) {
                Some(process) if process.pid == viewer.pid => return true,
                Some(process) => pid = process.parent,
                None => return false,
            }
        }
        false
    };
    let page = all.iter().find(|p| p.name == PAGE && is_below(p.pid))?;
    Some([
        first.begun.checked_sub(begun)?,
        viewer.begun.checked_sub(first.begun)?,
        page.begun.checked_sub(viewer.begun)?,
        total.saturating_sub(page.begun - begun),
    ])
}

fn processes() -> Vec<Process> {
    let folders = fs::read_dir("/proc").into_iter().flatten().flatten();
    let read = |folder: fs::DirEntry| {
        let pid = folder.file_name().to_str()?.parse().ok()?;
        process(pid, &fs::read_to_string(folder.path().join("stat")).ok()?)
    };
    folders.filter_map(read).collect()
}

/// One line of `/proc/PID/stat`. A name can contain blanks and brackets.
fn process(pid: u32, line: &str) -> Option<Process> {
    let (head, tail) = line.rsplit_once(')')?;
    let mut fields = tail.split_ascii_whitespace();
    Some(Process {
        pid,
        name: head.split_once('(')?.1.into(),
        parent: fields.nth(1)?.parse().ok()?,
        begun: fields.nth(17)?.parse::<u64>().ok()? * TICK,
    })
}

/// In KiB since the TV started.
fn read_from_storage() -> u64 {
    let counts = fs::read_to_string("/proc/vmstat").unwrap_or_default();
    let mut lines = counts.lines();
    let count = lines.find_map(|line| line.strip_prefix("pgpgin ")?.parse().ok());
    count.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit() -> Vec<Process> {
        let process = |pid, parent, name: &str, begun| Process {
            pid,
            parent,
            name: name.into(),
            begun,
        };
        vec![
            process(1, 0, "init", 0),
            // The desktop has a page process too.
            process(30, 1, PAGE, 100),
            process(50, 1, "launch", 5000),
            process(51, 50, "ld-linux-armhf.", 5040),
            process(52, 51, "worker", 5050),
            process(53, 50, "ld-linux-armhf.", 5100),
            process(54, 50, "ld-linux-armhf.", 5200),
            process(55, 54, "ld-linux-armhf.", 5210),
            process(56, 55, "view", 5220),
            process(57, 56, "WPENetworkProce", 5700),
            process(58, 56, PAGE, 5760),
        ]
    }

    #[test]
    fn the_parts_add_up_to_the_whole_start() {
        let found = parts(&visit(), 50, 2960).unwrap();
        assert_eq!(found, [40, 160, 560, 2200]);
        assert_eq!(found.iter().sum::<u64>(), 2960);
    }

    #[test]
    fn a_visit_that_is_ending_has_no_parts() {
        let mut all = visit();
        all.retain(|process| process.pid != 58);
        assert!(parts(&all, 50, 2960).is_none());
        all.retain(|process| process.pid != 50);
        assert!(parts(&all, 50, 2960).is_none());
        assert!(parts(&[], 50, 2960).is_none());
    }

    #[test]
    fn the_kernels_line_gives_the_parent_and_the_moment() {
        let line = "58 (a (b) c) S 56 58 58 0 -1 4202752 11 0 0 0 3 4 0 0 20 0 9 0 576 100 200";
        let found = process(58, line).unwrap();
        assert_eq!((found.parent, found.begun), (56, 5760));
        assert_eq!(found.name, "a (b) c");
        assert!(process(58, "58 (cut) S 56").is_none());
    }
}
