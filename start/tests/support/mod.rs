// SPDX-License-Identifier: GPL-2.0-or-later
//! A system partition with nothing but Lumo, with real mounts on this computer.
//!
//! `inside` starts one test again in a small world of `unshare`, where it is root and has mounts of
//! its own. The system partition is there a file system in memory that is read-only, as on the TV.
//! `tests/release.sh` makes the releases. The folder of the world goes with the test.
#![allow(dead_code)] // Each test needs a part of this.
use lumo_start::{cover, releases};
use std::fs;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod cut;

const WORLD: &str = "LUMO_TEST_WORLD";
const STEPS: &str = r#"umask 022; mkdir -p "$LUMO_TEST_WORLD/system"
mount -t tmpfs system "$LUMO_TEST_WORLD/system"; mkdir "$LUMO_TEST_WORLD/system/bin"
echo first > "$LUMO_TEST_WORLD/system/bin/partition_mount.sh"
mount --options-source disable -o remount,ro "$LUMO_TEST_WORLD/system"; exec "$@""#;

pub struct Tv {
    around: PathBuf,
    pub system: PathBuf,
}

impl Tv {
    /// Give the Base stub a different body for each release.
    pub fn archive(&self, text: &str, owner: &str) -> Vec<u8> {
        let work = self.around.join("make");
        let _ = fs::remove_dir_all(&work);
        fs::create_dir(&work).unwrap();
        let made = Command::new("bash")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/release.sh"))
            .arg(&work)
            .args([text, owner])
            .env("TEST_ADDITIONS", if text == "2" { "yes" } else { "no" })
            .output()
            .unwrap();
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        made.stdout
    }

    /// A start of the TV up to the moment when `init` goes on: what runs then.
    pub fn start(&self) -> Result<String> {
        self.uncover()?;
        cover::lay(&releases::begin(&self.system)?, &self.system)?;
        assert!(releases::is_alone(&self.system));
        fs::read_to_string(self.system.join("bin/run_plfapp.sh"))
    }

    fn uncover(&self) -> Result<()> {
        while cover::is_laid(&self.system) {
            let mut umount = Command::new("umount");
            umount.arg("-l").arg(&self.system).status()?;
        }
        Ok(())
    }

    /// Do something that sees the system partition, as a login does.
    pub fn below<T>(&self, act: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
        self.uncover()?;
        act(&self.system)
    }

    pub fn folder(&self) -> String {
        let names = fs::read_dir(self.system.join("lumo")).unwrap();
        let mut names: Vec<_> = names.map(|name| name.unwrap().file_name()).collect();
        names.sort();
        names
            .iter()
            .map(|name| format!("{} ", name.display()))
            .collect()
    }
}

/// The world of this test, or nothing after it has run there.
pub fn inside(test: &str) -> Option<Tv> {
    let Some(around) = std::env::var_os(WORLD) else {
        let around =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{test}-{}", std::process::id()));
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
            .args([test, "--exact", "--nocapture"]);
        let done = world.env(WORLD, &around).output().unwrap();
        fs::remove_dir_all(&around).unwrap();
        let text = [done.stdout, done.stderr].concat();
        let text = String::from_utf8_lossy(&text);
        assert!(done.status.success() && text.contains("1 passed"), "{text}");
        return None;
    };
    let around = PathBuf::from(around);
    let system = around.join("system");
    Some(Tv { around, system })
}
