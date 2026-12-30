// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::sample::Sample;

const VISIT: &str = "aaaa0000aaaa0000aaaa0000aaaa0000";

fn page(parent: &str, offset: usize) -> Value {
    json!({"VISIT":VISIT, "SEQ":1, "OP":"LIST", "REF":parent, "OFFSET":offset, "LIMIT":20})
}

fn search(parent: &str, query: &str) -> Value {
    json!({"VISIT":VISIT, "SEQ":2, "OP":"SEARCH", "REF":parent, "QUERY":query, "OFFSET":0, "LIMIT":8})
}

fn token<'a>(page: &'a Value, name: &str) -> &'a str {
    page["ROWS"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["NAME"] == name)
        .unwrap()["REF"]
        .as_str()
        .unwrap()
}

fn title(reference: &str) -> Value {
    json!({"VISIT":VISIT, "SEQ":3, "OP":"TITLE", "REF":reference})
}

#[test]
fn catalog_browses_signed_in_sources_and_rechecks_membership() {
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 4096);
    let source = token(&root, "Jellyfin");
    assert_eq!(root["ROWS"][0]["FLAGS"], json!(["LIST", "SEARCH"]));
    assert_eq!(root["ROWS"].as_array().unwrap().len(), 1);
    assert!(!root.to_string().contains(crate::sample::SERVER));
    let home = catalog.read(&mut library, false, &page(source, 0), 4096);
    let shelf = token(&home, "Continue Watching");
    let page = catalog.read(&mut library, false, &page(shelf, 0), 4096);
    let reference = token(&page, "Blue Hour");
    let ask = title(reference);
    let details = catalog.read(&mut library, false, &ask, 4096);
    assert_eq!(details["STATE"], "TITLE");
    assert_eq!(details["ROW"]["REF"], reference);
    assert_eq!(details["ROW"]["DURATION_MS"], 92 * 60_000);
    assert_eq!(details["ROW"]["RESUME_MS"], 43 * 60_000);
    assert!(details["ABOUT"].as_str().unwrap().contains("ferry"));
    let id = catalog
        .recheck(
            &mut library,
            false,
            reference,
            page["LIST"].as_str(),
            |_, queue, at| {
                assert!(queue.len() >= 2);
                Ok(queue[at].id.clone())
            },
        )
        .unwrap();
    assert_ne!(id, reference);
    assert!(!page.to_string().contains(&id));
    assert!(!details.to_string().contains(&id));
    assert_eq!(
        catalog.recheck(
            &mut library,
            false,
            reference,
            home["LIST"].as_str(),
            |_, _, _| Ok(())
        ),
        Err(UNAVAILABLE)
    );
    library.mark(&id, true).unwrap();
    assert_eq!(
        catalog.read(&mut library, false, &ask, 4096),
        json!({"STATE":UNAVAILABLE})
    );
}

#[test]
fn catalog_limits_escaped_bytes_and_keeps_references_stable() {
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 4096);
    let home = catalog.read(
        &mut library,
        false,
        &page(token(&root, "Jellyfin"), 0),
        4096,
    );
    let films = token(&home, "Films");
    let short = catalog.read(&mut library, false, &page(films, 0), 700);
    assert!(short.to_string().len() <= 700);
    let next = short["NEXT_OFFSET"].as_u64().unwrap() as usize;
    assert_eq!(next, short["ROWS"].as_array().unwrap().len());
    assert!((1..20).contains(&next));
    let second = catalog.read(&mut library, false, &page(films, next), 4096);
    let long = catalog.read(&mut library, false, &page(films, 0), 16384);
    assert_eq!(long["ROWS"].as_array().unwrap().len(), 20);
    assert_eq!(short["LIST"], second["LIST"]);
    assert_eq!(short["LIST"], long["LIST"]);
    assert_eq!(short["ROWS"][0], long["ROWS"][0]);
    assert_eq!(second["ROWS"][0], long["ROWS"][next]);
    let last = catalog.read(&mut library, false, &page(films, 5000), 4096);
    assert_eq!(last["ROWS"], json!([]));
    assert!(last["NEXT_OFFSET"].is_null());
}

#[test]
fn catalog_search_is_bound_to_source_phone_visit_and_access() {
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 4096);
    let source = token(&root, "Jellyfin");
    let found = catalog.read(&mut library, false, &search(source, "blue hour"), 4096);
    let reference = token(&found, "Blue Hour");
    assert_eq!(
        catalog.read(&mut library, false, &search(reference, "blue"), 4096)["STATE"],
        UNAVAILABLE
    );
    assert_eq!(
        catalog.read(&mut library, true, &page("ROOT", 0), 4096)["ROWS"],
        json!([])
    );
    assert_eq!(
        catalog.read(&mut library, true, &search(source, "blue"), 4096)["STATE"],
        UNAVAILABLE
    );
    let ask = title(reference);
    assert_eq!(
        Catalog::default().read(&mut library, false, &ask, 4096)["STATE"],
        STALE
    );
    library.sign_out().unwrap();
    assert_eq!(
        catalog.read(&mut library, false, &ask, 4096)["STATE"],
        UNAVAILABLE
    );
    let mut changed = ask;
    changed["VISIT"] = "bbbb0000bbbb0000bbbb0000bbbb0000".into();
    assert_eq!(
        catalog.read(&mut library, false, &changed, 4096)["STATE"],
        STALE
    );
}

#[test]
fn catalog_keeps_eight_lists_and_only_their_latest_two_hundred_rows() {
    let mut catalog = Catalog::default();
    let path = Path::Search(Source::Jellyfin, "first".into());
    let items = (0..201)
        .map(|n| Item::new(n.to_string(), Kind::Film, format!("Film {n}")))
        .collect();
    let source = Rows::items(items);
    let list = catalog.list(path.clone()).unwrap();
    let first = source.page(list, 0, 20, 4096).unwrap();
    let zero = token(&first, "Film 0");
    let one = token(&first, "Film 1");
    for offset in (20..200).step_by(20) {
        source.page(list, offset, 20, 4096).unwrap();
    }
    source.page(list, 0, 1, 4096).unwrap();
    source.page(list, 200, 1, 4096).unwrap();
    assert_eq!(list.refs.len(), REFERENCES);
    assert!(matches!(catalog.lookup(one, None), Err(STALE)));
    assert!(catalog.lookup(zero, None).is_ok());
    for n in 1..8 {
        catalog
            .list(Path::Search(Source::Jellyfin, n.to_string()))
            .unwrap();
    }
    assert_eq!(catalog.list(path).unwrap().id, first["LIST"]);
    catalog.list(Path::Root).unwrap();
    assert!(matches!(catalog.lookup(zero, None), Err(STALE)));
}

#[test]
fn catalog_filters_controls_bounds_unicode_and_omits_locations() {
    let mut catalog = Catalog::default();
    let list = catalog.list(Path::Source(Source::Immich)).unwrap();
    let mut photo = Item::new("server-id".into(), Kind::Photo, "\u{202e}🌦\"\n".repeat(100));
    photo.note = Some("https://example.invalid/photos/test".into());
    photo.artist = Some("/some/path".into());
    photo.art = Some("server-art-id".into());
    let items = vec![photo; 8];
    let rows = Rows::items(items);
    let page = rows.page(list, 0, 8, 3800).unwrap();
    assert!(page.to_string().len() <= 3800);
    assert_ne!(page["ROWS"][0]["REF"], page["ROWS"][1]["REF"]);
    let row = &page["ROWS"][0];
    assert_eq!(row["NAME"].as_str().unwrap(), "🌦\"".repeat(48));
    assert_eq!(row["SUBTITLE"], "");
    let title = rows::title(
        &mut Sample::default(),
        &rows.items[0],
        row["REF"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(title["ABOUT"], "");
    assert!(!title.to_string().contains("server"));
}

#[test]
fn catalog_counts_shelves_inside_the_final_offset() {
    let mut catalog = Catalog::default();
    let list = catalog.list(Path::Source(Source::Jellyfin)).unwrap();
    let folders = (0..MOST_ITEMS)
        .map(|i| Item::new(i.to_string(), Kind::Folder, format!("Folder {i}")))
        .collect();
    let rows = Rows::home(Home {
        added: vec![Item::new("first".into(), Kind::Film, "First".into())],
        folders,
        ..Home::default()
    });
    let almost = rows.page(list, 4998, 1, 4096).unwrap();
    assert_eq!(almost["NEXT_OFFSET"], 4999);
    let last = rows.page(list, 4999, 20, 4096).unwrap();
    assert_eq!(last["ROWS"].as_array().unwrap().len(), 1);
    assert_eq!(last["ROWS"][0]["NAME"], "Folder 4998");
    assert!(last["NEXT_OFFSET"].is_null());
    let empty = rows.page(list, 5000, 20, 4096).unwrap();
    assert_eq!(empty["ROWS"], json!([]));
    assert!(empty["NEXT_OFFSET"].is_null());
}

#[test]
fn catalog_rechecks_hidden_people_before_asking_for_their_photos() {
    let photo_owner = "pp-0c9d1c70-e0f3-4b5d-831b-a5725ef81b12";
    assert_eq!(
        crate::immich::visible_parent(photo_owner).as_deref(),
        Some("pm-people")
    );
    assert!(crate::immich::visible_parent("pm-recent").is_none());
    let path = Path::Folder(Source::Immich, vec![photo_owner.into()]);
    assert!(matches!(
        path.load(&mut Sample::default(), None),
        Err(UNAVAILABLE)
    ));
}
