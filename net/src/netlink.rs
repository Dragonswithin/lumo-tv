// SPDX-License-Identifier: GPL-2.0-or-later
//! Talks with the kernel about the network: interfaces, addresses, routes and the radio.
//!
//! The kernel takes numbered requests over a netlink socket. A message is a header, a
//! fixed part that depends on its kind, and a list of attributes. An attribute has a
//! number and a value, and a value can be a list of attributes again. All numbers have
//! the byte order of the processor.
//!
//! `Netlink::ask` sends one request and waits for the whole answer, at most for
//! `PATIENCE`. A socket that has joined a group receives events instead. The program
//! never uses one socket for both, so an event can never be taken for an answer.
use crate::system::{bind, blank, receive, send_to, set_option, socket};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

/// How long an answer of the kernel can take, in seconds. A radio driver sends some
/// requests on to its chip and waits for that.
const PATIENCE: i32 = 5;
/// More than the kernel puts into one packet.
const ROOM: usize = 64 * 1024;
const HEADER: usize = 16;

/// The flags of a request that the callers need.
pub const DUMP: u16 = libc::NLM_F_DUMP as u16;
pub const REPLACE: u16 = (libc::NLM_F_CREATE | libc::NLM_F_REPLACE) as u16;

/// The upper two bits of an attribute's number are flags.
const NUMBER: u16 = 0x3fff;

/// A request that is being put together.
pub struct Request(Vec<u8>);

impl Request {
    pub fn new(kind: u16, flags: u16, fixed: &[u8]) -> Self {
        let flags = flags | (libc::NLM_F_REQUEST | libc::NLM_F_ACK) as u16;
        let mut bytes = vec![0; HEADER];
        bytes[4..6].copy_from_slice(&kind.to_ne_bytes());
        bytes[6..8].copy_from_slice(&flags.to_ne_bytes());
        bytes.extend(fixed);
        pad(&mut bytes);
        Self(bytes)
    }

    pub fn with(mut self, number: u16, value: &[u8]) -> Self {
        attribute(&mut self.0, number, value);
        self
    }

    /// Add the attribute only if there is a value.
    pub fn with_some(self, number: u16, value: Option<&[u8]>) -> Self {
        match value {
            Some(value) => self.with(number, value),
            None => self,
        }
    }
}

fn pad(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}

/// Append an attribute to a message, or to the value of another attribute.
pub fn attribute(bytes: &mut Vec<u8>, number: u16, value: &[u8]) {
    bytes.extend((value.len() as u16 + 4).to_ne_bytes());
    bytes.extend(number.to_ne_bytes());
    bytes.extend(value);
    pad(bytes);
}

/// The attributes in `bytes`. A damaged one ends the list.
pub fn attributes(mut bytes: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let length = usize::from(short(bytes, 0)?);
        let number = short(bytes, 2)? & NUMBER;
        let value = bytes.get(4..length)?;
        bytes = bytes.get(length.next_multiple_of(4)..).unwrap_or(&[]);
        Some((number, value))
    })
}

/// The value of the first attribute with this number.
pub fn find(bytes: &[u8], number: u16) -> Option<&[u8]> {
    attributes(bytes)
        .find(|(n, _)| *n == number)
        .map(|(_, v)| v)
}

/// A number of 16 bits at `at`.
pub fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let value = bytes.get(at..at + 2)?;
    Some(u16::from_ne_bytes(value.try_into().ok()?))
}

/// A number of 32 bits at `at`.
pub fn long(bytes: &[u8], at: usize) -> Option<u32> {
    let value = bytes.get(at..at + 4)?;
    Some(u32::from_ne_bytes(value.try_into().ok()?))
}

/// A message of the kernel, without its header.
#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    pub kind: u16,
    pub content: Vec<u8>,
}

/// The messages in one packet, each with the number of the request that it answers.
fn messages(mut packet: &[u8]) -> impl Iterator<Item = (u32, Message)> {
    std::iter::from_fn(move || {
        let length = long(packet, 0)? as usize;
        let content = packet.get(HEADER..length)?.to_vec();
        let (kind, sequence) = (short(packet, 4)?, long(packet, 8)?);
        packet = packet.get(length.next_multiple_of(4)..).unwrap_or(&[]);
        Some((sequence, Message { kind, content }))
    })
}

/// The address of the kernel. For an own socket it means that the kernel chooses one.
fn kernel() -> libc::sockaddr_nl {
    let mut address: libc::sockaddr_nl = blank();
    address.nl_family = libc::AF_NETLINK as _;
    address
}

/// One connection to the kernel.
pub struct Netlink {
    socket: OwnedFd,
    sequence: u32,
}

impl Netlink {
    pub fn open(protocol: i32) -> Result<Self> {
        let socket = socket(libc::AF_NETLINK, libc::SOCK_RAW, protocol)?;
        let mut patience: libc::timeval = blank();
        patience.tv_sec = PATIENCE as _;
        set_option(&socket, libc::SOL_SOCKET, libc::SO_RCVTIMEO, &patience)?;
        // This gives the socket a number of its own. Without one it receives no events,
        // because the kernel takes it for the sender.
        bind(&socket, &kernel())?;
        Ok(Self {
            socket,
            sequence: 0,
        })
    }

    /// Receive the events of a group from now on.
    pub fn join(&self, group: u32) -> Result<()> {
        let (level, name) = (libc::SOL_NETLINK, libc::NETLINK_ADD_MEMBERSHIP);
        set_option(&self.socket, level, name, &group)
    }

    /// Send a request and collect the messages that answer it. An error is the kernel's
    /// refusal, or `TimedOut`.
    pub fn ask(&mut self, request: Request) -> Result<Vec<Message>> {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        let mut bytes = request.0;
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_ne_bytes());
        bytes[8..12].copy_from_slice(&self.sequence.to_ne_bytes());
        send_to(&self.socket, &bytes, &kernel())?;
        let (mut answers, mut buffer) = (Vec::new(), vec![0; ROOM]);
        loop {
            let packet = receive::<libc::sockaddr_nl>(&self.socket, &mut buffer, true)?;
            let (length, _) = packet.ok_or(ErrorKind::TimedOut)?;
            for (sequence, message) in messages(&buffer[..length]) {
                if sequence != self.sequence {
                    continue;
                }
                match i32::from(message.kind) {
                    libc::NLMSG_ERROR => {
                        return match long(&message.content, 0).unwrap_or(0) as i32 {
                            0 => Ok(answers),
                            code => Err(Error::from_raw_os_error(-code)),
                        };
                    }
                    libc::NLMSG_DONE => return Ok(answers),
                    _ => answers.push(message),
                }
            }
        }
    }

    /// Take all events that have arrived. After an error, events are missing, and the
    /// caller has to read the whole state again.
    pub fn events(&self) -> Result<Vec<Message>> {
        let (mut events, mut buffer) = (Vec::new(), vec![0; ROOM]);
        while let Some((length, _)) =
            receive::<libc::sockaddr_nl>(&self.socket, &mut buffer, false)?
        {
            events.extend(messages(&buffer[..length]).map(|(_, message)| message));
        }
        Ok(events)
    }
}

impl AsFd for Netlink {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::process::Command;

    /// Run the test with this name once more in an empty network of its own, where it has all
    /// rights and reaches nobody. Whether this is that run.
    pub fn is_alone(name: &str) -> bool {
        const MARK: &str = "LUMO_TEST_IS_ALONE";
        if std::env::var_os(MARK).is_some() {
            return true;
        }
        let mut again = Command::new("unshare");
        again.args(["--user", "--map-root-user", "--net"]);
        again.arg(std::env::current_exe().unwrap());
        again.args(["--exact", name]).env(MARK, "");
        let output = again.output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains(" 1 passed"), "{said}");
        false
    }

    #[test]
    fn attributes_survive_the_way_there_and_back() {
        let mut inner = Vec::new();
        attribute(&mut inner, 7, b"abc");
        attribute(&mut inner, 8, b"");
        let request = Request::new(1, DUMP, &[9; 6]).with(0x8003, &inner);
        assert_eq!(request.0.len(), HEADER + 8 + 4 + 12);
        let list: Vec<_> = attributes(&request.0[HEADER + 8..]).collect();
        assert_eq!(list, [(3, &inner[..])]);
        assert_eq!(find(list[0].1, 7), Some(&b"abc"[..]));
        assert_eq!(find(list[0].1, 8), Some(&b""[..]));
        assert_eq!(find(list[0].1, 9), None);
    }

    #[test]
    fn damaged_attributes_end_the_list() {
        assert_eq!(attributes(&[200, 0, 1, 0, 1, 2]).count(), 0);
        assert_eq!(attributes(&[3, 0, 1, 0]).count(), 0);
        assert_eq!(attributes(&[5]).count(), 0);
        // The last one can lack its padding.
        assert_eq!(attributes(&[5, 0, 1, 0, 42]).next(), Some((1, &[42][..])));
    }

    #[test]
    fn a_packet_can_hold_several_messages() {
        let message = |kind: u16, content: &[u8]| {
            let mut bytes = Request::new(kind, 0, content).0;
            let length = bytes.len() as u32;
            bytes[..4].copy_from_slice(&length.to_ne_bytes());
            bytes[8] = 5;
            bytes
        };
        let packet = [message(16, &[1; 4]), message(17, &[2; 8])].concat();
        let list: Vec<_> = messages(&packet).collect();
        assert_eq!(list.len(), 2);
        assert_eq!((list[1].0, list[1].1.kind), (5, 17));
        assert_eq!(list[1].1.content, [2; 8]);
        assert_eq!(messages(&packet[..30]).count(), 1);
    }
}
