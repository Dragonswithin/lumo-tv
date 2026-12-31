// SPDX-License-Identifier: GPL-2.0-or-later
//! The program's side: its own copy of each piece of the chip's memory, and each call passed on.
//!
//! The program writes into its copy. Before a message goes to the signed program, every piece goes to
//! the helper, and after a reply every piece comes back. So it does not matter which of them the
//! message means. The address that the program gets for a piece is the chip's real one.
use crate::wire::{self, FAILED, MOST_ALL, MOST_ONE, OK, ORDER, PART, PIECES, ask};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, OwnedFd};

/// The number of the connection in the program's process.
pub const FILE: i32 = 11;

/// One question and its answer.
pub trait Link {
    fn ask(&mut self, question: &[u8]) -> Result<Vec<u8>>;
}

/// A connection that keeps messages apart, to the helper.
pub struct Connection(pub OwnedFd);

impl Link for Connection {
    fn ask(&mut self, question: &[u8]) -> Result<Vec<u8>> {
        let file = self.0.as_raw_fd();
        let mut answer = vec![0; wire::LONGEST];
        // SAFETY: the kernel reads the question and writes within the length of the answer.
        let got = unsafe {
            let sent = libc::send(
                file,
                question.as_ptr().cast(),
                question.len(),
                libc::MSG_NOSIGNAL,
            );
            if sent < 0 {
                return Err(Error::last_os_error());
            }
            libc::recv(file, answer.as_mut_ptr().cast(), answer.len(), 0)
        };
        match usize::try_from(got) {
            Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(length) => {
                answer.truncate(length);
                Ok(answer)
            }
            Err(_) => Err(Error::last_os_error()),
        }
    }
}

struct Piece {
    address: u32,
    /// Words, so that the program's structures lie as they should.
    copy: Box<[u64]>,
    length: usize,
}

impl Piece {
    fn start(&self) -> *const u8 {
        self.copy.as_ptr().cast()
    }
    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the words have room for this many bytes.
        unsafe { std::slice::from_raw_parts_mut(self.copy.as_mut_ptr().cast(), self.length) }
    }
}

pub struct Client<L> {
    link: L,
    pieces: Vec<Piece>,
}

impl<L: Link> Client<L> {
    pub fn new(link: L) -> Self {
        Self {
            link,
            pieces: Vec::new(),
        }
    }

    /// The first word of the answer and what follows it.
    fn ask(&mut self, words: [u32; 4], bytes: &[u8]) -> Option<(u32, Vec<u8>)> {
        let mut answer = self.link.ask(&wire::message(words, bytes)).ok()?;
        let first = u32::from_le_bytes(answer.get(..4)?.try_into().ok()?);
        answer.drain(..4);
        Some((first, answer))
    }

    fn result(&mut self, words: [u32; 4], bytes: &[u8]) -> u32 {
        self.ask(words, bytes).map_or(FAILED, |answer| answer.0)
    }

    /// The program's copy of new memory of the chip.
    pub fn malloc(&mut self, length: usize) -> Option<*mut u8> {
        let used: usize = self.pieces.iter().map(|piece| piece.length).sum();
        if length == 0
            || length > MOST_ONE
            || used + length > MOST_ALL
            || self.pieces.len() >= PIECES
        {
            return None;
        }
        let (address, _) = self.ask([ask::MALLOC, length as u32, 0, 0], &[])?;
        if address == 0 {
            return None;
        }
        let mut piece = Piece {
            address,
            copy: vec![0; length.div_ceil(8)].into(),
            length,
        };
        let start = piece.bytes().as_mut_ptr();
        self.pieces.push(piece);
        Some(start)
    }

    /// The chip's address of a place in one of the copies, or 0.
    pub fn address(&self, place: *const u8) -> u32 {
        let place = place as usize;
        let within = |piece: &&Piece| {
            let start = piece.start() as usize;
            (start..start + piece.length).contains(&place)
        };
        let found = self.pieces.iter().find(within);
        found.map_or(0, |piece| {
            piece.address + (place - piece.start() as usize) as u32
        })
    }

    pub fn free(&mut self, place: *const u8) {
        if let Some(at) = self.pieces.iter().position(|piece| piece.start() == place) {
            let address = self.pieces.remove(at).address;
            self.result([ask::FREE, address, 0, 0], &[]);
        }
    }

    pub fn load(&mut self, slot: u32) -> u32 {
        self.result([ask::LOAD, slot, 0, 0], &[])
    }

    pub fn unload(&mut self, slot: u32) -> u32 {
        self.result([ask::UNLOAD, slot, 0, 0], &[])
    }

    /// Bring every piece to the helper, then send the order.
    pub fn send(&mut self, channel: u32, order: [u32; ORDER]) -> u32 {
        for at in 0..self.pieces.len() {
            let address = self.pieces[at].address;
            let bytes = self.pieces[at].bytes().to_vec();
            for (number, part) in bytes.chunks(PART).enumerate() {
                let from = (number * PART) as u32;
                if self.result([ask::WRITE, address, from, 0], part) != OK {
                    return FAILED;
                }
            }
        }
        let order: Vec<u8> = order.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.result([ask::SEND, channel, 0, 0], &order)
    }

    /// The next reply. With one, every piece comes back, because the signed program may have written
    /// into any of them.
    pub fn get(&mut self, channel: u32) -> (u32, [u32; ORDER]) {
        let none = (FAILED, [0; ORDER]);
        let Some((result, bytes)) = self.ask([ask::GET, channel, 0, 0], &[]) else {
            return none;
        };
        if result != OK {
            return (result, [0; ORDER]);
        }
        let Some(reply) = wire::words(&bytes) else {
            return none;
        };
        for at in 0..self.pieces.len() {
            let address = self.pieces[at].address;
            let length = self.pieces[at].length;
            for from in (0..length).step_by(PART) {
                let part = PART.min(length - from);
                let question = [ask::READ, address, from as u32, part as u32];
                match self.ask(question, &[]) {
                    Some((OK, bytes)) if bytes.len() == part => {
                        self.pieces[at].bytes()[from..from + part].copy_from_slice(&bytes);
                    }
                    _ => return none,
                }
            }
        }
        (result, reply)
    }
}
