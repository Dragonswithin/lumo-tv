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
const PASSPHRASE: u8 = 2;
/// Encryption for everybody in the network at once. TKIP is the old way, which mixed
/// networks still use for this.
pub const TKIP: u8 = 2;
pub const AES: u8 = 4;
/// The bit of an access point that accepts only devices with protected management
/// packets. The radio seems to know them, but Lumo does not set them up yet.
const PROTECTED_MANAGEMENT: u16 = 0x40;

/// How a network is protected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA2 with a passphrase, and the encryption of packets to everybody.
    Passphrase {
        group: u8,
    },
    /// In a way that this program cannot use, for example with a user name.
    Other,
}

impl Security {
    /// The word for other programs.
    pub fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Passphrase { .. } => "passphrase",
            Self::Other => "other",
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
    let abilities = element.get(end..end + 2).unwrap_or(&[0, 0]);
    let abilities = u16::from_le_bytes([abilities[0], abilities[1]]);
    let usable =
        has(pair, keys, AES) && has(keys, end, PASSPHRASE) && abilities & PROTECTED_MANAGEMENT == 0;
    usable.then_some(Security::Passphrase { group })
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

/// The element that tells an access point how this TV wants to be protected.
pub fn wish(group: u8) -> Vec<u8> {
    let mut element = vec![PROTECTION, 20, 1, 0];
    let list = [(None, group), (Some(1u16), AES), (Some(1), PASSPHRASE)];
    for (count, method) in list {
        element.extend(count.map(u16::to_le_bytes).iter().flatten());
        element.extend(STANDARD);
        element.push(method);
    }
    element.extend([0, 0]);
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
        assert_eq!(
            changed(&[(20, 0xc0)]),
            Security::Other,
            "protected management"
        );
        assert_eq!(read(0x11, &[HOME]).security, Security::Other, "WEP");
        let first = [221, 6, 0, 0x50, 0xf2, 1, 1, 0];
        assert_eq!(read(1, &[HOME, &first]).security, Security::Other);
        assert_eq!(read(1, &[HOME]).security, Security::Open);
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
