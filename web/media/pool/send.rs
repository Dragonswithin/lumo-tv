// SPDX-License-Identifier: GPL-2.0-or-later
//! Transfer one read-only file between Base and the dedicated movie renderer.
//! Neither this descriptor nor the GPU command socket goes to WebKit.
use super::{EMPTY, expect, header};
use lumo_line::web::buffers::{Planes, SLOT_COUNT};
use lumo_line::web::{Bounds, Pixels, Video};
use std::fs::File;
use std::io::{Error, ErrorKind, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::time::Instant;

const ATTACH: i32 = 63;
const FIRST: i32 = 64;
const _: () = assert!(SLOT_COUNT == 4);

#[repr(C)]
struct Right {
    header: libc::cmsghdr,
    number: libc::c_int,
}

// SAFETY: CMSG_LEN only computes the aligned control header and one fd.
const LENGTH: usize = unsafe { libc::CMSG_LEN(size_of::<libc::c_int>() as _) } as usize;
const _: () = assert!(LENGTH == std::mem::offset_of!(Right, number) + size_of::<libc::c_int>());

fn attach(wire: &mut UnixStream, file: &File) -> Result<()> {
    wire.write_all(&header(ATTACH, EMPTY, (0, 0)))?;
    let mut mark = b'P';
    let mut bytes = libc::iovec {
        iov_base: (&mut mark as *mut u8).cast(),
        iov_len: 1,
    };
    // SAFETY: zero sets all padding, lengths and optional pointers to zero.
    let mut right: Right = unsafe { std::mem::zeroed() };
    right.header.cmsg_len = LENGTH as _;
    right.header.cmsg_level = libc::SOL_SOCKET;
    right.header.cmsg_type = libc::SCM_RIGHTS;
    right.number = file.as_raw_fd();
    // SAFETY: an empty msghdr has null pointers and zero sizes.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &mut bytes;
    message.msg_iovlen = 1;
    message.msg_control = (&mut right as *mut Right).cast();
    message.msg_controllen = LENGTH as _;
    // SAFETY: the borrowed descriptors, marker and control message remain
    // live through sendmsg. No other task writes to this end of the socket.
    let sent = unsafe { libc::sendmsg(wire.as_raw_fd(), &message, libc::MSG_NOSIGNAL) };
    match sent {
        1 => expect(wire, b'K'),
        -1 => Err(Error::last_os_error()),
        _ => Err(ErrorKind::WriteZero.into()),
    }
}

#[derive(Default)]
pub(super) struct Link {
    inode: Option<(u64, u64)>,
    frames: u64,
    mapped: u64,
    payload: u64,
    copied: u64,
    write_us: u128,
    slots: u32,
}

impl Link {
    pub(super) fn send<'a>(
        &mut self,
        wire: &mut UnixStream,
        op: i32,
        area: Bounds,
        video: &'a Video,
    ) -> Result<Option<&'a Planes>> {
        if !(6..=9).contains(&op) || video.planes.len() != video.width * video.height * 3 / 2 {
            return Err(ErrorKind::InvalidData.into());
        }
        let start = Instant::now();
        let size = (video.width as i32, video.height as i32);
        let length = video.planes.len() as u64;
        let held = match &video.planes {
            Pixels::Owned(body) => {
                wire.write_all(&header(op, area, size))?;
                wire.write_all(body)?;
                self.copied += length;
                None
            }
            Pixels::Shared(planes) => {
                let meta = planes.file().metadata()?;
                let id = (meta.dev(), meta.ino());
                match self.inode {
                    Some(old) if old != id => return Err(ErrorKind::InvalidData.into()),
                    Some(_) => (),
                    None => {
                        attach(wire, planes.file())?;
                        self.inode = Some(id);
                    }
                }
                let slot = planes.slot();
                if slot >= SLOT_COUNT {
                    return Err(ErrorKind::InvalidData.into());
                }
                // On any error after begin, including a failed flip receipt,
                // drop retires this slot. A late renderer may still read it.
                planes.begin()?;
                let command = FIRST + (slot as i32) * 4 + (op - 6);
                wire.write_all(&header(command, area, size))?;
                self.slots |= 1 << slot;
                self.mapped += 1;
                Some(planes)
            }
        };
        self.write_us += start.elapsed().as_micros();
        self.frames += 1;
        self.payload += length;
        Ok(held)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if self.frames != 0 {
            crate::note!(
                "Web movie frames {} mapped {} slots {} payload {} sent {} write_us {}",
                self.frames,
                self.mapped,
                self.slots.count_ones(),
                self.payload,
                self.copied,
                self.write_us,
            );
        }
    }
}
