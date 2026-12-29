// SPDX-License-Identifier: GPL-2.0-or-later
//! Each buffer has exactly one writer. The player writes I420 pictures
//! and the page reader writes BGRA controls. Each writer drops the file
//! descriptor after mapping. The GPU only gets unlinked read-only files.
use super::MAX;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Error, ErrorKind, Read, Result};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::ptr::NonNull;

const WRITER: u8 = b'W';

// Exactly one descriptor. On a 64-bit host CMSG_SPACE has enough tail
// padding for a second descriptor, so offer only CMSG_LEN to recvmsg.
#[repr(C)]
struct Right {
    header: libc::cmsghdr,
    fd: RawFd,
}

// SAFETY: CMSG_LEN computes the size without dereferencing any pointers.
const LENGTH: usize = unsafe { libc::CMSG_LEN(size_of::<RawFd>() as _) as usize };
const _: () = assert!(LENGTH == std::mem::offset_of!(Right, fd) + size_of::<RawFd>());

fn message(byte: &mut u8, data: &mut libc::iovec, right: &mut Right) -> libc::msghdr {
    data.iov_base = (byte as *mut u8).cast();
    data.iov_len = 1;
    // SAFETY: null pointers and zero lengths describe an empty message.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = data;
    msg.msg_iovlen = 1;
    msg.msg_control = (right as *mut Right).cast();
    msg.msg_controllen = LENGTH as _;
    msg
}

/// One startup transfer over an otherwise idle private socket.
pub(crate) fn send_file(socket: &impl AsRawFd, file: &File, mut marker: u8) -> Result<()> {
    // SAFETY: empty C message buffers contain only integers and raw pointers.
    let (mut data, mut right): (libc::iovec, Right) = unsafe { std::mem::zeroed() };
    right.header.cmsg_len = LENGTH as _;
    right.header.cmsg_level = libc::SOL_SOCKET;
    right.header.cmsg_type = libc::SCM_RIGHTS;
    right.fd = file.as_raw_fd();
    let msg = message(&mut marker, &mut data, &mut right);
    // SAFETY: all buffers and both borrowed descriptors are live for sendmsg.
    let n = unsafe {
        libc::sendmsg(
            socket.as_raw_fd(),
            &msg,
            libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
        )
    };
    match n {
        1 => Ok(()),
        -1 => Err(Error::last_os_error()),
        _ => Err(ErrorKind::WriteZero.into()),
    }
}

fn receive_file(control: &File) -> Result<File> {
    let mut marker = 0;
    // SAFETY: empty C message buffers contain only integers and raw pointers.
    let (mut data, mut right): (libc::iovec, Right) = unsafe { std::mem::zeroed() };
    let mut msg = message(&mut marker, &mut data, &mut right);
    let capacity = msg.msg_controllen;
    // SAFETY: the kernel can fill one byte and at most one descriptor in
    // the supplied buffers. The launcher queued it before either exec.
    let n = unsafe {
        libc::recvmsg(
            control.as_raw_fd(),
            &mut msg,
            libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC,
        )
    };
    if n < 0 {
        return Err(Error::last_os_error());
    }
    if msg.msg_controllen != capacity
        || right.header.cmsg_len != capacity
        || right.header.cmsg_level != libc::SOL_SOCKET
        || right.header.cmsg_type != libc::SCM_RIGHTS
        || right.fd < 0
    {
        return Err(ErrorKind::InvalidData.into());
    }
    // SAFETY: SCM_RIGHTS installed one fresh descriptor. Own it before
    // checking the payload so a rejected message cannot leak that file.
    let file = unsafe { File::from_raw_fd(right.fd) };
    if n != 1 || marker != WRITER || msg.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) != 0 {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(file)
}

fn inspect(file: &File, access: i32, size: u64) -> Result<Metadata> {
    // SAFETY: query the current flags of the borrowed descriptor.
    let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
    crate::check(flags)?;
    let meta = file.metadata()?;
    if flags & (libc::O_PATH | libc::O_ACCMODE) != access
        || !meta.is_file()
        || meta.len() != size
        || meta.nlink() != 0
    {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(meta)
}

pub(super) fn reader(file: &File) -> Result<&File> {
    inspect(file, libc::O_RDONLY, MAX)?;
    Ok(file)
}

fn same_file(read: &File, write: &File) -> Result<()> {
    check_pair(read, write, MAX)
}

fn check_pair(read: &File, write: &File, size: u64) -> Result<()> {
    let a = inspect(read, libc::O_RDONLY, size)?;
    let b = inspect(write, libc::O_RDWR, size)?;
    if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(())
}

/// The caller has made a private tmpfs. Linux 3.10 has no memfd_create.
/// Open the reader separately, then remove the only name.
fn pair(path: &Path, size: u64) -> Result<(File, File)> {
    let mut write = OpenOptions::new()
        .create_new(true)
        .mode(0o600)
        .read(true)
        .write(true)
        .open(path)?;
    let read = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path);
    fs::remove_file(path)?;
    let read = read?;
    // A sparse tmpfs file can fault on the first shared store if the
    // browser has filled /dev/shm. Allocate each page before launching it.
    io::copy(&mut io::repeat(0).take(size), &mut write)?;
    check_pair(&read, &write, size)?;
    Ok((write, read))
}

pub(super) fn create(path: &Path, to_player: &File) -> Result<File> {
    let (write, read) = pair(path, MAX)?;
    // Only the player's socket can receive this handle. Its sole local
    // copy closes here, before the launcher forks the screen helper.
    send_file(to_player, &write, WRITER)?;
    Ok(read)
}

pub(crate) struct Mapping(NonNull<u8>, usize);

// SAFETY: only an exclusive borrow can access the bytes. Moving the owner
// between threads does not move the mapping or extend a borrow.
unsafe impl Send for Mapping {}
// SAFETY: shared references never expose the address or the mapped bytes.
unsafe impl Sync for Mapping {}

impl Mapping {
    pub(super) fn receive(control: &File, read: &File) -> Result<Self> {
        let write = receive_file(control)?;
        same_file(read, &write)?;
        Self::map(write, MAX as usize)
    }

    #[cfg(feature = "gpu-video")]
    pub(crate) fn overlay(path: &Path) -> Result<(Self, File)> {
        let size = crate::frames::FRAME;
        let (write, read) = pair(path, size.into())?;
        Ok((Self::map(write, size as usize)?, read))
    }

    fn map(write: File, size: usize) -> Result<Self> {
        // SAFETY: each caller verified and populated all size bytes.
        // No writable descriptor survives this function.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                write.as_raw_fd(),
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        let Some(base) = NonNull::new(address.cast()) else {
            // SAFETY: a successful null mapping cannot back a Rust slice.
            unsafe { libc::munmap(address, size) };
            return Err(ErrorKind::InvalidData.into());
        };
        Ok(Self(base, size))
    }

    pub(crate) fn pixels(&mut self, length: usize) -> Result<&mut [u8]> {
        if length > self.1 {
            return Err(ErrorKind::InvalidInput.into());
        }
        // SAFETY: this is the sole write mapping. The channel borrows
        // it exclusively after the prior reader has released the frame.
        // The slice cannot outlive the borrow and lies inside the file.
        Ok(unsafe { std::slice::from_raw_parts_mut(self.0.as_ptr(), length) })
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: this owner has the original mapping and no live borrow.
        unsafe { libc::munmap(self.0.as_ptr().cast(), self.1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn pending() -> Result<(File, File, File)> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "cast-storage-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let (screen, player) = crate::helper::connection()?;
        let screen = File::from(screen);
        let read = create(&path, &screen)?;
        assert!(!path.exists());
        Ok((read, screen, File::from(player)))
    }

    #[test]
    fn only_the_decoder_gets_the_handle_and_it_must_match_the_reader() -> Result<()> {
        let (read, screen, player) = pending()?;
        assert_eq!(
            receive_file(&screen).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        let write = receive_file(&player)?;
        same_file(&read, &write)?;
        // SAFETY: query the flags of the newly received descriptor.
        let flags = unsafe { libc::fcntl(write.as_raw_fd(), libc::F_GETFD) };
        assert_eq!(flags, libc::FD_CLOEXEC);
        assert!(reader(&write).is_err());
        let (other, _, _) = pending()?;
        assert!(same_file(&other, &write).is_err());
        write.set_len(MAX - 1)?;
        assert!(reader(&read).is_err());
        send_file(&screen, &write, WRITER)?;
        assert!(Mapping::receive(&player, &read).is_err());
        Ok(())
    }

    #[test]
    fn reject_a_missing_descriptor_wrong_tag_or_read_only_writer() -> Result<()> {
        let (read, mut screen, player) = pending()?;
        drop(receive_file(&player)?);
        screen.write_all(&[WRITER])?;
        assert!(receive_file(&player).is_err());
        send_file(&screen, &read, b'R')?;
        assert!(receive_file(&player).is_err());
        send_file(&screen, &read, WRITER)?;
        assert!(Mapping::receive(&player, &read).is_err());
        Ok(())
    }
}
