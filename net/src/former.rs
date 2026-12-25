// SPDX-License-Identifier: GPL-2.0-or-later
//! The radio networks that the TV's own system knows, for the first start of Lumo.
//!
//! A TV without a cable needs its network at once, because the phone that controls it is there.
//! So whoever installs Lumo asks for this once (`carry=` in `main`). A start of the TV never
//! does it by itself: after a reset Lumo would otherwise join a network again that the owner
//! wanted it to forget.
//!
//! The file has the public form of `wpa_supplicant.conf`. Lumo takes the networks that it can
//! join, which are open or have one passphrase for everybody, and only reads the file.
use crate::store::{Known, Store};
use lumo_line::json::{read_hex, show_name};
use std::io::Result;
use std::path::Path;

/// Let the store in the folder `settings` know the networks in `file`. The answer is a sentence
/// for the person who installs Lumo. A store that somebody has used already stays as it is.
pub fn carry(file: &Path, settings: &Path) -> Result<String> {
    let mut store = Store::open(settings);
    if store.is_used() {
        return Ok("Lumo has its own list of Wi-Fi networks already".into());
    }
    let (networks, others) = networks(&std::fs::read(file)?);
    let names: Vec<_> = networks
        .iter()
        .map(|known| show_name(&known.name))
        .collect();
    // The one that comes last in the file is the newest, and `add` puts each before the others.
    for known in networks {
        store.add(known)?;
    }
    let taken = match &names[..] {
        [] => "Lumo takes over no Wi-Fi network".into(),
        names => format!("Lumo takes over the Wi-Fi of the TV: {}", names.join(", ")),
    };
    Ok(match others {
        0 => taken,
        others => format!("{taken}. It cannot join {others} other(s) that the TV knows"),
    })
}

/// The networks that Lumo can join, and the number of the others.
fn networks(file: &[u8]) -> (Vec<Known>, usize) {
    let (mut networks, mut others) = (Vec::new(), 0);
    let mut open: Option<Entry> = None;
    for line in file.split(|byte| *byte == b'\n').map(<[u8]>::trim_ascii) {
        match &mut open {
            None if line == b"network={" => open = Some(Entry::default()),
            None => {}
            Some(entry) if line == b"}" => {
                match entry.known() {
                    Some(known) => networks.push(known),
                    None => others += 1,
                }
                open = None;
            }
            Some(entry) => entry.read(line),
        }
    }
    (networks, others)
}

/// What stands between `network={` and `}`.
#[derive(Default)]
struct Entry {
    name: Option<Vec<u8>>,
    /// A passphrase, or the key made of it in 64 digits.
    key: String,
    hidden: bool,
    /// The ways into the network. Without this line it is the one with a passphrase.
    ways: Option<String>,
    /// It uses a kind of key that anybody can break.
    is_old: bool,
}

impl Entry {
    fn read(&mut self, line: &[u8]) {
        let Some(at) = line.iter().position(|byte| *byte == b'=') else {
            return;
        };
        let (name, value) = (&line[..at], &line[at + 1..]);
        let plain = || {
            let value = value.split(|byte| *byte == b'#').next().unwrap_or_default();
            String::from_utf8_lossy(value.trim_ascii()).into_owned()
        };
        let quoted = quoted(value);
        match name {
            b"ssid" => self.name = quoted.map(<[u8]>::to_vec).or_else(|| read_hex(&plain())),
            b"psk" => {
                self.key = quoted.map_or_else(plain, |text| String::from_utf8_lossy(text).into());
            }
            b"scan_ssid" => self.hidden = plain() == "1",
            b"key_mgmt" => self.ways = Some(plain()),
            name => self.is_old |= name.starts_with(b"wep_key"),
        }
    }

    fn known(&self) -> Option<Known> {
        let ways = self.ways.as_deref().unwrap_or("WPA-PSK");
        let mut ways = ways.split_ascii_whitespace();
        let fits = match self.key.is_empty() {
            false => ways.any(|way| way == "WPA-PSK"),
            true => ways.eq(["NONE"]) && !self.is_old,
        };
        let name = self.name.clone().filter(|_| fits)?;
        Known::new(name, &self.key, self.hidden).ok()
    }
}

/// What stands in double quotes, up to the last one in the line. A name can have some inside.
fn quoted(value: &[u8]) -> Option<&[u8]> {
    let text = value.strip_prefix(b"\"")?;
    let end = text.iter().rposition(|byte| *byte == b'"')?;
    Some(&text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::Folder;
    use std::fs;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn known(name: &[u8], key: &str, hidden: bool) -> Known {
        Known::new(name.to_vec(), key, hidden).unwrap()
    }

    #[test]
    fn a_file_as_the_tv_writes_it() {
        let file = format!(
            "ctrl_interface=/dev/socket\nupdate_config=1\ncountry=US\n\n\
             network={{\n\tssid=\"The Lab\"\n\tscan_ssid=1\n\tpsk={KEY}\n\tproto=RSN\n\
             \tkey_mgmt=WPA-PSK\n\tpairwise=CCMP\n}}\n"
        );
        assert_eq!(
            networks(file.as_bytes()),
            (vec![known(b"The Lab", KEY, true)], 0)
        );
    }

    #[test]
    fn other_forms_of_the_same() {
        let file = b"network={\n ssid=\"a \"b\" # c\" # a remark\n psk=\"a phrase # for all\"\n}\n\
            network={\n ssid=48c3a9ff\n key_mgmt=NONE # open\n}\r\n\
            network={\n ssid=\"both\"\n key_mgmt=WPA-EAP WPA-PSK\n psk=\"12345678\"\n}";
        let expected = vec![
            known(b"a \"b\" # c", "a phrase # for all", false),
            known(b"H\xc3\xa9\xff", "", false),
            known(b"both", "12345678", false),
        ];
        assert_eq!(networks(file), (expected, 0));
    }

    #[test]
    fn what_lumo_cannot_join_is_only_counted() {
        for entry in [
            "ssid=\"work\"\nkey_mgmt=WPA-EAP\nidentity=\"x\"\npassword=\"y\"",
            "ssid=\"old\"\nkey_mgmt=NONE\nwep_key0=\"12345\"",
            "ssid=\"new\"\nkey_mgmt=SAE\npsk=\"12345678\"",
            // Without its key nobody could tell it from an open one.
            "ssid=\"lost\"\nkey_mgmt=WPA-PSK",
            "ssid=\"lost\"",
            "ssid=\"short\"\npsk=\"1234567\"",
            "ssid=P\"escaped\\n\"\npsk=\"12345678\"",
            "psk=\"12345678\"",
            "",
        ] {
            let file = format!("network={{\n{entry}\n}}\n");
            assert_eq!(networks(file.as_bytes()), (vec![], 1), "{entry}");
        }
        // The end is missing.
        let half = b"network={\nssid=\"half\"\npsk=\"12345678\"\n";
        assert_eq!(networks(half), (vec![], 0));
    }

    #[test]
    fn it_happens_once_and_the_newest_network_comes_first() {
        let folder = Folder::new("former");
        fs::create_dir_all(&folder.0).unwrap();
        let (file, settings) = (folder.0.join("wpa_supplicant.conf"), folder.0.join("lumo"));
        let entry = |name| format!("network={{\nssid=\"{name}\"\npsk={KEY}\n}}\n");
        fs::write(&file, entry("One") + &entry("Two") + "network={\n}\n").unwrap();
        let answer = carry(&file, &settings).unwrap();
        let expected = "Lumo takes over the Wi-Fi of the TV: One, Two. \
            It cannot join 1 other(s) that the TV knows";
        assert_eq!(answer, expected);
        let list = [known(b"Two", KEY, false), known(b"One", KEY, false)];
        assert_eq!(Store::open(&settings).networks(), list);

        // The owner has Lumo forget one. It stays forgotten.
        Store::open(&settings).remove(b"Two").unwrap();
        let answer = carry(&file, &settings).unwrap();
        assert_eq!(answer, "Lumo has its own list of Wi-Fi networks already");
        assert_eq!(Store::open(&settings).networks(), &list[1..]);
    }

    #[test]
    fn a_tv_on_the_cable_has_nothing_to_take_over() {
        let folder = Folder::new("former-none");
        fs::create_dir_all(&folder.0).unwrap();
        let file = folder.0.join("wpa_supplicant.conf");
        assert!(carry(&file, &folder.0).is_err());
        fs::write(&file, "country=US\n").unwrap();
        let answer = carry(&file, &folder.0).unwrap();
        assert_eq!(answer, "Lumo takes over no Wi-Fi network");
        assert!(!Store::open(&folder.0).is_used());
    }
}
