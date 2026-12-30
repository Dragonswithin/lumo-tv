// SPDX-License-Identifier: GPL-2.0-or-later
//! Count actual Jellyfin requests. A playlist can contain 5,000 songs
//! even though the Songs shelf offers a random selection at this size.
use super::*;
use crate::jellyfin::Jellyfin;
use crate::logins::tests::Room;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const PLAYLIST: &str = "abba0000000000000000000000000000";
const SERVER: &str = "aaaa0000000000000000000000000000";

fn reply(path: &str, counts: &[AtomicUsize; 3]) -> Value {
    if path == "/System/Info/Public" {
        counts[0].fetch_add(1, Relaxed);
        return json!({"Id":SERVER});
    }
    let (call, query) = path.split_once('?').unwrap();
    if call == format!("/Items/{PLAYLIST}") {
        counts[1].fetch_add(1, Relaxed);
        return json!({"Id":PLAYLIST,"Name":"All tracks","Type":"Playlist"});
    }
    assert_eq!(call, "/Items");
    assert!(query.starts_with(&format!("ParentId={PLAYLIST}&")));
    let number = |key: &str| -> usize {
        query
            .split('&')
            .find_map(|s| s.strip_prefix(key))
            .unwrap()
            .parse()
            .unwrap()
    };
    let first = number("StartIndex=");
    let end = (first + number("Limit=")).min(MOST_ITEMS);
    counts[2].fetch_add(1, Relaxed);
    let items: Vec<_> = (first..end)
        .map(|i| json!({"Id":format!("{i:032x}"),"Name":format!("Song {i}"),"Type":"Audio"}))
        .collect();
    json!({"Items":items,"StartIndex":first,"TotalRecordCount":MOST_ITEMS})
}

#[test]
fn jellyfin_playlist_http_reads_stop_after_the_first_window() {
    let host = TcpListener::bind("127.0.0.1:0").unwrap();
    let room = Room::new("playlist-http");
    let [place, ..] = room.places();
    place
        .save(&json!({
            "address":format!("http://{}",host.local_addr().unwrap()),"server":SERVER,
            "name":"Test","device":"b".repeat(32),"user_id":"c".repeat(32),
            "user":"Guest","token":"d".repeat(32)
        }))
        .unwrap();
    let mut library = Jellyfin::saved(place, rustls::RootCertStore::empty().into()).unwrap();
    let counts = [const { AtomicUsize::new(0) }; 3];
    let reads = || counts.each_ref().map(|n| n.load(Relaxed));
    let (stop, until_done) = std::io::pipe().unwrap();
    std::thread::scope(|scope| {
        let _stop_on_return = until_done;
        scope.spawn(|| {
            loop {
                let ready = lumo_line::wait(&[host.as_fd(), stop.as_fd()], Duration::from_secs(10))
                    .unwrap();
                if !ready[0] {
                    return;
                }
                let (mut socket, _) = host.accept().unwrap();
                let mut lines = BufReader::new(&socket).lines().map_while(|l| l.ok());
                let request = lines.next().unwrap();
                lines.find(|line| line.is_empty()).unwrap();
                let path = request
                    .strip_prefix("GET ")
                    .unwrap()
                    .split_once(' ')
                    .unwrap()
                    .0;
                let body = reply(path, &counts).to_string();
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });

        // Measure a full list once, including the one-time identity check.
        // Reloading it for every window cost (1 + 20) * 250 = 5,250 GETs
        // for an already active session. Avoid repeating that work here.
        assert_eq!(library.list(PLAYLIST).unwrap().len(), MOST_ITEMS);
        assert_eq!(reads(), [1, 1, 20]);
        let mut catalog = Catalog {
            visit: SERVER.into(),
            ..Catalog::default()
        };
        let reference = random_id().unwrap();
        catalog
            .list(Path::Source(Source::Jellyfin))
            .unwrap()
            .remember(
                reference.clone(),
                Key::Item(Kind::Folder, PLAYLIST.into(), 0),
            );
        for offset in (0..MOST_ITEMS).step_by(20) {
            let request =
                json!({"VISIT":SERVER,"OP":"LIST","REF":reference,"OFFSET":offset,"LIMIT":20});
            let page = catalog.read(&mut library, false, &request, 16_384 - 160);
            assert_eq!(page["STATE"], "PAGE");
            let rows = page["ROWS"].as_array().unwrap();
            assert_eq!(rows.len(), 20);
            assert_eq!(rows[0]["NAME"], format!("Song {offset}"));
            assert_eq!(rows[19]["NAME"], format!("Song {}", offset + 19));
            assert_eq!(reads(), [1, 2, 40]);
        }
    });
}
