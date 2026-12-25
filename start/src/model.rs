// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether this TV is one that Lumo knows.
//!
//! Lumo talks to the chips of one board, drives the lamps of one panel and uses the drivers of
//! one kernel. Nobody has tried what the same orders do on another model or with another version
//! of the firmware. So Lumo neither installs itself nor starts on a TV that it does not know.
//!
//! The maker gave every board and every panel a number. A locked script of the TV reads both
//! and writes them into two small files, each time the TV starts. `init` runs it before the
//! system partition is there, so before `hook` asks for a system. The kernel says when it was
//! built, and it only changes together with the rest of the locked part. If something of this
//! is missing, Lumo does not start either.
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

/// The numbers of the M60-D1.
const BOARD: u32 = 0x68;
const PANEL: u32 = 0x27;
/// The day in the kernel of firmware 11.0.120.1-1.
const BUILT: &str = "Mon Dec 7 11:31:25 CST 2020";

/// An error if the TV below `root` is another model or has another version of the firmware.
pub fn check(root: &Path) -> Result<()> {
    let number = |file| number(&root.join(file));
    let (board, panel) = (number("tmp/boardid"), number("tmp/panelid"));
    let kernel = fs::read_to_string(root.join("proc/version")).unwrap_or_default();
    let what = if (board, panel) != (Some(BOARD), Some(PANEL)) {
        let name = |number: Option<u32>| number.map_or("unknown".into(), |n| format!("{n:#x}"));
        format!("Its board is {} and its panel {}", name(board), name(panel))
    } else if !kernel.trim_end().ends_with(BUILT) {
        "It has another version of the firmware than 11.0.120.1-1".into()
    } else {
        return Ok(());
    };
    let text = format!("Lumo does not know this TV. {what}");
    Err(Error::new(ErrorKind::Unsupported, text))
}

/// A file with a number like `0x68` and perhaps spaces.
fn number(file: &Path) -> Option<u32> {
    let text = fs::read_to_string(file).ok()?;
    u32::from_str_radix(text.trim().strip_prefix("0x")?, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KERNEL: &str = "Linux version 3.10.0 (x@y) #1 SMP Mon Dec 7 11:31:25 CST 2020\n";

    /// The answer for a TV with these files.
    fn answer(
        name: &str,
        board: Option<&str>,
        panel: Option<&str>,
        kernel: Option<&str>,
    ) -> String {
        let root = std::env::temp_dir().join(format!("lumo-model-{}-{name}", std::process::id()));
        for (file, text) in [
            ("tmp/boardid", board),
            ("tmp/panelid", panel),
            ("proc/version", kernel),
        ] {
            let file = root.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            if let Some(text) = text {
                fs::write(file, text).unwrap();
            }
        }
        let answer = check(&root);
        fs::remove_dir_all(&root).unwrap();
        answer.map_or_else(|error| error.to_string(), |()| "known".into())
    }

    #[test]
    fn only_the_known_board_with_the_known_panel_will_do() {
        assert_eq!(
            answer("own", Some("0x68 \n"), Some("0x27 \n"), Some(KERNEL)),
            "known"
        );
        for (name, board, panel, expected) in [
            (
                "panel",
                Some("0x68 \n"),
                Some("0x17 \n"),
                "Its board is 0x68 and its panel 0x17",
            ),
            (
                "board",
                Some("0x30\n"),
                Some("0x27\n"),
                "Its board is 0x30 and its panel 0x27",
            ),
            (
                "none",
                None,
                None,
                "Its board is unknown and its panel unknown",
            ),
            (
                "empty",
                Some("0x68"),
                Some(""),
                "Its board is 0x68 and its panel unknown",
            ),
            (
                "words",
                Some("68"),
                Some("0xzz"),
                "Its board is unknown and its panel unknown",
            ),
        ] {
            let text = format!("Lumo does not know this TV. {expected}");
            assert_eq!(answer(name, board, panel, Some(KERNEL)), text);
        }
    }

    #[test]
    fn only_the_known_firmware_will_do() {
        for (name, kernel) in [
            (
                "newer",
                Some("Linux version 3.10.0 (x@y) #1 SMP Tue Jan 4 10:00:00 CST 2022\n"),
            ),
            ("nothing", Some("")),
            ("unreadable", None),
        ] {
            let text = answer(name, Some("0x68"), Some("0x27"), kernel);
            assert!(
                text.ends_with("another version of the firmware than 11.0.120.1-1"),
                "{text}"
            );
        }
    }
}
