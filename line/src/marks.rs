// SPDX-License-Identifier: GPL-2.0-or-later
//! What this TV calls itself to a streaming service: the words that its first browser added to the
//! name it gave every website, so that a service knows which browser and TV it has. Both browsers
//! that open such a service say them, see `streaming`.
//!
//! The two versions in them are read from the TV's own files. Nothing is made up: without both
//! there are no such words.
use std::fs;
use std::path::Path;

/// The only TV that Lumo is for.
pub const MODEL: &str = "M60-D1";
/// Where the TV's first system says its own version, and the browser's image its version.
/// The first file is on the original system partition, see `streaming::original`.
const FIRMWARE: (&str, &str) = ("build.prop", "ro.build.version.incremental");
const BROWSER: (&str, &str) = ("/data/Demo/apps/conjure.sx7.img.ver", "APP_VER");

/// The two versions, each empty if it cannot be read.
pub struct Versions {
    pub firmware: String,
    pub browser: String,
}

impl Versions {
    pub fn read() -> Self {
        let value = |(file, name): (&str, &str)| {
            // A whole path, such as that of `BROWSER`, stays as it is.
            let file = Path::new(crate::streaming::original()).join(file);
            let text = fs::read(file).unwrap_or_default();
            version(&String::from_utf8_lossy(&text), name)
        };
        Self {
            firmware: value(FIRMWARE),
            browser: value(BROWSER),
        }
    }

    /// The words for the end of the browser's name, with the space before them.
    pub fn user_agent(&self) -> Option<String> {
        let Self { firmware, browser } = self;
        (!firmware.is_empty() && !browser.is_empty())
            .then(|| format!(" VIZIO SmartCast(Conjure/{browser} FW/{firmware} Model/{MODEL})"))
    }
}

/// The value of a line `name=value`. Only the signs of a version, because it goes into a script and
/// into the arguments of a program.
fn version(text: &str, name: &str) -> String {
    let value = text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key == name).then(|| value.trim_matches(|sign: char| !sign.is_ascii_graphic()))
    });
    let fits = |sign: char| sign.is_ascii_alphanumeric() || ".-_".contains(sign);
    let value = value.filter(|it| it.len() <= 40 && it.chars().all(fits));
    value.unwrap_or_default().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_from_its_line_and_nothing_else_is_taken() {
        let text = "A=1\nAPP_VER=SX7A-4.6.419.12          \0\0\nB=2";
        assert_eq!(version(text, "APP_VER"), "SX7A-4.6.419.12");
        assert_eq!(version("APP_VER=\"};alert(1)", "APP_VER"), "");
        assert_eq!(version("", "APP_VER"), "");
    }

    #[test]
    fn the_name_of_the_browser_needs_both_versions() {
        let mut versions = Versions {
            firmware: "1.2".into(),
            browser: String::new(),
        };
        assert_eq!(versions.user_agent(), None);
        versions.browser = "3.4".into();
        let expected = " VIZIO SmartCast(Conjure/3.4 FW/1.2 Model/M60-D1)";
        assert_eq!(versions.user_agent().as_deref(), Some(expected));
    }
}
