// SPDX-License-Identifier: GPL-2.0-or-later
//! Switches on protections that the locked kernel has but leaves off.
//!
//! The kernel is from 2013 and cannot be updated. So a program without rights, such as the Cast
//! receiver or a web page's browser, should learn as little as possible about it, and strangers in
//! the home network should not steer the TV. `on` does this before the first of those programs
//! starts. The values end with the power, and none of them needs a tool.
//!
//! Two more are left alone on purpose. `modules_disabled` would keep `lumo-net` from loading the
//! driver of the radio when somebody turns Wi-Fi on later. `rp_filter` could drop good packets
//! while the TV is in the same network by cable and by radio.
use std::fs::{self, OpenOptions};
use std::io::{Error, Result, Write};
use std::path::{Path, PathBuf};

const PLACE: &str = "/proc/sys";

/// What to write, and where.
const SWITCHES: [(&str, &str); 6] = [
    // The places of the kernel's own code and data, which an attack needs. Root still sees them.
    ("kernel/kptr_restrict", "1"),
    // The kernel's log, which names such places too. Any program can still write into it.
    ("kernel/dmesg_restrict", "1"),
    // Measuring the kernel from a program without rights.
    ("kernel/perf_event_paranoid", "2"),
    // A link that a stranger has put into a folder for everybody, such as /tmp, leads a program
    // with more rights nowhere. Nobody can make a second name for a file of somebody else.
    ("fs/protected_symlinks", "1"),
    ("fs/protected_hardlinks", "1"),
    // An answer to a question for the whole network, which can flood a third party.
    ("net/ipv4/icmp_echo_ignore_broadcasts", "1"),
];

/// Folders with one folder for each interface, and `default` for those that come later.
const INTERFACES: [&str; 2] = ["net/ipv4/conf", "net/ipv6/conf"];
/// Whether a message from the network can change the way of the TV's packets. The router's own
/// announcements are something else and stay.
const REDIRECTS: &str = "accept_redirects";

/// Switch everything on. One that fails does not keep the others off, and the error names each.
pub fn on() -> Result<()> {
    on_below(Path::new(PLACE))
}

fn on_below(place: &Path) -> Result<()> {
    let mut failed = Vec::new();
    let mut write = |file: PathBuf, value: &str| {
        let done = OpenOptions::new().write(true).open(&file);
        if let Err(error) = done.and_then(|mut file| file.write_all(value.as_bytes())) {
            failed.push(format!("{}: {error}", file.display()));
        }
    };
    for (name, value) in SWITCHES {
        write(place.join(name), value);
    }
    for folder in INTERFACES {
        let folder = place.join(folder);
        match fs::read_dir(&folder) {
            Ok(all) => all
                .flatten()
                .for_each(|one| write(one.path().join(REDIRECTS), "0")),
            // This names the folder with its own error.
            Err(_) => write(folder, "0"),
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    Err(Error::other(failed.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the kernel's folder with the values that it starts with.
    struct Kernel(PathBuf);

    impl Kernel {
        fn new(name: &str) -> Self {
            let name = format!("lumo-shield-{name}-{}", std::process::id());
            let kernel = Self(std::env::temp_dir().join(name));
            SWITCHES.iter().for_each(|(file, _)| kernel.put(file, "0"));
            for folder in INTERFACES {
                for interface in ["all", "default", "eth0", "lo"] {
                    kernel.put(&format!("{folder}/{interface}/{REDIRECTS}"), "1");
                }
            }
            kernel
        }

        fn put(&self, file: &str, value: &str) {
            let file = self.0.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, value).unwrap();
        }

        fn get(&self, file: &str) -> String {
            fs::read_to_string(self.0.join(file)).unwrap()
        }
    }

    impl Drop for Kernel {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn everything_is_on_for_each_interface() {
        let kernel = Kernel::new("all");
        on_below(&kernel.0).unwrap();
        for (file, value) in SWITCHES {
            assert_eq!(kernel.get(file), value, "{file}");
        }
        for folder in INTERFACES {
            for interface in ["all", "default", "eth0", "lo"] {
                assert_eq!(
                    kernel.get(&format!("{folder}/{interface}/{REDIRECTS}")),
                    "0"
                );
            }
        }
    }

    #[test]
    fn a_missing_switch_is_named_and_stops_no_other() {
        let kernel = Kernel::new("missing");
        let (first, _) = SWITCHES[0];
        fs::remove_file(kernel.0.join(first)).unwrap();
        fs::remove_dir_all(kernel.0.join(INTERFACES[1])).unwrap();
        let error = on_below(&kernel.0).unwrap_err().to_string();
        assert!(error.contains(first) && error.contains(INTERFACES[1]));
        assert!(!kernel.0.join(first).exists());
        assert_eq!(kernel.get(SWITCHES[5].0), "1");
        assert_eq!(kernel.get("net/ipv4/conf/eth0/accept_redirects"), "0");
    }
}
