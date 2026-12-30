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
    assert_eq!(short["ROWS"][0]["REF"], long["ROWS"][0]["REF"]);
    assert_eq!(second["ROWS"][0]["REF"], long["ROWS"][next]["REF"]);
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
    assert_eq!(row["SUBTITLE"], "/some/path");
    let title = rows::title(
        &mut Sample::default(),
        &rows.items[0],
        row["REF"].as_str().unwrap(),
        true,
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

#[derive(Default)]
struct Songs {
    reads: usize,
    changed: bool,
}

const ALBUM: &str = "00000000000000000000000000000001";

impl Library for Songs {
    fn identity(&self) -> Account {
        Account::SignedIn {
            server: "Sample".into(),
            user: "Viewer".into(),
        }
    }
    fn list(&mut self, id: &str) -> Result<Vec<Item>> {
        assert_eq!(id, ALBUM);
        self.reads += 1;
        let name = if self.changed { "Replacement" } else { "Song" };
        Ok((0..MOST_ITEMS)
            .map(|i| Item {
                artist: Some("Test Artist".into()),
                album: Some("Test Album".into()),
                length: Duration::from_secs(190),
                ..Item::new(
                    format!("{:032x}", i + if self.changed { 10000 } else { 2 }),
                    Kind::Song,
                    format!("{name} {i}"),
                )
            })
            .collect())
    }
    fn account(&mut self) -> Result<Account> {
        unreachable!()
    }
    fn servers(&mut self) -> Result<Vec<crate::library::Server>> {
        unreachable!()
    }
    fn sign_in(&mut self, _: &str) -> Result<()> {
        unreachable!()
    }
    fn sign_out(&mut self) -> Result<()> {
        unreachable!()
    }
    fn home(&mut self) -> Result<Home> {
        unreachable!()
    }
    fn title(&mut self, _: &str) -> Result<crate::library::Title> {
        unreachable!()
    }
    fn search(&mut self, _: &str) -> Result<Vec<Item>> {
        unreachable!()
    }
    fn open(&mut self, _: &crate::library::Wish) -> Result<crate::library::Data> {
        unreachable!()
    }
    fn song(&mut self, _: &str, _: Duration) -> Result<crate::library::Song> {
        unreachable!()
    }
    fn subtitles(&mut self, _: &str, _: u32) -> Result<String> {
        unreachable!()
    }
    fn report(&mut self, _: crate::library::Moment, _: Duration) -> Result<()> {
        unreachable!()
    }
}

fn album() -> (Catalog, String) {
    let mut catalog = Catalog {
        visit: VISIT.into(),
        ..Catalog::default()
    };
    let reference = random_id().unwrap();
    catalog
        .list(Path::Source(Source::Jellyfin))
        .unwrap()
        .remember(reference.clone(), Key::Item(Kind::Album, ALBUM.into(), 0));
    (catalog, reference)
}

#[test]
fn catalog_snapshot_five_thousand_songs() {
    let cap = 16_384 - 160;
    for cached in [false, true] {
        let (mut catalog, album) = album();
        let mut server = Songs::default();
        let mut times = Vec::new();
        let mut list = None;
        for offset in (0..MOST_ITEMS).step_by(20) {
            let request = page(&album, offset);
            let start = Instant::now();
            let reply = if cached {
                catalog.read(&mut server, false, &request, cap)
            } else {
                // Control: load the complete directory for every window,
                // as before snapshots and on the oversize fallback.
                let path = Path::Folder(Source::Jellyfin, vec![ALBUM.into()]);
                let rows = path.load(&mut server, None).unwrap();
                rows.page(catalog.list(path).unwrap(), offset, 20, cap)
                    .unwrap()
            };
            times.push(start.elapsed().as_micros());
            assert_eq!(reply["STATE"], "PAGE");
            assert_eq!(
                reply["LIST"],
                *list.get_or_insert_with(|| reply["LIST"].clone())
            );
            let rows = reply["ROWS"].as_array().unwrap();
            assert_eq!(rows.len(), 20);
            assert_eq!(rows[0]["NAME"], format!("Song {offset}"));
            assert_eq!(rows[19]["NAME"], format!("Song {}", offset + 19));
            assert_eq!(
                reply["NEXT_OFFSET"],
                json!((offset + 20 < MOST_ITEMS).then_some(offset + 20))
            );
        }
        assert_eq!(server.reads, if cached { 1 } else { 250 });
        let first = times[0];
        times.sort_unstable();
        eprintln!(
            "catalog 5000 songs, 250 pages of 20, snapshot={cached}, list reads={}, page us first={first} median={} p95={} max={}",
            server.reads, times[124], times[237], times[249]
        );
    }
}

#[test]
fn catalog_snapshot_holds_order_refreshes_at_zero_and_rechecks_live() {
    let (mut catalog, album) = album();
    let mut server = Songs::default();
    let first = catalog.read(&mut server, false, &page(&album, 0), 16384);
    let song = token(&first, "Song 0");
    server.changed = true;
    let next = catalog.read(&mut server, false, &page(&album, 20), 16384);
    assert_eq!(next["ROWS"][0]["NAME"], "Song 20");
    assert_eq!(server.reads, 1);
    assert_eq!(
        catalog.read(&mut server, false, &title(song), 4096)["STATE"],
        UNAVAILABLE
    );
    assert_eq!(server.reads, 2);
    let fresh = catalog.read(&mut server, false, &page(&album, 0), 16384);
    assert_eq!(fresh["LIST"], first["LIST"]);
    assert_eq!(fresh["ROWS"][0]["NAME"], "Replacement 0");
    assert_eq!(server.reads, 3);
    let before = Instant::now() - Duration::from_secs(59);
    catalog.snapshot.as_mut().unwrap().touched = before;
    let deadline = catalog.expiry().unwrap();
    catalog.read(&mut server, false, &page(&album, 20), 16384);
    assert!(catalog.expiry().unwrap() > deadline);
    catalog.expire(deadline);
    assert!(catalog.snapshot.is_some());
    catalog.expire(catalog.expiry().unwrap());
    assert!(catalog.snapshot.is_none());
    catalog.read(&mut server, false, &page(&album, 40), 16384);
    assert_eq!(server.reads, 4);
    catalog.read(&mut server, false, &page("ROOT", 0), 16384);
    catalog.read(&mut server, false, &page(&album, 60), 16384);
    assert_eq!(server.reads, 5);
}

#[test]
fn catalog_snapshot_oversize_falls_back_to_one_window() {
    let mut song = Item::new("x".repeat(80), Kind::Song, "🌦".repeat(96));
    song.artist = Some("🎵".repeat(96));
    let rows = Rows::items(vec![song; MOST_ITEMS]);
    assert!(rows.snapshot(ALBUM, Instant::now()).is_none());
    let mut catalog = Catalog::default();
    let list = catalog.list(Path::Source(Source::Music)).unwrap();
    let tail = rows.page(list, 4999, 20, 4096).unwrap();
    assert_eq!(tail["ROWS"].as_array().unwrap().len(), 1);
    assert!(tail["NEXT_OFFSET"].is_null());
}

#[test]
fn catalog_names_keep_slashes_and_only_location_words_leave_descriptions() {
    let mut catalog = Catalog::default();
    let list = catalog.list(Path::Source(Source::Music)).unwrap();
    let mut song = Item::new("media".into(), Kind::Song, "Up \\ Down / Live\n".into());
    song.artist = Some("The /Players \\ Band".into());
    song.note =
        Some("Before https://example.invalid/path and /mnt/album or C:\\music after".into());
    let rows = Rows::items(vec![song]);
    let shown = rows
        .snapshot(ALBUM, Instant::now())
        .unwrap()
        .page(list, 0, 20, 4096)
        .unwrap();
    let row = &shown["ROWS"][0];
    assert_eq!(row["NAME"], "Up \\ Down / Live");
    assert_eq!(row["SUBTITLE"], "The /Players \\ Band");
    let title = rows::title(&mut Sample::default(), &rows.items[0], "reference", true).unwrap();
    assert_eq!(title["ROW"]["NAME"], row["NAME"]);
    assert_eq!(title["ROW"]["SUBTITLE"], row["SUBTITLE"]);
    assert_eq!(title["ABOUT"], "Before and or after");
}

fn select(page: &Value, name: &str, mode: &str) -> Value {
    json!({"VERSION":1, "OP":"PLAY", "VISIT":VISIT, "SEQ":4, "LIST":page["LIST"],
        "REF":token(page, name), "MODE":mode})
}

#[test]
fn catalog_play_film_needs_the_matching_presented_page_and_one_action() {
    use crate::pages::{Effect, Visit};
    use lumo_line::{
        page::{Choice, Order, Page, Value as PageValue},
        player,
    };
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let mut visit = Visit::new(8);
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 3936);
    let find = search(token(&root, "Jellyfin"), "Blue Hour");
    let found = catalog.read(&mut library, false, &find, 3936);
    let play = select(&found, "Blue Hour", "RESUME");
    let row = &found["ROWS"][0];
    assert_eq!(row["FLAGS"], json!(["TITLE", "PLAY", "RESUME"]));
    let opened = catalog.play(&mut library, false, &play, &mut visit);
    assert_eq!(opened["STATE"], "OPEN");
    assert_eq!(opened["ROW"], 0);
    assert_eq!(opened["ACTION"], "RESUME");
    let page = opened["PAGE"].as_str().unwrap();
    assert!(page.starts_with("title.phone-"));
    let address = player::address(8, page);
    let choose = Order::Choose {
        page: address.clone(),
        row: "resume".into(),
        choice: Choice::Action,
    };
    assert!(visit.request(&mut library, &choose, false).is_err());
    let open = Order::Page(address.clone());
    assert!(visit.request(&mut library, &open, true).is_err());
    let reply = visit.request(&mut library, &open, false).unwrap();
    assert_eq!(reply.effect, Effect::None);
    let view = Page::read(&reply.lines, &address).unwrap();
    assert_eq!(view.rows[0].value, PageValue::Action);
    assert_eq!(view.rows[0].id, "resume");
    assert!(visit.offer().is_none());
    assert!(visit.request(&mut library, &choose, true).is_err());
    let effect = visit.request(&mut library, &choose, false).unwrap().effect;
    let Effect::Play(start) = effect else {
        panic!()
    };
    assert_eq!(start.title.item.name, "Blue Hour");
    assert_eq!(start.from.as_secs(), 43 * 60);
    assert!(visit.request(&mut library, &choose, false).is_err());
    let after = visit.request(&mut library, &open, false).unwrap();
    assert_eq!(
        Page::read(&after.lines, &address).unwrap().rows[0].value,
        PageValue::Leave
    );
}

#[test]
fn catalog_rejects_an_expired_film_position_before_replacing_playback() {
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let mut staging = Visit::new(8);
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 16224);
    let find = search(token(&root, "Jellyfin"), "Blue Hour");
    let found = catalog.read(&mut library, false, &find, 16224);
    let play = select(&found, "Blue Hour", "RESUME");
    assert!(found["ROWS"][0]["RESUME_MS"].is_number());
    // The film stays in search results after its last bookmark is cleared.
    let id = library.search("Blue Hour").unwrap().remove(0).id;
    library.mark(&id, false).unwrap();
    assert_eq!(
        catalog.play(&mut library, false, &play, &mut staging),
        json!({"STATE":UNAVAILABLE})
    );
    assert!(staging.pending_phone.is_none());
    let start = select(&found, "Blue Hour", "START");
    assert_eq!(
        catalog.play(&mut library, false, &start, &mut staging)["STATE"],
        "OPEN"
    );
}

#[test]
fn catalog_play_checks_membership_authority_and_cancellation() {
    use crate::pages::Visit;
    use lumo_line::{page::Order, player};
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let mut visit = Visit::new(8);
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 4096);
    let home = catalog.read(
        &mut library,
        false,
        &page(token(&root, "Jellyfin"), 0),
        4096,
    );
    let shelf = catalog.read(
        &mut library,
        false,
        &page(token(&home, "Continue Watching"), 0),
        4096,
    );
    let mut play = select(&shelf, "Blue Hour", "START");
    let open = catalog.play(&mut library, false, &play, &mut visit);
    let page = Order::Page(player::address(8, open["PAGE"].as_str().unwrap()));
    visit.cancel_phone();
    assert!(visit.request(&mut library, &page, false).is_err());
    assert_eq!(
        catalog.play(&mut library, true, &play, &mut visit)["STATE"],
        UNAVAILABLE
    );
    play["LIST"] = home["LIST"].clone();
    assert_eq!(
        catalog.play(&mut library, false, &play, &mut visit)["STATE"],
        UNAVAILABLE
    );
    play["LIST"] = shelf["LIST"].clone();
    let id = catalog
        .recheck(
            &mut library,
            false,
            play["REF"].as_str().unwrap(),
            None,
            |_, items, index| Ok(items[index].id.clone()),
        )
        .unwrap();
    library.mark(&id, true).unwrap();
    assert_eq!(
        catalog.play(&mut library, false, &play, &mut visit)["STATE"],
        UNAVAILABLE
    );
}

#[test]
fn catalog_play_music_preserves_the_whole_queue_after_a_later_offset() {
    use crate::pages::{Effect, Visit};
    use lumo_line::{
        page::{Choice, Order},
        player,
    };
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let mut visit = Visit::new(8);
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 4096);
    let found = catalog.read(
        &mut library,
        false,
        &search(token(&root, "Jellyfin"), "Low Water"),
        4096,
    );
    let songs = catalog.read(
        &mut library,
        false,
        &page(token(&found, "Low Water"), 1),
        4096,
    );
    let mut play = select(&songs, "Harbor Wall", "RESUME");
    assert_eq!(
        catalog.play(&mut library, false, &play, &mut visit)["STATE"],
        UNAVAILABLE
    );
    play["MODE"] = "START".into();
    let open = catalog.play(&mut library, false, &play, &mut visit);
    assert_eq!(open["ACTION"], "START");
    let page = player::address(8, open["PAGE"].as_str().unwrap());
    visit
        .request(&mut library, &Order::Page(page.clone()), false)
        .unwrap();
    let choose = Order::Choose {
        page,
        row: "start".into(),
        choice: Choice::Action,
    };
    let Effect::Music(queue) = visit.request(&mut library, &choose, false).unwrap().effect else {
        panic!()
    };
    assert_eq!(queue.at, 1);
    assert_eq!(queue.songs[0].name, "Morning Ferry");
    assert_eq!(queue.songs[2].name, "Tide Table");
    assert_eq!(queue.songs.len(), 4);
}

#[test]
fn catalog_play_wire_flags_follow_the_transport() {
    let mut item = Item::new("media".into(), Kind::Photo, "Photo".into());
    item.art = Some("art".into());
    let mut catalog = Catalog::default();
    let list = catalog.list(Path::Source(Source::Immich)).unwrap();
    let rows = Rows::items(vec![item.clone(), item.clone()]);
    let snapshot = rows.snapshot(&list.id, Instant::now()).unwrap();
    let radio = snapshot.page(list, 1, 8, 3936).unwrap();
    let wifi = snapshot.page(list, 1, 20, 16224).unwrap();
    assert_eq!(radio["ROWS"][0]["REF"], wifi["ROWS"][0]["REF"]);
    assert_eq!(snapshot.page(list, 1, 8, 3936).unwrap(), radio);
    assert_eq!(radio["ROWS"][0]["FLAGS"], json!(["TITLE", "PLAY"]));
    assert_eq!(wifi["ROWS"][0]["FLAGS"], json!(["TITLE", "PLAY", "ART"]));
    assert_eq!(
        rows::title(&mut Sample::default(), &item, "x", true).unwrap()["ROW"]["FLAGS"],
        radio["ROWS"][0]["FLAGS"]
    );
    assert_eq!(
        rows::title(&mut Sample::default(), &item, "x", false).unwrap()["ROW"]["FLAGS"],
        wifi["ROWS"][0]["FLAGS"]
    );
}

#[test]
fn catalog_art_rechecks_live_visibility_and_omits_identifiers() {
    const CAP: usize = 34 * 1024 - 160;
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 16224);
    let sources = catalog.read(
        &mut library,
        false,
        &page(token(&root, "Jellyfin"), 0),
        16224,
    );
    let watching = catalog.read(
        &mut library,
        false,
        &page(token(&sources, "Continue Watching"), 0),
        16224,
    );
    let reference = token(&watching, "Blue Hour");
    let art = json!({"VERSION":1,"VISIT":VISIT,"SEQ":4,"OP":"ART","REF":reference});
    assert_eq!(
        catalog.read(&mut library, false, &art, 3936)["STATE"],
        UNAVAILABLE
    );
    let picture = catalog.read(&mut library, false, &art, CAP);
    assert_eq!(picture["STATE"], "ART");
    assert_eq!(picture.as_object().unwrap().len(), 2);
    let jpeg = picture["JPEG"].as_str().unwrap();
    assert!(jpeg.starts_with("/9j/") && jpeg.len() <= 32 * 1024 && jpeg.len().is_multiple_of(4));
    let id = library.search("Blue Hour").unwrap().remove(0).id;
    library.mark(&id, true).unwrap();
    assert_eq!(
        catalog.read(&mut library, false, &art, CAP),
        json!({"STATE":UNAVAILABLE})
    );
    for cap in [3936, 16224] {
        assert_eq!(
            catalog.read(&mut library, false, &title(reference), cap),
            json!({"STATE":UNAVAILABLE})
        );
    }
}

#[test]
fn a_disconnected_mount_invalidates_only_its_own_lists() {
    let mut library = Sample::default();
    let mut catalog = Catalog::default();
    let root = catalog.read(&mut library, false, &page("ROOT", 0), 4096);
    let movies = catalog.read(
        &mut library,
        false,
        &search(token(&root, "Jellyfin"), "blue hour"),
        4096,
    );
    let film = token(&movies, "Blue Hour");
    let drive = Path::Source(Source::Usb);
    catalog
        .list(drive)
        .unwrap()
        .remember("drive".into(), Key::Item(Kind::Folder, "u-0".into(), 0));
    catalog.usb = Some(Usb {
        reader: Box::new(Sample::default()),
        home: Home::default(),
    });
    let movie = catalog.dispatch(&title(film));
    assert!(!movie.uses_usb());
    catalog.finish(movie);
    let mut lost = catalog.dispatch(&page("drive", 0));
    assert!(lost.uses_usb());
    lost.forget_usb();
    catalog.finish(lost);
    assert!(!catalog.uses_usb());
    assert!(catalog.lookup("drive", None).is_err());
    assert!(catalog.snapshot.is_some());
    assert_eq!(
        catalog.read(&mut library, false, &title(film), 4096)["STATE"],
        "TITLE"
    );
}
