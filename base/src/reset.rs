// SPDX-License-Identifier: GPL-2.0-or-later
//! Makes the TV as new for the next person.
//!
//! Everything goes that people have set or that belongs to them: settings, names, the keys of
//! their radio networks, fixed addresses, paired phones and assistants, the certificate with its
//! key, the library of Lumo Hub, what Cast pages have stored and every installed Web app.
//! An app can bring a server address in its package. Disabled apps and interrupted installs
//! can also hold a sign-in, so the whole Web apps folder goes. The engine stays installed.
//! Of the streaming apps, everything goes that the services keep, and the apps themselves stay.
//! Of the optional desktop, the file with all documents, downloads and sign-ins goes, and the
//! desktop itself stays installed.
//! A link goes without its target. The owner's login, factory data and other programs stay.
//!
//! A reset has two halves. `decide` puts a mark into the folder of the base. Then this
//! program ends, all others end with it, and it starts again. `finish` finds the mark and
//! deletes everything, before anybody reads a setting and before another program runs. So no
//! program can hold the reset up or write something back.
//!
//! The mark is on the card before anything goes, and it only goes after the rest is surely
//! gone. So a power cut before that leaves the TV as it was, and after a later one the next
//! start goes on with the work. If something cannot be deleted, the mark stays. As long as it
//! is there, the TV uses fresh settings in memory. Only the network may start for the owner's
//! login, with an empty folder of its own. No old phone or app can control a reset TV.
use lumo_line::reset::{MARK, directory, pending};
use lumo_line::{desktop, streaming, web};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// Let the next start delete everything. `own` is the folder of the base. After an error the
/// TV stays as it is.
pub fn decide(own: &Path) -> Result<()> {
    fs::create_dir_all(own)?;
    if pending(own)? {
        return Ok(());
    }
    let mark = own.join(MARK);
    let file = File::create_new(&mark)?;
    file.sync_all().and_then(|()| sync(own)).inspect_err(|_| {
        let _ = fs::remove_file(&mark);
        let _ = sync(own);
    })
}

/// Finish a decided reset before reading any saved settings or starting an app.
pub fn finish(own: &Path, others: &[&Path], extras: &Path) -> Result<bool> {
    if !pending(own)? {
        return Ok(false);
    }
    let mark = own.join(MARK);
    let own_files = fs::read_dir(own)?.map(|file| Ok(file?.path()));
    let mut all: Vec<PathBuf> = own_files.collect::<Result<_>>()?;
    all.retain(|path| *path != mark);
    all.extend(others.iter().map(PathBuf::from));
    let installed = directory(extras);
    if matches!(installed, Ok(true)) {
        all.push(extras.join(web::APPS));
        let services = Path::new(streaming::FOLDER).file_name().unwrap_or_default();
        let owned: [(PathBuf, &[&str]); 2] = [
            (extras.join(desktop::PLACE), &desktop::HOME_FILES),
            (extras.join(services), &streaming::HOMES),
        ];
        for (folder, names) in owned {
            match directory(&folder) {
                Ok(true) => all.extend(names.iter().map(|name| folder.join(name))),
                // Nothing is there, or something else that goes itself.
                _ => all.push(folder),
            }
        }
    }
    // Each of them has its turn before an error ends this.
    let done: Vec<_> = all.iter().map(|path| remove(path)).collect();
    done.into_iter().collect::<Result<()>>()?;
    installed?;
    let around: BTreeSet<_> = all.iter().filter_map(|path| path.parent()).collect();
    around.into_iter().try_for_each(sync)?;
    fs::remove_file(&mark)?;
    sync(own)?;
    Ok(true)
}

/// Delete this so that it does not come back if the power goes now. It is no error if there is none.
pub fn forget(path: &Path) -> Result<()> {
    let is_there = path.symlink_metadata().is_ok();
    remove(path)?;
    match path.parent() {
        Some(folder) if is_there => sync(folder),
        _ => Ok(()),
    }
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
    use crate::input::Input;
    use crate::parts;
    use crate::settings::Settings;
    use crate::store::Store;
    use std::os::unix::fs::symlink;

    /// A data partition for one test, which disappears with it.
    struct Card(PathBuf);

    /// What the programs of Lumo have written. The names of the inputs are in the first file, and
    /// the passwords of radio networks in `network.json`.
    const MEMORIES: [&str; 38] = [
        "lumo/base.conf",
        "lumo/base.new",
        "lumo-bluetooth/bonds/identity",
        "lumo-bluetooth/bonds/bond-0",
        "lumo/extras/player/program",
        "lumo-cast/identity",
        "lumo-cast/pages/stored",
        "lumo-hub/library.json",
        "lumo-player/session.json",
        "lumo-player/music.json",
        "lumo-player/photos.json",
        "lumo-hub/library.new",
        "lumo-player/session.new",
        "lumo-net/network.json",
        "lumo-net/address.json",
        "lumo-phone/certificate.json",
        "lumo-phone/phones.json",
        "lumo-phone/phones.new",
        "lumo-extras/web-apps/films/login",
        "lumo-extras/web-apps/films/later/cookies",
        "lumo-extras/web-apps/.off-photos/.login-new",
        "lumo-extras/web-apps/.off-photos/title",
        "lumo-extras/web-apps/films/assets/login",
        "lumo-extras/web-apps/films/digest",
        "lumo-extras/web-apps/films/online",
        "lumo-extras/web-apps/films/receipt",
        "lumo-extras/web-apps/films/title",
        "lumo-extras/web-apps/.installing/preset",
        "lumo-extras/web-apps/.old-photos/unknown",
        "lumo-extras/desktop/home.ext4",
        "lumo-extras/desktop/home.new",
        "lumo-extras/desktop/home.failed",
        "lumo-extras/desktop/health",
        "lumo-extras/streaming/home/Default/Cookies",
        "lumo-extras/streaming/home-cobalt/storage",
        "lumo-extras/streaming/home-netflix/var/sign-in",
        "lumo-extras/streaming/home-playready/keyfile.dat",
        "lumo-extras/streaming/home-lumo/plex/cookies",
    ];
    /// One of each folder.
    const SOME: [&str; 9] = [
        "lumo/base.conf",
        "lumo-bluetooth/bonds/bond-0",
        "lumo-cast/pages/stored",
        "lumo-hub/library.json",
        "lumo-player/session.json",
        "lumo-net/network.json",
        "lumo-phone/phones.json",
        "lumo-extras/web-apps/films/login",
        "lumo-extras/web-apps/.off-photos/.login-new",
    ];
    /// What may be left: the programs, and what belongs to somebody else. Some of the names
    /// look like those of Lumo. In the order of `Card::files`.
    const NEIGHBORS: [&str; 15] = [
        "authorized_keys",
        "lumo-extras/cast.img",
        "lumo-extras/desktop/0123.squashfs",
        "lumo-extras/desktop/installed",
        "lumo-extras/streaming/apps",
        "lumo-extras/web/installed",
        "lumo-manager.hold",
        "lumo-net2/network.json",
        "lumo-network/network.json",
        "lumo-phone.old/phones.json",
        "lumo-system/start",
        "lumo.conf",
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

        fn extras(&self) -> PathBuf {
            self.0.join("lumo-extras")
        }

        fn decide(&self) {
            decide(&self.own()).unwrap();
        }

        fn finish(&self) -> Result<bool> {
            let others: Vec<_> = Self::programs().map(|name| self.0.join(name)).collect();
            let others: Vec<_> = others.iter().map(PathBuf::as_path).collect();
            finish(&self.own(), &others, &self.extras())
        }

        /// The folders of all programs that there are.
        fn programs() -> impl Iterator<Item = &'static Path> {
            let name = |folder: &'static Path| folder.strip_prefix("/data").unwrap();
            parts::settings().into_iter().map(name)
        }

        /// All files, whoever has written them.
        fn files(&self) -> Vec<String> {
            fn look(folder: &Path, found: &mut Vec<PathBuf>) {
                for file in fs::read_dir(folder).unwrap() {
                    let path = file.unwrap().path();
                    match path.symlink_metadata().unwrap().is_dir() {
                        true => look(&path, found),
                        false => found.push(path),
                    }
                }
            }
            let mut found = Vec::new();
            look(&self.0, &mut found);
            let name = |path: PathBuf| path.strip_prefix(&self.0).unwrap().to_str().unwrap().into();
            let mut found: Vec<String> = found.into_iter().map(name).collect();
            found.sort();
            found
        }

        /// Whether only what may stay is left. That has to be as it was in any case.
        fn is_as_new(&self) -> bool {
            let same = |file: &&str| fs::read_to_string(self.0.join(file)).unwrap() == **file;
            assert!(NEIGHBORS.iter().all(same));
            let is_there = |name: &Path| self.0.join(name).symlink_metadata().is_ok();
            self.files() == NEIGHBORS
                && !Self::programs().any(is_there)
                && !self.extras().join(web::APPS).exists()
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
        assert_eq!(card.files(), NEIGHBORS);
        assert!(card.is_as_new());
        let desktop = card.0.join("lumo-extras/desktop");
        assert_eq!(desktop.read_dir().unwrap().count(), 2, "it stays installed");
        // It is over, so the next start keeps what people have set since.
        card.write(MEMORIES[0]);
        assert!(!card.finish().unwrap());
        assert!(card.0.join(MEMORIES[0]).exists());
    }

    #[test]
    fn after_a_reset_lumo_chooses_every_picture_mode_again() {
        let card = Card::new("modes");
        let chooses = || {
            let store = Store::open(&card.own()).unwrap();
            let settings = Settings::read(store.text());
            Input::ALL.map(|input| settings.chooses_mode(input))
        };
        let chosen = "hdmi2.picture_mode = Standard\nhdmi5.picture_mode = Computer\n";
        fs::write(card.0.join(MEMORIES[0]), chosen).unwrap();
        assert_eq!(chooses(), [true, false, true, true, false]);
        card.decide();
        assert!(card.finish().unwrap());
        assert_eq!(chooses(), [true; 5]);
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
            ("lumo-extras/web-apps/.off-photos/login", "authorized_keys"),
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
        for gone in 0..1 << SOME.len() {
            let card = Card::new("cut");
            card.decide();
            for (i, file) in SOME.iter().enumerate() {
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
        fs::remove_file(card.0.join("lumo-extras/desktop/home.ext4")).unwrap();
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
            let error = finish(&card.own(), &[stubborn, &network], &card.extras()).unwrap_err();
            assert!(error.to_string().starts_with("/proc/version: "), "{error}");
            assert!(card.own().join(MARK).exists());
            assert!(!network.exists() && !card.0.join(MEMORIES[0]).exists());
        }
        // The same if nobody can say what is in the apps.
        assert!(finish(&card.own(), &[], stubborn).is_err());
        assert!(card.own().join(MARK).exists());
        assert!(card.finish().unwrap());
        assert!(card.is_as_new());
    }

    #[test]
    fn a_missing_engine_or_a_replaced_folder_does_not_send_reset_elsewhere() {
        let card = Card::new("replaced");
        let extras = card.extras();
        let elsewhere = card.0.join("elsewhere");
        fs::rename(&extras, &elsewhere).unwrap();
        symlink(&elsewhere, &extras).unwrap();
        card.decide();
        assert!(card.finish().is_err());
        assert!(card.own().join(MARK).exists());
        assert!(elsewhere.join("web-apps/films/login").is_file());
        fs::remove_file(&extras).unwrap();
        assert!(card.finish().unwrap());
        assert!(elsewhere.join("web-apps/films/login").is_file());

        fs::create_dir(&extras).unwrap();
        symlink(&elsewhere, extras.join(web::APPS)).unwrap();
        card.decide();
        assert!(card.finish().unwrap());
        assert!(elsewhere.join("web-apps/films/login").is_file());
        assert!(extras.join(web::APPS).symlink_metadata().is_err());

        let home = elsewhere.join("desktop").join(desktop::HOME);
        fs::write(&home, "somebody else's").unwrap();
        symlink(elsewhere.join("desktop"), extras.join(desktop::PLACE)).unwrap();
        card.decide();
        assert!(card.finish().unwrap());
        assert!(home.is_file());
        assert!(extras.join(desktop::PLACE).symlink_metadata().is_err());
    }

    #[test]
    fn a_link_cannot_decide_a_reset_or_discard_a_marker() {
        let card = Card::new("mark");
        let mark = card.own().join(MARK);
        symlink(card.0.join("authorized_keys"), &mark).unwrap();
        assert!(decide(&card.own()).is_err());
        assert!(card.finish().is_err());
        assert!(mark.is_symlink());
        assert_eq!(
            fs::read_to_string(card.0.join("authorized_keys")).unwrap(),
            "authorized_keys"
        );
        assert!(card.0.join(MEMORIES[0]).is_file());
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
