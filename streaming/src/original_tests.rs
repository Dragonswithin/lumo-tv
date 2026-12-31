// SPDX-License-Identifier: GPL-2.0-or-later
//! Compares the files of the original that the helpers `amazon`, `seal`, `prseal` and `nfseal` name
//! with the two lists of `start`: `parts.rs`, which brings them back to a TV that was cleaned, and
//! `stock.rs`, which has `clean` keep them. A helper whose file is on neither list does not start on
//! such a TV, and nothing says so but its log. `start` cannot see the names, so this reads its text.
use crate::{amazon, netflix, nfseal, prseal, seal};

const PARTS: &str = include_str!("../../start/src/parts.rs");
const NETFLIX: &str = include_str!("../../start/src/parts/netflix");
const STOCK: &str = include_str!("../../start/src/stock.rs");

/// All that the helpers need of the original, below `/system`.
fn needed() -> Vec<String> {
    let libraries = [
        &amazon::LIBRARIES[..],
        &seal::LIBRARIES,
        &prseal::LIBRARIES,
        &nfseal::LIBRARIES,
    ];
    let signed = [seal::PROGRAM, prseal::PROGRAM, nfseal::PROGRAM];
    let libraries = libraries.concat().into_iter().map(|it| format!("lib/{it}"));
    let signed = signed.map(|name| format!("misc/xtask/{name}"));
    let others = [amazon::PROGRAM, amazon::DESCRIPTION, netflix::SEALED].map(String::from);
    libraries.chain(signed).chain(others).collect()
}

/// Whether `parts` has the file, or a link and in the end the file that it leads to.
fn comes(path: &str) -> bool {
    let link = format!("(\"{path}\", \"");
    if let Some((_, rest)) = PARTS.split_once(&link) {
        let (folder, _) = path.rsplit_once('/').unwrap();
        let (target, _) = rest.split_once('"').unwrap();
        return comes(&format!("{folder}/{target}"));
    }
    PARTS.contains(&format!("path: \"{path}\""))
        || NETFLIX
            .lines()
            .any(|line| line.split(' ').nth(2) == Some(path))
}

#[test]
fn a_cleaned_tv_gets_and_keeps_all_that_the_helpers_need() {
    let missing = |is_there: &dyn Fn(&str) -> bool| {
        let mut names = needed();
        names.retain(|name| !is_there(name));
        names
    };
    let none: [&str; 0] = [];
    assert_eq!(missing(&|name| comes(&format!("system/{name}"))), none);
    assert_eq!(
        missing(&|name| STOCK.contains(&format!("\"{name}\""))),
        none
    );
    // The two ways to be on a list, and neither.
    assert!(comes("system/lib/libz.so.1") && comes("system/lib/libz.so.1.2.8"));
    assert!(!comes("system/lib/libz.so"));
}
