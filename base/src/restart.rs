// SPDX-License-Identifier: GPL-2.0-or-later
//! Remembers across a restart of the TV whether Lumo expected one, and why.
//!
//! The power controller takes the power away and gives it back after an order and after a
//! missing sign of life. It reports both in the same way, see `controller::Reason`, and the log
//! goes with the power. So the base leaves a word on the card first: that it gives the order, or
//! that it holds the signs of life back because the chips are silent.
//!
//! Without such a word the base had no time for one, or did not know. Then the whole system may
//! have stopped. It can also be another program that gave the order, such as the restore mode of
//! `lumo-first`, or a release of Lumo from before this file.
//!
//! The word is a small file in the folder of the base. The thread of `store` writes it, so a card
//! that hangs cannot hold up a restart. `recall` takes it away, so it counts for one start only.
//! Nothing but the log depends on it.
use crate::note;
use std::fs::{self, File};
use std::io::{ErrorKind, Result, Write};
use std::path::Path;

const FILE: &str = "restart";

/// Why the base expects a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Somebody has asked for it, or an update needs it.
    Ordered,
    /// The chips do not answer, so the controller hears no sign of life any more.
    Silence,
}

impl Cause {
    const ALL: [Self; 2] = [Self::Ordered, Self::Silence];

    fn word(self) -> &'static str {
        match self {
            Self::Ordered => "ordered",
            Self::Silence => "silence",
        }
    }
}

/// Leave word about a restart that may come now, or take it back.
pub fn expect(own: &Path, cause: Option<Cause>) -> Result<()> {
    let place = own.join(FILE);
    match cause {
        Some(cause) => {
            fs::create_dir_all(own)?;
            let mut file = File::create(place)?;
            file.write_all(cause.word().as_bytes())?;
            file.sync_all()?;
        }
        None => match fs::remove_file(place) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            done => done?,
        },
    }
    File::open(own)?.sync_all()
}

/// What was left before this start. Another call finds nothing.
pub fn recall(own: &Path) -> Option<Cause> {
    let word = fs::read(own.join(FILE)).ok()?;
    if let Err(error) = expect(own, None) {
        note!("the word about the last restart stays: {error}");
    }
    // A power cut in the middle of the writing leaves no whole word.
    let is_it = |cause: &Cause| cause.word().as_bytes() == word;
    Cause::ALL.into_iter().find(is_it)
}

/// A line for the log about a restart by the controller. `count` is how many there were since the
/// TV has had power.
pub fn explain(cause: Option<Cause>, count: u8) -> String {
    let why = match cause {
        Some(Cause::Ordered) => "as ordered",
        Some(Cause::Silence) => "because the chips did not answer",
        None => "and Lumo did not expect it",
    };
    format!("the power controller has restarted the TV, {why} (number {count} since it has power)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder for one test, which disappears with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("lumo-restart-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_word_counts_for_one_start() {
        // The folder is missing before the first start.
        let folder = Folder::new("once");
        assert_eq!(recall(&folder.0), None);
        for cause in Cause::ALL {
            expect(&folder.0, Some(cause)).unwrap();
            assert_eq!(recall(&folder.0), Some(cause));
            assert_eq!(recall(&folder.0), None);
        }
    }

    #[test]
    fn chips_that_answer_again_take_the_word_back() {
        let folder = Folder::new("back");
        expect(&folder.0, Some(Cause::Silence)).unwrap();
        expect(&folder.0, None).unwrap();
        expect(&folder.0, None).unwrap();
        assert_eq!(recall(&folder.0), None);
    }

    #[test]
    fn half_a_word_is_none_and_does_not_stay() {
        let folder = Folder::new("half");
        fs::create_dir_all(&folder.0).unwrap();
        for word in [&b""[..], b"order", b"ordered\n", b"\xff"] {
            fs::write(folder.0.join(FILE), word).unwrap();
            assert_eq!(recall(&folder.0), None);
            assert!(!folder.0.join(FILE).exists());
        }
    }

    #[test]
    fn each_cause_reads_differently() {
        let [ordered, silence] = Cause::ALL.map(|cause| explain(Some(cause), 1));
        let unknown = explain(None, 2);
        assert!(ordered.contains("as ordered"));
        assert!(silence.contains("chips did not answer"));
        assert!(unknown.contains("did not expect it") && unknown.contains("number 2"));
    }
}
