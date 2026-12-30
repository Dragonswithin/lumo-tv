// SPDX-License-Identifier: GPL-2.0-or-later
//! Walk the same lists as the TV inside lab/large_music.py. Only the private
//! loopback server exists here. Neither credentials nor media IDs are printed.
use lumo_player::{
    immich::Immich,
    jellyfin::Jellyfin,
    library::{Item, Kind, Library, Login, Special},
    servers::Servers,
    subsonic::Subsonic,
};
use std::{collections::HashSet, sync::Arc, time::Instant};

// Player requests Connection: close every time. No other client runs during
// the walk, so the namespace's active TCP opens count the requests without
// a proxy, a log of URLs or any instrumentation inside Player.
fn calls() -> usize {
    let counts = std::fs::read_to_string("/proc/net/snmp").expect("private network counters");
    let mut tcp = counts.lines().filter(|line| line.starts_with("Tcp:"));
    let field = tcp
        .next()
        .unwrap()
        .split_whitespace()
        .position(|name| name == "ActiveOpens")
        .unwrap();
    tcp.next()
        .unwrap()
        .split_whitespace()
        .nth(field)
        .unwrap()
        .parse()
        .unwrap()
}

fn measure(name: &str, get: impl FnOnce() -> Vec<Item>) -> Vec<Item> {
    let before = calls();
    let start = Instant::now();
    let list = get();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{name}: {} rows, {} calls, {ms:.2} ms",
        list.len(),
        calls() - before
    );
    list
}

fn walk(library: &mut Servers, name: &str, kind: Kind, expected: usize) {
    let id = format!("sm-{name}");
    let groups = measure(name, || library.list(&id).expect("letters"));
    assert!(groups.iter().all(|row| row.kind == Kind::Folder));
    let first = groups.iter().find(|row| row.name == "R").expect("R");
    let sample = measure(&format!("{name} R"), || library.list(&first.id).expect("R"));
    assert!(!sample.is_empty() && sample.iter().all(|row| row.kind == kind));
    let back = measure(&format!("{name} Back"), || library.list(&id).expect("Back"));
    assert!(groups == back);
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut pending: Vec<_> = groups
        .iter()
        .filter(|row| row.id != first.id)
        .cloned()
        .collect();
    pending.extend(sample);
    let mut visited = HashSet::new();
    while let Some(row) = pending.pop() {
        if row.kind == Kind::Folder {
            assert!(visited.insert(row.id.clone()), "duplicate folder");
            pending.extend(library.list(&row.id).expect("letter or part"));
        } else {
            assert_eq!(row.kind, kind);
            assert!(ids.insert(row.id), "duplicate ID");
            assert!(names.insert(row.name), "duplicate name");
        }
    }
    assert_eq!(ids.len(), expected);
    println!("{name}: {} distinct entries", ids.len());
}

fn main() {
    assert_eq!(
        std::env::var("LUMO_TEST_LIBRARY").as_deref(),
        Ok("isolated")
    );
    let count: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut password = String::new();
    std::io::stdin()
        .read_line(&mut password)
        .expect("temporary login");
    let roots = Arc::new(rustls::RootCertStore::empty());
    let mut library = Servers::new(
        Jellyfin::new("lumo-test".into(), roots.clone()),
        Subsonic::new(roots.clone()),
        Immich::new(roots),
    );
    library
        .sign_in_special(
            Special::Music,
            &Login {
                address: "127.0.0.1".into(),
                name: "admin".into(),
                password: password.trim_end_matches('\n').into(),
            },
        )
        .expect("Navidrome sign-in");
    let folders = measure("Music", || library.home().expect("home").folders);
    assert!(
        folders
            .iter()
            .any(|row| row.id == "sm-songs" && row.name == "Random Songs")
    );
    walk(&mut library, "albums", Kind::Album, count);
    walk(&mut library, "artists", Kind::Artist, count / 2);
    let songs = measure("Random Songs", || library.list("sm-songs").expect("songs"));
    assert_eq!(songs.len(), 56);
    assert!(songs.iter().all(|item| item.kind == Kind::Song));
}
