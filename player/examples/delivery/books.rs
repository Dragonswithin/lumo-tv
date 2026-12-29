// SPDX-License-Identifier: GPL-2.0-or-later
//! The audiobooks of lab/player_books.py: one file with marks, and one for each chapter. The place in
//! them has to survive a new look at the server, which keeps it for each file alone.
use super::listen::{names, play};
use lumo_player::{
    jellyfin::Jellyfin,
    library::{Item, Library},
    pages::Queue,
};
use std::time::Duration;

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// For each chapter its place, and whether it was heard.
fn state(chapters: &[Item]) -> Vec<(u64, bool)> {
    let one = |item: &Item| (item.position.as_secs(), item.is_seen);
    chapters.iter().map(one).collect()
}

pub fn check(library: &mut Jellyfin) {
    let folders = library.home().expect("home").folders;
    // The other library with books has only one to read.
    assert!(!names(&folders).contains(&"Reading"));
    let books = folders.iter().find(|folder| folder.name == "Books");
    let shelf = library.list(&books.expect("books").id).expect("authors");
    assert_eq!(names(&shelf), ["Ada Reed", "Loose One", "Loose Two"]);
    let author = library.list(&shelf[0].id).expect("author");
    assert_eq!(names(&author), ["Harbor Lights", "Long Road"]);
    let harbor = library.list(&author[0].id).expect("book in one file");
    assert_eq!(names(&harbor), ["Arrival", "The Keeper", "Departure"]);
    let lengths: Vec<_> = harbor.iter().map(|item| item.length.as_secs()).collect();
    assert_eq!(lengths, [310, 200, 390]);
    // By their names, Dusk would be the second one.
    let road = library.list(&author[1].id).expect("book in three files");
    assert_eq!(names(&road), ["Dawn", "Noon", "Dusk"]);
    assert_eq!(road[1].artist.as_deref(), Some("Ada Reed"));
    // These have no tags, but the top of a library is no book.
    let loose = library.list(&shelf[1].id).expect("loose book");
    assert_eq!(names(&loose), ["Loose One"]);

    // Over the border of a chapter in the file, which is no border for the sound.
    let queue = |items: &[Item], at, from| Queue {
        at,
        from: seconds(from),
        ..Queue::new(items, None).expect("chapters")
    };
    let far = |title: &'static str, at: u64| {
        move |film: &lumo_line::player::Film| film.title == title && film.position >= seconds(at)
    };
    let titles = play(
        library,
        queue(&harbor, 1, 180),
        Duration::ZERO,
        "marks",
        far("Departure", 15),
    );
    assert_eq!(titles, ["The Keeper", "Departure"]);
    let harbor = library.list(&author[0].id).expect("again");
    let place = state(&harbor);
    assert!((15..18).contains(&place[2].0) && !place[2].1, "{place:?}");
    assert_eq!(place[..2], [(0, true), (0, true)]);

    // Over the border of two files.
    let titles = play(
        library,
        queue(&road, 0, 640),
        Duration::ZERO,
        "files",
        far("Noon", 20),
    );
    assert_eq!(titles, ["Dawn", "Noon"]);
    // The server forgets the first five minutes of a file, but not which one it was.
    let road = library.list(&author[1].id).expect("again");
    assert_eq!(state(&road), [(0, true), (0, false), (0, false)]);
    let at = Queue::resume(&road).expect("a place").at;
    assert_eq!(at, 1);
    play(
        library,
        queue(&road, 1, 0),
        seconds(330),
        "later",
        far("Noon", 340),
    );
    let begun = library.home().expect("home").begun;
    assert_eq!(names(&begun), ["Long Road", "Harbor Lights"]);
    let road = library.list(&begun[0].id).expect("from the first page");
    let queue = Queue::resume(&road).expect("a place");
    assert_eq!((queue.at, queue.songs.len()), (1, 3));
    assert!((340..343).contains(&queue.from.as_secs()));
    let found = library.search("harbor").expect("search");
    assert_eq!(names(&found), ["Harbor Lights"]);
    library.sign_out().expect("sign out");
}
