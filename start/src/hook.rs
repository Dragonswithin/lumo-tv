// SPDX-License-Identifier: GPL-2.0-or-later
//! The one line in a script of the original that asks which system the TV starts.
//!
//! `init` runs this script after the partitions are there and before it starts any service,
//! and it waits for its end. The script itself only sets up reports about crashes. So the TV
//! starts even if this file is missing or damaged, and no other script that runs this early
//! can say that.
//!
//! The functions only transform bytes. `install` reads and writes the file.

/// The script, below the folder of the system.
pub const SCRIPT: &str = "bin/process_coredump.sh";
/// The copy of this program that the line runs, and its folder. They are on the system
/// partition, because the line has to find them before anything else is decided.
pub const FOLDER: &str = "lumo";
pub const PROGRAM: &str = "lumo/lumo-start";

const SHELL: &[u8] = b"#!/bin/sh\n";
/// Without the program the line does nothing.
const LINE: &[u8] = b"test -x /system/lumo/lumo-start && /system/lumo/lumo-start choose\n";
const MENTION: &[u8] = b"/system/lumo/";

/// The script with the line at its end. None if it is no complete shell script or if Lumo is
/// already mentioned in it.
pub fn add(script: &[u8]) -> Option<Vec<u8>> {
    let whole = script.starts_with(SHELL) && script.ends_with(b"\n");
    (whole && !mentions(script)).then(|| [script, LINE].concat())
}

/// The script as it was before `add`, byte for byte. None if it does not end with the line or
/// if something else mentions Lumo.
pub fn remove(script: &[u8]) -> Option<Vec<u8>> {
    let before = script.strip_suffix(LINE)?;
    (before.ends_with(b"\n") && !mentions(before)).then(|| before.to_vec())
}

fn mentions(script: &[u8]) -> bool {
    script.windows(MENTION.len()).any(|part| part == MENTION)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &[u8] = b"#!/bin/sh\n\nif true; then\n    echo 1 > /tmp/x\nfi\n";

    #[test]
    fn the_line_comes_last_and_goes_without_a_trace() {
        let changed = add(SCRIPT).unwrap();
        assert!(changed.starts_with(SCRIPT) && changed.ends_with(b"lumo-start choose\n"));
        assert_eq!(remove(&changed).unwrap(), SCRIPT);
        // The path in the line is the one where `install` puts the program.
        assert!(String::from_utf8(changed).unwrap().contains(PROGRAM));
    }

    #[test]
    fn an_unexpected_script_stays_as_it_is() {
        let changed = add(SCRIPT).unwrap();
        for script in [
            &b""[..],
            b"\x7fELF\n",
            b"#!/bin/sh",
            b"#!/bin/sh\necho",
            &changed,
        ] {
            assert_eq!(add(script), None);
        }
        let more = [&changed, &b"echo later\n"[..]].concat();
        let twice = [&changed, LINE].concat();
        for script in [&b""[..], SCRIPT, LINE, &more, &twice] {
            assert_eq!(remove(script), None);
        }
    }
}
