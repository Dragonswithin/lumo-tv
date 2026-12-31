// SPDX-License-Identifier: GPL-2.0-or-later
//! Files on a USB drive that the owner has signed for this TV: the desktop's image and web
//! apps. `lumo-desktop install` and `lumo-web` take them, and only with the feature `usb`.
//! `lumo-first`, which starts the TV, has neither and must not change by a single byte.
//!
//! | Bytes | What |
//! | --- | --- |
//! | 16 | The kind of file. It keeps an app, a desktop and a release apart |
//! | 64 | Ed25519 signature over the kind and the next 176 bytes |
//! | 176 | A text about the rest, with its size and SHA-256, then zeros |
//! | the rest | The image or the app |
//!
//! The key is the one that signs releases of Lumo for this TV, `lumo_first::package::key_of`.
//! `signed` only checks the head. Whoever reads the rest has to compare it with the text.
//!
//! `lend` lends one file for as long as somebody reads it. `lumo_first::drive` finds drives in
//! the same way, but it reads a whole file into the memory, and an image is too large for that.
//! The device node and the mount are in a tmpfs that only this process sees. The drive is
//! read-only, and nothing on it can run.
use crate::clean::KEY;
use ring::signature::{ED25519, UnparsedPublicKey};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The size of the first three parts.
pub const KIND: usize = 16;
pub const SIGNATURE: usize = 64;
pub const TEXT: usize = 176;
const HEAD: usize = KIND + SIGNATURE + TEXT;

/// The signed text. None if somebody else has made the file, or if it is of another kind, cut
/// or damaged here. The rest comes next. An error is one of the drive.
pub fn signed(file: &mut impl Read, kind: &[u8; KIND], key: &[u8; KEY]) -> Result<Option<String>> {
    let Some(head) = beginning(file)?.filter(|head| head.starts_with(kind)) else {
        return Ok(None);
    };
    let (signature, text) = head[KIND..].split_at(SIGNATURE);
    let is_owners = UnparsedPublicKey::new(&ED25519, key)
        .verify(&[&kind[..], text].concat(), signature)
        .is_ok();
    Ok(if is_owners { plain(text) } else { None })
}

/// What the file says about itself, for a computer, which has no key to check the signature
/// with. Never install by it. The rest comes next.
pub fn claimed(file: &mut impl Read, kind: &[u8; KIND]) -> Result<Option<String>> {
    let head = beginning(file)?.filter(|head| head.starts_with(kind));
    Ok(head.and_then(|head| plain(&head[HEAD - TEXT..])))
}

fn beginning(file: &mut impl Read) -> Result<Option<[u8; HEAD]>> {
    let mut head = [0; HEAD];
    match file.read_exact(&mut head) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(None),
        done => done.map(|()| Some(head)),
    }
}

fn plain(field: &[u8]) -> Option<String> {
    let end = field.iter().position(|&byte| byte == 0);
    let (text, zeros) = field.split_at(end.unwrap_or(field.len()));
    let is_plain = zeros.iter().all(|&byte| byte == 0);
    let text = std::str::from_utf8(text).ok();
    text.filter(|_| is_plain).map(Into::into)
}

/// The kernel's list of drives and their partitions. USB drives are the only ones with `DISKS`.
const LIST: &str = "/sys/class/block";
const DISKS: &str = "sd";
/// What people have on their drives and the TV's kernel can read.
const SYSTEMS: [&CStr; 2] = [c"vfat", c"exfat"];

/// A partition, or a drive without any: its name and its device number.
pub type Part = (String, libc::dev_t);

/// Those that are plugged in now. The partitions of a drive come before the drive itself.
pub fn parts() -> Result<Vec<Part>> {
    list(Path::new(LIST))
}

fn list(folder: &Path) -> Result<Vec<Part>> {
    let mut parts = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with(DISKS) {
            continue;
        }
        // It can be pulled out just now.
        let Ok(text) = fs::read_to_string(entry.path().join("dev")) else {
            continue;
        };
        let number = text.trim().split_once(':');
        let number = number.and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
        if let Some((major, minor)) = number {
            parts.push((name, libc::makedev(major, minor)));
        }
    }
    parts.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(parts)
}

/// Give the file of the first partition that has it to `work`, which must not keep it. `base`
/// is an empty tmpfs of this process. `NotFound` if no partition has the file.
pub fn lend<T>(
    base: &Path,
    parts: &[Part],
    name: &str,
    mut work: impl FnMut(File) -> Result<T>,
) -> Result<T> {
    let mut answer = Error::from(ErrorKind::NotFound);
    let (device, files) = (base.join("drive"), base.join("files"));
    fs::create_dir(&files)?;
    for (part, number) in parts {
        node(&device, *number)?;
        let mounted = mount(&device, &files);
        fs::remove_file(&device)?;
        let done = match mounted {
            Ok(true) => {
                let done = open(&files.join(name)).and_then(&mut work);
                detach(&files)?;
                done
            }
            // Something else is on this one.
            Ok(false) => continue,
            Err(error) => Err(error),
        };
        match done {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => answer = Error::other(format!("{part}: {e}")),
            done => return done,
        }
    }
    Err(answer)
}

/// Neither a link nor something that would make this wait.
fn open(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    match file.metadata()?.is_file() {
        true => Ok(file),
        false => Err(ErrorKind::NotFound.into()),
    }
}

/// False if none of `SYSTEMS` is on the device.
fn mount(device: &Path, at: &Path) -> Result<bool> {
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    let device = text(device)?;
    for system in SYSTEMS {
        match attach(Some(&device), at, Some(system), flags, c"") {
            Ok(()) => return Ok(true),
            Err(e) => match e.raw_os_error() {
                // Not this one, or the kernel doesn't know it.
                Some(libc::EINVAL | libc::ENODEV) => {}
                // A reader for memory cards without a card.
                Some(libc::ENOMEDIUM | libc::ENXIO) => return Ok(false),
                _ => return Err(e),
            },
        }
    }
    Ok(false)
}

/// From now on no mount of this process reaches the rest of the TV, and `at` is an empty tmpfs
/// for `lend`. Only once, in a process with a single thread.
pub fn alone(at: &Path) -> Result<()> {
    // SAFETY: a system call without pointers. No other thread shares the mounts.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    let private = libc::MS_PRIVATE | libc::MS_REC;
    attach(None, Path::new("/"), None, private, c"")?;
    let flags = libc::MS_NOSUID | libc::MS_NOEXEC;
    let small = c"mode=700,size=64k,nr_inodes=16";
    attach(Some(c"tmpfs"), at, Some(c"tmpfs"), flags, small)
}

fn check(n: i32) -> Result<()> {
    match n {
        ..0 => Err(Error::last_os_error()),
        _ => Ok(()),
    }
}

fn text(path: &Path) -> Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

fn node(at: &Path, number: libc::dev_t) -> Result<()> {
    let at = text(at)?;
    // SAFETY: a C string that lives through the call.
    check(unsafe { libc::mknod(at.as_ptr(), libc::S_IFBLK | 0o600, number) })
}

fn attach(
    source: Option<&CStr>,
    at: &Path,
    system: Option<&CStr>,
    flags: libc::c_ulong,
    options: &CStr,
) -> Result<()> {
    let at = text(at)?;
    let pointer = |text: Option<&CStr>| text.map_or(std::ptr::null(), CStr::as_ptr);
    // SAFETY: C strings that live through the call, or null where Linux ignores them.
    check(unsafe {
        libc::mount(
            pointer(source),
            at.as_ptr(),
            pointer(system),
            flags,
            options.as_ptr().cast(),
        )
    })
}

/// Let go of a mount of this process, also while something in it is still open.
pub fn detach(at: &Path) -> Result<()> {
    let at = text(at)?;
    // SAFETY: a C string that lives through the call.
    check(unsafe { libc::umount2(at.as_ptr(), libc::MNT_DETACH) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = format!("lumo-usb-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            fs::create_dir(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_the_owners_text_of_this_kind_is_taken() {
        let pair = |seed| Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let key = |pair: &Ed25519KeyPair| pair.public_key().as_ref().try_into().unwrap();
        let (kind, other) = (b"Lumo web app 1\n\0", b"Lumo desktop 1\n\0");
        let owner = pair(1);
        let write = |kind: &[u8; KIND], text: &[u8]| {
            let mut field = text.to_vec();
            field.resize(TEXT, 0);
            let signature = owner.sign(&[&kind[..], &field].concat());
            [&kind[..], signature.as_ref(), &field, b"rest"].concat()
        };
        let good = write(kind, b"bytes 4\n");
        let mut file = &good[..];
        let text = signed(&mut file, kind, &key(&owner)).unwrap();
        assert_eq!(text.as_deref(), Some("bytes 4\n"));
        assert_eq!(file, b"rest");
        assert_eq!(claimed(&mut &good[..], kind).unwrap(), text);

        let refuses = |file: &[u8], key: &[u8; KEY]| {
            assert_eq!(signed(&mut &file[..], kind, key).unwrap(), None);
        };
        refuses(&good, &key(&pair(2)));
        refuses(&good[..HEAD - 1], &key(&owner));
        refuses(&write(other, b"bytes 4\n"), &key(&owner));
        refuses(&write(kind, b"bytes 4\n\0more"), &key(&owner));
        for at in 0..HEAD {
            let mut damaged = good.clone();
            damaged[at] ^= 1;
            refuses(&damaged, &key(&owner));
        }
    }

    #[test]
    fn partitions_come_first_and_the_tvs_own_storage_never() {
        let folder = Folder::new("list");
        for (name, dev) in [
            ("mmcblk0p9", "179:9"),
            ("sda", "8:0"),
            ("sda1", "8:1\n"),
            ("sda2", "8:2\n"),
            ("sdb", "nonsense"),
            ("loop1", "7:1"),
        ] {
            fs::create_dir(folder.0.join(name)).unwrap();
            fs::write(folder.0.join(name).join("dev"), dev).unwrap();
        }
        fs::create_dir(folder.0.join("sdc")).unwrap();
        let found = list(&folder.0).unwrap();
        let part = |name: &str, minor| (name.to_owned(), libc::makedev(8, minor));
        assert_eq!(found, [part("sda2", 2), part("sda1", 1), part("sda", 0)]);
    }

    #[test]
    fn only_a_plain_file_is_lent() {
        let folder = Folder::new("lend");
        fs::write(folder.0.join("file"), "").unwrap();
        fs::create_dir(folder.0.join("folder")).unwrap();
        symlink("file", folder.0.join("link")).unwrap();
        assert!(open(&folder.0.join("file")).is_ok());
        for name in ["folder", "link", "none"] {
            assert!(open(&folder.0.join(name)).is_err(), "{name}");
        }
    }
}
