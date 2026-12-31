// SPDX-License-Identifier: GPL-2.0-or-later
//! The way from the open file of a drive to an installed desktop, with a throwaway key.
use super::package::MAGIC;
use super::*;
use crate::store::tests::Folder;
use lumo_start::usb::TEXT as FIELD;
use ring::digest::digest;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fs;
use std::io::Error;
use std::process::Command;

const PLENTY: u64 = 1 << 40;

struct Owner(Ed25519KeyPair);

impl Owner {
    fn new(seed: u8) -> Self {
        Self(Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap())
    }

    fn key(&self) -> [u8; clean::KEY] {
        self.0.public_key().as_ref().try_into().unwrap()
    }

    fn sign(&self, magic: &[u8; 16], text: &str, image: &[u8]) -> Vec<u8> {
        let mut field = text.as_bytes().to_vec();
        field.resize(FIELD, 0);
        let signature = self.0.sign(&[&magic[..], &field].concat());
        [&magic[..], signature.as_ref(), &field, image].concat()
    }

    fn package(&self, image: &[u8]) -> Vec<u8> {
        self.sign(MAGIC, &stamp(image).text(), image)
    }
}

fn stamp(image: &[u8]) -> Stamp {
    let hash = digest(&SHA256, image);
    Stamp {
        interface: INTERFACE,
        bytes: image.len() as u64,
        sha256: hash.as_ref().iter().map(|b| format!("{b:02x}")).collect(),
    }
}

fn image(seed: u8, size: usize) -> Vec<u8> {
    (0..size).map(|n| (n / 7) as u8 ^ seed).collect()
}

fn install(store: &Store, file: &[u8], free: u64) -> std::result::Result<Outcome, Trouble> {
    copy(store, file, &Owner::new(1).key(), free, &mut |_| {})
}

fn installed(store: &Store) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    store.image().ok()?.read_to_end(&mut bytes).unwrap();
    Some(bytes)
}

fn files(store: &Store) -> usize {
    fs::read_dir(store.folder()).unwrap().count()
}

#[test]
fn a_signed_image_is_installed_and_tells_how_far_it_is() {
    let folder = Folder::new("signed");
    let store = Store::make(&folder.0).unwrap();
    let image = image(1, 3 * PIECE + 5);
    let (owner, mut told) = (Owner::new(1), Vec::new());
    let file = owner.package(&image);
    // What follows on the drive doesn't belong to it.
    let file = [&file[..], b"rest"].concat();
    let mut tell = |percent| told.push(percent);
    let done = copy(&store, &file[..], &owner.key(), PLENTY, &mut tell).unwrap();
    assert_eq!(done, Outcome::Installed);
    assert_eq!(told, [33, 66, 99, 100]);
    assert_eq!(installed(&store).unwrap(), image);
    assert_eq!(files(&store), 2);
}

#[test]
fn nothing_else_changes_the_present_desktop() {
    let folder = Folder::new("refused");
    let store = Store::make(&folder.0).unwrap();
    let (owner, old, new) = (Owner::new(1), image(1, 900), image(2, 700));
    install(&store, &owner.package(&old), PLENTY).unwrap();
    let good = owner.package(&new);
    let refuses = |file: &[u8], outcome| {
        assert_eq!(install(&store, file, PLENTY).unwrap(), outcome);
        assert_eq!(installed(&store).unwrap(), old);
        assert_eq!(files(&store), 2);
    };
    let head = MAGIC.len() + usb::SIGNATURE + FIELD;
    for at in (0..head).chain([head, good.len() - 1]) {
        let mut damaged = good.clone();
        damaged[at] ^= 1;
        refuses(&damaged, Outcome::NotOwners);
    }
    for length in [0, 15, head - 1, head, good.len() - 1] {
        refuses(&good[..length], Outcome::NotOwners);
    }
    refuses(&Owner::new(2).package(&new), Outcome::NotOwners);
    // The owner has signed these, but not as a desktop.
    let release = lumo_first::package::MAGIC;
    let text = stamp(&new).text();
    refuses(&owner.sign(release, &text, &new), Outcome::NotOwners);
    for text in ["", "nonsense", &format!("{text}\0more")] {
        refuses(&owner.sign(MAGIC, text, &new), Outcome::NotOwners);
    }
    let other = Stamp {
        interface: INTERFACE + 1,
        ..stamp(&new)
    };
    refuses(
        &owner.sign(MAGIC, &other.text(), &new),
        Outcome::OtherVersion,
    );
}

/// Somebody pulls the drive out after this many bytes.
struct Pulled<'a>(&'a [u8]);

impl Read for Pulled<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        match self.0.read(buffer) {
            Ok(0) => Err(Error::from_raw_os_error(libc::EIO)),
            done => done,
        }
    }
}

#[test]
fn a_drive_that_goes_away_leaves_no_rest() {
    let folder = Folder::new("pulled");
    let store = Store::make(&folder.0).unwrap();
    let owner = Owner::new(1);
    let good = owner.package(&image(1, 900));
    for length in [0, 100, 300, good.len() - 1] {
        let drive = Pulled(&good[..length]);
        let done = copy(&store, drive, &owner.key(), PLENTY, &mut |_| {});
        assert_eq!(done.unwrap(), Outcome::DriveFailed, "{length}");
        assert_eq!(files(&store), 0);
    }
}

#[test]
fn there_has_to_be_room_for_lumo_and_for_home() {
    let folder = Folder::new("room");
    let store = Store::make(&folder.0).unwrap();
    let file = Owner::new(1).package(&image(1, 900));
    let enough = 900 + home::RESERVE;
    let first = enough + home::SIZE;
    assert_eq!(install(&store, &file, first - 1).unwrap(), Outcome::NoSpace);
    assert_eq!(files(&store), 0);
    fs::write(folder.0.join(HOME), "").unwrap();
    assert_eq!(
        install(&store, &file, enough - 1).unwrap(),
        Outcome::NoSpace
    );
    assert_eq!(install(&store, &file, enough).unwrap(), Outcome::Installed);
}

#[test]
fn the_same_one_is_installed_again_only_if_it_is_damaged() {
    let folder = Folder::new("again");
    let store = Store::make(&folder.0).unwrap();
    let image = image(1, 900);
    let file = Owner::new(1).package(&image);
    assert_eq!(install(&store, &file, PLENTY).unwrap(), Outcome::Installed);
    assert_eq!(
        install(&store, &file, PLENTY).unwrap(),
        Outcome::SameVersion
    );
    // One byte of it has changed on the TV. Its name and size are still right.
    let path = folder.0.join(stamp(&image).image());
    let mut damaged = image.clone();
    damaged[500] ^= 1;
    fs::write(&path, damaged).unwrap();
    assert_eq!(install(&store, &file, PLENTY).unwrap(), Outcome::Installed);
    assert_eq!(installed(&store).unwrap(), image);
    assert_eq!(files(&store), 2);
}

/// `package.sh` with a throwaway key, as the owner of a TV uses it.
#[test]
fn the_tv_takes_what_the_owners_tool_makes() {
    let folder = Folder::new("tool");
    let parent = folder.0.parent().unwrap().to_owned();
    let (owner, drive) = (parent.join("owner"), parent.join("drive"));
    for path in [&owner, &drive] {
        fs::create_dir(path).unwrap();
    }
    let openssl = |words: &[&str]| {
        let done = Command::new("openssl").args(words).output().unwrap();
        assert!(done.status.success(), "{words:?}");
        done.stdout
    };
    let pem = owner.join("owner.pem");
    let pem = pem.to_str().unwrap();
    openssl(&["genpkey", "-algorithm", "ed25519", "-out", pem]);
    let public = openssl(&["pkey", "-in", pem, "-pubout", "-outform", "DER"]);
    let key: [u8; clean::KEY] = *public.last_chunk().unwrap();

    let mut image = image(1, 3000);
    image[..4].copy_from_slice(b"hsqs");
    let source = parent.join("image");
    let run = || {
        fs::write(&source, &image).unwrap();
        let mut tool = Command::new("bash");
        tool.arg(concat!(env!("CARGO_MANIFEST_DIR"), "/package.sh"));
        tool.args([&source, &drive]).env("OWNER", &owner);
        tool.output().unwrap().status.success()
    };
    fs::write(drive.join(package::FILE), "an earlier one").unwrap();
    assert!(run());
    assert_eq!(fs::read_dir(&drive).unwrap().count(), 1);
    let file = fs::File::open(drive.join(package::FILE)).unwrap();
    let store = Store::make(&folder.0).unwrap();
    let done = copy(&store, file, &key, PLENTY, &mut |_| {}).unwrap();
    assert_eq!(done, Outcome::Installed);
    assert_eq!(installed(&store).unwrap(), image);

    // The TV has the key of somebody else.
    let mut first = b"program".to_vec();
    first.extend([7; clean::KEY]);
    fs::write(owner.join("lumo-first"), first).unwrap();
    assert!(!run());
    assert_eq!(fs::read_dir(&drive).unwrap().count(), 1);
}
