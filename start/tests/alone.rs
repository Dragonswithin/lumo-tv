// SPDX-License-Identifier: GPL-2.0-or-later
//! The releases of a TV that has nothing but Lumo, with real mounts on this computer.
//!
//! The test starts itself again in a small world of `unshare`, where it is root and has mounts of
//! its own. The system partition is there a file system that is read-only, as on the TV.
use lumo_start::{clean, cover, releases};
use std::fs;
use std::io::Result;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const WORLD: &str = "LUMO_TEST_WORLD";
const STEPS: &str = r#"umask 022; mkdir -p "$LUMO_TEST_WORLD/system"
mount -t tmpfs system "$LUMO_TEST_WORLD/system"; mkdir "$LUMO_TEST_WORLD/system/bin"
echo first > "$LUMO_TEST_WORLD/system/bin/partition_mount.sh"
mount --options-source disable -o remount,ro "$LUMO_TEST_WORLD/system"; exec "$@""#;

struct Tv {
    around: PathBuf,
    system: PathBuf,
}

impl Tv {
    /// An archive with one program that says which release it is.
    fn archive(&self, name: &str, text: &str) -> Vec<u8> {
        let tree = self.around.join("make/tree");
        let _ = fs::remove_dir_all(&tree);
        for folder in ["bin", "etc", "original"] {
            fs::create_dir_all(tree.join(folder)).unwrap();
        }
        let program = tree.join("bin/run_plfapp.sh");
        fs::write(&program, text).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(tree.join("etc/version"), format!("{name}\n")).unwrap();
        let mut tar = Command::new("tar");
        tar.args(["-c", "--format=ustar", "-C"]);
        tar.arg(self.around.join("make")).arg("tree");
        tar.output().unwrap().stdout
    }

    /// A start of the TV up to the moment when `init` goes on: what runs then.
    fn start(&self) -> Result<String> {
        while cover::is_laid(&self.system) {
            Command::new("umount")
                .arg("-l")
                .arg(&self.system)
                .status()?;
        }
        cover::lay(&releases::begin(&self.system)?, &self.system)?;
        assert!(releases::is_alone(&self.system));
        fs::read_to_string(self.system.join("bin/run_plfapp.sh"))
    }

    /// Do something that sees the system partition, as a login does.
    fn below<T>(&self, act: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
        Command::new("umount")
            .arg("-l")
            .arg(&self.system)
            .status()?;
        act(&self.system)
    }

    fn folder(&self) -> String {
        let names = fs::read_dir(self.system.join("lumo")).unwrap();
        let mut names: Vec<_> = names.map(|name| name.unwrap().file_name()).collect();
        names.sort();
        names
            .iter()
            .map(|name| format!("{} ", name.display()))
            .collect()
    }
}

#[test]
fn a_tv_with_nothing_but_lumo_has_one_release() {
    let Some(around) = std::env::var_os(WORLD) else {
        let around =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("alone-{}", std::process::id()));
        fs::create_dir_all(&around).unwrap();
        let mut world = Command::new("unshare");
        world.args([
            "--user",
            "--map-root-user",
            "--mount",
            "sh",
            "-euc",
            STEPS,
            "world",
        ]);
        world
            .arg(std::env::current_exe().unwrap())
            .arg("--nocapture");
        let done = world.env(WORLD, &around).output().unwrap();
        fs::remove_dir_all(&around).unwrap();
        let text = [done.stdout, done.stderr].concat();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&text));
        return;
    };
    let around = PathBuf::from(around);
    let system = around.join("system");
    let tv = Tv { around, system };
    let system = &tv.system;
    let first = [b"\x7fELF", &clean::MARK[..], &[7; clean::KEY]].concat();

    // Nothing starts before there is a release.
    assert!(tv.start().is_err() && clean::put_first(system, &first).is_err());
    releases::replace(system, &tv.archive("one", "1")).unwrap();
    assert_eq!(tv.folder(), "current r-one ");
    clean::put_first(system, &first).unwrap();
    clean::take_first_back(system).unwrap();
    assert_eq!(fs::read(system.join(clean::FIRST)).unwrap(), b"first\n");
    clean::put_first(system, &first).unwrap();
    clean::put_first(system, &first).unwrap();
    assert_eq!(tv.start().unwrap(), "1");
    assert!(fs::write(system.join("x"), "").is_err());
    assert!(fs::write(system.join("original/x"), "").is_err());

    // A new one that nobody keeps runs once.
    tv.below(|system| releases::offer(system, &tv.archive("two", "2"), &system.join("lumo/r-one")))
        .unwrap();
    assert!(releases::has_next(system));
    assert_eq!(tv.start().unwrap(), "2");
    assert!(!releases::has_next(&system.join("original")));
    assert_eq!(tv.start().unwrap(), "1");

    // One that somebody keeps is the only one afterwards.
    tv.below(|system| releases::offer(system, &tv.archive("two", "2"), &system.join("lumo/r-one")))
        .unwrap();
    assert_eq!(tv.start().unwrap(), "2");
    let running = tv.below(|system| Ok(system.join("lumo/r-two"))).unwrap();
    releases::settle(system, &running).unwrap();
    assert_eq!(tv.folder(), "current first-before r-two ");

    // What is no whole release changes nothing.
    let good = tv.archive("three", "3");
    let unsafe_name = tv.archive("../three", "3");
    for bad in [&good[..2048], b"", &unsafe_name] {
        assert!(releases::replace(system, bad).is_err());
        assert_eq!(tv.folder(), "current first-before r-two ");
    }

    // Restore mode can bring the release again that is there and damaged.
    let change = |rights| {
        let options = format!("remount,{rights}");
        let mut mount = Command::new("mount");
        mount
            .args(["--options-source", "disable", "-o", &options])
            .arg(system);
        assert!(mount.status().unwrap().success());
    };
    change("rw");
    fs::remove_file(running.join("bin/run_plfapp.sh")).unwrap();
    fs::create_dir(system.join("lumo/new.part")).unwrap();
    fs::write(system.join("rest"), "").unwrap();
    change("ro");
    assert!(tv.start().is_err());
    for expected in ["r-two-2", "r-two"] {
        releases::replace(system, &tv.archive("two", "2")).unwrap();
        assert_eq!(tv.folder(), format!("current first-before {expected} "));
    }
    assert_eq!(tv.start().unwrap(), "2");

    // The rest goes by the list.
    tv.below(|system| {
        let part = clean::system(system, &running)?;
        change("rw");
        part.clean()?;
        change("ro");
        Ok(())
    })
    .unwrap();
    assert_eq!(tv.folder(), "current r-two ");
    assert_eq!(fs::read_dir(system).unwrap().count(), 2);
    assert_eq!(tv.start().unwrap(), "2");
}
