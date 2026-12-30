// SPDX-License-Identifier: GPL-2.0-or-later
//! One Player connection owns the read-only volumes. Only the TV picks
//! devices, mount points and options. No directory entries or file names
//! on a stick are read as root. This thread never runs on the keys path.
use lumo_line::player::{USER, usb::*};
use std::ffi::CString;
use std::fs::{self, File, Permissions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{
    DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt, fchown,
};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const BLOCK: &str = "/sys/class/block";
// A partitioned stick can have unrelated volumes. Limit the work done
// before showing an answer, including when none can be mounted.
const PROBES: usize = 12;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Part {
    name: String,
    minor: u32,
    // Removing a drive destroys its sysfs entry, even on reuse of a name.
    inode: u64,
    created: (i64, i64),
}

fn disk(name: &str) -> Option<&str> {
    let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let tail = letters.strip_prefix("sd")?;
    (tail.len() == 1 && tail.as_bytes()[0].is_ascii_lowercase()).then_some(letters)
}

fn partitions(mut parts: Vec<Part>) -> Vec<Part> {
    parts.sort();
    let mut iter = parts.into_iter().peekable();
    let mut found = Vec::new();
    while let Some(part) = iter.next() {
        let whole = iter
            .peek()
            .is_some_and(|next| disk(&next.name) == Some(&part.name));
        if !whole {
            found.push(part);
        }
    }
    found
}

fn scan() -> Result<Vec<Part>> {
    let mut parts = Vec::new();
    for entry in fs::read_dir(BLOCK)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // On this board the removable drives are sd on SCSI disk major
        // eight. Internal storage, loop and memory disks never qualify.
        if disk(&name).is_none() {
            continue;
        }
        // An unrelated stick can disappear during enumeration. An absent
        // mounted partition will still fail the identity check below.
        let number = match fs::read_to_string(entry.path().join("dev")) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            other => other?,
        };
        let Some(minor) = number
            .trim()
            .strip_prefix("8:")
            .and_then(|s| s.parse::<u8>().ok())
        else {
            continue;
        };
        let info = match fs::metadata(entry.path()) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            other => other?,
        };
        parts.push(Part {
            name,
            minor: minor.into(),
            inode: info.ino(),
            created: (info.ctime(), info.ctime_nsec()),
        });
    }
    Ok(partitions(parts))
}

fn text(path: &Path) -> Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

/// This lives on the TV's in-memory /dev, outside the Player account.
/// Player has search permission only. It cannot change any mount point.
fn exclusive() -> Result<File> {
    match fs::DirBuilder::new().mode(0o700).create(FOLDER) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let dir = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(FOLDER)?;
    dir.try_lock().map_err(|_| ErrorKind::WouldBlock)?;
    let meta = dir.metadata()?;
    if meta.uid() != 0 || meta.mode() & 0o022 != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    fchown(&dir, None, Some(USER))?;
    dir.set_permissions(Permissions::from_mode(0o710))?;
    Ok(dir)
}

struct Slot(PathBuf);

impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(place) = text(&self.0) {
            // SAFETY: the private name stays live. Detach even if a last
            // picture still has an open file on a disconnected drive.
            unsafe { libc::umount2(place.as_ptr(), libc::MNT_DETACH) };
        }
        let _ = fs::remove_dir(&self.0);
    }
}

/// Do not replay a journal. Skip ext volumes that need recovery or
/// weren't cleanly unmounted. The ext superblock begins at byte 1024.
fn clean_ext(head: &[u8; 2048]) -> bool {
    let sb = &head[1024..];
    sb[0x38..0x3c] == [0x53, 0xef, 1, 0] && sb[0x60] & 4 == 0
}

fn attach(device: &Path, place: &Path) -> Result<u8> {
    let mut head = [0u8; 2048];
    File::open(device)?.read_exact_at(&mut head, 0)?;
    let ntfs = &head[3..11] == b"NTFS    ";
    let exfat = &head[3..11] == b"EXFAT   ";
    let (kind, code, data) = if ntfs {
        (c"ntfs", NTFS, format!("uid={USER},gid={USER},umask=0077"))
    } else if exfat {
        (c"exfat", EXFAT, format!("uid={USER},gid={USER},umask=0077"))
    } else if clean_ext(&head) {
        (c"ext4", EXT, "noload".into())
    } else if head[510..512] == [0x55, 0xaa] && head[1080..1082] != [0x53, 0xef] {
        (
            c"vfat",
            FAT,
            format!("uid={USER},gid={USER},umask=0077,utf8=1"),
        )
    } else {
        return Err(ErrorKind::Unsupported.into());
    };
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    let (device, place, data) = (text(device)?, text(place)?, CString::new(data)?);
    // SAFETY: all four strings live until mount returns.
    let mounted = unsafe {
        libc::mount(
            device.as_ptr(),
            place.as_ptr(),
            kind.as_ptr(),
            flags,
            data.as_ptr().cast(),
        )
    };
    if mounted == 0 {
        Ok(code)
    } else {
        Err(Error::last_os_error())
    }
}

fn volume(number: usize, part: &Part) -> Result<(Slot, u8)> {
    let slot = Slot(Path::new(FOLDER).join(number.to_string()));
    fs::DirBuilder::new().mode(0o700).create(&slot.0)?;
    let device = Path::new(FOLDER).join("block");
    let name = text(&device)?;
    // SAFETY: the private name lives until the call returns. The block
    // node is read-only for root and disappears before Player gets a reply.
    let made = unsafe {
        libc::mknod(
            name.as_ptr(),
            libc::S_IFBLK | 0o400,
            libc::makedev(8, part.minor),
        )
    };
    if made != 0 {
        return Err(Error::last_os_error());
    }
    let code = attach(&device, &slot.0);
    fs::remove_file(device)?;
    Ok((slot, code?))
}

// The index is Player's slot number. Never sort or replace an open slot.
struct Mount<S> {
    part: Part,
    _slot: S,
    format: u8,
}

fn present<S>(held: &[Mount<S>], parts: &[Part]) -> bool {
    held.iter().all(|m| parts.contains(&m.part))
}

fn append<S>(
    held: &mut Vec<Mount<S>>,
    parts: Vec<Part>,
    active: &AtomicBool,
    mut mount: impl FnMut(usize, &Part) -> Result<(S, u8)>,
) {
    for part in parts.into_iter().take(PROBES) {
        if held.len() == MOST || !active.load(Ordering::Acquire) {
            break;
        }
        if !held.iter().any(|m| m.part == part)
            && let Ok((slot, format)) = mount(held.len(), &part)
        {
            held.push(Mount {
                part,
                _slot: slot,
                format,
            });
        }
    }
}

fn formats<S>(held: &[Mount<S>]) -> Vec<u8> {
    let mut reply = vec![held.len() as u8];
    reply.extend(held.iter().map(|m| m.format));
    reply
}

pub(super) fn serve(
    mut stream: UnixStream,
    active: &AtomicBool,
    invalidate: impl FnOnce(),
) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    if !active.load(Ordering::Acquire) {
        return Ok(());
    }
    let before = scan()?;
    if before.is_empty() {
        return stream.write_all(&[0]);
    }
    let _owner = exclusive()?;
    // Clean up our own fixed names after an interrupted Base. Never reuse
    // a mount from a different visit, even if its drive is still there.
    for i in 0..MOST {
        drop(Slot(Path::new(FOLDER).join(i.to_string())));
    }
    let _ = fs::remove_file(Path::new(FOLDER).join("block"));
    let mut held = Vec::new();
    append(&mut held, before, active, volume);
    if !active.load(Ordering::Acquire) {
        return Ok(());
    }
    if held.is_empty() {
        return stream.write_all(&[UNREADABLE]);
    }
    if !present(&held, &scan()?) {
        return Ok(());
    }
    stream.write_all(&formats(&held))?;
    let changed = monitor(stream, active, held, scan, volume)?;
    if changed {
        invalidate();
    }
    Ok(())
}

// The last phone may still have an idle cursor or be waiting for a different
// server. Drop the read-only mounts on removal without waiting for its next
// request. Only check the same drive identities we already use on a read.
fn monitor<S>(
    mut stream: UnixStream,
    active: &AtomicBool,
    mut held: Vec<Mount<S>>,
    mut scan: impl FnMut() -> Result<Vec<Part>>,
    mut mount: impl FnMut(usize, &Part) -> Result<(S, u8)>,
) -> Result<bool> {
    while active.load(Ordering::Acquire) {
        let mut check = [0];
        let request = match stream.read(&mut check) {
            Ok(1) if matches!(check[0], 0 | REFRESH) => Some(check[0]),
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => None,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            _ => break,
        };
        if !active.load(Ordering::Acquire) {
            break;
        }
        let Ok(parts) = scan() else {
            return Ok(true);
        };
        if !present(&held, &parts) {
            return Ok(true);
        }
        if request == Some(REFRESH) {
            let count = held.len();
            append(&mut held, parts, active, &mut mount);
            if !active.load(Ordering::Acquire) {
                break;
            }
            if count != held.len() && !scan().is_ok_and(|parts| present(&held, &parts)) {
                return Ok(true);
            }
            stream.write_all(&formats(&held))?;
        } else if request == Some(0) {
            stream.write_all(&[1])?;
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str) -> Part {
        Part {
            name: name.into(),
            minor: name.as_bytes()[2].into(),
            inode: 7,
            created: (1, 2),
        }
    }

    fn mounted() -> Vec<Mount<()>> {
        vec![Mount {
            part: part("sdb"),
            _slot: (),
            format: FAT,
        }]
    }

    #[test]
    fn only_home_appends_drives_and_slot_order_survives_the_next_scan() {
        let (base, mut phone) = UnixStream::pair().unwrap();
        let active = AtomicBool::new(true);
        let mut held = Vec::new();
        append(
            &mut held,
            vec![part("sdb"), part("sdc")],
            &active,
            |_, p| {
                if p.name == "sdb" {
                    Ok(((), FAT))
                } else {
                    Err(ErrorKind::Unsupported.into())
                }
            },
        );
        assert_eq!(formats(&held), [1, FAT]);
        // The unsupported drive disappears and a new drive sorts first.
        // The two checks must not mount it, even when it comes and goes.
        phone.write_all(&[0, 0, REFRESH, REFRESH, 0]).unwrap();
        phone.shutdown(std::net::Shutdown::Write).unwrap();
        let mut seen = ["ab", "b", "ab", "ab", "ab", "ab"].into_iter();
        let mut calls = Vec::new();
        let changed = monitor(
            base,
            &active,
            held,
            || {
                Ok(seen
                    .next()
                    .unwrap()
                    .chars()
                    .map(|c| part(&format!("sd{c}")))
                    .collect())
            },
            |slot, p| {
                calls.push((slot, p.name.clone()));
                Ok(((), EXT))
            },
        )
        .unwrap();
        assert!(!changed && seen.next().is_none());
        assert_eq!(calls, [(1, "sda".into())]);
        let mut reply = Vec::new();
        phone.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, [1, 1, 2, FAT, EXT, 2, FAT, EXT, 1]);
    }

    #[test]
    fn replacement_with_the_same_device_number_requires_a_new_lease() {
        for command in [0, REFRESH] {
            for inode in [true, false] {
                let (base, mut phone) = UnixStream::pair().unwrap();
                phone.write_all(&[command]).unwrap();
                let changed = monitor(
                    base,
                    &AtomicBool::new(true),
                    mounted(),
                    || {
                        let mut other = part("sdb");
                        if inode {
                            other.inode += 1;
                        } else {
                            other.created.1 += 1;
                        }
                        Ok(vec![other])
                    },
                    |_, _| panic!(),
                )
                .unwrap();
                assert!(changed);
                assert_eq!(phone.read(&mut [0]).unwrap(), 0);
            }
        }
    }

    #[test]
    fn removal_ends_an_idle_phone_mount_and_a_read_in_progress() {
        for idle in [true, false] {
            let (base, mut phone) = UnixStream::pair().unwrap();
            base.set_read_timeout(Some(Duration::from_millis(20)))
                .unwrap();
            if !idle {
                phone.write_all(&[0]).unwrap();
            }
            let active = AtomicBool::new(true);
            assert!(monitor(base, &active, mounted(), || Ok(vec![]), |_, _| panic!()).unwrap());
            assert_eq!(phone.read(&mut [0]).unwrap(), 0);
        }
        let (base, phone) = UnixStream::pair().unwrap();
        drop(phone);
        assert!(
            !monitor(
                base,
                &AtomicBool::new(true),
                mounted(),
                || panic!(),
                |_, _| panic!()
            )
            .unwrap()
        );
    }

    #[test]
    fn sticks_without_or_with_partitions_but_no_internal_storage() {
        for name in [
            "mmcblk0",
            "mmcblk0p1",
            "loop0",
            "sd",
            "sd1",
            "sda/2",
            "sda1a",
        ] {
            assert_eq!(disk(name), None);
        }
        let parts = ["sdb", "sda1", "sdc2", "sda", "sdc", "sda2"].map(|name| Part {
            name: name.into(),
            minor: 0,
            inode: 1,
            created: (0, 0),
        });
        let names: Vec<_> = partitions(parts.into())
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["sda1", "sda2", "sdb", "sdc2"]);
    }

    #[test]
    fn never_recover_a_linux_drive() {
        let mut head = [0; 2048];
        assert!(!clean_ext(&head));
        head[1080..1084].copy_from_slice(&[0x53, 0xef, 1, 0]);
        assert!(clean_ext(&head));
        head[1120] = 4;
        assert!(!clean_ext(&head));
        head[1120] = 0;
        head[1082] = 3;
        assert!(!clean_ext(&head));
    }
}
