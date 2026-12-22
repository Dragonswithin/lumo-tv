// SPDX-License-Identifier: GPL-2.0-or-later
//! The one line that starts Lumo's backup login (home/fallback) with the TV.
//!
//! The stock system has no place for an owner's own startup programs. The
//! line therefore goes into a stock startup script that the TV runs once per
//! boot and that the owner may already have extended. `add` and `remove` only
//! transform bytes. The caller chooses the file, writes it and keeps a copy.
//!
//! The line goes directly after `#!/bin/sh`. That place does not depend on how
//! the owner's own additions end, and a later command that exits or hangs
//! cannot stop it. All other bytes stay as they are, so removal is exact even
//! if the owner edits the rest of the script in between.
//!
//! The command runs in its own background shell. The script does not wait for
//! it, and a missing or damaged program ends only that shell. The program and
//! its keys are under /system because the TV makes /data writable by every
//! program at each boot, and root must not run anything from there.
#![forbid(unsafe_code)]

const SHELL: &[u8] = b"#!/bin/sh\n";
/// Any mention of this directory means that the script was already changed.
const FOLDER: &[u8] = b"/system/lumo/";
/// A login inherits the server's umask, so the line sets the usual one for
/// root. Otherwise it would depend on init and on the rest of the script.
pub const LINE: &[u8] = b"(umask 022; exec /system/lumo/lumo-fallback -p 2222 \
-r /system/lumo/access/host_key -D /system/lumo/access) >/dev/null 2>&1 &\n";

pub fn mentions(script: &[u8]) -> bool {
    script.windows(FOLDER.len()).any(|part| part == FOLDER)
}

/// The script with the line added, or None if it is not a plain shell script
/// or already refers to Lumo's directory.
pub fn add(script: &[u8]) -> Option<Vec<u8>> {
    let rest = script.strip_prefix(SHELL)?;
    (!mentions(script)).then(|| [SHELL, LINE, rest].concat())
}

/// The script without the line, or None if the exact line is not where `add`
/// puts it or if anything else refers to Lumo's directory.
pub fn remove(script: &[u8]) -> Option<Vec<u8>> {
    let rest = script.strip_prefix(SHELL)?.strip_prefix(LINE)?;
    (!mentions(rest)).then(|| [SHELL, rest].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOCK: &[u8] = b"#!/bin/sh\nrm /data/example/*\n\n";

    #[test]
    fn removal_restores_every_byte() {
        // The last two end without a newline and in the middle of a string.
        for owner in [&b""[..], b"/own/sshd -p 22 &", b"exit 0\necho 'open \\"] {
            let script = [STOCK, owner].concat();
            let changed = add(&script).unwrap();
            assert_eq!(changed.len(), script.len() + LINE.len());
            assert_eq!(remove(&changed).unwrap(), script);
        }
    }

    #[test]
    fn later_edits_by_the_owner_survive_removal() {
        let edited = [&add(STOCK).unwrap(), &b"/own/tool &\n"[..]].concat();
        assert_eq!(remove(&edited).unwrap(), [STOCK, b"/own/tool &\n"].concat());
    }

    #[test]
    fn other_files_are_refused() {
        for script in [
            &b""[..],
            b"#!/bin/sh",
            b"#!/bin/bash\nid\n",
            b"\n#!/bin/sh\n",
            b"\x7fELF",
        ] {
            assert_eq!(add(script), None);
        }
        let once = add(STOCK).unwrap();
        assert_eq!(add(&once), None);
        assert_eq!(remove(STOCK), None);
        let moved = [STOCK, LINE].concat();
        assert_eq!(remove(&moved), None);
        assert_eq!(remove(&[&once, LINE].concat()), None);
    }

    #[test]
    fn the_line_is_one_background_command() {
        assert!(LINE.ends_with(b" &\n"));
        assert_eq!(LINE.iter().filter(|b| **b == b'\n').count(), 1);
    }
}
