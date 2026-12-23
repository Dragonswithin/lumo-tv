// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV's own programs as clients of the phone interface.
//!
//! Some programs of the TV ask its manager over the same interface as a phone. The
//! one that announces the TV in the home network is the reason why Lumo answers them:
//! without it no phone finds the TV by itself. They come from the TV's own address and
//! cannot pair. Instead they show a word that the manager leaves in a file, and get a
//! key for it that they send with each further request.
//!
//! Here only root and the group of the announcing program can read that file, and the
//! key opens nothing but the questions of the announcement (`READS`, `PROGRESS`). Any other
//! request is answered as unknown. `Programs` names each of them once, so the TV's log shows what
//! else its programs look for. Streaming apps look for more. That is a later step.
//!
//! The word and the key are new at each start of Lumo's manager.
use crate::file::{random, replace};
use lumo_home::remote::POWER;
use lumo_home::smartcast;
use lumo_home::state::DEVICE;
use lumo_home::status::Refusal;
use lumo_home::tv::{Reply, Tv};
use serde_json::{Map, json};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;

const SIGN_IN: &str = "/pairing/getSessionAuthToken";
const SIGN_OUT: &str = "/pairing/deleteSessionAuthToken";
const SETTINGS: &str = "/menu_native/dynamic/tv_settings/";
/// What the announcement tells about the TV, or needs to know. VIZIO's own number of
/// the TV is not here, so the announcement leaves it out.
const READS: [&str; 10] = [
    "cast/tos_accepted",
    "system/local_time_settings/country",
    "system/menu_language",
    "system/system_information/network_information/bt_mac_address",
    "system/system_information/network_information/rj45_mac_address",
    "system/system_information/network_information/wlan_mac_address",
    "system/system_information/tv_information/cast_name",
    "system/system_information/tv_information/model_name",
    "system/system_information/tv_information/serial_number",
    "system/system_information/tv_information/version",
];
/// How far the first setup and an update of the TV are, with the types of these values.
/// The announcement takes no answer for a setup that is not finished, and phones may act
/// on that.
const PROGRESS: [(&str, &str); 2] = [
    ("/oobe/currentstate", "T_STRING_V1"),
    ("/uli/update_status", "T_UPDATE_STATUS_V1"),
];
/// How many unknown requests the log can name.
const NAMED: usize = 100;

pub struct Programs {
    word: String,
    key: String,
    named: BTreeSet<String>,
}

/// Letters and digits after the capital letter that these programs expect.
fn word(first: char) -> io::Result<String> {
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0; 9];
    random(&mut bytes)?;
    let letters = bytes.map(|byte| char::from(LETTERS[usize::from(byte % 32)]));
    Ok(std::iter::once(first).chain(letters).collect())
}

/// Such a value as the TV has it, under the same path there.
fn progress(tv: &mut impl Tv, path: &str, kind: &str) -> Reply {
    let mut fields = Map::new();
    let outcome = tv.read(path.trim_start_matches('/')).map(|reading| {
        let item = json!({"TYPE": kind, "VALUE": reading.value});
        fields.insert("ITEM".to_owned(), item);
    });
    Reply::new(path, outcome, fields)
}

impl Programs {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            word: word('C')?,
            key: word('Q')?,
            named: BTreeSet::new(),
        })
    }

    /// Leave the word in `file`, where the TV's programs look for it. Apart from root,
    /// only the group `readers` can read it.
    ///
    /// The original ends the line. The announcement puts the whole file into an address,
    /// and that is not a valid one with a line end, so it could never sign in. The
    /// original answers it all the same.
    pub fn publish(&self, file: &Path, readers: u32) -> io::Result<()> {
        replace(file, self.word.as_bytes(), Some(readers))
    }

    /// Answer a request from the TV's own address. `key` is what it brought along.
    /// Returns `None` if it does not come from one of these programs.
    pub fn answer(
        &mut self,
        tv: &mut impl Tv,
        key: Option<&str>,
        (method, uri): (&str, &str),
    ) -> Option<Reply> {
        let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
        if path == SIGN_IN {
            return Some(self.sign_in(path, query));
        }
        if key != Some(self.key.as_str()) {
            return None;
        }
        if method == "GET" {
            let known = path.strip_prefix(SETTINGS);
            if known.map_or([DEVICE, POWER].contains(&path), |name| {
                READS.contains(&name)
            }) {
                return smartcast::answer(tv, true, method, path, b"").ok();
            }
            if let Some((_, kind)) = PROGRESS.iter().find(|(known, _)| *known == path) {
                return Some(progress(tv, path, kind));
            }
        }
        if path == SIGN_OUT {
            // All of these programs share one key, so it stays for the others.
            return Some(Reply::new(path, Ok(()), Map::new()));
        }
        self.name(method, path);
        Some(Reply::new(path, Err(Refusal::URI_NOT_FOUND), Map::new()))
    }

    fn sign_in(&self, path: &str, query: &str) -> Reply {
        let given = query.split('&').find_map(|part| part.strip_prefix("CRED="));
        let mut fields = Map::new();
        let outcome = match given {
            None => Err(Refusal::FAILURE),
            Some(word) if word != self.word => Err(Refusal::INVALID_PARAMETER),
            Some(_) => {
                fields.insert("ITEM".to_owned(), json!({"SESSION": self.key}));
                Ok(())
            }
        };
        Reply::new(path, outcome, fields)
    }

    fn name(&mut self, method: &str, path: &str) {
        let plain = path.len() < 200 && path.bytes().all(|byte| byte.is_ascii_graphic());
        if plain && self.named.len() < NAMED && self.named.insert(format!("{method} {path}")) {
            eprintln!("lumo-manager: a program of the TV asked for {method} {path}");
        }
    }
}
