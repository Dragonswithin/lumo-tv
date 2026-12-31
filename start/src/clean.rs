// SPDX-License-Identifier: GPL-2.0-or-later
//! Deletes everything on the TV that is not part of Lumo, once Lumo starts without the original.
//!
//! It goes by a short list of what stays, so nothing can be forgotten: whatever is not on it goes.
//! `list` names it all first and changes nothing. The locked part of the TV has partitions of
//! its own, which this never opens. On the data partition the calibration of this one TV stays.
//! The files that two extras need from the original stay too, see `stock`.
//!
//! There is no way back from here on the TV itself, only a release on a USB drive (`lumo-first`).
//! The caller has made sure that the first program and a whole release are in their places.
use crate::{install, releases, stock};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The program that `init` runs before everything else, see `lumo-first`.
pub const FIRST: &str = "bin/partition_mount.sh";
/// At the end of that program, before the owner's key.
pub const MARK: &[u8; 16] = b"Lumo owner key\n\0";
pub const KEY: usize = 32;

/// On the system partition. The release that runs stays, too.
const SYSTEM: [&str; 3] = [FIRST, "lumo/access", "lumo/current"];
/// The base's data and this panel's calibration. Optional programs are
/// checked against the running release below.
const DATA: [&str; 7] = [
    "lumo",
    "lumo-cast",
    "lumo-extras",
    "lumo-net",
    "lumo-phone",
    "Factory",
    "FactoryProtect",
];
/// Belongs to the file system itself.
const LOST: &str = "lost+found";

/// A partition with what stays on it.
pub struct Part {
    pub place: PathBuf,
    pub stays: Vec<PathBuf>,
}

/// The system partition with this release. An error if the TV could not start without the rest.
pub fn system(place: &Path, release: &Path) -> Result<Part> {
    let first = fs::read(place.join(FIRST))?;
    if !is_first(&first) || !releases::is_kept(place, release) {
        let text = "Lumo does not start by itself yet";
        return Err(Error::new(ErrorKind::Unsupported, text));
    }
    let release = release.strip_prefix(place).map_err(Error::other)?;
    let mut stays: Vec<_> = SYSTEM.map(PathBuf::from).into();
    stays.push(release.into());
    stays.extend(stock::SYSTEM.iter().map(PathBuf::from));
    Ok(Part {
        place: place.into(),
        stays,
    })
}

/// Whether these are the bytes of `lumo-first` with the key of an owner.
pub fn is_first(program: &[u8]) -> bool {
    let end = program.len().checked_sub(MARK.len() + KEY);
    program.starts_with(b"\x7fELF") && end.is_some_and(|end| program[end..].starts_with(MARK))
}

pub fn data(place: &Path, running: &Path) -> Result<Part> {
    let mut part = Part {
        place: place.into(),
        stays: DATA.map(PathBuf::from).into(),
    };
    part.stays.extend(stock::DATA.iter().map(PathBuf::from));
    // Keep the library even with the System switch off. A read error
    // must stop the inventory before it can mistake an app for leftovers.
    for app in ["lumo-hub", "lumo-player"] {
        if running.join("bin").join(app).try_exists()? {
            part.stays.push(app.into());
        }
    }
    Ok(part)
}

/// A partition that Lumo does not use at all.
pub fn empty(place: &Path) -> Part {
    Part {
        place: place.into(),
        stays: Vec::new(),
    }
}

impl Part {
    /// What is there and stays, by the names on the lists.
    pub fn kept(&self) -> Vec<&Path> {
        let there = |path: &&PathBuf| fs::symlink_metadata(self.place.join(path)).is_ok();
        self.stays
            .iter()
            .filter(there)
            .map(PathBuf::as_path)
            .collect()
    }

    /// All that goes: whole folders where nothing in them stays.
    pub fn list(&self) -> Result<Vec<PathBuf>> {
        let mut goes = Vec::new();
        self.look(Path::new(""), &mut goes)?;
        goes.sort();
        Ok(goes)
    }

    fn look(&self, below: &Path, goes: &mut Vec<PathBuf>) -> Result<()> {
        for file in fs::read_dir(self.place.join(below))? {
            let path = below.join(file?.file_name());
            if path == Path::new(LOST) || self.stays.contains(&path) {
                continue;
            }
            // `starts_with` compares whole names, and a link is never followed.
            if self.stays.iter().any(|stays| stays.starts_with(&path)) {
                self.look(&path, goes)?;
            } else {
                goes.push(path);
            }
        }
        Ok(())
    }

    /// Delete it. This goes on after an error, and says the first one at the end.
    pub fn clean(&self) -> Result<()> {
        let mut done = Ok(());
        for path in self.list()? {
            let path = self.place.join(path);
            let is_folder = fs::symlink_metadata(&path).is_ok_and(|about| about.is_dir());
            let gone = match is_folder {
                true => fs::remove_dir_all(&path),
                false => fs::remove_file(&path),
            };
            let named =
                |error: Error| Error::new(error.kind(), format!("{}: {error}", path.display()));
            done = done.and(gone.map_err(named));
        }
        done
    }
}

/// Put `program` into the place of the first program. The one that is there stays under its own
/// name beside Lumo's releases until `clean`.
pub fn put_first(system: &Path, program: &[u8]) -> Result<()> {
    if !is_first(program) {
        let text = "this is no first program with the key of an owner";
        return Err(Error::new(ErrorKind::InvalidData, text));
    }
    if !releases::is_there(system) {
        return Err(Error::new(ErrorKind::NotFound, "there is no release yet"));
    }
    let place = system.join(FIRST);
    let before = fs::read(&place)?;
    install::writable(system, || {
        if !is_first(&before) {
            let kept = system.join(releases::FOLDER).join(FORMER);
            install::replace(&kept, &before, 0o755, None)?;
        }
        install::replace(&place, program, 0o755, None)
    })
}

/// The original's first program, in Lumo's folder.
const FORMER: &str = "first-before";

/// Put the original's first program back. Only before `clean`.
pub fn take_first_back(system: &Path) -> Result<()> {
    let kept = system.join(releases::FOLDER).join(FORMER);
    let before = fs::read(&kept)?;
    install::writable(system, || {
        install::replace(&system.join(FIRST), &before, 0o755, None)?;
        fs::remove_file(&kept)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_hub_release_keeps_its_private_library() {
        let root = std::env::temp_dir().join(format!("lumo-data-{}", std::process::id()));
        let place = root.join("data");
        let running = root.join("release");
        fs::create_dir(&root).unwrap();
        for dir in ["lumo-hub", "lumo-hub-other", "lumo-phone", "Factory"] {
            fs::create_dir_all(place.join(dir)).unwrap();
        }
        fs::create_dir_all(running.join("bin")).unwrap();
        let extra = PathBuf::from("lumo-hub-other");
        let leftovers = || data(&place, &running).unwrap().list().unwrap();
        assert_eq!(leftovers(), [PathBuf::from("lumo-hub"), extra.clone()]);
        fs::write(running.join("bin/lumo-hub"), b"present").unwrap();
        fs::write(place.join("lumo-hub/library"), b"app").unwrap();
        fs::create_dir(place.join("lumo-player")).unwrap();
        fs::write(place.join("lumo-player/session.json"), b"private").unwrap();
        assert_eq!(leftovers(), [extra.clone(), PathBuf::from("lumo-player")]);
        fs::write(running.join("bin/lumo-player"), b"present").unwrap();
        assert_eq!(leftovers(), [extra]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_whole_stock_tree_keeps_exactly_the_parts_of_the_extras() {
        let root = std::env::temp_dir().join(format!("lumo-stock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (system_place, data_place) = (root.join("system"), root.join("data"));
        let make = |place: &Path, names: &[&str]| {
            for name in names {
                let file = place.join(name);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, b"x").unwrap();
            }
        };
        make(
            &system_place,
            stock::SYSTEM
                .iter()
                .filter(|name| **name != "chrome")
                .copied()
                .collect::<Vec<_>>()
                .as_slice(),
        );
        make(
            &system_place,
            &["chrome/cast_shell", "chrome/lib/libffmpeg.so"],
        );
        make(
            &system_place,
            &[
                "lib/libcurl.so",
                "misc/xtask/xtask_uli.aload",
                "oem_cast_shlib/libcast_media_1.0.so",
                "bin/tee",
                "lumo/r-1/bin/lumo-base",
            ],
        );
        make(&data_place, stock::DATA);
        make(
            &data_place,
            &["Demo/apps/viziondk.sx7.img", "chromium/cache", "netflix/a"],
        );
        let first = [b"\x7fELF", &MARK[..], &[7; KEY]].concat();
        make(&system_place, &[FIRST]);
        fs::write(system_place.join(FIRST), first).unwrap();
        symlink("r-1", system_place.join("lumo/current")).unwrap();
        let system = system(&system_place, &system_place.join("lumo/r-1")).unwrap();
        let goes = [
            "bin/tee",
            "lib/libcurl.so",
            "misc/xtask/xtask_uli.aload",
            "oem_cast_shlib/libcast_media_1.0.so",
        ];
        assert_eq!(system.list().unwrap(), goes.map(PathBuf::from));
        let data = data(&data_place, &system_place.join("lumo/r-1")).unwrap();
        let goes = ["Demo/apps/viziondk.sx7.img", "chromium", "netflix"];
        assert_eq!(data.list().unwrap(), goes.map(PathBuf::from));
        assert_eq!(
            data.kept(),
            stock::DATA.iter().map(Path::new).collect::<Vec<_>>()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_what_is_on_the_list_stays() {
        let place = std::env::temp_dir().join(format!("lumo-clean-{}", std::process::id()));
        let _ = fs::remove_dir_all(&place);
        for folder in [
            "bin",
            "lumo/access",
            "lumo/r-1/bin",
            "lumo/r-10",
            "etc/ssl",
            LOST,
        ] {
            fs::create_dir_all(place.join(folder)).unwrap();
        }
        let first = [b"\x7fELF", &MARK[..], &[7; KEY]].concat();
        for (file, bytes) in [
            (FIRST, &first[..]),
            ("bin/partition_mount.sh.old", b"x"),
            ("bin/sh", b"x"),
            ("etc/ssl/a", b"x"),
            ("lumo/access/host_key", b"x"),
            ("lumo/first-before", b"x"),
            ("lumo/r-1/bin/lumo-base", b"x"),
            ("outside", b"x"),
        ] {
            fs::write(place.join(file), bytes).unwrap();
        }
        symlink("r-1", place.join("lumo/current")).unwrap();
        symlink("lumo", place.join("link")).unwrap();
        assert!(system(&place, &place.join("lumo/r-10")).is_err());
        let part = system(&place, &place.join("lumo/r-1")).unwrap();
        let goes: Vec<_> = part.list().unwrap();
        let names = [
            "bin/partition_mount.sh.old",
            "bin/sh",
            "etc",
            "link",
            "lumo/first-before",
        ];
        let names: Vec<_> = names.into_iter().chain(["lumo/r-10", "outside"]).collect();
        assert_eq!(goes, names.iter().map(PathBuf::from).collect::<Vec<_>>());
        part.clean().unwrap();
        assert!(part.list().unwrap().is_empty());
        for stays in [
            FIRST,
            "lumo/access/host_key",
            "lumo/r-1/bin/lumo-base",
            "lumo/current",
        ] {
            assert!(place.join(stays).exists(), "{stays}");
        }
        fs::write(place.join(FIRST), "#!/bin/sh").unwrap();
        assert!(system(&place, &place.join("lumo/r-1")).is_err());
        fs::remove_dir_all(&place).unwrap();
    }
}
