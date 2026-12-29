// SPDX-License-Identifier: GPL-2.0-or-later
//! The songs of lab/player_music.py: every list of them, one album from its first sound to the end
//! and a jump into its last song.
//!
//! `play` is the TV: it takes the frames as fast as they come and says with its clock that all of
//! them were heard. lab/player_music.py listens to the files that it leaves.
use lumo_line::cast::media::{Kind, Link, Message};
use lumo_line::player::{News, Order};
use lumo_player::{
    feed::song::Song,
    jellyfin::Jellyfin,
    library::{Item, Library},
    pages::Queue,
    playback::{Event, Program},
    transport::Transport,
};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

const SECOND: i64 = 1_000_000;

fn names(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.name.as_str()).collect()
}

pub fn check(library: &mut Jellyfin) {
    let folders = library.home().expect("home").folders;
    let music = folders.iter().find(|folder| folder.name == "Music");
    let lists = library.list(&music.expect("music").id).expect("lists");
    assert_eq!(names(&lists), ["Artists", "Albums", "Songs"]);
    let mut list = |id: &str| library.list(id).expect("list");
    let [artists, albums, songs] = [0, 1, 2].map(|at| list(&lists[at].id));
    // The server sorts without the article.
    assert_eq!(names(&artists), ["The Lanterns", "Nora Vale"]);
    assert_eq!(names(&albums), ["Paper Maps", "The Tides"]);
    assert_eq!(albums[1].artist.as_deref(), Some("The Lanterns"));
    assert_eq!(songs.len(), 7);
    assert!(songs.iter().any(|song| song.name == "Street"));
    let band = list(&artists[0].id);
    assert_eq!(names(&band), ["The Tides", "Songs"]);
    // Their part in a song of somebody else counts too.
    let of_band = list(&band[1].id);
    assert_eq!(
        names(&of_band),
        ["Unfolded", "Low", "Broken", "Middle", "High"]
    );
    // Two discs, and between them a file that got lost after the server had read it.
    let tides = list(&albums[1].id);
    assert_eq!(names(&tides), ["Low", "Broken", "Middle", "High"]);
    let seconds: Vec<_> = tides.iter().map(|song| song.length.as_secs()).collect();
    assert_eq!(seconds, [8, 3, 7, 9]);
    assert_eq!(tides[0].album.as_deref(), Some("The Tides"));
    let evening = folders.iter().find(|folder| folder.name == "Playlists");
    let evening = list(&evening.expect("playlists").id);
    assert_eq!(names(&list(&evening[0].id)), ["High", "Unfolded"]);
    let found = library.search("tides").expect("search");
    assert_eq!(names(&found), ["The Tides"]);

    let titles = play(library, &tides, 0, Duration::ZERO, "album");
    assert_eq!(titles, ["Low", "Middle", "High"]);
    // The server begins five seconds before the end at the latest. Nobody may hear that.
    let titles = play(library, &tides, 3, Duration::from_millis(6500), "jump");
    assert_eq!(titles, ["High"]);
    let after = library.list(&albums[1].id).expect("list again");
    let heard: Vec<_> = after.iter().map(|song| song.is_seen).collect();
    assert_eq!(heard, [true, false, true, true]);
    assert!(library.home().expect("home").begun.is_empty());
    library.sign_out().expect("sign out");
}

/// Play this song and all after it. What comes is in `NAME.aac`, and its times in `NAME.times`.
fn play(
    library: &mut Jellyfin,
    songs: &[Item],
    at: usize,
    to: Duration,
    name: &str,
) -> Vec<String> {
    let mut queue = Queue::new(songs, None).expect("songs");
    queue.at = at;
    let mut transport = Transport::new().unwrap();
    let (player, tv) = UnixStream::pair().unwrap();
    let mut tv = Link::new(tv).unwrap();
    let begin = Instant::now();
    transport
        .start(player, Program::Music(queue), begin)
        .unwrap();
    if !to.is_zero() {
        transport.order(Order::Seek(to), begin);
    }
    let mut sound = std::fs::File::create(format!("{name}.aac")).unwrap();
    let mut times: Vec<String> = Vec::new();
    let (mut starts, mut last, mut end) = (0, 0, None);
    let (mut titles, mut borders): (Vec<String>, _) = (Vec::new(), Vec::new());
    let mut is_over = false;
    while !is_over {
        assert!(begin.elapsed() < Duration::from_secs(20), "{name} is stuck");
        transport.run(Instant::now());
        while let Some(event) = transport.next_event() {
            match event {
                Event::Song {
                    number, id, from, ..
                } => {
                    let song = Song::open(library, &id, from, number);
                    transport.loaded_song(number, song);
                }
                Event::Save(moment, position) => {
                    library.report(moment, position).expect("report");
                }
                Event::Tell(News::Film(film)) if titles.last() != Some(&film.title) => {
                    titles.push(film.title);
                    borders.push(last);
                }
                Event::Over { finished, .. } => is_over = finished,
                _ => {}
            }
        }
        while let Ok(Some(message)) = tv.take() {
            match message.kind {
                Kind::Start => starts += 1,
                Kind::Frame => {
                    last = message.pts;
                    times.push(message.pts.to_string());
                    sound.write_all(&message.data).unwrap();
                }
                Kind::SoundEnd => end = Some(message.pts),
                _ => {}
            }
        }
        if let Some(playing) = transport.playing() {
            let at = end.map_or(last, |end| end + SECOND);
            let clock = Message::new(playing.number(), Kind::Clock, at);
            tv.send(&clock).unwrap();
            tv.flush().unwrap();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(starts, 1);
    times.push(end.expect("an end").to_string());
    std::fs::write(format!("{name}.times"), times.join("\n")).unwrap();
    titles
}
