// SPDX-License-Identifier: GPL-2.0-or-later
//! Decides whether Lumo's program or the stock one starts with the TV, and
//! lets Lumo's program report that it works.
//!
//! A stock script asks src/main.rs right before it starts the stock program.
//! src/line.rs adds that question to the script. Unless the answer is a clear
//! yes, the script goes on with its own unchanged command. The way back
//! therefore needs nothing of ours to work.
//!
//! Two files hold the state of a program:
//!
//! - `/data/lumo-NAME.hold` is on the card. While it exists, the TV uses the
//!   stock program. `ask` creates it empty before every start of Lumo's
//!   program, and that program deletes it with `confirm` once it works. After
//!   a failed start, a hang or a power cut it is still there. The owner can
//!   delete it to try Lumo again, or write any text into it to go back to the
//!   stock program. `confirm` never deletes a file with text in it.
//! - `/tmp/lumo-NAME.ran` is in memory and disappears when the TV restarts.
//!   The TV starts these programs once. A second question means that Lumo's
//!   program ended, so the stock one takes over until the next restart.
//!
//! Every program on the TV can write to /data and /tmp. A forged or deleted
//! mark can only choose between the two installed programs. Marks are created
//! with O_EXCL, so a link in their place is refused and never followed.
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

pub mod line;

/// A stock program that Lumo can stand in for.
#[derive(Debug, PartialEq)]
pub struct Program {
    /// Selects the program in the script and names its marks.
    pub name: &'static str,
    /// The end of the stock program's path, which identifies its script line.
    pub stock: &'static str,
    /// Seconds after which the kernel ends a start that was not confirmed.
    pub limit: u32,
}

/// The TV's own interface restarts a silent manager after about 30 seconds.
pub const MANAGER: Program = Program {
    name: "manager",
    stock: "/bin/manage",
    limit: 60,
};
const PROGRAMS: [&Program; 1] = [&MANAGER];

fn valid(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or(ErrorKind::InvalidData.into())
}

/// Create an empty file that is on the card before this returns.
fn mark(path: &Path) -> io::Result<()> {
    let create = || {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
            .sync_all()?;
        sync(path.parent().ok_or(ErrorKind::InvalidInput)?)
    };
    // The TV's log then names the file that holds Lumo's program back.
    create().map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

fn sync(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

/// End this process after `seconds`, or never for 0. The limit stays in force
/// when the process turns into another program. A parent may have ignored or
/// blocked the signal, and a new program inherits both.
fn end_after(seconds: u32) {
    // SAFETY: `set` is initialized by sigemptyset before its other uses and
    // outlives them. No call runs any code of ours: the default action of
    // SIGALRM ends the process.
    unsafe {
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGALRM);
        libc::signal(libc::SIGALRM, libc::SIG_DFL);
        libc::sigprocmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
        libc::alarm(seconds);
    }
}

impl Program {
    pub fn named(name: &str) -> Option<&'static Self> {
        PROGRAMS.into_iter().find(|program| program.name == name)
    }

    /// `root` is / on the TV, or a stand-in for it in a test.
    pub fn hold(&self, root: &Path) -> PathBuf {
        root.join(format!("data/lumo-{}.hold", self.name))
    }

    fn ran(&self, root: &Path) -> PathBuf {
        root.join(format!("tmp/lumo-{}.ran", self.name))
    }

    fn file(&self, root: &Path) -> PathBuf {
        root.join(format!("system/lumo/lumo-{}", self.name))
    }

    /// Whether the card is there to remember a failed start. Before the TV
    /// mounts /data, a mark would land in memory and a restart would lose it.
    pub fn can_remember(root: &Path) -> io::Result<()> {
        valid(fs::metadata(root.join("data"))?.dev() != fs::metadata(root)?.dev())
    }

    /// Permission to start Lumo's program now. Any error means no. The order
    /// matters: after a program that worked ends, the mark in memory answers
    /// first and leaves no hold behind, so the next restart tries Lumo again.
    pub fn ask(&self, root: &Path) -> io::Result<()> {
        let info = fs::symlink_metadata(self.file(root))?;
        valid(info.is_file() && info.mode() & 0o111 != 0)?;
        mark(&self.ran(root))?;
        mark(&self.hold(root))
    }

    /// Turn this process into Lumo's program with the stock program's
    /// arguments, or into the stock program if the kernel refuses that file.
    /// Returns only if neither can start.
    pub fn run(&self, root: &Path, stock: &OsStr, arguments: &[OsString]) -> io::Error {
        end_after(self.limit);
        let error = Command::new(self.file(root)).args(arguments).exec();
        end_after(0);
        eprintln!("lumo-starter: using the stock {}: {error}", self.name);
        Command::new(stock).args(arguments).exec()
    }

    /// For Lumo's program itself, once the TV has accepted its work. An error
    /// is no reason to stop: the next restart then uses the stock program.
    pub fn confirm(&self, root: &Path) -> io::Result<()> {
        end_after(0);
        let hold = self.hold(root);
        match fs::symlink_metadata(&hold) {
            // The owner decided during this start. That is not ours to undo.
            Ok(info) if info.len() > 0 => return Ok(()),
            Ok(_) => fs::remove_file(hold)?,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        sync(&root.join("data"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A small TV in a folder of its own, deleted at the end.
    struct Tv(PathBuf);

    impl Tv {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("starter-{}-{name}", std::process::id()));
            for folder in ["data", "tmp", "system/lumo"] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            let tv = Self(root);
            fs::write(MANAGER.file(&tv.0), "").unwrap();
            tv.mode(0o755);
            tv
        }

        fn mode(&self, mode: u32) {
            fs::set_permissions(MANAGER.file(&self.0), fs::Permissions::from_mode(mode)).unwrap();
        }

        fn restart(&self) {
            fs::remove_dir_all(self.0.join("tmp")).unwrap();
            fs::create_dir(self.0.join("tmp")).unwrap();
        }

        fn lumo(&self) -> bool {
            MANAGER.ask(&self.0).is_ok()
        }

        fn held(&self) -> bool {
            fs::symlink_metadata(MANAGER.hold(&self.0)).is_ok()
        }
    }

    impl Drop for Tv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_confirmed_program_starts_with_every_restart() {
        let tv = Tv::new("confirmed");
        for _ in 0..3 {
            assert!(tv.lumo() && tv.held());
            MANAGER.confirm(&tv.0).unwrap();
            assert!(!tv.held());
            tv.restart();
        }
    }

    #[test]
    fn a_failed_start_keeps_the_stock_program_until_the_owner_decides() {
        let tv = Tv::new("failed");
        assert!(tv.lumo());
        assert!(!tv.lumo(), "again in the same run of the TV");
        for _ in 0..3 {
            tv.restart();
            assert!(!tv.lumo() && tv.held());
        }
        fs::remove_file(MANAGER.hold(&tv.0)).unwrap();
        tv.restart();
        assert!(tv.lumo());
    }

    #[test]
    fn a_program_that_ends_later_returns_with_the_next_restart() {
        let tv = Tv::new("later");
        assert!(tv.lumo());
        MANAGER.confirm(&tv.0).unwrap();
        for _ in 0..3 {
            assert!(!tv.lumo() && !tv.held());
        }
        tv.restart();
        assert!(tv.lumo());
    }

    #[test]
    fn the_owner_can_hold_lumo_back_at_any_time() {
        let tv = Tv::new("owner");
        assert!(tv.lumo());
        fs::write(MANAGER.hold(&tv.0), "stock").unwrap();
        MANAGER.confirm(&tv.0).unwrap();
        tv.restart();
        let error = MANAGER.ask(&tv.0).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert!(error.to_string().contains("/data/lumo-manager.hold: "));
    }

    #[test]
    fn an_unusable_program_leaves_no_mark() {
        let tv = Tv::new("unusable");
        let file = MANAGER.file(&tv.0);
        tv.mode(0o644);
        assert!(!tv.lumo());
        fs::remove_file(&file).unwrap();
        assert!(!tv.lumo());
        symlink("/bin/sh", &file).unwrap();
        assert!(!tv.lumo());
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(!tv.lumo());
        assert!(!tv.held() && !MANAGER.ran(&tv.0).exists());
    }

    #[test]
    fn a_mark_that_cannot_be_written_means_no() {
        for folder in ["data", "tmp"] {
            let tv = Tv::new(folder);
            fs::remove_dir(tv.0.join(folder)).unwrap();
            assert!(!tv.lumo());
        }
    }

    #[test]
    fn a_link_is_refused_and_not_followed() {
        for mark in [Program::hold, Program::ran] {
            let tv = Tv::new("link");
            let target = tv.0.join("target");
            symlink(&target, mark(&MANAGER, &tv.0)).unwrap();
            assert!(!tv.lumo());
            assert!(!target.exists());
        }
    }

    #[test]
    fn a_missing_hold_is_already_confirmed() {
        MANAGER.confirm(&Tv::new("missing").0).unwrap();
    }

    #[test]
    fn only_known_programs_have_a_name() {
        assert_eq!(Program::named("manager"), Some(&MANAGER));
        for name in ["", "manage", "../manager", "manager "] {
            assert_eq!(Program::named(name), None);
        }
    }
}
