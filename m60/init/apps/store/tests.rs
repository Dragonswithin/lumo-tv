// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use ring::signature::{Ed25519KeyPair, KeyPair};

fn put(ram: &Region, offset: usize, bytes: &[u8]) {
    ram.put_word(offset, bytes.len() as u32);
    for (i, b) in bytes.iter().enumerate() {
        ram.put_byte(offset + 4 + i, *b);
    }
}

fn catalog() -> Store {
    let ram = Region::anonymous(SIZE);
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).unwrap();
    let signer = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let sign = |s: &[u8]| [signer.sign(s).as_ref(), s].concat();
    let mut index = b"LC02".to_vec();
    for (i, text) in [
        include_str!("../../../../apps/jellyfin/v1.json"),
        include_str!("../../../../apps/jellyfin/v2.json"),
        include_str!("../../../../apps/watchlist/v1.json"),
    ]
    .iter()
    .enumerate()
    {
        let manifest: Value = serde_json::from_str(text).unwrap();
        let body = json!({"manifest":manifest,"html":"<main></main>","css":"x","script":"x"});
        let data = sign(body.to_string().as_bytes());
        put(&ram, CATALOG + (i + 1) * BLOCK, &data);
        index.extend_from_slice(digest::digest(&digest::SHA256, &data).as_ref());
    }
    put(&ram, CATALOG, &sign(&index));
    Store {
        ram,
        key: signer.public_key().as_ref().try_into().unwrap(),
        ready: false,
    }
}

fn install(store: &Store) {
    let mut stage = store.begin(false).unwrap();
    while !store.advance(&mut stage).unwrap() {}
}

#[test]
fn offline_app_has_a_separate_quota_and_installation() {
    let s = catalog();
    install(&s);
    s.set_quality(true);
    assert!(s.save("no app").is_err());
    let mut stage = s.begin(true).unwrap();
    while !s.advance(&mut stage).unwrap() {}
    assert_eq!(s.document(Origin::Watchlist).unwrap()["library"], false);
    let data = "n".repeat(512);
    s.save(&data).unwrap();
    assert!(s.save(&"t".repeat(513)).is_err());
    assert_eq!(s.saved().unwrap(), data);
    s.save("new").unwrap();
    assert_eq!(s.document(Origin::Watchlist).unwrap()["storage"], "new");
    assert!(s.prefers_720());
    s.uninstall();
    assert_eq!(s.saved().unwrap(), "new");
    assert!(s.watchlist());
    install(&s);
    s.uninstall_watchlist();
    assert!(s.document(Origin::Watchlist).is_err());
    assert_eq!(s.version(), 1);
    assert!(s.read(WATCH, 2 * BLOCK).iter().all(|b| *b == 0));
}

#[test]
fn restart_at_each_partial_write_preserves_previous_version_and_quality() {
    let s = catalog();
    assert_eq!(s.version(), 0);
    assert!(s.document(Origin::Jellyfin).is_err());
    install(&s);
    s.set_quality(true);
    for step in 0..8 {
        let mut stage = s.begin(false).unwrap();
        for _ in 0..step {
            assert!(!s.advance(&mut stage).unwrap());
        }
        assert!(s.recover().is_some());
        assert_eq!(s.document(Origin::Jellyfin).unwrap()["version"], 1);
        assert!(s.prefers_720());
        assert!(s.advance(&mut stage).is_err());
    }
    install(&s);
    assert!(s.recover().is_none());
    assert_eq!(s.document(Origin::Jellyfin).unwrap()["version"], 2);
    assert!(s.prefers_720());
    s.restore().unwrap();
    assert_eq!(s.document(Origin::Jellyfin).unwrap()["version"], 1);
    assert!(s.prefers_720());
    s.uninstall();
    assert!(s.document(Origin::Jellyfin).is_err() && s.restore().is_err() && !s.prefers_720());
    assert!(s.read(SELECT, 3 * BLOCK).iter().all(|b| *b == 0));
    install(&s);
    assert!(!s.prefers_720());
}

#[test]
fn alternate_sound_survives_a_replacement_but_not_removal() {
    let s = catalog();
    s.set_audio(true);
    install(&s);
    assert!(!s.alternate_audio());
    s.set_audio(true);
    install(&s);
    s.restore().unwrap();
    assert!(s.alternate_audio());
    s.uninstall();
    install(&s);
    assert!(!s.alternate_audio());
}

#[test]
fn wrong_catalog_and_incomplete_copy_never_replace_the_active_package() {
    let s = catalog();
    install(&s);
    let mut stage = s.begin(false).unwrap();
    assert!(!s.advance(&mut stage).unwrap());
    s.ram.put_word(SLOT[1] + 4, 0);
    for _ in 0..6 {
        assert!(!s.advance(&mut stage).unwrap());
    }
    assert!(s.advance(&mut stage).is_err());
    assert_eq!(s.version(), 1);
    put(&s.ram, CATALOG + 2 * BLOCK, &s.record(SLOT[0]).unwrap());
    assert!(s.begin(false).is_err());
    put(&s.ram, CATALOG, &catalog().record(CATALOG).unwrap());
    assert!(s.begin(false).is_err());
    s.ram.put_word(CATALOG, u32::MAX);
    assert!(s.begin(false).is_err());
    assert_eq!(s.document(Origin::Jellyfin).unwrap()["version"], 1);
}

#[test]
fn damaged_active_version_recovers_only_a_verified_copy() {
    let s = catalog();
    install(&s);
    install(&s);
    s.ram.put_word(SLOT[1], u32::MAX);
    assert!(s.recover().is_some());
    assert_eq!(s.version(), 1);
    put(&s.ram, SLOT[0], b"truncated");
    assert!(s.recover().is_some());
    assert_eq!(s.version(), 0);
}

#[test]
fn page_cannot_supply_privileges_and_manifest_permissions_are_exact() {
    let mut doc = json!({"html":"x","script":"x","css":"x","library":true});
    assert!(valid_document(doc.to_string().as_bytes(), Origin::Page, 0).is_err());
    doc.as_object_mut().unwrap().remove("library");
    assert_eq!(
        valid_document(doc.to_string().as_bytes(), Origin::Page, 0).unwrap()["library"],
        false
    );
    doc["manifest"] =
        serde_json::from_str(include_str!("../../../../apps/jellyfin/v1.json")).unwrap();
    doc["manifest"]["permissions"] = json!(["filesystem"]);
    assert!(valid_document(doc.to_string().as_bytes(), Origin::Jellyfin, 1).is_err());
    assert!(valid_document(doc.to_string().as_bytes(), Origin::Page, 0).is_err());
}
