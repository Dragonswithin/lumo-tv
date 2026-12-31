// SPDX-License-Identifier: GPL-2.0-or-later
//! The program's side and the helper together, with a stand-in for the maker's functions and for the
//! signed program. The stand-in turns the bytes that an order names around, so a reply shows that they
//! went there and came back.
use super::*;
use crate::client::{Client, Link};
use std::cell::RefCell;
use std::rc::Rc;

/// What the stand-in was asked, by name.
type Calls = Rc<RefCell<Vec<&'static str>>>;

#[derive(Default)]
struct StandIn {
    memory: Vec<Box<[u8]>>,
    calls: Calls,
    order: Option<[u32; ORDER]>,
}

/// The stand-in's address of its piece with this number.
fn address_of(number: usize) -> u32 {
    0x1000_0000 + (number as u32) * 0x20_0000
}

impl Maker for StandIn {
    fn malloc(&mut self, length: usize) -> Option<(*mut u8, u32)> {
        self.memory.push(vec![0xee; length].into());
        let number = self.memory.len() - 1;
        Some((self.memory[number].as_mut_ptr(), address_of(number)))
    }
    fn free(&mut self, _memory: *mut u8) {
        self.calls.borrow_mut().push("free");
    }
    fn load(&mut self, address: u32, length: usize, _slot: u32) -> u32 {
        self.calls.borrow_mut().push("load");
        let number = ((address - address_of(0)) / 0x20_0000) as usize;
        if self.memory[number][..length] == *b"signed" {
            OK
        } else {
            FAILED
        }
    }
    fn unload(&mut self, _slot: u32) -> u32 {
        self.calls.borrow_mut().push("unload");
        OK
    }
    fn send(&mut self, _channel: u32, order: &[u32; ORDER]) -> u32 {
        self.calls.borrow_mut().push("send");
        self.order = Some(*order);
        OK
    }
    fn get(&mut self, _channel: u32, reply: &mut [u32; ORDER]) -> u32 {
        let Some([_, address, length, _]) = self.order.take() else {
            return NOT_YET;
        };
        let number = ((address - address_of(0)) / 0x20_0000) as usize;
        let from = (address - address_of(number)) as usize;
        self.memory[number][from..from + length as usize].reverse();
        *reply = [1, address, length, 9];
        OK
    }
}

impl Link for Helper<StandIn> {
    fn ask(&mut self, question: &[u8]) -> Result<Vec<u8>> {
        assert!(question.len() <= wire::LONGEST);
        Ok(self.answer(question))
    }
}

fn client() -> (Client<Helper<StandIn>>, Calls) {
    let chip = StandIn::default();
    let calls = chip.calls.clone();
    (Client::new(Helper::new(chip, b"signed".to_vec())), calls)
}

#[test]
fn a_message_goes_to_the_signed_program_and_its_memory_comes_back() {
    let (mut client, calls) = client();
    assert_eq!(client.load(SLOT), OK);
    let length = 2 * PART + 5;
    let memory = client.malloc(length).unwrap();
    let other = client.malloc(8).unwrap();
    // SAFETY: the client's copies have these lengths.
    let (bytes, others) = unsafe {
        (
            std::slice::from_raw_parts_mut(memory, length),
            std::slice::from_raw_parts_mut(other, 8),
        )
    };
    bytes
        .iter_mut()
        .enumerate()
        .for_each(|(i, byte)| *byte = i as u8);
    others.copy_from_slice(b"12345678");
    let address = client.address(memory);
    assert_ne!(address, 0);
    assert_eq!(client.address(memory.wrapping_add(7)), address + 7);
    assert_eq!(client.address(std::ptr::null()), 0);

    assert_eq!(client.get(REPLIES).0, NOT_YET);
    assert_eq!(client.send(SLOT, [0, address, length as u32, 0]), OK);
    let (result, reply) = client.get(REPLIES);
    assert_eq!((result, reply), (OK, [1, address, length as u32, 9]));
    assert_eq!(bytes[0], (length - 1) as u8);
    assert_eq!(bytes[length - 1], 0);
    assert_eq!(others, b"12345678");

    client.free(memory);
    assert_eq!(client.address(memory), 0);
    assert_eq!(*calls.borrow(), ["load", "free", "send", "free"]);
}

#[test]
fn only_what_the_program_does_gets_to_the_chip() {
    let (mut client, calls) = client();
    let memory = client.malloc(64).unwrap();
    let address = client.address(memory);
    // Nothing is sent before the signed program is loaded, and only into its slot.
    assert_eq!(client.send(SLOT, [0, address, 64, 0]), FAILED);
    assert_eq!(client.load(SLOT + 1), FAILED);
    assert_eq!(client.unload(SLOT + 1), FAILED);
    assert_eq!(client.load(SLOT), OK);
    for (channel, order) in [
        (SLOT, [1, address, 64, 0]),
        (SLOT, [0, address, 65, 0]),
        (SLOT, [0, address - 1, 4, 0]),
        (SLOT, [0, address, u32::MAX, 0]),
        (SLOT, [0, address, 64, 1]),
        (REPLIES, [0, address, 64, 0]),
    ] {
        assert_eq!(client.send(channel, order), FAILED, "{order:x?}");
    }
    assert_eq!(client.get(SLOT).0, FAILED);
    assert!(!calls.borrow().contains(&"send"));
    assert!(client.malloc(0).is_none() && client.malloc(MOST_ONE + 1).is_none());
}

#[test]
fn questions_that_do_not_fit_get_a_no() {
    let mut helper = Helper::new(StandIn::default(), b"signed".to_vec());
    let no = FAILED.to_le_bytes();
    let address = u32::from_le_bytes(
        helper.answer(&wire::message([ask::MALLOC, 16, 0, 0], &[]))[..4]
            .try_into()
            .unwrap(),
    );
    for question in [
        wire::message([ask::WRITE, address, 9, 0], &[0; 8]),
        wire::message([ask::WRITE, address + 1, 0, 0], &[0; 8]),
        wire::message([ask::READ, address, u32::MAX, 4], &[]),
        wire::message([ask::READ, address, 0, 17], &[]),
        wire::message([99, 0, 0, 0], &[]),
        vec![0; 7],
    ] {
        assert_eq!(helper.answer(&question), no, "{question:x?}");
    }
    let calls = helper.maker.calls.clone();
    helper.end();
    assert_eq!(*calls.borrow(), ["free"]);
}

#[test]
fn the_channels_are_looked_for_until_the_signed_program_has_made_both() {
    let mut looks = Vec::new();
    let found = channels(
        |number| {
            looks.push(number);
            // The first one comes a little before the other.
            match looks.len() {
                0..=2 => 0,
                4 => 0,
                _ => number as usize,
            }
        },
        Duration::from_secs(5),
    );
    assert_eq!(found, [SLOT as usize, REPLIES as usize]);
    assert_eq!(looks, [SLOT, REPLIES].repeat(3));
    // One that never comes is a 0, and nothing is sent there.
    assert_eq!(channels(|_| 0, Duration::ZERO), [0, 0]);
}
