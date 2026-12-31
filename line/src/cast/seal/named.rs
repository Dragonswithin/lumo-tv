// SPDX-License-Identifier: GPL-2.0-or-later
//! The question to `lumo-playready`, which holds the PlayReady keys: an `Open` that also names the key.
//!
//! PlayReady's call takes one key, so each order is asked about by itself. Widevine's `Open` stays as it
//! is, and the two have different lengths, so neither process takes the other's question. The answer is
//! the same as to an `Open`, without a name: whoever asked knows which key it was. So `Opener::answer`
//! gives `Opened::All` or `Opened::Failed`.
//!
//! The base knows from the app which of the two it has started, and says so to its `Opener`. `Keys` never
//! comes from the program that plays the film.
use super::{Open, Opener};
use std::io::{ErrorKind, Result};

/// The most bytes in the name of a key in an order of Netflix's program.
pub const LONGEST_NAME: usize = 32;

/// Which process is at the other end of an `Opener`, and so how to ask it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keys {
    /// `lumo-cast-seal`. One `Open` is for all orders up to its end.
    #[default]
    Widevine,
    /// `lumo-playready`. Each order has an `OpenNamed` of its own.
    PlayReady,
}

/// Have the order at the read pointer of a list opened with the key of this name. The list's header
/// says where the orders end: it must be behind this one order only. A name says which film somebody
/// watches, so no log gets it, and this has no `Debug`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OpenNamed<'a> {
    /// The list and the end of the order, as in `Open`.
    pub open: Open,
    pub name: &'a [u8],
}

impl<'a> OpenNamed<'a> {
    pub const LONGEST: usize = Open::BYTES + LONGEST_NAME;

    /// Nothing unless there are 1 to `LONGEST_NAME` bytes of a name.
    fn to_bytes(self) -> Option<Vec<u8>> {
        let fits = (1..=LONGEST_NAME).contains(&self.name.len());
        fits.then(|| [&self.open.to_bytes()[..], self.name].concat())
    }

    /// The question in a message, if it is one.
    pub fn read(message: &'a [u8]) -> Option<Self> {
        let (open, name) = message.split_at_checked(Open::BYTES)?;
        let open = Open::read(open)?;
        let fits = (1..=LONGEST_NAME).contains(&name.len());
        fits.then_some(Self { open, name })
    }
}

impl Opener {
    /// The same connection, for the process with these keys.
    pub fn with(self, keys: Keys) -> Self {
        Self { keys, ..self }
    }

    pub fn keys(&self) -> Keys {
        self.keys
    }

    /// As `ask`, with the key's name. One question at a time, and `answer` says what came of it.
    pub fn ask_named(&mut self, question: OpenNamed) -> Result<()> {
        let bytes = question.to_bytes().ok_or(ErrorKind::InvalidInput)?;
        self.send(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Open = Open { list: 1, end: 2 };

    #[test]
    fn a_named_question_and_a_plain_one_are_never_taken_for_each_other() {
        for name in [&[7][..], &[7; LONGEST_NAME]] {
            let bytes = OpenNamed { open: OPEN, name }.to_bytes().unwrap();
            let read = OpenNamed::read(&bytes).unwrap();
            assert!(read.open == OPEN && read.name == name);
            assert_eq!(Open::read(&bytes), None);
        }
        assert!(OpenNamed::read(&OPEN.to_bytes()).is_none());
        assert!(OpenNamed::read(&[0; OpenNamed::LONGEST + 1]).is_none());
        for name in [&[][..], &[0; LONGEST_NAME + 1]] {
            let (mut opener, _other) = Opener::pair().unwrap();
            let refused = opener.ask_named(OpenNamed { open: OPEN, name });
            assert_eq!(refused.unwrap_err().kind(), ErrorKind::InvalidInput);
            assert!(!opener.is_asking());
        }
    }
}
