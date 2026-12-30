// SPDX-License-Identifier: GPL-2.0-or-later
//! Mutations of a real tree.sh fixture. A version at the front or middle
//! of a release cannot make a malformed tail safe to activate.
use lumo_start::{
    archive::{Layout, Release},
    releases, versions,
};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::Command;

mod support;

const BLOCK: usize = 512;

struct Kit {
    folder: PathBuf,
    data: Vec<u8>,
}

impl Kit {
    fn new(name: &str, owner: bool) -> Self {
        let folder = std::env::temp_dir().join(format!("lumo-kit-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        let mut make = Command::new("bash");
        make.arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/release.sh"))
            .arg(&folder)
            .arg("base");
        make.env_remove("TEST_PLAYER").env_remove("TEST_ADDITIONS");
        if let Some(mode) = name.strip_prefix("player-") {
            let door = match mode {
                "future" => "/tmp/lumo-base/player-9000.sock",
                "prior" => "/tmp/lumo-base/player-0001.sock",
                "v2" => "/tmp/lumo-base/player-0002.sock",
                "reserved" => "/tmp/lumo-base/player-0000.sock",
                _ => lumo_line::player::DOOR,
            };
            make.env("TEST_PLAYER", mode).env("TEST_DOOR", door);
        }
        if name.starts_with("additions-") {
            make.env("TEST_ADDITIONS", "yes");
        }
        if owner {
            make.arg("stub");
        }
        let result = make.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        Self {
            folder,
            data: result.stdout,
        }
    }

    fn offset(&self, name: &str) -> usize {
        self.data
            .as_chunks::<BLOCK>()
            .0
            .iter()
            .position(|b| b.starts_with(format!("tree/{name}\0").as_bytes()))
            .unwrap()
            * BLOCK
    }

    /// Recalculate the ustar header checksum to test the reader's other checks.
    fn changed(&self, name: &str, at: usize, bytes: &[u8]) -> Vec<u8> {
        let mut bad = self.data.clone();
        let start = self.offset(name);
        let header = &mut bad[start..start + BLOCK];
        header[at..at + bytes.len()].copy_from_slice(bytes);
        header[148..156].fill(b' ');
        let sum: usize = header.iter().map(|&b| b as usize).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        bad
    }
}

impl Drop for Kit {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.folder).unwrap();
    }
}

#[test]
fn validate_the_entire_owner_release_before_reporting_a_version() {
    let kit = Kit::new("whole", true);
    let good = &kit.data;
    let accept = |data: &[u8]| releases::version_in(data).is_ok();
    assert!(accept(good));
    assert!(Release::parse(good, Layout::Reversible).is_err());
    for end in (0..good.len()).step_by(BLOCK / 2) {
        assert!(!accept(&good[..end]), "accepted prefix {end}");
    }
    for at in [
        0,
        157,
        445,
        kit.offset("bin/lumo-base") + BLOCK,
        kit.offset("etc/version") + BLOCK,
        kit.offset("owner/authorized_keys") + BLOCK + 32,
        good.len() - 1,
    ] {
        let mut bad = good.clone();
        bad[at] ^= 1;
        assert!(!accept(&bad), "accepted mutation at {at}");
    }
    assert!(!accept(&[good.as_slice(), &[0; 20 * BLOCK]].concat()));
    for kind in [b'1', b'3', b'4', b'6', b'g', b'x', b'L', 0] {
        assert!(!accept(&kit.changed("owner/authorized_keys", 156, &[kind])));
    }
    for (offset, value) in [
        (0, &b"/root\0"[..]),
        (0, b"tree/../home/key\0"),
        (0, b"tree/bin/lumo-net\0"),
        (0, b"tree/etc/resolv.conf/more\0"),
        (0, b"tree/extra\0"),
        (100, b"0004755"),
        (108, b"0000001"),
        (124, b"77777777777"),
        (136, b"00000000001"),
        (157, b"link"),
        (345, b"prefix"),
    ] {
        assert!(!accept(&kit.changed(
            "owner/authorized_keys",
            offset,
            value
        )));
    }
    assert!(!accept(&kit.changed(
        "bin/lumo-shell",
        157,
        b"lumo-phone\0"
    )));
    assert!(!accept(&kit.changed("bin/", 124, b"00000000001")));
    let mut duplicate = good.clone();
    let start = kit.offset("owner/authorized_keys");
    duplicate.copy_within(start..start + 2 * BLOCK, start + 2 * BLOCK);
    assert!(!accept(&duplicate));
}

#[test]
fn reversible_update_requires_a_new_tree_and_real_parent() {
    let kit = Kit::new("layout", false);
    let release = Release::parse(&kit.data, Layout::Reversible).unwrap();
    assert!(Release::parse(&kit.data, Layout::Owner).is_err());
    let outside = kit.folder.join("outside");
    let link = kit.folder.join("link");
    fs::create_dir(&outside).unwrap();
    fs::create_dir(outside.join("new.part")).unwrap();
    symlink(&outside, &link).unwrap();
    assert!(versions::offer(&link, &mut kit.data.as_slice()).is_err());
    assert!(outside.join("new.part").is_dir());
    assert!(release.unpack(&link.join("draft")).is_err());
    assert!(release.unpack(&outside).is_err());
    let tree = kit.folder.join("draft");
    release.unpack(&tree).unwrap();
    release.compare(&tree).unwrap();
    let base = tree.join("bin/lumo-base");
    fs::set_permissions(&base, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(release.compare(&tree).is_err());
    fs::remove_file(&base).unwrap();
    symlink(kit.folder.join("programs/lumo-base"), &base).unwrap();
    assert!(release.compare(&tree).is_err());
}

#[test]
fn declared_programs_and_licences_survive_updates_and_usb_restore() {
    for (name, layout) in [
        ("additions-owner", Layout::Owner),
        ("additions-public", Layout::Reversible),
    ] {
        let kit = Kit::new(name, layout == Layout::Owner);
        let release = Release::parse(&kit.data, layout).unwrap();
        let copy = kit.folder.join("checked");
        release.unpack(&copy).unwrap();
        release.compare(&copy).unwrap();
        for (file, content, mode) in [
            ("bin/lumo-player-2", "player\n", 0o755),
            ("etc/licenses/Codec2-LICENSE", "licence\n", 0o644),
            ("etc/licenses/lumo-extra-COPYRIGHT", "rights\n", 0o644),
        ] {
            let path = copy.join(file);
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                mode
            );
        }
        let program = "bin/lumo-player-2";
        let inventory = "etc/additions.sha256";
        let accept = |data: &[u8]| Release::parse(data, layout).is_ok();
        for (path, byte, value) in [
            (program, 0, &b"tree/bin/lumo-first\0"[..]),
            (program, 0, b"tree/bin/lumo-update\0"),
            (program, 0, b"tree/bin/lumo-X\0"),
            (program, 100, b"0000644"),
            ("etc/licenses/Codec2-LICENSE", 100, b"0000755"),
            (inventory, 100, b"0000755"),
        ] {
            assert!(!accept(&kit.changed(path, byte, value)));
        }
        let mut bad = kit.data.clone();
        bad[kit.offset(inventory) + BLOCK] ^= 1;
        assert!(!accept(&bad));
    }
}

/// Give every variation a valid inventory and content version.
#[test]
fn player_needs_a_hub_a_notice_and_matching_movie_protocols() {
    for layout in [Layout::Owner, Layout::Reversible] {
        let owner = layout == Layout::Owner;
        for mode in [
            "current",
            "prior",
            "v2",
            "future",
            "reserved",
            "mismatch",
            "ambiguous",
            "nohub",
            "old",
            "missing",
            "nonotice",
            "music",
            "photos",
            "more",
            "short",
            "access",
        ] {
            let kit = Kit::new(&format!("player-{mode}"), owner);
            let ok = matches!(
                mode,
                "current" | "prior" | "v2" | "future" | "more" | "access"
            );
            assert_eq!(Release::parse(&kit.data, layout).is_ok(), ok, "TV {mode}");
            let file = kit.folder.join("program.tar");
            fs::write(&file, &kit.data).unwrap();
            let pc = Command::new("python3")
                .args([
                    "-BI",
                    "-c",
                    r#"
import sys
from pathlib import Path
sys.path.insert(0,sys.argv[1])
import release
try:
    info,_ = release.contents(Path(sys.argv[2]).read_bytes(),reversible=sys.argv[3]=="public")
except ValueError:
    sys.exit(7)
assert info["player"]["protocol"]==int(sys.argv[4])
"#,
                ])
                .arg(env!("CARGO_MANIFEST_DIR"))
                .arg(file)
                .arg(if owner { "owner" } else { "public" })
                .arg(match mode {
                    "future" => "9000",
                    "prior" => "1",
                    "v2" => "2",
                    _ => "3",
                })
                .status()
                .unwrap();
            assert_eq!(pc.code(), Some(if ok { 0 } else { 7 }), "PC {mode}");
        }
    }
}

// The removal archive has no Player. Only the kept release tells the
// updater which account files can exist when removal is confirmed.
#[test]
fn removal_checks_the_old_player_before_preparing_a_trial() {
    let Some(tv) = support::inside("removal_checks_the_old_player_before_preparing_a_trial") else {
        return;
    };
    for (mode, short_ok) in [("player-more", true), ("player-access", false)] {
        let initial = Kit::new(mode, true);
        let current = releases::replace(&tv.system, &initial.data).unwrap();
        let before = tv.folder();
        let path = initial.folder.join("source.tar");
        fs::write(&path, &initial.data).unwrap();
        for (name, ok) in [
            ("legacy-removal", false),
            ("removed", short_ok),
            ("all-removed", true),
        ] {
            let next = Kit::new(&format!("player-{name}"), true);
            let target = next.folder.join("target.tar");
            fs::write(&target, &next.data).unwrap();
            let out = next.folder.join("package");
            let plan = Command::new("python3")
                .args(["-BI", concat!(env!("CARGO_MANIFEST_DIR"), "/release.py")])
                .arg(&target)
                .arg("--installed")
                .arg(&path)
                .arg("--stage-update")
                .arg(&out)
                .output()
                .unwrap();
            assert_eq!(plan.status.success(), ok, "{name}");
            assert_eq!(out.exists(), ok);
            let result = releases::offer(&tv.system, &next.data, &current);
            assert_eq!(result.is_ok(), ok, "{name}, {result:?}");
            if !ok {
                assert_eq!(tv.folder(), before);
                assert!(
                    String::from_utf8_lossy(&plan.stderr)
                        .contains("cannot remove all Player accounts")
                );
            } else {
                assert!(releases::removes_player(&tv.system, &result.unwrap()).unwrap());
            }
        }
    }
}
