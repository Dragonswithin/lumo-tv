// SPDX-License-Identifier: GPL-2.0-or-later
//! The parent owns discovery and passes only the already claimed
//! interface 0. No USB configuration, firmware commands or device reset.
use bt_hci::transport::PacketKind;
use lumo_bluetooth::wire::{self, Inbox, Wire};
use std::fs::File;
use std::io::{self, Error, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::Arc;

#[repr(C)]
struct Control {
    kind: u8,
    request: u8,
    value: u16,
    interface: u16,
    length: u16,
    millis: u32,
    data: *const u8,
}
#[repr(C)]
struct Transfer {
    endpoint: u32,
    length: u32,
    millis: u32,
    data: *const u8,
}
fn checked(result: i32) -> io::Result<usize> {
    usize::try_from(result).map_err(|_| Error::last_os_error())
}
#[cfg(any(target_arch = "arm", test))]
pub(crate) const CONTROL: u32 = libc::_IOWR::<Control>(USB, 0) as u32;
#[cfg(any(target_arch = "arm", test))]
pub(crate) const BULK: u32 = libc::_IOWR::<Transfer>(USB, 2) as u32;
const USB: u32 = b'U' as u32;
fn send(file: &File, kind: PacketKind, bytes: &[u8]) -> io::Result<()> {
    let count = match kind {
        PacketKind::Cmd => {
            let mut command = Control {
                kind: 0x20,
                request: 0,
                value: 0,
                interface: 0,
                length: bytes.len() as u16,
                millis: 1200,
                data: bytes.as_ptr(),
            };
            // SAFETY: USBDEVFS_CONTROL sends exactly the given read-only bytes.
            checked(unsafe {
                libc::ioctl(
                    file.as_raw_fd(),
                    libc::_IOWR::<Control>(USB, 0),
                    &raw mut command,
                )
            })?
        }
        PacketKind::AclData => {
            let mut acl = Transfer {
                endpoint: 2,
                length: bytes.len() as u32,
                millis: 1200,
                data: bytes.as_ptr(),
            };
            // SAFETY: USBDEVFS_BULK sends to an OUT endpoint within this slice.
            checked(unsafe {
                libc::ioctl(
                    file.as_raw_fd(),
                    libc::_IOWR::<Transfer>(USB, 2),
                    &raw mut acl,
                )
            })?
        }
        _ => return Err(ErrorKind::InvalidData.into()),
    };
    if count != bytes.len() {
        return Err(ErrorKind::WriteZero.into());
    }
    Ok(())
}

/// The interrupt endpoint returns up to 16 bytes, ACL up to 512.
/// Keep a partial transfer until the HCI length says it is complete.
fn read(file: &File, out: &Inbox, events: bool) -> io::Result<()> {
    let (ep, max, kind) = if events {
        (0x81, 16, PacketKind::Event)
    } else {
        (0x82, 512, PacketKind::AclData)
    };
    let mut buffer = [0u8; 512];
    let mut record = Vec::new();
    loop {
        let mut input = Transfer {
            endpoint: ep,
            length: max,
            // usb_bulk_msg on the 3.10 guest can outlive a thread's
            // exit request. Bound even an idle read so closing the last
            // descriptor releases the interface on every exit path.
            millis: 500,
            data: buffer.as_mut_ptr(),
        };
        // SAFETY: this synchronous IN call writes at most max bytes into
        // buffer. The kernel holds the pointer only until it returns.
        let n = match checked(unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                libc::_IOWR::<Transfer>(USB, 2),
                &raw mut input,
            )
        }) {
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::TimedOut) => continue,
            other => other?,
        };
        if n > max as usize || n == 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        record.extend_from_slice(&buffer[..n]);
        let size = match record.as_slice() {
            [_, n, ..] if events => 2 + usize::from(*n),
            [_, _, a, b, ..] => 4 + usize::from(u16::from_le_bytes([*a, *b])),
            _ => continue,
        };
        if size > 259 || record.len() > size {
            return Err(ErrorKind::InvalidData.into());
        }
        if size == record.len() && !out.put(Some((kind, std::mem::take(&mut record)))) {
            return Ok(());
        }
    }
}

pub fn open() -> io::Result<Wire> {
    // SAFETY: F_GETFD takes no output pointer. The child has not opened
    // any other file or started threads before accepting the inherited fd.
    checked(unsafe { libc::fcntl(3, libc::F_GETFD) })?;
    // SAFETY: the launcher transfers sole ownership of descriptor 3.
    let usb = Arc::new(unsafe { File::from_raw_fd(3) });
    let writer = usb.clone();
    let (wire, inbox) = wire::channel(move |kind, bytes| send(&writer, kind, bytes));
    for events in [true, false] {
        let (device, out) = (usb.clone(), inbox.clone());
        std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(move || {
                if read(&device, &out, events).is_err() {
                    out.put(None);
                }
            })?;
    }
    Ok(wire)
}
