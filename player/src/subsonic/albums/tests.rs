// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::{immich::Immich, jellyfin::Jellyfin, library::Library, pages::Visit, servers::Servers};
use lumo_line::{
    page::{Order, Page, Row, Value},
    player,
};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    thread,
};

const START: usize = 16900;
const S: usize = 2289;

#[derive(Default)]
struct Counts {
    calls: AtomicUsize,
    blocks: AtomicUsize,
    connections: AtomicUsize,
}

fn host(count: usize, delay: Duration) -> (Servers, Arc<Counts>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let calls = Arc::new(Counts::default());
    let recorded = calls.clone();
    thread::spawn(move || {
        for stream in listener.incoming().take(3).flatten() {
            recorded.connections.fetch_add(1, Relaxed);
            let counts = recorded.clone();
            thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                loop {
                    let mut head = String::new();
                    while !head.ends_with("\r\n\r\n") {
                        if !matches!(reader.read_line(&mut head), Ok(n) if n > 0) {
                            return;
                        }
                    }
                    let path = head.split_whitespace().nth(1).unwrap();
                    let body = if path.starts_with("/rest/getAlbumList2?") {
                        counts.calls.fetch_add(1, Relaxed);
                        let field = |key| {
                            path.split('&')
                                .find_map(|s| s.strip_prefix(key))
                                .unwrap()
                                .parse::<usize>()
                                .unwrap()
                        };
                        let offset = field("offset=");
                        let size = field("size=");
                        if size == STEP {
                            counts.blocks.fetch_add(1, Relaxed);
                        }
                        thread::sleep(delay);
                        let rows: Vec<_> = (offset..count).take(size).map(|i| {
                            let initial = if count == 12000 { i * 26 / count }
                                else if i < START { i * 18 / START }
                                else if i < START + S { 18 }
                                else {19 + (i - START - S) * 7 / (count - START - S)};
                            let label = format!("{} {i}", char::from(b'A' + initial as u8));
                            json!({"id":i.to_string(),"name":label,"artist":"Test","coverArt":i.to_string()})
                        }).collect();
                        json!({"status":"ok","albumList2":{"album":rows}})
                    } else if path.starts_with("/rest/getAlbum?") {
                        json!({"status":"ok","album":{"song":[{"id":"first","title":"One"},{"id":"second","title":"Two"}]}})
                    } else {
                        assert!(path.starts_with("/rest/ping?"));
                        json!({"status":"ok"})
                    };
                    let data = json!({"subsonic-response": body}).to_string();
                    if write!(
                        reader.get_mut(),
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{data}",
                        data.len()
                    )
                    .is_err()
                    {
                        return;
                    }
                }
            });
        }
    });
    let roots = Arc::new(RootCertStore::empty());
    let mut music = Subsonic::new(roots.clone());
    music
        .sign_in(&Login {
            address,
            name: "test".into(),
            password: "test".into(),
        })
        .unwrap();
    let library = Servers::new(
        Jellyfin::new("test".into(), roots.clone()),
        music,
        Immich::new(roots),
    );
    (library, calls)
}

#[test]
fn tv_visits_each_of_twelve_thousand_albums_exactly_once() {
    let (mut library, counts) = host(12000, Duration::ZERO);
    let mut titles = Vec::new();
    for letter in library.browse("sm-albums").unwrap() {
        for row in library.browse(&letter.id).unwrap() {
            if row.kind == Kind::Folder {
                titles.extend(
                    library
                        .browse(&row.id)
                        .unwrap()
                        .into_iter()
                        .map(|entry| entry.id),
                );
            } else {
                titles.push(row.id);
            }
        }
    }
    assert_eq!(titles.len(), 12000);
    assert!(
        titles
            .iter()
            .enumerate()
            .all(|(i, id)| *id == format!("sb-{i}"))
    );
    assert_eq!(counts.connections.load(Relaxed), 3);
    library.leave_browse();
}

fn opens(row: &Row) -> &str {
    let Value::Page { id, .. } = &row.value else {
        panic!()
    };
    id
}

#[test]
fn the_first_albums_precede_the_tail_and_back_keeps_the_same_group() {
    let (mut library, counts) = host(22579, Duration::from_millis(250));
    let mut visit = Visit::new(9);
    let mut page = |name: &str| {
        let addr = player::address(9, name);
        let response = visit
            .request(&mut library, &Order::Page(addr.clone()), false)
            .unwrap();
        Page::read(&response.lines, &addr).unwrap()
    };
    let opened = Instant::now();
    let letters = page("list.sm-albums");
    // Simulate time spent moving from the top of the index to S.
    thread::sleep(Duration::from_secs(2));
    let letter = letters.rows.iter().find(|r| r.title == "S").unwrap();
    let warming = opened.elapsed();
    let before = counts.calls.load(Relaxed);
    let start = Instant::now();
    let first = page(opens(letter));
    let early = start.elapsed();
    let started = counts.blocks.load(Relaxed);
    assert_eq!(first.rows.len(), CHANCE);
    let last = opens(first.rows.last().unwrap());
    let groups = page(last);
    let full = start.elapsed();
    let loaded = counts.calls.load(Relaxed);
    let blocks = counts.blocks.load(Relaxed);
    eprintln!(
        "22579 albums, 250 ms per reply, letter index + navigation {warming:?} ({before} requests), first {early:?}, all {full:?}, {} further requests ({blocks} blocks), {} connections",
        loaded - before,
        counts.connections.load(Relaxed)
    );
    assert!(started < blocks);
    let mut ids: Vec<_> = first
        .rows
        .iter()
        .take(FIRST)
        .map(|row| row.id.clone())
        .collect();
    for group in &groups.rows {
        let rows = page(opens(group));
        ids.extend(rows.rows.into_iter().map(|row| row.id));
    }
    assert_eq!(ids.len(), S);
    assert!(
        ids.iter()
            .enumerate()
            .all(|(i, id)| *id == format!("sb-{}", i + START))
    );
    let group = opens(&groups.rows[3]);
    let row = page(group).rows[7].clone();
    assert!(!row.art.is_empty());
    assert_eq!(page(opens(&row)).rows[0].title, "Play");
    let back = Instant::now();
    assert_eq!(page(group).rows[7], row);
    assert_eq!(page(opens(letter)), first);
    assert_eq!(counts.calls.load(Relaxed), loaded);
    eprintln!(
        "Back + first group {:?}, zero further list requests",
        back.elapsed()
    );
    visit.leave(&mut library);
}
