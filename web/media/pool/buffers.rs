// SPDX-License-Identifier: GPL-2.0-or-later
//! One private I420 pool per guest Web reader. Each successful read
//! owns a slot until the last Rust reference goes away. Once a picture
//! has been offered to the renderer, reuse also needs its explicit ack.
use std::fs::{File, OpenOptions};
use std::io::{self, Error, ErrorKind, Read, Result};
use std::ops::Deref;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

pub const SLOT_BYTES: usize = 1280 * 720 * 3 / 2;
pub const SLOT_COUNT: usize = 4;
const BYTES: usize = SLOT_COUNT * SLOT_BYTES;
const NAME: &std::ffi::CStr = c".lumo-frames";

fn open(dir: &File, flags: i32) -> Result<File> {
    // SAFETY: the directory stays open, NAME is one fixed component,
    // and the mode argument is present for the exclusive create.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            NAME.as_ptr(),
            flags | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
            0o400 as libc::mode_t,
        )
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: openat returned a new, owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn backing(path: &Path) -> Result<(File, File)> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path.components().as_path())?;
    let meta = dir.metadata()?;
    // SAFETY: geteuid takes no arguments.
    let uid = unsafe { libc::geteuid() };
    if meta.uid() != uid || meta.mode() & 0o7777 != 0o700 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut fs = std::mem::MaybeUninit::uninit();
    // SAFETY: the descriptor is live and fs can hold one statfs record.
    if unsafe { libc::fstatfs(dir.as_raw_fd(), fs.as_mut_ptr()) } != 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: fstatfs succeeded. Host unit tests use private SSD scratch.
    let kind = unsafe { fs.assume_init() }.f_type as libc::c_ulong;
    if kind != libc::TMPFS_MAGIC as libc::c_ulong && !cfg!(test) {
        return Err(ErrorKind::Unsupported.into());
    }
    // Linux 3.10 has no memfd. Both opens and unlink use the same pinned
    // directory. The creator alone gets a writable open file description.
    let mut writer = open(&dir, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL)?;
    let reader = open(&dir, libc::O_RDONLY);
    // SAFETY: as for openat. Remove the name even if the second open failed.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), NAME.as_ptr(), 0) } != 0 {
        return Err(Error::last_os_error());
    }
    let reader = reader?;
    let a = writer.metadata()?;
    let b = reader.metadata()?;
    if !a.is_file()
        || a.nlink() != 0
        || a.uid() != uid
        || a.mode() & 0o7777 != 0o400
        || (a.dev(), a.ino()) != (b.dev(), b.ino())
    {
        return Err(ErrorKind::InvalidData.into());
    }
    // Allocate every tmpfs page before mapping. A sparse file can cause
    // SIGBUS while receiving the first picture on a full mount.
    if io::copy(&mut io::repeat(0).take(BYTES as u64), &mut writer)? != BYTES as u64
        || reader.metadata()?.len() != BYTES as u64
    {
        return Err(ErrorKind::WriteZero.into());
    }
    Ok((reader, writer))
}

struct Storage {
    base: NonNull<u8>,
    reader: File,
    occupied: [AtomicBool; SLOT_COUNT],
}

// SAFETY: the mapping has a fixed address and lifetime. A slot has at
// most one writer, only during read_exact, before any Planes can escape.
// Every later Rust borrow is immutable and keeps the slot occupied.
unsafe impl Send for Storage {}
// SAFETY: atomic claims exclude concurrent writes to the same slot.
// Other processes receive only the read-only descriptor.
unsafe impl Sync for Storage {}

impl Drop for Storage {
    fn drop(&mut self) {
        // SAFETY: the last owner has gone. The renderer has its own mapping.
        unsafe { libc::munmap(self.base.as_ptr().cast(), BYTES) };
    }
}

pub struct Pool(Arc<Storage>);

impl Pool {
    pub fn create(path: &Path) -> Result<Self> {
        let (reader, writer) = backing(path)?;
        // SAFETY: all BYTES are allocated in the unlinked file. This
        // process alone has a writable mapping and closes writer here.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                BYTES,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                writer.as_raw_fd(),
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        let Some(base) = NonNull::new(address.cast()) else {
            // SAFETY: a mapping at zero cannot back Rust slices.
            unsafe { libc::munmap(address, BYTES) };
            return Err(ErrorKind::InvalidData.into());
        };
        Ok(Self(Arc::new(Storage {
            base,
            reader,
            occupied: Default::default(),
        })))
    }

    /// On exhaustion the caller can still read the entire frame another way.
    pub fn read(&self, input: &mut impl Read, length: usize) -> Result<Option<Planes>> {
        if !(1..=SLOT_BYTES).contains(&length) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let Some(slot) = self.0.occupied.iter().position(|busy| {
            busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        }) else {
            return Ok(None);
        };
        let frame = Planes {
            storage: self.0.clone(),
            slot,
            length,
            phase: AtomicU8::new(FRESH),
        };
        // SAFETY: the acquired slot is disjoint from all others, initialized
        // and large enough. Only this call owns frame until the read ends.
        // Its destructor also frees the slot on a partial read or unwind.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(self.0.base.as_ptr().add(slot * SLOT_BYTES), length)
        };
        input.read_exact(bytes)?;
        Ok(Some(frame))
    }
}

const FRESH: u8 = 0;
const IN_FLIGHT: u8 = 1;
const ACKED: u8 = 2;

pub struct Planes {
    storage: Arc<Storage>,
    slot: usize,
    length: usize,
    phase: AtomicU8,
}

impl Planes {
    pub fn slot(&self) -> usize {
        self.slot
    }

    /// Transfer once per pool to the dedicated renderer only.
    pub fn file(&self) -> &File {
        &self.storage.reader
    }

    /// Call before sending the slot command. Each sample can be sent once.
    pub fn begin(&self) -> Result<()> {
        self.phase
            .compare_exchange(FRESH, IN_FLIGHT, Ordering::Release, Ordering::Relaxed)
            .map(|_| ())
            .map_err(|_| ErrorKind::AlreadyExists.into())
    }

    /// Only after the matching successful receipt, once rendering has
    /// stopped reading this slot. A failed transfer must never call this.
    pub fn release(&self) {
        let _ = self
            .phase
            .compare_exchange(IN_FLIGHT, ACKED, Ordering::Relaxed, Ordering::Relaxed);
    }
}

impl Deref for Planes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: the successful read initialized this range. This borrow
        // keeps the mapping and exclusive slot claim alive even after ack.
        unsafe {
            std::slice::from_raw_parts(
                self.storage.base.as_ptr().add(self.slot * SLOT_BYTES),
                self.length,
            )
        }
    }
}

impl Drop for Planes {
    fn drop(&mut self) {
        // No acknowledgment means a late renderer may still be reading.
        // Leave that claim permanently occupied until the pool goes away.
        if *self.phase.get_mut() != IN_FLIGHT {
            self.storage.occupied[self.slot].store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, FileExt, PermissionsExt, symlink};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU32;

    fn private() -> Result<PathBuf> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("frames-{}-{id}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(path)
    }

    fn pool() -> Result<Pool> {
        let path = private()?;
        let pool = Pool::create(&path)?;
        fs::remove_dir(path)?; // The file must already be anonymous.
        Ok(pool)
    }

    #[test]
    fn private_directory_and_exclusive_create() -> Result<()> {
        let path = private()?;
        let link = path.join("link");
        symlink(&path, &link)?;
        assert!(Pool::create(&link).is_err());
        fs::remove_file(link)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750))?;
        assert!(matches!(Pool::create(&path), Err(e) if e.kind() == ErrorKind::PermissionDenied));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        let existing = path.join(NAME.to_str().unwrap());
        fs::write(&existing, b"existing")?;
        assert!(matches!(Pool::create(&path), Err(e) if e.kind() == ErrorKind::AlreadyExists));
        assert_eq!(fs::read(&existing)?, b"existing");
        fs::remove_file(existing)?;
        fs::remove_dir(path)
    }

    #[test]
    fn packed_file_is_anonymous_read_only_and_outlives_pool() -> Result<()> {
        struct Probe(usize);

        impl Read for Probe {
            fn read(&mut self, bytes: &mut [u8]) -> Result<usize> {
                self.0 = bytes.as_ptr().addr();
                bytes.fill(7);
                Ok(bytes.len())
            }
        }

        let pool = pool()?;
        let mut input = Probe(0);
        let first = pool.read(&mut input, SLOT_BYTES)?.unwrap();
        assert_eq!(first.as_ptr().addr(), input.0);
        let second = pool.read(&mut &[1, 2, 3, 4, 5, 6][..], 6)?.unwrap();
        drop(pool);
        assert_eq!((first.slot(), second.slot()), (0, 1));
        assert_eq!(first.file().as_raw_fd(), second.file().as_raw_fd());
        let file = first.file();
        let m = file.metadata()?;
        assert_eq!(
            (m.mode() & 0o7777, m.nlink(), m.len()),
            (0o400, 0, 5_529_600)
        );
        // SAFETY: both fcntl queries borrow the live file.
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
        let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        assert_eq!(flags & (libc::O_ACCMODE | libc::O_PATH), libc::O_RDONLY);
        assert_eq!(fd, libc::FD_CLOEXEC);
        assert!(file.write_at(b"x", 0).is_err());
        let mut edge = [0; 7];
        file.read_exact_at(&mut edge, SLOT_BYTES as u64 - 1)?;
        assert_eq!(edge, [7, 1, 2, 3, 4, 5, 6]);
        assert_eq!(&*second, &edge[1..]);
        assert_eq!(first.len(), SLOT_BYTES);
        assert!(first.iter().all(|&b| b == 7));
        Ok(())
    }

    #[test]
    fn short_read_returns_claim_and_exhaustion_preserves_input() -> Result<()> {
        let pool = pool()?;
        let mut input = &[1, 2, 3, 4, 5][..];
        for n in [0, SLOT_BYTES + 1, usize::MAX] {
            assert!(
                matches!(pool.read(&mut input, n), Err(e) if e.kind() == ErrorKind::InvalidInput)
            );
        }
        assert!(
            matches!(pool.read(&mut &[7, 8][..], 3), Err(e) if e.kind() == ErrorKind::UnexpectedEof)
        );
        let mut held = Vec::new();
        for i in 0..SLOT_COUNT {
            let frame = pool.read(&mut input, 1)?.unwrap();
            assert_eq!(frame.slot(), i);
            assert_eq!(frame[0], i as u8 + 1);
            held.push(frame);
        }
        assert!(pool.read(&mut input, 1)?.is_none());
        assert_eq!(input, &[5]);
        drop(held.remove(2));
        let next = pool.read(&mut input, 1)?.unwrap();
        assert_eq!((next.slot(), next[0]), (2, 5));
        Ok(())
    }

    #[test]
    fn concurrent_reads_claim_disjoint_full_slots() -> Result<()> {
        let pool = pool()?;
        let ready = std::sync::Barrier::new(SLOT_COUNT);
        let read = |byte| {
            ready.wait();
            pool.read(&mut io::repeat(byte), SLOT_BYTES)
                .unwrap()
                .unwrap()
        };
        let frames = std::thread::scope(|scope| {
            let jobs = (1..=SLOT_COUNT as u8)
                .map(|byte| scope.spawn(move || read(byte)))
                .collect::<Vec<_>>();
            jobs.into_iter()
                .map(|j| j.join().unwrap())
                .collect::<Vec<_>>()
        });
        let mut used = [false; SLOT_COUNT];
        for (i, frame) in frames.iter().enumerate() {
            assert!(!used[frame.slot()]);
            used[frame.slot()] = true;
            assert!(frame.iter().all(|&byte| byte == i as u8 + 1));
        }
        assert!(pool.read(&mut io::empty(), 6)?.is_none());
        Ok(())
    }

    #[test]
    fn only_one_offer_and_ack_does_not_release_a_live_frame() -> Result<()> {
        let pool = pool()?;
        let frame = Arc::new(pool.read(&mut io::repeat(1), 6)?.unwrap());
        let retained = frame.clone();
        let other = frame.clone();
        let attempt = std::thread::spawn(move || other.begin());
        assert_ne!(frame.begin().is_ok(), attempt.join().unwrap().is_ok());
        frame.release();
        frame.release();
        assert!(frame.begin().is_err());
        drop(frame);
        let later = pool.read(&mut io::repeat(2), 6)?.unwrap();
        assert_eq!(later.slot(), 1);
        assert_eq!(&**retained, &[1; 6]);
        drop(retained);
        let reused = pool.read(&mut io::repeat(3), 6)?.unwrap();
        assert_eq!(reused.slot(), 0);
        reused.begin()?;
        reused.release();
        Ok(())
    }

    #[test]
    fn lost_ack_permanently_retires_each_slot() -> Result<()> {
        let pool = pool()?;
        let reader = pool.0.reader.try_clone()?;
        for i in 0..SLOT_COUNT {
            let frame = pool.read(&mut io::repeat(i as u8 + 1), 6)?.unwrap();
            assert_eq!(frame.slot(), i);
            frame.release(); // A stale acknowledgment cannot authorize reuse.
            frame.begin()?;
        }
        let mut input = &[99][..];
        assert!(pool.read(&mut input, 1)?.is_none());
        assert_eq!(input, &[99]);
        drop(pool);
        for i in 0..SLOT_COUNT {
            let mut bytes = [0; 6];
            reader.read_exact_at(&mut bytes, (i * SLOT_BYTES) as u64)?;
            assert_eq!(bytes, [i as u8 + 1; 6]);
        }
        Ok(())
    }
}
