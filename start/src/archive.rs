// SPDX-License-Identifier: GPL-2.0-or-later
//! Reads the archive that `tools/base.sh` makes of Lumo's folder, `lumo-system.tar`.
//!
//! It is a plain `tar` file (POSIX `ustar`) with folders, files and links below `TREE`. The
//! TV has a `tar` of its own, but nobody could tell from it whether an archive ended too early.
//! Here one without its end is an error, and so is everything that such an archive never has.
//!
//! All files belong to whoever runs this, and only that person can change them.
use crate::TREE;
use std::fs::{self, File, Permissions};
use std::io::{Error, ErrorKind, Read, Result, copy, sink};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};

/// Headers and files begin at multiples of this.
const BLOCK: usize = 512;
/// The places in a header: from and length.
const NAME: (usize, usize) = (0, 100);
const RIGHTS: (usize, usize) = (100, 8);
const SIZE: (usize, usize) = (124, 12);
const SUM: (usize, usize) = (148, 8);
const KIND: usize = 156;
const TARGET: (usize, usize) = (157, 100);
const MAGIC: (usize, usize) = (257, 5);
const PREFIX: (usize, usize) = (345, 155);
/// No file of Lumo comes near this.
const LARGEST: u64 = 64 << 20;

fn bad(what: &str) -> Error {
    Error::new(ErrorKind::InvalidData, format!("the archive {what}"))
}

struct Header([u8; BLOCK]);

impl Header {
    fn field(&self, (from, length): (usize, usize)) -> &[u8] {
        let field = &self.0[from..from + length];
        field.split(|byte| *byte == 0).next().unwrap_or_default()
    }

    fn text(&self, place: (usize, usize)) -> Result<&str> {
        str::from_utf8(self.field(place)).map_err(|_| bad("has a strange name"))
    }

    /// Numbers are written in octal digits.
    fn number(&self, place: (usize, usize)) -> Result<u64> {
        u64::from_str_radix(self.text(place)?.trim(), 8).map_err(|_| bad("has a damaged number"))
    }

    /// The sum over the header, as if its own field were full of spaces.
    fn is_whole(&self) -> Result<bool> {
        let own = SUM.0..SUM.0 + SUM.1;
        let bytes = self.0.iter().enumerate();
        let sum = bytes.map(|(at, byte)| {
            let counts = if own.contains(&at) { b' ' } else { *byte };
            u64::from(counts)
        });
        Ok(self.field(MAGIC) == b"ustar" && self.number(SUM)? == sum.sum::<u64>())
    }

    /// The name, below the folder of the archive. No name leads out of it.
    fn name(&self) -> Result<PathBuf> {
        if !self.field(PREFIX).is_empty() {
            return Err(bad("has a name that is too long"));
        }
        let name = Path::new(self.text(NAME)?);
        let plain = |part: Component| matches!(part, Component::Normal(_));
        match name.strip_prefix(TREE) {
            Ok(below) if below.components().all(plain) => Ok(below.into()),
            _ => Err(bad("has a file in a strange place")),
        }
    }
}

/// Write the folder of the archive to `to`, which must not exist yet.
pub fn unpack(from: &mut impl Read, to: &Path) -> Result<()> {
    let mut header = Header([0; BLOCK]);
    loop {
        from.read_exact(&mut header.0)
            .map_err(|_| bad("ends too early"))?;
        if header.0 == [0; BLOCK] {
            // Two of them are the end.
            return match from.read_exact(&mut header.0) {
                Ok(()) if header.0 == [0; BLOCK] => Ok(()),
                _ => Err(bad("ends too early")),
            };
        }
        if !header.is_whole()? {
            return Err(bad("is damaged or none"));
        }
        // An empty name below a folder is the folder itself.
        let name = header.name()?;
        let path = if name.as_os_str().is_empty() {
            to.into()
        } else {
            to.join(name)
        };
        match header.0[KIND] {
            b'5' => fs::create_dir(&path)?,
            b'2' => {
                symlink(header.text(TARGET)?, &path)?;
                continue;
            }
            b'0' => write(from, header.number(SIZE)?, &path)?,
            _ => return Err(bad("has something else than files")),
        }
        // Nobody but the owner may write, whatever the archive says.
        let rights = header.number(RIGHTS)? as u32 & 0o755;
        fs::set_permissions(&path, Permissions::from_mode(rights))?;
    }
}

/// An error if the folder `at` does not have exactly the files of the archive. This reads all of
/// them.
pub fn compare(from: &mut impl Read, at: &Path) -> Result<()> {
    let mut header = Header([0; BLOCK]);
    let mut names = 0;
    loop {
        from.read_exact(&mut header.0)?;
        if header.0 == [0; BLOCK] {
            break;
        }
        let name = header.name()?;
        let path = at.join(&name);
        let is_same = match header.0[KIND] {
            b'5' => path.is_dir(),
            b'2' => fs::read_link(&path)? == Path::new(header.text(TARGET)?),
            _ => {
                let size = header.number(SIZE)?.min(LARGEST);
                let mut bytes = vec![0; size.next_multiple_of(BLOCK as u64) as usize];
                from.read_exact(&mut bytes)?;
                fs::read(&path)? == bytes[..size as usize]
            }
        };
        if !is_same {
            let text = format!("{} is not as in the archive", path.display());
            return Err(Error::new(ErrorKind::InvalidData, text));
        }
        names += 1;
    }
    match count(at)? {
        there if there == names => Ok(()),
        _ => Err(bad("has other files than the folder")),
    }
}

/// How many files, links and folders there are, with the folder itself.
fn count(folder: &Path) -> Result<usize> {
    fs::read_dir(folder)?.try_fold(1, |sum, file| {
        let file = file?;
        Ok(sum
            + if file.file_type()?.is_dir() {
                count(&file.path())?
            } else {
                1
            })
    })
}

/// One file, and what fills its last block up.
fn write(from: &mut impl Read, size: u64, path: &Path) -> Result<()> {
    if size > LARGEST {
        return Err(bad("has a file that is too large"));
    }
    let rest = size.next_multiple_of(BLOCK as u64) - size;
    let written = copy(&mut from.take(size), &mut File::create_new(path)?)?;
    if written + copy(&mut from.take(rest), &mut sink())? != size + rest {
        return Err(bad("ends too early"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    /// One entry of an archive, as `tar` writes it.
    fn entry(name: &str, kind: u8, rights: u32, target: &str, data: &[u8]) -> Vec<u8> {
        let mut block = vec![0; BLOCK];
        let mut put =
            |at: usize, text: &str| block[at..at + text.len()].copy_from_slice(text.as_bytes());
        put(NAME.0, name);
        put(RIGHTS.0, &format!("{rights:07o}"));
        put(SIZE.0, &format!("{:011o}", data.len()));
        put(TARGET.0, target);
        put(MAGIC.0, "ustar");
        put(SUM.0, "        ");
        block[KIND] = kind;
        let sum: u64 = block.iter().map(|byte| u64::from(*byte)).sum();
        block[SUM.0..SUM.0 + 7].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        block.extend(data);
        block.resize(block.len().next_multiple_of(BLOCK), 0);
        block
    }

    fn whole() -> Vec<u8> {
        let mut archive = entry("tree/", b'5', 0o777, "", b"");
        archive.extend(entry("tree/bin/", b'5', 0o755, "", b""));
        archive.extend(entry("tree/bin/one", b'0', 0o4777, "", &[7; 700]));
        archive.extend(entry("tree/bin/two", b'0', 0o644, "", b""));
        archive.extend(entry("tree/bin/three", b'2', 0o777, "one", b""));
        archive
    }

    fn end(mut archive: Vec<u8>) -> Vec<u8> {
        archive.resize(archive.len() + 2 * BLOCK, 0);
        archive
    }

    /// The folder that comes out of an archive, in a folder that goes away again.
    fn unpacked(archive: &[u8], look: impl Fn(Result<()>, &Path)) {
        let name = format!("lumo-start-archive-{}", std::process::id());
        let around = std::env::temp_dir().join(name);
        fs::create_dir(&around).unwrap();
        let done = unpack(&mut &archive[..], &around.join("to"));
        look(done, &around.join("to"));
        fs::remove_dir_all(&around).unwrap();
    }

    /// All in one, because they share the folder.
    #[test]
    fn a_whole_archive_arrives_and_any_other_is_an_error() {
        unpacked(&end(whole()), |done, to| {
            done.unwrap();
            let rights = |name| fs::symlink_metadata(to.join(name)).unwrap().mode() & 0o7777;
            assert_eq!(
                ["", "bin", "bin/one", "bin/two"].map(rights),
                [0o755, 0o755, 0o755, 0o644]
            );
            assert_eq!(fs::read(to.join("bin/one")).unwrap(), [7; 700]);
            assert_eq!(fs::read(to.join("bin/two")).unwrap(), []);
            assert_eq!(
                fs::read_link(to.join("bin/three")).unwrap(),
                Path::new("one")
            );
        });
        // It can end at every place, also right after a file and after the first empty block.
        let good = end(whole());
        for length in (0..good.len()).step_by(BLOCK / 2) {
            unpacked(&good[..length], |done, _| {
                let error = done.unwrap_err().to_string();
                assert!(error.contains("ends too early"), "{length}: {error}");
            });
        }
        // Every header has a sum. The files have none.
        for at in [0, 150, 700] {
            let mut damaged = good.clone();
            damaged[at] ^= 1;
            unpacked(&damaged, |done, _| assert!(done.is_err(), "{at}"));
        }
        for name in [
            "/tree/x",
            "tree/../x",
            "x",
            "tree2/x",
            "",
            "tree/bin/../../../x",
        ] {
            let mut archive = entry("tree/", b'5', 0o755, "", b"");
            archive.extend(entry(name, b'0', 0o755, "", b"x"));
            unpacked(&end(archive), |done, _| assert!(done.is_err(), "{name}"));
        }
        for kind in [b'1', b'3', b'4', b'6', b'x', b'L', 0] {
            let mut archive = entry("tree/", b'5', 0o755, "", b"");
            archive.extend(entry("tree/x", kind, 0o755, "", b""));
            unpacked(&end(archive), |done, _| assert!(done.is_err(), "{kind}"));
        }
    }
}
