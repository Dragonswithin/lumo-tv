// SPDX-License-Identifier: GPL-2.0-or-later
//! Makes the TV as new for the next person.
//!
//! Everything goes that people have set or that belongs to them: settings, names, the keys of
//! their radio networks, fixed addresses, paired phones and assistants, and the certificate
//! with its key. Each program of Lumo keeps all of this in one folder, and nothing else is
//! touched. A link in such a folder goes without what it points to. The owner's login, the
//! values of the factory and the files of other programs are elsewhere, so they stay.
//!
//! A reset has two halves. `decide` puts a mark into the folder of the base. Then this
//! program ends, all others end with it, and it starts again. `finish` finds the mark and
//! deletes everything, before anybody reads a setting and before another program runs. So no
//! program can hold the reset up or write something back.
//!
//! The mark is on the card before anything goes, and it only goes after the rest is surely
//! gone. So a power cut before that leaves the TV as it was, and after a later one the next
//! start goes on with the work. If something cannot be deleted, the mark stays. As long as it
//! is there, the TV has its usual settings and the other programs do not run, so the settings
//! are never new while an old phone still controls the TV.
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The mark is an empty file in the folder of the base.
const MARK: &str = "reset";

/// Let the next start delete everything. `own` is the folder of the base. After an error the
/// TV stays as it is.
pub fn decide(own: &Path) -> Result<()> {
    let mark = own.join(MARK);
    let write = || {
        fs::create_dir_all(own)?;
        File::create(&mark)?.sync_all()?;
        sync(own)
    };
    write().inspect_err(|_| {
        // Nobody expects a reset any more, so a later start must not find it.
        let _ = fs::remove_file(&mark);
    })
}

/// Delete what is in `own` and all of `others`, if that is decided. The answer says whether it
/// was.
pub fn finish(own: &Path, others: &[&Path]) -> Result<bool> {
    let mark = own.join(MARK);
    if !mark.exists() {
        return Ok(false);
    }
    let own_files = fs::read_dir(own)?.map(|file| Ok(file?.path()));
    let mut all: Vec<PathBuf> = own_files.collect::<Result<_>>()?;
    all.retain(|path| *path != mark);
    all.extend(others.iter().map(PathBuf::from));
    // Each of them has its turn before an error ends this.
    let done: Vec<_> = all.iter().map(|path| remove(path)).collect();
    done.into_iter().collect::<Result<()>>()?;
    let around: BTreeSet<_> = all.iter().filter_map(|path| path.parent()).collect();
    around.into_iter().try_for_each(sync)?;
    fs::remove_file(&mark)?;
    sync(own)?;
    Ok(true)
}

/// Delete a file, a link or a whole folder. It is no error if there is none.
fn remove(path: &Path) -> Result<()> {
    let done = match path.symlink_metadata() {
        // Another user can own the folder. This follows no link, even if somebody puts one
        // there at the same time.
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    done.map_err(|error| Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// Bring what has changed in this folder onto the card.
fn sync(folder: &Path) -> Result<()> {
    File::open(folder)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A data partition for one test, which disappears with it.
    struct Card(PathBuf);

    /// What the programs of Lumo have written.
    const MEMORIES: [&str; 8] = [
        "lumo/base.conf",
        "lumo/base.new",
        "lumo/extras/player/program",
        "lumo-net/network.json",
        "lumo-net/address.json",
        "lumo-phone/certificate.json",
        "lumo-phone/phones.json",
        "lumo-phone/phones.new",
    ];
    /// What belongs to somebody else. Some of the names look like those of Lumo.
    const NEIGHBORS: [&str; 9] = [
        "authorized_keys",
        "lumo.conf",
        "lumo-manager.hold",
        "lumo-net2/network.json",
        "lumo-network/network.json",
        "lumo-phone.old/phones.json",
        "lumonet/network.json",
        "misc/wifi/network.conf",
        "reset",
    ];

    impl Card {
        /// A card after some months in a home.
        fn new(name: &str) -> Self {
            let name = format!("lumo-reset-{name}-{}", std::process::id());
            let card = Self(std::env::temp_dir().join(name));
            for file in MEMORIES.iter().chain(&NEIGHBORS) {
                card.write(file);
            }
            card
        }

        fn write(&self, file: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }

        fn own(&self) -> PathBuf {
            self.0.join("lumo")
        }

        fn decide(&self) {
            decide(&self.own()).unwrap();
        }

        fn finish(&self) -> Result<bool> {
            let others = ["lumo-net", "lumo-phone"].map(|name| self.0.join(name));
            finish(&self.own(), &[&others[0], &others[1]])
        }

        /// Nothing of Lumo is left, and everything else is as it was.
        fn is_as_new(&self) -> bool {
            let is_there = |name: &&str| self.0.join(name).symlink_metadata().is_ok();
            let same = |file: &&str| fs::read_to_string(self.0.join(file)).unwrap() == **file;
            assert!(NEIGHBORS.iter().all(same));
            let own = fs::read_dir(self.own()).map_or(0, Iterator::count);
            own == 0 && !["lumo-net", "lumo-phone"].iter().any(is_there)
        }
    }

    impl Drop for Card {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn everything_of_lumo_goes_and_nothing_else() {
        let card = Card::new("all");
        assert!(!card.finish().unwrap());
        assert!(MEMORIES.iter().all(|file| card.0.join(file).exists()));
        card.decide();
        assert!(!card.is_as_new());
        assert!(card.finish().unwrap());
        assert!(card.is_as_new());
        // It is over, so the next start keeps what people have set since.
        card.write(MEMORIES[0]);
        assert!(!card.finish().unwrap());
        assert!(card.0.join(MEMORIES[0]).exists());
    }

    #[test]
    fn a_link_goes_without_what_it_points_to() {
        let card = Card::new("links");
        for (link, target) in [
            ("lumo/link", "authorized_keys"),
            ("lumo-net/link", "misc"),
            ("lumo-phone/link", "misc/wifi/network.conf"),
            ("lumo-phone/up", ""),
            ("lumo-phone/nowhere", "nothing"),
        ] {
            symlink(card.0.join(target), card.0.join(link)).unwrap();
        }
        card.decide();
        assert!(card.finish().unwrap());
        assert!(card.is_as_new());
        // The whole folder can be a link, too.
        symlink(card.0.join("misc"), card.0.join("lumo-net")).unwrap();
        card.decide();
        assert!(card.finish().unwrap());
        assert!(card.is_as_new());
    }

    #[test]
    fn a_power_cut_in_between_changes_nothing_about_the_end() {
        // Each number stands for the files that are already gone when the power fails.
        for gone in 0..1 << MEMORIES.len() {
            let card = Card::new("cut");
            card.decide();
            for (i, file) in MEMORIES.iter().enumerate() {
                if gone & 1 << i != 0 {
                    fs::remove_file(card.0.join(file)).unwrap();
                }
            }
            assert!(card.finish().unwrap());
            assert!(card.is_as_new(), "{gone:b}");
        }
        let card = Card::new("cut");
        card.decide();
        for name in ["lumo-phone", "lumo-net"] {
            fs::remove_dir_all(card.0.join(name)).unwrap();
        }
        assert!(card.finish().unwrap());
        assert!(card.is_as_new());
    }

    #[test]
    fn the_mark_stays_as_long_as_something_is_left() {
        let card = Card::new("left");
        card.decide();
        // Not even root can delete this one.
        let stubborn = Path::new("/proc/version");
        let network = card.0.join("lumo-net");
        for _ in 0..2 {
            let error = finish(&card.own(), &[stubborn, &network]).unwrap_err();
            assert!(error.to_string().starts_with("/proc/version: "), "{error}");
            assert!(card.own().join(MARK).exists());
            assert!(!network.exists() && !card.0.join(MEMORIES[0]).exists());
        }
        assert!(card.finish().unwrap());
        assert!(card.is_as_new());
    }

    #[test]
    fn a_tv_that_remembers_nothing_can_be_reset() {
        let card = Card::new("empty");
        for name in ["lumo", "lumo-net", "lumo-phone"] {
            fs::remove_dir_all(card.0.join(name)).unwrap();
        }
        card.decide();
        assert!(card.finish().unwrap());
        assert!(card.is_as_new());
        assert!(decide(Path::new("/proc/none")).is_err());
    }
}
