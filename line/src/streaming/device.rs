// SPDX-License-Identifier: GPL-2.0-or-later
//! The number of this TV that four services ask for and do nothing without: a random UUID that the
//! TV's first system made and gave to every app.
//!
//! By the owner's decision Lumo gives it to those of `SERVICES` alone, and only if the owner has put
//! it into `FILE` with `tools/device_number.py`. A line of the list asks for it with
//! `"device":true`. Without the file, or with one that is not as that tool leaves it, the service
//! gets an empty answer.
//!
//! `lumo-streaming` and `lumo-web` read the file as root when such an app opens, and `start` hands
//! the number to `lumo-streaming answers` over its standard input, because everybody on the TV can
//! read the arguments of a process. `streaming/src/answers.rs` has the rest of the way. An app that
//! got the number has no `messages` for `look`, see `UNSAID`.
//!
//! `Number` has neither `Debug` nor `Display`, so it can't get into a line of a log by mistake, and it is
//! erased when nobody needs it any more. No error in here says what was in the file.
use super::{App, Browser, is_host};
use crate::erase::erase_text;
use crate::process;
use std::fs::OpenOptions;
use std::io::{Read, Result, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};

const FILE: &str = "/data/lumo-extras/identity/device/number";
/// Bloomberg, Fox Nation, Angel Studios and FOX One, by the maker's numbers of them.
const SERVICES: [&str; 4] = ["294", "357", "479", "574"];
/// The word for `lumo-streaming answers` that something comes over its standard input.
pub const WORD: &str = "device";
/// What `messages` of `look` has instead. A page can write the number in any form, so its words
/// can't be cleaned of it for certain.
pub const UNSAID: &str = "(This app has the number of this TV, so nothing that it says is kept.)\n";
/// More than any list of hosts and the number.
const LONGEST: u64 = 4096;

/// Whether the app with this number may ask. Cobalt counts apart, so there it is another one.
pub(super) fn may_ask(browser: Browser, number: Option<&str>) -> bool {
    matches!(browser, Browser::Original | Browser::Lumo)
        && number.is_some_and(|number| SERVICES.contains(&number))
}

pub struct Number(String);

impl Number {
    /// A UUID of version 4 in its usual form, and nothing else.
    fn new(text: &str) -> Option<Self> {
        let is_right = text.len() == 36
            && text.bytes().enumerate().all(|(at, sign)| match at {
                8 | 13 | 18 | 23 => sign == b'-',
                14 => sign == b'4',
                19 => b"89abAB".contains(&sign),
                _ => sign.is_ascii_hexdigit(),
            });
        is_right.then(|| Self(text.into()))
    }

    /// Only from a file that nobody but this user, who is root on the TV, can read.
    fn read(file: &Path) -> Option<Self> {
        let mut options = OpenOptions::new();
        let options = options
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(file).ok()?;
        let about = file.metadata().ok()?;
        if !about.is_file() || about.uid() != process::user() || about.mode() & 0o077 != 0 {
            return None;
        }
        let mut text = String::new();
        let end = file.take(64).read_to_string(&mut text);
        let number = end.ok().and_then(|_| Self::new(text.trim_end()));
        erase_text(&mut text);
        number
    }

    /// For the one place that puts it into an answer.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for Number {
    fn drop(&mut self) {
        erase_text(&mut self.0);
    }
}

/// The number, the only hosts whose pages may have it, and the user of the browser's processes that load the
/// pages. No other program on the TV gets it.
pub struct Given {
    pub user: u32,
    pub hosts: Vec<String>,
    pub number: Number,
}

impl Given {
    /// What `app` gets on this TV, in a browser of this user. Nothing for every app that may not ask.
    pub fn find(app: &App, user: u32) -> Option<Self> {
        Self::find_in(app, user, Path::new(FILE))
    }

    fn find_in(app: &App, user: u32, file: &Path) -> Option<Self> {
        let number = app.device.then(|| Number::read(file))??;
        let hosts = app.hosts.clone();
        Some(Self {
            user,
            hosts,
            number,
        })
    }

    /// What `start` has sent, or nothing if it isn't complete.
    pub fn hear(from: impl Read) -> Option<Self> {
        let mut text = String::new();
        let end = from.take(LONGEST).read_to_string(&mut text);
        let given = end.ok().and_then(|_| {
            let (user, rest) = text.strip_suffix('\n')?.split_once('\n')?;
            let (hosts, number) = rest.split_once('\n')?;
            let user = user.parse().ok()?;
            let hosts: Vec<_> = hosts.split(' ').map(str::to_owned).collect();
            let number = Number::new(number)?;
            hosts.iter().all(|host| is_host(host)).then_some(Self {
                user,
                hosts,
                number,
            })
        });
        erase_text(&mut text);
        given
    }
}

/// Start `lumo-streaming answers`, whose arguments are complete but for `WORD`.
pub fn start(mut answers: Command, given: Option<&Given>) -> Result<Child> {
    let Some(given) = given else {
        return answers.stdin(Stdio::null()).spawn();
    };
    let mut child = answers.arg(WORD).stdin(Stdio::piped()).spawn()?;
    if let Some(mut to) = child.stdin.take() {
        let (hosts, number) = (given.hosts.join(" "), given.number.as_str());
        let mut text = format!("{}\n{hosts}\n{number}\n", given.user);
        // If it has ended already, there are no answers at all.
        let _ = to.write_all(text.as_bytes());
        erase_text(&mut text);
    }
    Ok(child)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// Made up for the tests, and no number of any TV.
    const EXAMPLE: &str = "00000000-1111-4222-8333-444444444444";

    fn app(more: &str) -> Option<App> {
        let line = format!(r#"{{"id":"test","name":"Test",{more}}}"#);
        App::read(&line, |_, _| Some("https://tv.example.test/a".into()))
    }

    #[test]
    fn only_the_four_services_may_ask() {
        for number in SERVICES {
            let line = format!(r#""number":"{number}""#);
            assert!(!app(&line).unwrap().device, "it has to ask");
            assert!(!app(&format!(r#"{line},"device":false"#)).unwrap().device);
            for browser in ["original", "lumo"] {
                let asks = format!(r#"{line},"browser":"{browser}","device":true"#);
                assert!(app(&asks).unwrap().device);
            }
            let cobalt = format!(r#"{line},"browser":"cobalt","device":true"#);
            assert_eq!(app(&cobalt), None);
            let wrong = format!(r#"{line},"device":"true""#);
            assert_eq!(app(&wrong), None);
        }
        for other in [
            r#""number":"4","device":true"#,
            r#""number":"2940","device":true"#,
            r#""number":"0294","device":true"#,
            r#""start":"https://tv.example.test/a","hosts":"tv.example.test","device":true"#,
            r#""browser":"netflix","device":true"#,
        ] {
            assert_eq!(app(other), None, "{other}");
        }
        // The list that Lumo ships.
        let list = include_str!("../../../streaming/apps");
        for line in list.lines().filter(|line| line.contains("device")) {
            assert!(SERVICES.iter().any(|n| line.contains(&format!("\"{n}\""))));
        }
    }

    #[test]
    fn the_file_has_to_be_as_the_tool_leaves_it() {
        let folder = std::env::temp_dir().join(format!("lumo-device-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("number");
        let asks = app(r#""number":"294","device":true"#).unwrap();
        let find =
            |app: &App| Given::find_in(app, 7, &file).map(|given| given.number.as_str() == EXAMPLE);
        assert_eq!(find(&asks), None, "no file");
        let put = |text: &str, mode| {
            let _ = fs::remove_file(&file);
            fs::write(&file, text).unwrap();
            fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
        };
        put(EXAMPLE, 0o400);
        assert_eq!(find(&asks), Some(true));
        put(&format!("{EXAMPLE}\n"), 0o600);
        assert_eq!(find(&asks), Some(true));
        // Every other app gets nothing, although the file is there.
        let other = app(r#""number":"294""#).unwrap();
        assert_eq!(find(&other), None);
        for mode in [0o440, 0o404, 0o644] {
            put(EXAMPLE, mode);
            assert_eq!(find(&asks), None, "{mode:o}");
        }
        for wrong in [
            "",
            "\n",
            "none",
            &EXAMPLE[1..],
            &format!("{EXAMPLE}0"),
            &format!("{EXAMPLE}\n{EXAMPLE}"),
            &EXAMPLE.replace("-4", "-1"),
            &EXAMPLE.replace("-8", "-c"),
            &EXAMPLE.replace('-', "0"),
            &EXAMPLE.replacen("00", "\"+", 1),
            &" ".repeat(5000),
        ] {
            put(wrong, 0o400);
            assert_eq!(find(&asks), None, "{wrong:?}");
        }
        put(EXAMPLE, 0o400);
        fs::rename(&file, folder.join("real")).unwrap();
        symlink("real", &file).unwrap();
        assert_eq!(find(&asks), None, "a link");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_number_goes_over_the_standard_input_and_not_among_the_arguments() {
        let given = Given {
            user: 7,
            hosts: vec!["tv.example.test".into(), "b.example".into()],
            number: Number::new(EXAMPLE).unwrap(),
        };
        let said = |given: Option<&Given>| {
            let mut command = Command::new("sh");
            // Its arguments as the kernel shows them to everybody, and then its input.
            command.args([
                "-c",
                "tr '\\0' ' ' </proc/$$/cmdline; echo; cat; :",
                "answers",
            ]);
            command.stdout(Stdio::piped());
            let end = start(command, given).unwrap().wait_with_output().unwrap();
            String::from_utf8(end.stdout).unwrap()
        };
        let all = said(Some(&given));
        let (arguments, input) = all.split_once('\n').unwrap();
        assert!(arguments.ends_with("answers device ") && !arguments.contains(EXAMPLE));
        let heard = Given::hear(input.as_bytes()).unwrap();
        assert_eq!((heard.user, &heard.hosts), (7, &given.hosts));
        assert!(heard.number.as_str() == EXAMPLE);
        let all = said(None);
        assert!(all.ends_with("answers \n"), "{all}");
        for wrong in [
            "",
            EXAMPLE,
            &input[..input.len() - 1],
            &format!("tv.example.test\n{EXAMPLE}\n"),
            &format!("7\n*.test\n{EXAMPLE}\n"),
            &format!("7\ntv.example.test\n{EXAMPLE}\nmore\n"),
            "7\ntv.example.test\n\n",
        ] {
            assert!(Given::hear(wrong.as_bytes()).is_none());
        }
    }
}
