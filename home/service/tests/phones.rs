// SPDX-License-Identifier: GPL-2.0-or-later
//! Which phones may control the TV: the original's list and Lumo's own one.
mod lab;
mod original;

use lab::{Scratch, contents};
use lumo_service::file::Folder;
use lumo_service::phones::{MOST, Phones, Trouble};
use lumo_service::pickle::{Unreadable, phones as read};
use original::{Pickle, list};
use std::fs::{self, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{PermissionsExt, symlink};

const BEFORE: [(&str, &str, Option<&str>); 3] = [
    ("one", "Kitchen", Some("Zfirst0001")),
    ("two", "Küche", Some("Zsecond002")),
    ("three", "Not finished", None),
];

fn known(phones: &Phones) -> Vec<&str> {
    phones.list().map(|phone| phone.id.as_str()).collect()
}

/// The same TV after a restart of its manager.
fn start(scratch: &Scratch) -> (Phones, Option<Trouble>) {
    Phones::read(scratch.folder(), &scratch.path("pairedDevices"))
}

fn before(scratch: &Scratch) -> Phones {
    fs::write(scratch.path("pairedDevices"), list(&BEFORE)).unwrap();
    let (phones, trouble) = start(scratch);
    assert_eq!(trouble, None);
    phones
}

#[test]
fn phones_from_before_lumo_stay_paired() {
    let scratch = Scratch::new();
    let phones = before(&scratch);
    assert_eq!(known(&phones), ["one", "two"]);
    let two = phones.find("Zsecond002").unwrap();
    assert_eq!((two.id.as_str(), two.name.as_str()), ("two", "Küche"));
    for wrong in ["", "Zsecond00", "zsecond002", "None", "4711"] {
        assert!(phones.find(wrong).is_none(), "{wrong}");
    }
    for few in 0..=1 {
        let text = list(&BEFORE[..few]);
        assert_eq!(read(&text).unwrap().len(), few);
    }
}

#[test]
fn a_new_phone_is_known_after_a_restart_but_its_key_is_not_saved() {
    let scratch = Scratch::new();
    let (mut phones, trouble) = start(&scratch);
    assert_eq!((phones.list().count(), trouble), (0, None));
    let key = phones.add("new", "Phone \"7\"").unwrap();
    assert!(key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let (phones, trouble) = start(&scratch);
    assert_eq!(trouble, None);
    let phone = phones.find(&key).unwrap();
    assert_eq!(
        (phone.id.as_str(), phone.name.as_str()),
        ("new", "Phone \"7\"")
    );
    assert!(!contents(&scratch.path("lumo")).contains(&key));
    let mode = fs::metadata(scratch.path("lumo/phones.json"))
        .unwrap()
        .permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
}

#[test]
fn pairing_again_ends_the_old_key_and_leaves_the_originals_file_alone() {
    let scratch = Scratch::new();
    let mut phones = before(&scratch);
    let first = phones.add("one", "Kitchen").unwrap();
    let second = phones.add("one", "Kitchen again").unwrap();
    assert!(phones.remove("two").unwrap());
    assert!(!phones.remove("two").unwrap());
    for phones in [phones, start(&scratch).0] {
        assert_eq!(known(&phones), ["one"]);
        assert_eq!(phones.find(&second).unwrap().name, "Kitchen again");
        for old in [&first, "Zfirst0001", "Zsecond002"] {
            assert!(phones.find(old).is_none());
        }
    }
    let original = fs::read(scratch.path("pairedDevices")).unwrap();
    assert_eq!(original, list(&BEFORE));
}

#[test]
fn a_damaged_list_pairs_nobody_until_someone_pairs_again() {
    let scratch = Scratch::new();
    before(&scratch).remove("one").unwrap();
    let file = scratch.path("lumo/phones.json");
    let good = fs::read_to_string(&file).unwrap();
    for damaged in [
        "",
        "{}",
        &good[..good.len() - 1],
        &good.replace("removed", "Removed"),
    ] {
        fs::write(&file, damaged).unwrap();
        let (phones, trouble) = start(&scratch);
        assert_eq!(
            (phones.list().count(), trouble),
            (0, Some(Trouble::Damaged))
        );
    }
    let key = start(&scratch).0.add("two", "Again").unwrap();
    let (phones, trouble) = start(&scratch);
    assert_eq!((known(&phones), trouble), (vec!["two"], None));
    assert!(phones.find(&key).is_some());
}

#[test]
fn an_unreadable_original_costs_only_its_own_phones() {
    let scratch = Scratch::new();
    let key = before(&scratch).add("new", "New").unwrap();
    fs::write(scratch.path("pairedDevices"), "no list").unwrap();
    let (phones, trouble) = start(&scratch);
    assert_eq!(
        (known(&phones), trouble),
        (vec!["new"], Some(Trouble::Unreadable))
    );
    assert!(phones.find(&key).is_some());
}

/// A phone that Lumo has removed must not come back when both files change again.
#[test]
fn a_removed_phone_stays_away_while_the_original_still_lists_it() {
    let scratch = Scratch::new();
    before(&scratch).remove("one").unwrap();
    fs::write(scratch.path("pairedDevices"), "no list").unwrap();
    let key = start(&scratch).0.add("new", "New").unwrap();
    fs::write(scratch.path("pairedDevices"), list(&BEFORE)).unwrap();
    let phones = start(&scratch).0;
    assert_eq!(known(&phones), ["two", "new"]);
    assert!(phones.find("Zfirst0001").is_none() && phones.find(&key).is_some());
}

#[test]
fn there_is_room_for_thirty_phones() {
    let scratch = Scratch::new();
    let mut phones = before(&scratch);
    for number in 2..MOST {
        assert!(phones.room("another"));
        phones.add(&format!("phone {number}"), "Phone").unwrap();
    }
    assert_eq!(phones.list().count(), MOST);
    assert!(!phones.room("another"));
    assert!(phones.room("one") && phones.room("phone 9"));
}

#[test]
fn a_list_that_cannot_be_saved_does_not_change() {
    let scratch = Scratch::new();
    let mut phones = before(&scratch);
    let folder = scratch.path("lumo");
    fs::set_permissions(&folder, Permissions::from_mode(0o500)).unwrap();
    assert!(phones.add("new", "New").is_err());
    assert!(phones.add("one", "Again").is_err());
    assert!(phones.remove("two").is_err());
    assert_eq!(known(&phones), ["one", "two"]);
    assert!(phones.find("Zfirst0001").is_some());
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
    assert!(phones.add("new", "New").is_ok());
}

#[test]
fn only_a_private_folder_is_used_and_later_changes_do_not_matter() {
    let scratch = Scratch::new();
    let path = scratch.path("lumo");
    let mut phones = before(&scratch);
    // Another program moves the folder away and leaves its own in that place.
    fs::rename(&path, scratch.path("moved")).unwrap();
    fs::create_dir(&path).unwrap();
    phones.add("new", "New").unwrap();
    assert!(scratch.path("moved/phones.json").exists());
    assert!(!scratch.path("lumo/phones.json").exists());
    fs::set_permissions(&path, Permissions::from_mode(0o770)).unwrap();
    let refused = |path| Folder::open(path).err().map(|error| error.kind());
    assert_eq!(refused(&path), Some(ErrorKind::PermissionDenied));
    fs::write(scratch.path("file"), "").unwrap();
    assert_eq!(
        refused(&scratch.path("file")),
        Some(ErrorKind::PermissionDenied)
    );
    // Nor is a file written through a link that waits in its place.
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
    let folder = Folder::open(&path).unwrap();
    symlink(scratch.path("file"), path.join("phones.json")).unwrap();
    symlink(scratch.path("file"), path.join("phones.part")).unwrap();
    folder.write("phones.json", b"new").unwrap();
    assert_eq!(fs::read(scratch.path("file")).unwrap(), b"");
    assert_eq!(folder.read("phones.json").unwrap().unwrap(), b"new");
}

#[test]
fn a_file_with_anything_else_is_refused_as_a_whole() {
    let good = list(&BEFORE);
    assert_eq!(read(&good).unwrap().len(), 2);
    for end in 0..good.len() {
        assert_eq!(read(&good[..end]), Err(Unreadable), "cut after {end} bytes");
    }
    let mut more = good.clone();
    more.push(b'.');
    assert_eq!(read(&more), Err(Unreadable));
    // A general reader would run these.
    let call: &[u8] = b"cos\nsystem\n(U\x02idtR";
    let make: &[u8] = b"(U\x02ios\nsystem\n";
    let new: &[u8] = b"cos\nsystem\n)\x81";
    for code in [call, make, new] {
        let mut pickle = Pickle::new();
        pickle.add(b"}").text("id").add(code).add(b"s.");
        assert_eq!(read(&pickle.data), Err(Unreadable));
    }
    let wrong: [&[u8]; 8] = [
        b"N.",
        b"].",
        b"}.}.",
        b"}U\x01aU\x01b.",
        b"}K\x01U\x01bs.",
        b"h\x00.",
        b"(u.",
        b"}(U\x01au.",
    ];
    for code in wrong {
        assert_eq!(
            read(Pickle::new().add(code).data.as_slice()),
            Err(Unreadable)
        );
    }
    let deep = vec![b'('; 5000];
    assert_eq!(
        read(Pickle::new().add(&deep).data.as_slice()),
        Err(Unreadable)
    );
    assert_eq!(read(&vec![0x80; 1 << 20]), Err(Unreadable));
    // A damaged file never ends the program, whatever its bytes are.
    for at in 0..good.len() {
        for byte in [0, b'(', b'}', b's', b'u', b'b', b'.', 0xff] {
            let mut bad = good.clone();
            bad[at] = byte;
            let _ = read(&bad);
        }
    }
}
