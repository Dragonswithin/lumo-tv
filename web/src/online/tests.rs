// SPDX-License-Identifier: GPL-2.0-or-later
//! Lists with a throwaway key: which one is taken, which one is refused, and what it leads to.
use super::*;
use crate::tests::Trial;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn maker(seed: u8) -> (Ed25519KeyPair, String) {
    let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
    let public = pair.public_key().as_ref().iter();
    let public = public.map(|byte| format!("{byte:02x}")).collect();
    (pair, public)
}

fn list(pair: &Ed25519KeyPair, body: &Value) -> Vec<u8> {
    let body = body.to_string();
    let mut text = format!("bytes {}\nsha256 {}\n", body.len(), hash(body.as_bytes())).into_bytes();
    text.resize(usb::TEXT, 0);
    let signature = pair.sign(&[&KIND[..], &text].concat());
    [&KIND[..], signature.as_ref(), &text, body.as_bytes()].concat()
}

fn numbered(number: u64) -> Value {
    json!({"format": 1, "number": number, "apps": [
        {"sha256": SHA, "size": 900, "bytes": 800, "id": "weather", "title": "Weather", "later": 1},
        {"sha256": "short", "size": 900, "id": "weather"},
        {"sha256": SHA.replace('0', "f"), "size": 90 << 20, "id": "rain"},
    ]})
}

#[test]
fn an_older_list_never_replaces_a_newer_one() {
    let trial = Trial::new();
    let ((pair, key), (other, _)) = (maker(1), maker(2));
    let sees = |file: &[u8]| {
        let seen = accept(&trial.dir, file, &key).unwrap();
        seen.map(|list| list.number)
    };
    let kept = || fs::read(trial.dir.join(KEPT)).unwrap_or_default();
    let (old, new) = (list(&pair, &numbered(7)), list(&pair, &numbered(8)));
    for number in [7, 7, 8, 8] {
        assert_eq!(sees(&list(&pair, &numbered(number))), Ok(number));
    }
    assert_eq!(kept(), new);
    // Base reads the text of the kept list from here on.
    let text = &new[lumo_line::web::LIST_HEAD..];
    assert_eq!(text, numbered(8).to_string().as_bytes());
    let mut damaged = list(&pair, &numbered(9));
    *damaged.last_mut().unwrap() ^= 1;
    for bad in [old, damaged, list(&other, &numbered(9)), vec![]] {
        assert_eq!(sees(&bad), Err(Outcome::NotOwners));
    }
    let later = json!({"format": 2, "number": 9, "apps": []});
    assert_eq!(sees(&list(&pair, &later)), Err(Outcome::OtherVersion));
    assert_eq!(kept(), new);
    // Whoever has another key begins again.
    fs::write(trial.dir.join(KEPT), list(&other, &numbered(99))).unwrap();
    assert_eq!(sees(&new), Ok(8));
    assert_eq!(read(&new, "").err(), Some(Outcome::NotOwners));
}

#[test]
fn the_list_says_which_file_an_app_is() {
    let (pair, key) = maker(1);
    let file = list(&pair, &numbered(1));
    let name = |sha: &str| package(&file, sha, &key);
    assert_eq!(name(SHA), Some(("weather-0123456789ab.lwa".into(), 900)));
    assert_eq!(name("short"), None);
    assert_eq!(name(&SHA.replace('0', "f")), None, "too large");
    assert_eq!(name(&SHA.replace('0', "e")), None);
}
