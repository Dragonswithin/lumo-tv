// SPDX-License-Identifier: GPL-2.0-or-later
//! Whole packets of one kind on one interface, past the kernel's own network code.
//!
//! Two things need this. A computer without an address cannot receive the packets that
//! give it one. And the keys of a radio network come in packets that are not IP at all.
//! For the first case, this module also puts the headers of IP and UDP around a message
//! and takes them off again.
use crate::link::Hardware;
use crate::system::{Step, bind, blank, receive, send_to, set_filter, set_option, socket};
use std::io::Result;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

/// Packets of IP version 4.
pub const IP: u16 = 0x0800;
/// Packets of the access control of a network, which carry its keys.
pub const ACCESS: u16 = 0x888e;
/// To every device in the network.
pub const EVERYBODY: Hardware = [0xff; 6];

const UDP: u8 = 17;
/// More than one packet of a home network.
const ROOM: usize = 4096;

pub struct Packets {
    socket: OwnedFd,
    index: u32,
    kind: u16,
}

impl Packets {
    /// Receive the packets of `kind` that arrive at the interface `index`.
    pub fn open(index: u32, kind: u16) -> Result<Self> {
        // The socket receives nothing before `bind`, and so nothing past the filter.
        let packets = Self {
            socket: socket(libc::AF_PACKET, libc::SOCK_DGRAM, 0)?,
            index,
            kind,
        };
        if kind == IP {
            set_filter(&packets.socket, &only_answers())?;
        }
        bind(&packets.socket, &packets.address([0; 6]))?;
        Ok(packets)
    }

    fn address(&self, hardware: Hardware) -> libc::sockaddr_ll {
        let mut address: libc::sockaddr_ll = blank();
        address.sll_family = libc::AF_PACKET as _;
        address.sll_protocol = self.kind.to_be();
        address.sll_ifindex = self.index as _;
        address.sll_halen = hardware.len() as _;
        address.sll_addr[..6].copy_from_slice(&hardware);
        address
    }

    pub fn send(&self, to: Hardware, packet: &[u8]) -> Result<()> {
        send_to(&self.socket, packet, &self.address(to))
    }

    /// The next packet and its sender. `None` if none has arrived.
    pub fn receive(&self) -> Result<Option<(Vec<u8>, Hardware)>> {
        let mut buffer = vec![0; ROOM];
        let packet = receive::<libc::sockaddr_ll>(&self.socket, &mut buffer, false)?;
        Ok(packet.map(|(length, from)| {
            buffer.truncate(length);
            let mut hardware = [0; 6];
            hardware.copy_from_slice(&from.sll_addr[..6]);
            (buffer, hardware)
        }))
    }
}

impl AsFd for Packets {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

/// The port of a computer that asks for an address, and that of the server.
pub const CLIENT: u16 = 68;
pub const SERVER: u16 = 67;

/// An ordinary UDP socket of a computer that already has the address `from`. Its packets
/// leave through the interface `name`, even if the kernel prefers another one.
pub fn renewal(name: &str, from: Ipv4Addr) -> Result<UdpSocket> {
    let socket = UdpSocket::bind((from, CLIENT))?;
    let mut value = [0; 16];
    let length = name.len().min(15);
    value[..length].copy_from_slice(&name.as_bytes()[..length]);
    set_option(&socket, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, &value)?;
    Ok(socket)
}

/// A filter in the kernel that lets only UDP packets to the port `CLIENT` pass, so that
/// a film that plays over the same interface does not wake the program.
fn only_answers() -> [Step; 9] {
    // Each step is a command, how many steps to leave out if it is true or false, and
    // a number.
    [
        (0x30, 0, 0, 9),             // load byte 9, the protocol
        (0x15, 0, 6, UDP.into()),    // is it this one?
        (0x28, 0, 0, 6),             // load bytes 6 and 7, the place of a part
        (0x45, 4, 0, 0x1fff),        // is it a later part, which has no port?
        (0xb1, 0, 0, 0),             // find the end of the IP header
        (0x48, 0, 0, 2),             // load the port behind it
        (0x15, 0, 1, CLIENT.into()), // is it this one?
        (0x06, 0, 0, 0xffff),        // take the packet
        (0x06, 0, 0, 0),             // drop the packet
    ]
}

/// The checksum of IP and UDP. It is 0 over data that holds its own right checksum.
fn checksum(parts: &[&[u8]]) -> u16 {
    let mut sum = 0u32;
    for part in parts {
        for pair in part.chunks(2) {
            let low = pair.get(1).copied().unwrap_or(0);
            sum += u32::from(u16::from_be_bytes([pair[0], low]));
        }
    }
    while sum > 0xffff {
        sum = (sum >> 16) + (sum & 0xffff);
    }
    !(sum as u16)
}

/// What the checksum of UDP covers besides the UDP packet.
fn ends(from: Ipv4Addr, to: Ipv4Addr, length: u16) -> [u8; 12] {
    let mut ends = [0; 12];
    ends[..4].copy_from_slice(&from.octets());
    ends[4..8].copy_from_slice(&to.octets());
    ends[9] = UDP;
    ends[10..].copy_from_slice(&length.to_be_bytes());
    ends
}

/// Put `data` into a UDP packet.
pub fn wrap(from: SocketAddrV4, to: SocketAddrV4, data: &[u8]) -> Vec<u8> {
    let length = data.len() as u16 + 8;
    let mut udp = Vec::with_capacity(length.into());
    udp.extend(from.port().to_be_bytes());
    udp.extend(to.port().to_be_bytes());
    udp.extend(length.to_be_bytes());
    udp.extend([0, 0]);
    udp.extend(data);
    let sum = match checksum(&[&ends(*from.ip(), *to.ip(), length), &udp]) {
        // 0 would mean that there is no checksum.
        0 => 0xffff,
        sum => sum,
    };
    udp[6..8].copy_from_slice(&sum.to_be_bytes());

    let mut packet = vec![0x45, 0, 0, 0, 0, 0, 0, 0, 64, UDP, 0, 0];
    packet[2..4].copy_from_slice(&(length + 20).to_be_bytes());
    packet.extend(from.ip().octets());
    packet.extend(to.ip().octets());
    let sum = checksum(&[&packet]);
    packet[10..12].copy_from_slice(&sum.to_be_bytes());
    packet.extend(udp);
    packet
}

/// Take the data out of an undamaged UDP packet to the port `CLIENT`.
pub fn unwrap(packet: &[u8]) -> Option<&[u8]> {
    let size = usize::from(packet.first()? & 15) * 4;
    let total = usize::from(u16::from_be_bytes([*packet.get(2)?, *packet.get(3)?]));
    let (header, udp) = packet.get(..total)?.split_at_checked(size)?;
    if packet[0] >> 4 != 4 || size < 20 || header[9] != UDP || checksum(&[header]) != 0 {
        return None;
    }
    let length = u16::from_be_bytes([*udp.get(4)?, *udp.get(5)?]);
    let udp = udp.get(..length.into())?;
    let address = |at: usize| Ipv4Addr::from([0, 1, 2, 3].map(|i| header[at + i]));
    let ends = ends(address(12), address(16), length);
    let without_sum = udp.get(6..8)? == [0, 0];
    let right = without_sum || checksum(&[&ends, udp]) == 0;
    (right && udp[2..4] == CLIENT.to_be_bytes()).then(|| &udp[8..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(port: u16) -> Vec<u8> {
        let from = SocketAddrV4::new([10, 0, 2, 2].into(), SERVER);
        let to = SocketAddrV4::new([255; 4].into(), port);
        wrap(from, to, b"hello")
    }

    #[test]
    fn a_packet_can_be_opened_again() {
        let good = packet(CLIENT);
        assert_eq!(good.len(), 33);
        assert_eq!(unwrap(&good), Some(&b"hello"[..]));
        // Ethernet fills short packets up.
        assert_eq!(unwrap(&[&good[..], &[0; 13]].concat()), Some(&b"hello"[..]));
        assert_eq!(unwrap(&packet(1234)), None);
    }

    #[test]
    fn a_damaged_packet_is_refused() {
        let good = packet(CLIENT);
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0x10;
            assert_eq!(unwrap(&bad), None, "byte {i}");
            unwrap(&good[..i]);
            assert_eq!(unwrap(&good[..i]), None, "length {i}");
        }
    }

    #[test]
    fn the_checksum_is_that_of_the_standard() {
        // RFC 1071, section 3.
        let data = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(checksum(&[&data]), !0xddf2);
    }

    /// A small machine for the filter, so that a wrong jump shows here and not on a TV.
    fn passes(packet: &[u8]) -> bool {
        let (mut at, mut a, mut x) = (0, 0u32, 0usize);
        let steps = only_answers();
        loop {
            let (code, yes, no, k) = steps[at];
            at += 1;
            let short = |i: usize| u32::from(packet[i]) << 8 | u32::from(packet[i + 1]);
            match code {
                0x30 => a = packet[k as usize].into(),
                0x28 => a = short(k as usize),
                0x48 => a = short(x + k as usize),
                0xb1 => x = usize::from(packet[k as usize] & 15) * 4,
                0x15 => at += usize::from(if a == k { yes } else { no }),
                0x45 => at += usize::from(if a & k != 0 { yes } else { no }),
                0x06 => return k != 0,
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn the_filter_passes_only_answers() {
        assert!(passes(&packet(CLIENT)));
        assert!(!passes(&packet(1234)));
        let mut tcp = packet(CLIENT);
        tcp[9] = 6;
        assert!(!passes(&tcp));
        let mut later_part = packet(CLIENT);
        later_part[7] = 1;
        assert!(!passes(&later_part));
        let mut first_part = packet(CLIENT);
        first_part[6] = 0x20;
        assert!(passes(&first_part));
    }
}
