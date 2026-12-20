// SPDX-License-Identifier: GPL-2.0-or-later
//! Bluetooth LE credit-based channels over the Linux Bluetooth stack.
//! A private service-data UUID carries the protocol version and the
//! kernel-allocated PSM. Neither Wi-Fi nor a simulated TCP port is involved.
use crate::{hci, linux};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    ptr, thread,
    time::{Duration, Instant},
};

const FAMILY: u16 = libc::AF_BLUETOOTH as u16;
const HCI: i32 = 1;
const L2CAP: i32 = 0;
const LE_PUBLIC: u8 = 1;
const READ_INDEX_LIST: u16 = 3;
const SET_POWERED: u16 = 5;
const SET_LE: u16 = 0x0d;
const ADD_ADVERTISING: u16 = 0x3e;
const REMOVE_ADVERTISING: u16 = 0x3f;
const BT_SNDMTU: i32 = 12;
const CONTROL: u16 = 3;
const NONE: u16 = 0xffff;

// Linux sockaddr_hci and sockaddr_l2. This guest is little-endian ARMv7.
#[repr(C)]
struct HciAddress {
    family: u16,
    device: u16,
    channel: u16,
}

#[repr(C)]
struct LeAddress {
    family: u16,
    psm: u16,
    addr: [u8; 6],
    cid: u16,
    kind: u8,
    pad: u8,
}

fn check(value: i32) -> io::Result<i32> {
    if value < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(value)
    }
}

fn bind<T>(kind: i32, protocol: i32, address: &T) -> io::Result<File> {
    // SAFETY: The new descriptor has one owner. Both address types use
    // Linux C layout, fully initialized and live across the bind call.
    unsafe {
        let fd = check(libc::socket(
            libc::AF_BLUETOOTH,
            kind | libc::SOCK_CLOEXEC,
            protocol,
        ))?;
        let f = File::from_raw_fd(fd);
        check(libc::bind(
            fd,
            ptr::from_ref(address).cast(),
            size_of::<T>() as _,
        ))?;
        Ok(f)
    }
}

fn short(slice: &[u8]) -> u16 {
    u16::from_le_bytes([slice[0], slice[1]])
}

struct Management(File);

impl Management {
    fn command(&mut self, index: u16, op: u16, data: &[u8]) -> io::Result<Vec<u8>> {
        let mut cmd = Vec::with_capacity(data.len() + 6);
        for word in [op, index, data.len() as u16] {
            cmd.extend(word.to_le_bytes());
        }
        cmd.extend(data);
        if self.0.write(&cmd)? != cmd.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0; 512];
        loop {
            let left = deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            if left == 0
                || !linux::readable(self.0.as_raw_fd(), left as i32).map_err(io::Error::other)?
            {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let len = self.0.read(&mut buf)?;
            if len < 9
                || !matches!(short(&buf), 1 | 2)
                || short(&buf[2..]) != index
                || short(&buf[6..]) != op
            {
                continue; // unrelated management event
            }
            if len != 6 + usize::from(short(&buf[4..])) || buf[8] != 0 {
                return Err(io::Error::other(format!(
                    "management {op:#x} status {}",
                    buf[8]
                )));
            }
            return Ok(buf[9..len].to_vec());
        }
    }

    fn initialize(&mut self) -> io::Result<u16> {
        let index = hci::start()?;
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            let controllers = self.command(NONE, READ_INDEX_LIST, &[])?;
            if controllers
                .as_chunks::<2>()
                .0
                .iter()
                .skip(1)
                .any(|id| short(id) == index)
            {
                break;
            }
            if Instant::now() >= deadline {
                return Err(io::Error::other("virtual controller unavailable"));
            }
            thread::sleep(Duration::from_millis(30));
        }
        self.command(index, SET_LE, &[1])?;
        self.command(index, SET_POWERED, &[1])?;
        Ok(index)
    }
}

pub(crate) fn advertisement(psm: u16) -> Vec<u8> {
    // 11ff7c4e-f298-4797-8ef8-142ae9576cd3 in Bluetooth wire order
    let uuid = [
        0xd3, 0x6c, 0x57, 0xe9, 0x2a, 0x14, 0xf8, 0x8e, 0x97, 0x47, 0x98, 0xf2, 0x4e, 0x7c, 0xff,
        0x11,
    ];
    // Instance 1, connectable, discoverable, managed flags. The scan
    // response carries the name. The service data fits legacy advertising.
    let mut data = vec![1, 11, 0, 0, 0, 0, 0, 0, 0, 21, 9, 20, 0x21];
    data.extend(uuid);
    data.push(1);
    data.extend(psm.to_le_bytes());
    data.extend([8, 0x09]);
    data.extend(b"Lumo TV");
    data
}

pub struct Listener {
    mgmt: Management,
    index: u16,
    server: File,
    psm: u16,
}

impl Listener {
    pub fn start() -> io::Result<Self> {
        let mut mgmt = Management(bind(
            libc::SOCK_RAW,
            HCI,
            &HciAddress {
                family: FAMILY,
                device: NONE,
                channel: CONTROL,
            },
        )?);
        let index = mgmt.initialize()?;
        let mut address = LeAddress {
            family: FAMILY,
            psm: 0,
            addr: [0; 6],
            cid: 0,
            kind: LE_PUBLIC,
            pad: 0,
        };
        let server = bind(libc::SOCK_SEQPACKET, L2CAP, &address)?;
        let fd = server.as_raw_fd();
        let mut len = size_of::<LeAddress>() as libc::socklen_t;
        // SAFETY: address has the correct size and layout for this socket.
        unsafe {
            check(libc::getsockname(
                fd,
                ptr::from_mut(&mut address).cast(),
                &mut len,
            ))?;
            check(libc::listen(fd, 2))?;
        }
        if len as usize != size_of::<LeAddress>() || !(0x80..=0xff).contains(&address.psm) {
            return Err(io::Error::other("no dynamic LE PSM"));
        }
        Ok(Self {
            mgmt,
            index,
            server,
            psm: address.psm,
        })
    }

    pub fn advertise(&mut self, visible: bool) -> io::Result<()> {
        if visible {
            self.mgmt
                .command(self.index, ADD_ADVERTISING, &advertisement(self.psm))?;
        } else {
            self.mgmt.command(self.index, REMOVE_ADVERTISING, &[1])?;
        }
        Ok(())
    }

    pub fn accept(&self, ms: i32) -> io::Result<Option<Stream>> {
        let fd = self.server.as_raw_fd();
        if !linux::readable(fd, ms).map_err(io::Error::other)? {
            return Ok(None);
        }
        // SAFETY: No peer address is requested. The new descriptor is
        // transferred immediately to File. mtu is an initialized u16.
        let mut mtu = 0u16;
        let mut len = size_of::<u16>() as libc::socklen_t;
        let peer = unsafe {
            let sock = check(libc::accept4(
                fd,
                ptr::null_mut(),
                ptr::null_mut(),
                libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            ))?;
            let peer = File::from_raw_fd(sock);
            check(libc::getsockopt(
                sock,
                libc::SOL_BLUETOOTH,
                BT_SNDMTU,
                ptr::from_mut(&mut mtu).cast(),
                &mut len,
            ))?;
            peer
        };
        if len != 2 || mtu < 23 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(Stream {
            peer,
            mtu: usize::from(mtu),
            buf: [0; 1024],
            start: 0,
            end: 0,
        }))
    }
}

// SEQPACKET truncates a message on a short read. Receive a whole SDU
// (the Linux default receive MTU is 672) and serve TLS smaller reads.
pub struct Stream {
    peer: File,
    mtu: usize,
    buf: [u8; 1024],
    start: usize,
    end: usize,
}

impl Stream {
    fn wait(&self, events: i16) -> io::Result<()> {
        let mut descriptor = libc::pollfd {
            fd: self.peer.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: exactly one initialized descriptor is provided.
        if check(unsafe { libc::poll(&mut descriptor, 1, 3000) })? == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

impl Read for Stream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.start == self.end {
            self.wait(libc::POLLIN)?;
            self.start = 0;
            self.end = self.peer.read(&mut self.buf)?;
        }
        let count = (self.end - self.start).min(out.len());
        out[..count].copy_from_slice(&self.buf[self.start..self.start + count]);
        self.start += count;
        Ok(count)
    }
}

impl Write for Stream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.wait(libc::POLLOUT)?;
        self.peer.write(&data[..data.len().min(self.mtu)])
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_advertising_and_scan_response_are_consistent() {
        let data = advertisement(0x91);
        assert_eq!(
            data.len(),
            11 + usize::from(data[9]) + usize::from(data[10])
        );
        assert_eq!(data[9], data[11] + 1);
        assert_eq!(data[10], data[32] + 1);
        assert_eq!(&data[29..32], &[1, 0x91, 0]);
        assert!(data[9] + 3 <= 31);
    }
}
