// SPDX-License-Identifier: GPL-2.0-or-later
//! Where the pages of the streaming services are, by the number that the maker gave each app.
//!
//! The TV's first system downloaded that list for its own apps, and the TV still has it, or its
//! owner has it in a saved copy. No address of it is part of Lumo: the list of `streaming` only
//! names the number. The maker's access keys are in the same file, so only its two tables of addresses
//! are ever taken out, and nothing else of it is kept, logged or passed on.
//! `tools/streaming_addresses.py` makes a file with these two tables alone out of a saved copy, for a
//! TV that has been cleaned.
use super::Browser;
use crate::json::{self, Value};
use std::collections::HashMap;
use std::path::Path;

/// In `streaming::FOLDER`, with the same two tables.
pub const FILE: &str = "addresses";
/// The last download of the TV's first system, and below `original()` the list it came with.
const DOWNLOADED: &str = "/data/tv/save/sc-config.json";
const DELIVERED: &str = "misc/sc-config.json";
/// The two tables, each one flat object with a number and an address in each field. Cobalt's numbers
/// are its own: the same number is another app in the other table.
const PAGES: &str = "\"ChromiumHtmlAppUris\"";
const COBALT: &str = "\"CobaltAppUris\"";
/// The download has less than 300 kB.
const LONGEST: u64 = 1 << 20;

#[derive(Default)]
pub struct Addresses {
    pages: HashMap<String, String>,
    cobalt: HashMap<String, String>,
}

impl Addresses {
    pub fn of(&self, browser: Browser, number: &str) -> Option<String> {
        let table = match browser {
            Browser::Original | Browser::Lumo => &self.pages,
            Browser::Cobalt => &self.cobalt,
            // Its program knows where its service is.
            Browser::Netflix => return None,
        };
        table.get(number).cloned()
    }
}

/// The first of the three files that has addresses decides.
pub fn read(folder: &Path) -> Addresses {
    let delivered = Path::new(super::original()).join(DELIVERED);
    [&folder.join(FILE), Path::new(DOWNLOADED), &delivered]
        .into_iter()
        .filter_map(|file| find(&super::read(file, LONGEST).ok()?))
        .next()
        .unwrap_or_default()
}

fn find(text: &str) -> Option<Addresses> {
    let found = Addresses {
        pages: table(text, PAGES).unwrap_or_default(),
        cobalt: table(text, COBALT).unwrap_or_default(),
    };
    (!found.pages.is_empty() || !found.cobalt.is_empty()).then_some(found)
}

fn table(text: &str, name: &str) -> Option<HashMap<String, String>> {
    // The addresses are plain texts, so the first bracket ends the table. No address has one.
    let rest = text.split_once(name)?.1.trim_start().strip_prefix(':')?;
    let address = |(number, value)| match value {
        Value::Text(address) => Some((number, address)),
        _ => None,
    };
    let fields = json::read(&rest[..=rest.find('}')?])?;
    Some(fields.into_iter().filter_map(address).collect())
}

/// The address in the form that the Web Engine takes: with https and a path. A service that only
/// has http does not open there.
pub fn for_lumo(address: &str) -> String {
    let rest = address.strip_prefix("http://");
    let rest = rest.or_else(|| address.strip_prefix("https://"));
    let rest = rest.unwrap_or(address);
    let host = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let path = if rest[host..].starts_with('/') {
        ""
    } else {
        "/"
    };
    format!("https://{}{path}{}", &rest[..host], &rest[host..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_tables_come_out_of_the_whole_file_and_nothing_else() {
        let text = r#"{"Version":"1","Keys":{"9":"secret","7":"secret"},"ChromiumHtmlAppUris" : {"9":"https://a.example","12":"https:\/\/b.example\/tv?c=1"},"B":[1],"CobaltAppUris":{"9":"https://c.example"}}"#;
        let found = find(text).unwrap();
        assert_eq!((found.pages.len(), found.cobalt.len()), (2, 1));
        for browser in [Browser::Original, Browser::Lumo] {
            assert_eq!(found.of(browser, "9").unwrap(), "https://a.example");
            assert_eq!(found.of(browser, "12").unwrap(), "https://b.example/tv?c=1");
            assert_eq!(found.of(browser, "7"), None);
        }
        assert_eq!(found.of(Browser::Cobalt, "9").unwrap(), "https://c.example");
        assert_eq!(found.of(Browser::Cobalt, "12"), None);
        // One table is enough.
        let pages = find(r#"{"ChromiumHtmlAppUris":{"9":"https://a.example"}}"#).unwrap();
        assert!(pages.of(Browser::Lumo, "9").is_some() && pages.cobalt.is_empty());
        for text in [
            "",
            "{}",
            r#"{"ChromiumHtmlAppUris":[]}"#,
            r#"{"9":"https://a.example"}"#,
        ] {
            assert!(find(text).is_none(), "{text}");
        }
    }

    #[test]
    fn the_web_engine_gets_https_and_a_path() {
        for (given, taken) in [
            ("https://a.example", "https://a.example/"),
            ("http://a.example/tv", "https://a.example/tv"),
            ("https://a.example?b=1#c", "https://a.example/?b=1#c"),
            ("https://a.example/#c", "https://a.example/#c"),
        ] {
            assert_eq!(for_lumo(given), taken);
        }
    }
}
