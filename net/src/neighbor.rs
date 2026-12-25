// SPDX-License-Identifier: GPL-2.0-or-later
//! Asks who in the network has an address (ARP, RFC 826).
//!
//! Before anybody can send a packet to a device, it has to answer this. So the answer shows
//! that the device is there, even if it keeps silent about everything else.
use crate::link::Hardware;
use crate::packet::{EVERYBODY, Packets};
use lumo_line::wait;
use std::io::Result;
use std::net::Ipv4Addr;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

/// The kind of these packets.
const KIND: u16 = 0x0806;
const LENGTH: usize = 28;
/// Addresses of Ethernet, which have six bytes, for addresses of IP, which have four.
const FORM: [u8; 6] = [0, 1, 8, 0, 6, 4];
const QUESTION: [u8; 2] = [0, 1];

/// A device at home answers within a few milliseconds. A radio network can lose the
/// question, so it goes out several times.
const PAUSE: Duration = Duration::from_millis(500);
const ATTEMPTS: u32 = 4;

fn question(hardware: Hardware, own: Ipv4Addr, wanted: Ipv4Addr) -> Vec<u8> {
    let (own, wanted) = (own.octets(), wanted.octets());
    [&FORM[..], &QUESTION, &hardware, &own, &[0; 6], &wanted].concat()
}

/// Who says in this packet that the address is theirs. That can also be a question to
/// somebody else, because it names its sender in the same place.
fn owner(packet: &[u8], wanted: Ipv4Addr) -> Option<Hardware> {
    let packet = packet.get(..LENGTH)?;
    let is_theirs = packet[..6] == FORM && packet[14..18] == wanted.octets();
    packet[8..14].try_into().ok().filter(|_| is_theirs)
}

/// Ask who has these addresses behind the interface `index`, all at the same time. `own` is
/// the address of the TV there, or 0.0.0.0 if nobody must take it for its owner yet.
///
/// `hear` gets how many pauses are over and who has been found so far, after each pause and
/// as soon as somebody else answers. It says whether to go on. After two seconds nobody
/// else is going to answer.
pub fn ask<const N: usize>(
    index: u32,
    hardware: Hardware,
    own: Ipv4Addr,
    wanted: [Ipv4Addr; N],
    mut hear: impl FnMut(u32, [Option<Hardware>; N]) -> bool,
) -> Result<()> {
    let packets = Packets::open(index, KIND)?;
    let mut owners = [None; N];
    for pauses in 0..ATTEMPTS {
        for (wanted, _) in wanted.iter().zip(&owners).filter(|(_, o)| o.is_none()) {
            packets.send(EVERYBODY, &question(hardware, own, *wanted))?;
        }
        let end = Instant::now() + PAUSE;
        // The time counts for each packet, so a flood of others cannot hold this up.
        while let Some(rest) = end.checked_duration_since(Instant::now()) {
            let Some((packet, _)) = packets.receive()? else {
                wait(&[packets.as_fd()], rest)?;
                continue;
            };
            let before = owners;
            for (wanted, known) in wanted.iter().zip(&mut owners) {
                let found = owner(&packet, *wanted).filter(|owner| *owner != hardware);
                *known = known.or(found);
            }
            if owners != before && !hear(pauses, owners) {
                return Ok(());
            }
        }
        if !hear(pauses + 1, owners) {
            return Ok(());
        }
    }
    Ok(())
}

/// Find the device with the address `wanted`.
pub fn find(
    index: u32,
    hardware: Hardware,
    own: Ipv4Addr,
    wanted: Ipv4Addr,
) -> Result<Option<Hardware>> {
    let mut found = None;
    ask(index, hardware, own, [wanted], |_, [owner]| {
        found = owner;
        found.is_none()
    })?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::dice::{Dice, rounds};

    const TV: Hardware = [2, 0, 0, 0, 0, 1];
    const ROUTER: Hardware = [2, 0, 0, 0, 0, 9];
    const OWN: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);
    const WANTED: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

    /// What the router answers to the TV.
    fn answer() -> Vec<u8> {
        let mut answer = question(ROUTER, WANTED, OWN);
        answer[7] = 2;
        answer[18..24].copy_from_slice(&TV);
        answer
    }

    #[test]
    fn a_question_has_the_form_of_the_standard() {
        let expected = [
            0, 1, 8, 0, 6, 4, 0, 1, // Ethernet, IP, their lengths, a question
            2, 0, 0, 0, 0, 1, 192, 0, 2, 7, // from the TV
            0, 0, 0, 0, 0, 0, 192, 0, 2, 1, // to the one with this address
        ];
        assert_eq!(question(TV, OWN, WANTED), expected);
    }

    #[test]
    fn the_owner_of_an_address_is_its_sender() {
        assert_eq!(owner(&answer(), WANTED), Some(ROUTER));
        // Ethernet fills short packets up.
        let long = [answer(), vec![0; 18]].concat();
        assert_eq!(owner(&long, WANTED), Some(ROUTER));
        let asks = question(ROUTER, WANTED, OWN);
        assert_eq!(owner(&asks, WANTED), Some(ROUTER));
        assert_eq!(
            owner(&answer(), OWN),
            None,
            "the address of the one who asked"
        );
        assert_eq!(owner(&answer()[..27], WANTED), None);
        let mut other = answer();
        other[4] = 8;
        assert_eq!(owner(&other, WANTED), None, "another kind of address");
    }

    #[test]
    fn a_damaged_packet_is_no_problem() {
        let mut dice = Dice::new();
        for _ in 0..rounds(20_000) {
            let mut packet = answer();
            dice.damage(&mut packet);
            owner(&packet, WANTED);
        }
    }
}
