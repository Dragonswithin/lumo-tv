// SPDX-License-Identifier: GPL-2.0-or-later
//! What a radio network says about itself: its name and how it is protected.
//!
//! An access point announces both in a list of elements. Each has a number, a length
//! and a value. The one about protection is repeated in the exchange of keys, so its
//! bytes are kept as they are.
use crate::link::Hardware;

const NAME: u8 = 0;
/// The protection of WPA2 and later, called RSN in the standard.
const PROTECTION: u8 = 48;
/// Elements of a maker, and the first bytes of the one for the first WPA.
const MAKER: u8 = 221;
const FIRST_WPA: [u8; 4] = [0, 0x50, 0xf2, 1];
/// The bit of an access point that wants encrypted packets.
const ENCRYPTED: u16 = 0x10;

/// The standard's own methods start with these bytes.
const STANDARD: [u8; 3] = [0, 0x0f, 0xac];
/// Encryption for everybody in the network at once. TKIP is the old way, which mixed
/// networks still use for this.
pub const TKIP: u8 = 2;
pub const AES: u8 = 4;
/// The only way to sign management packets that WPA2 devices share (BIP with AES-CMAC).
pub const SIGNED: u8 = 6;
/// The bits of a side that can protect its management packets, and of one that insists.
const CAN_GUARD: u16 = 0x80;
const MUST_GUARD: u16 = 0x40;

/// The method with which both sides prove that they know the passphrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// The usual one.
    Sha1,
    /// The later one. Some access points offer no other with protected management packets.
    Sha256,
}

impl Proof {
    /// Its number in the standard.
    pub fn number(self) -> u8 {
        match self {
            Self::Sha1 => 2,
            Self::Sha256 => 6,
        }
    }
}

/// How a network is protected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA2 with a passphrase, and the encryption of packets to everybody.
    Passphrase {
        group: u8,
    },
    /// WPA2 with a passphrase, and only for devices that protect their management packets.
    /// Everything is encrypted with AES there.
    Guarded(Proof),
    /// In a way that this program cannot use, for example with a user name.
    Other,
}

impl Security {
    /// The word for other programs.
    pub fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Passphrase { .. } | Self::Guarded(_) => "passphrase",
            Self::Other => "other",
        }
    }

    /// The element that tells an access point how this TV wants to be protected there.
    pub fn wish(self) -> Option<Vec<u8>> {
        match self {
            Self::Passphrase { group } => Some(wish(group)),
            Self::Guarded(proof) => Some(guarded_wish(proof)),
            Self::Open | Self::Other => None,
        }
    }
}

/// A network at one access point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// Up to 32 bytes, mostly but not always text. Empty if the network hides it.
    pub name: Vec<u8>,
    pub point: Hardware,
    /// In MHz.
    pub frequency: u32,
    /// In dBm. -50 is very good, -80 is poor.
    pub signal: i32,
    pub security: Security,
    /// The element about protection, with its number and length.
    pub protection: Option<Vec<u8>>,
}

/// The elements in a list, each with its number and length. A damaged one ends the list.
fn elements(mut list: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let length = 2 + usize::from(*list.get(1)?);
        let element = list.get(..length)?;
        list = &list[length..];
        Some(element)
    })
}

/// The element about protection in a list.
pub fn protection(list: &[u8]) -> Option<&[u8]> {
    elements(list).find(|element| element[0] == PROTECTION)
}

/// Can this program use the protection that an element describes?
fn judge(element: &[u8]) -> Option<Security> {
    let suite = |at: usize| element.get(at..at + 4);
    let count = |at: usize| Some(usize::from(*element.get(at)?));
    let standard = |found: &[u8], method: u8| found[..3] == STANDARD && found[3] == method;
    let group = suite(4)?;
    let group = [AES, TKIP].into_iter().find(|m| standard(group, *m))?;
    let (pair, keys) = (8, 10 + 4 * count(8)?);
    let end = keys + 2 + 4 * count(keys)?;
    let has = |from: usize, to: usize, method: u8| {
        let mut places = (from + 2..to).step_by(4);
        places.any(|at| suite(at).is_some_and(|found| standard(found, method)))
    };
    // The usual proof comes first, because that is the one that is known to work on the TV.
    let mut proofs = [Proof::Sha1, Proof::Sha256].into_iter();
    let proof = proofs.find(|proof| has(keys, end, proof.number()))?;
    if !has(pair, keys, AES) {
        return None;
    }
    if abilities(element, end) & MUST_GUARD == 0 {
        return (proof == Proof::Sha1).then_some(Security::Passphrase { group });
    }
    // Behind the abilities come numbers of earlier keys, and then how to sign.
    let signed = match count(end + 2) {
        Some(earlier) => suite(end + 4 + 16 * earlier).is_none_or(|s| standard(s, SIGNED)),
        None => true,
    };
    (group == AES && signed).then_some(Security::Guarded(proof))
}

/// The bits about abilities at this place of an element. Without them there are none.
fn abilities(element: &[u8], at: usize) -> u16 {
    let bits = element.get(at..at + 2).unwrap_or(&[0, 0]);
    u16::from_le_bytes([bits[0], bits[1]])
}

/// What an element of this TV has asked for: the proof, and whether management packets are
/// protected. It names one method of each kind, as `wish` and `guarded_wish` write it.
pub fn asked(wish: &[u8]) -> (Proof, bool) {
    let proof = match wish.get(16..20) {
        Some([0, 0x0f, 0xac, 6]) => Proof::Sha256,
        _ => Proof::Sha1,
    };
    (proof, abilities(wish, 20) & CAN_GUARD != 0)
}

impl Network {
    /// Put together what a scan has found. `list` holds the elements, and `abilities`
    /// the bits from the same announcement.
    pub fn read(point: Hardware, frequency: u32, signal: i32, abilities: u16, list: &[u8]) -> Self {
        let name = elements(list)
            .find(|e| e[0] == NAME)
            .map_or(&[][..], |e| &e[2..]);
        // Some networks hide their name behind zeros.
        let hidden = name.iter().all(|byte| *byte == 0) || name.len() > 32;
        let first = |e: &[u8]| e[0] == MAKER && e[2..].starts_with(&FIRST_WPA);
        let protection = protection(list);
        let security = match protection {
            Some(element) => judge(element).unwrap_or(Security::Other),
            None if abilities & ENCRYPTED != 0 || elements(list).any(first) => Security::Other,
            None => Security::Open,
        };
        Self {
            name: if hidden { Vec::new() } else { name.to_vec() },
            point,
            frequency,
            signal,
            security,
            protection: protection.map(<[u8]>::to_vec),
        }
    }
}

/// The element for a usual network, with the encryption of packets to everybody.
pub fn wish(group: u8) -> Vec<u8> {
    let mut element = methods(group, Proof::Sha1);
    element.extend([0, 0]);
    element[1] = element.len() as u8 - 2;
    element
}

/// The element for a network that insists on protected management packets.
pub fn guarded_wish(proof: Proof) -> Vec<u8> {
    let mut element = methods(AES, proof);
    element.extend((CAN_GUARD | MUST_GUARD).to_le_bytes());
    // The TV remembers no earlier keys.
    element.extend([0, 0]);
    element.extend(STANDARD);
    element.push(SIGNED);
    element[1] = element.len() as u8 - 2;
    element
}

/// The first part of an element: its head without the length, and one method of each kind.
fn methods(group: u8, proof: Proof) -> Vec<u8> {
    let mut element = vec![PROTECTION, 0, 1, 0];
    let list = [(None, group), (Some(1u16), AES), (Some(1), proof.number())];
    for (count, method) in list {
        element.extend(count.map(u16::to_le_bytes).iter().flatten());
        element.extend(STANDARD);
        element.push(method);
    }
    element
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(abilities: u16, list: &[&[u8]]) -> Network {
        Network::read([1; 6], 2437, -42, abilities, &list.concat())
    }

    const HOME: &[u8] = b"\x00\x04Home";

    /// The element of a usual access point with some bytes changed.
    fn changed(changes: &[(usize, u8)]) -> Security {
        let mut element = wish(AES);
        for (place, value) in changes {
            element[*place] = *value;
        }
        read(0x11, &[HOME, &element]).security
    }

    #[test]
    fn the_wish_has_the_form_of_the_standard() {
        let expected = [
            48, 20, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0,
        ];
        assert_eq!(wish(AES), expected);
        assert_eq!(wish(TKIP)[7], TKIP);
        assert_eq!(protection(&[HOME, &expected].concat()), Some(&expected[..]));
    }

    #[test]
    fn networks_with_a_passphrase_are_recognized() {
        assert_eq!(changed(&[]), Security::Passphrase { group: AES });
        assert_eq!(changed(&[(7, TKIP)]), Security::Passphrase { group: TKIP });
        // WPA2 and WPA3 at the same time: the first method is a new one, the second
        // the one with a passphrase.
        let both = [
            48, 24, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 2, 0, 0, 15, 172, 8, 0, 15, 172, 2,
            0x80, 0,
        ];
        let network = read(0x11, &[HOME, &both]);
        assert_eq!(network.security, Security::Passphrase { group: AES });
        assert_eq!(network.name, b"Home");
        assert_eq!(network.protection.as_deref(), Some(&both[..]));
    }

    #[test]
    fn other_kinds_of_protection_are_not_taken_for_open() {
        assert_eq!(changed(&[(19, 1)]), Security::Other, "a user name");
        assert_eq!(changed(&[(19, 8)]), Security::Other, "only WPA3");
        assert_eq!(changed(&[(13, TKIP)]), Security::Other, "only the old way");
        assert_eq!(changed(&[(7, 1)]), Security::Other, "a broken group cipher");
        assert_eq!(read(0x11, &[HOME]).security, Security::Other, "WEP");
        let first = [221, 6, 0, 0x50, 0xf2, 1, 1, 0];
        assert_eq!(read(1, &[HOME, &first]).security, Security::Other);
        assert_eq!(read(1, &[HOME]).security, Security::Open);
    }

    /// The security of an access point that insists on protected management packets.
    fn guarded(proof: Proof, change: impl Fn(&mut Vec<u8>)) -> Security {
        let mut element = guarded_wish(proof);
        change(&mut element);
        element[1] = element.len() as u8 - 2;
        read(0x11, &[HOME, &element]).security
    }

    #[test]
    fn networks_with_protected_management_are_recognized() {
        let expected = [
            48, 26, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 6, 0xc0, 0, 0, 0,
            0, 15, 172, 6,
        ];
        assert_eq!(guarded_wish(Proof::Sha256), expected);
        for proof in [Proof::Sha1, Proof::Sha256] {
            let expected = Security::Guarded(proof);
            assert_eq!(guarded(proof, |_| ()), expected);
            // The way to sign can be missing, because there is a usual one. An access point
            // can also name earlier keys in front of it.
            assert_eq!(guarded(proof, |e| e.truncate(22)), expected);
            assert_eq!(guarded(proof, |e| e.truncate(24)), expected);
            let earlier = |e: &mut Vec<u8>| {
                e[22] = 1;
                e.splice(24..24, [7; 16]);
            };
            assert_eq!(guarded(proof, earlier), expected);
            assert_eq!(expected.word(), "passphrase");
            assert_eq!(expected.wish(), Some(guarded_wish(proof)));
            assert_eq!(asked(&guarded_wish(proof)), (proof, true));
        }
        assert_eq!(asked(&wish(AES)), (Proof::Sha1, false));
        // With both proofs, the usual one.
        let both = |e: &mut Vec<u8>| {
            e[14] = 2;
            e.splice(20..20, [0, 15, 172, 2]);
        };
        assert_eq!(guarded(Proof::Sha256, both), Security::Guarded(Proof::Sha1));
    }

    #[test]
    fn protected_management_that_the_tv_cannot_have_is_not_tried() {
        let with = |place: usize, value: u8| guarded(Proof::Sha1, |e| e[place] = value);
        assert_eq!(with(7, TKIP), Security::Other, "an old way for everybody");
        assert_eq!(with(27, 11), Security::Other, "another way to sign");
        assert_eq!(with(19, 8), Security::Other, "only WPA3");
        // An access point that only offers it is joined as before, without it.
        assert_eq!(with(20, 0x80), Security::Passphrase { group: AES });
        let later = guarded(Proof::Sha256, |e| e[20] = 0x80);
        assert_eq!(later, Security::Other, "the later proof alone");
    }

    #[test]
    fn damaged_elements_do_not_open_a_network() {
        let element = wish(AES);
        for length in 2..element.len() {
            let mut short = element[..length].to_vec();
            short[1] = length as u8 - 2;
            let security = read(0x11, &[HOME, &short]).security;
            // Without the last two bytes, the bits about abilities, it is still whole.
            let whole = length >= 20;
            assert_eq!(security != Security::Other, whole, "length {length}");
            assert_ne!(security, Security::Open);
        }
        let many = changed(&[(8, 255)]);
        assert_eq!(many, Security::Other);
    }

    #[test]
    fn hidden_names_are_empty() {
        assert_eq!(read(1, &[b"\x00\x00"]).name, b"");
        assert_eq!(read(1, &[b"\x00\x03\x00\x00\x00"]).name, b"");
        assert_eq!(read(1, &[]).name, b"");
        assert_eq!(read(1, &[b"\x00\x05ab"]).name, b"");
    }
}
