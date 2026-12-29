// SPDX-License-Identifier: GPL-2.0-or-later
//! What the next starts of the TV do.
//!
//! One small file on the data partition holds it, as words that a person can also write by
//! hand:
//!
//! | File | The next start | The starts after it |
//! |---|---|---|
//! | `lumo` | Lumo | Lumo, as long as it works |
//! | `lumo original` | Lumo, once | the original |
//! | `original lumo` | the original, once | Lumo |
//! | `original`, no file, or anything else | the original | the original |
//!
//! **A start of Lumo has to prove itself.** Each one is counted before it begins (`lumo 1`),
//! and `confirm` takes the count away once the TV has worked for a while. After `MOST` starts
//! in a row without that, the original runs until somebody decides again, or the former version
//! of Lumo if there is one (`versions`). This covers a program that ends, one that hangs, a
//! damaged file and a TV without a picture: a person without any remote control gets a working
//! TV back by unplugging it that often shortly after its start.
//!
//! The file is only ever replaced as a whole, so a power cut leaves the old one or the new
//! one.
use std::fs::{self, File};
use std::io::{ErrorKind, Result, Write};
use std::path::Path;

const FILE: &str = "plan";
/// A new file until it is complete.
const DRAFT: &str = "plan.new";
/// The starts of Lumo that may fail in a row. One would be too few, because the power can go
/// away twice in a thunderstorm. A TV that stays dark needs about a minute for each.
pub const MOST: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Lumo,
    Original,
}

impl System {
    pub fn name(self) -> &'static str {
        match self {
            Self::Lumo => "lumo",
            Self::Original => "original",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        [Self::Lumo, Self::Original]
            .into_iter()
            .find(|system| system.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub next: System,
    /// What follows after the next start.
    pub later: System,
    /// Starts of Lumo in a row that have not proved themselves.
    pub tries: u8,
}

impl Plan {
    pub const ORIGINAL: Self = Self::new(System::Original, System::Original);

    pub const fn new(next: System, later: System) -> Self {
        Self {
            next,
            later,
            tries: 0,
        }
    }

    /// The system for a start that happens now, and the plan for the one after it.
    pub fn begin(self) -> (System, Self) {
        match (self.next, self.later) {
            (System::Lumo, System::Lumo) if self.has_failed() => (System::Original, self),
            (System::Lumo, System::Lumo) => {
                let tries = self.tries + 1;
                (System::Lumo, Self { tries, ..self })
            }
            (next, later) => (next, Self::new(later, later)),
        }
    }

    /// Lumo has failed so often that only a person can choose it again.
    pub fn has_failed(self) -> bool {
        self.tries >= MOST
    }

    fn read(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let next = System::named(words.next()?)?;
        let mut plan = Self::new(next, next);
        for word in words {
            match System::named(word) {
                Some(system) => plan.later = system,
                None => plan.tries = word.parse().ok()?,
            }
        }
        Some(plan)
    }

    fn text(self) -> String {
        let mut text = self.next.name().to_string();
        if self.later != self.next {
            text = format!("{text} {}", self.later.name());
        }
        if self.tries > 0 {
            text = format!("{text} {}", self.tries);
        }
        text + "\n"
    }
}

/// The plan in `folder`. Without a readable one it is the original.
pub fn load(folder: &Path) -> Plan {
    let text = fs::read(folder.join(FILE)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    Plan::read(&text).unwrap_or(Plan::ORIGINAL)
}

/// A missing or unreadable file means the original at startup, but
/// it is not proof that this trial saved its automatic return.
pub fn returns_to_original(folder: &Path) -> bool {
    fs::read_to_string(folder.join(FILE)).is_ok_and(|text| text == Plan::ORIGINAL.text())
}

/// The menu can ask for a single visit to the original only if the
/// owner has already chosen Lumo for subsequent starts. On an
/// unapproved trial the original must remain the default.
pub fn original(folder: &Path, once: bool) -> Plan {
    let current = load(folder);
    if once && current.later == System::Lumo && !current.has_failed() {
        Plan::new(System::Original, System::Lumo)
    } else {
        Plan::ORIGINAL
    }
}

/// Remember the plan. It is on the card when this returns without an error.
pub fn save(folder: &Path, plan: Plan) -> Result<()> {
    let draft = folder.join(DRAFT);
    let mut file = File::create(&draft)?;
    file.write_all(plan.text().as_bytes())?;
    file.sync_all()?;
    fs::rename(&draft, folder.join(FILE))?;
    File::open(folder)?.sync_all()
}

/// This start of Lumo has worked, so the next one is the first again. It is no error if Lumo
/// is not installed.
pub fn confirm(folder: &Path) -> Result<()> {
    change(folder, |tries| if tries > 0 { 0 } else { tries })
}

/// Lumo has given up, so the next start is the original.
pub fn give_up(folder: &Path) -> Result<()> {
    change(folder, |_| MOST)
}

/// Count anew, if Lumo is what the TV starts.
fn change(folder: &Path, count: impl Fn(u8) -> u8) -> Result<()> {
    let plan = load(folder);
    let tries = count(plan.tries);
    let stays = (plan.next, plan.later) == (System::Lumo, System::Lumo);
    if !stays || tries == plan.tries {
        return Ok(());
    }
    match save(folder, Plan { tries, ..plan }) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::System::{Lumo, Original};
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn only_an_approved_start_can_return_to_lumo_through_the_menu() {
        for text in [
            None,
            Some("broken"),
            Some("original\n"),
            Some("lumo original\n"),
            Some("lumo 3\n"),
        ] {
            let folder = Folder::new(text);
            assert_eq!(returns_to_original(&folder.0), text == Some("original\n"));
            assert_eq!(original(&folder.0, true), Plan::ORIGINAL);
        }
        let folder = Folder::new(Some("lumo"));
        assert_eq!(original(&folder.0, true), Plan::new(Original, Lumo));
        assert_eq!(original(&folder.0, false), Plan::ORIGINAL);
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(text: Option<&str>) -> Self {
            static NUMBER: AtomicU32 = AtomicU32::new(0);
            let number = NUMBER.fetch_add(1, Ordering::Relaxed);
            let name = format!("lumo-start-plan-{}-{number}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            fs::create_dir_all(&folder.0).unwrap();
            if let Some(text) = text {
                fs::write(folder.0.join(FILE), text).unwrap();
            }
            folder
        }

        fn text(&self) -> String {
            fs::read_to_string(self.0.join(FILE)).unwrap()
        }

        /// One start of the TV.
        fn start(&self) -> System {
            let (system, plan) = load(&self.0).begin();
            save(&self.0, plan).unwrap();
            system
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn only_a_clear_word_starts_lumo() {
        for text in [
            "", "\n", "Lumo", "lumo2", "original", "lumo no", "lumo -1", "lumo 256", "\0\0\0\0",
        ] {
            let folder = Folder::new(Some(text));
            assert_eq!(load(&folder.0).begin().0, Original, "{text:?}");
        }
        assert_eq!(load(Path::new("/nowhere")), Plan::ORIGINAL);
        for text in ["lumo", " lumo \n", "lumo original", "lumo 2"] {
            let folder = Folder::new(Some(text));
            assert_eq!(load(&folder.0).begin().0, Lumo, "{text:?}");
        }
    }

    #[test]
    fn every_plan_can_be_read_again() {
        for next in [Lumo, Original] {
            for later in [Lumo, Original] {
                for tries in [0, 1, MOST] {
                    let plan = Plan { next, later, tries };
                    assert_eq!(Plan::read(&plan.text()), Some(plan));
                }
            }
        }
    }

    #[test]
    fn once_is_once() {
        let folder = Folder::new(Some("lumo original"));
        assert_eq!([(); 3].map(|()| folder.start()), [Lumo, Original, Original]);
        // A start that works changes nothing about that.
        let folder = Folder::new(Some("lumo original"));
        assert_eq!(folder.start(), Lumo);
        confirm(&folder.0).unwrap();
        give_up(&folder.0).unwrap();
        assert_eq!(folder.start(), Original);
        let folder = Folder::new(Some("original lumo"));
        assert_eq!([(); 3].map(|()| folder.start()), [Original, Lumo, Lumo]);
    }

    #[test]
    fn a_lumo_that_never_works_ends_with_the_original() {
        let folder = Folder::new(Some("lumo"));
        let starts = [(); 5].map(|()| folder.start());
        assert_eq!(starts, [Lumo, Lumo, Lumo, Original, Original]);
        assert!(load(&folder.0).has_failed());
        // Only a person brings it back.
        confirm(&Folder::new(None).0).unwrap();
        save(&folder.0, Plan::new(Lumo, Lumo)).unwrap();
        assert_eq!(folder.start(), Lumo);
    }

    #[test]
    fn a_start_that_works_makes_up_for_those_before() {
        let folder = Folder::new(Some("lumo"));
        for _ in 0..4 {
            assert_eq!([(); 2].map(|()| folder.start()), [Lumo, Lumo]);
            confirm(&folder.0).unwrap();
            assert_eq!(folder.text(), "lumo\n");
        }
        give_up(&folder.0).unwrap();
        assert_eq!(folder.start(), Original);
    }

    #[test]
    fn without_an_installation_nothing_is_written() {
        let folder = Folder::new(None);
        confirm(&folder.0).unwrap();
        give_up(&folder.0).unwrap();
        confirm(Path::new("/nowhere")).unwrap();
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }
}
