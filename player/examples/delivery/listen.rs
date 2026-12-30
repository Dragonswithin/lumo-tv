// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV for `music`, `books` and `navidrome`: it takes the frames of a list as fast as they come and says with its
//! clock that all of them were heard.
use lumo_line::cast::media::{Kind, Link, Message};
use lumo_line::player::{Film, News, Order};
use lumo_player::{
    feed::song::Song,
    library::{Item, Library},
    pages::Queue,
    playback::{Event, Program},
    transport::Transport,
};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

const SECOND: i64 = 1_000_000;

pub fn names(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.name.as_str()).collect()
}

/// Play from here on, or after a jump to that place, until `is_enough` or the end of the list. The
/// sound is in NAME.aac and NAME.pcm, with one record per frame in NAME.times and NAME.sizes.
/// The answer is what the screen has shown.
pub fn play(
    library: &mut dyn Library,
    queue: Queue,
    to: Duration,
    name: &str,
    is_enough: impl Fn(&Film) -> bool,
) -> Vec<String> {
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
    let mut stereo = std::fs::File::create(format!("{name}.pcm")).unwrap();
    let mut sizes = Vec::new();
    let mut times: Vec<String> = Vec::new();
    let (mut starts, mut last, mut end) = (0, 0, None);
    let mut titles: Vec<String> = Vec::new();
    let mut is_over = false;
    let mut is_stopping = false;
    while !is_over {
        assert!(begin.elapsed() < Duration::from_secs(30), "{name} is stuck");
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
                }
                Event::Over { finished, .. } => is_over = finished || is_stopping,
                _ => {}
            }
        }
        while let Ok(Some(message)) = tv.take() {
            match message.kind {
                Kind::Start => starts += 1,
                Kind::Frame | Kind::Sound => {
                    last = message.pts;
                    times.push(message.pts.to_string());
                    if message.kind == Kind::Sound {
                        sizes.push(message.data.len().to_string());
                        stereo.write_all(&message.data).unwrap();
                    } else {
                        sizes.push("0".into());
                        sound.write_all(&message.data).unwrap();
                    }
                }
                Kind::SoundEnd => end = Some(message.pts),
                _ => {}
            }
        }
        if let Some(playing) = transport.playing() {
            let at = end.map_or(last, |end| end + SECOND);
            let clock = Message::new(playing.number(), Kind::Clock, at);
            if !is_stopping && is_enough(playing.film()) {
                is_stopping = true;
                transport.order(Order::Stop, Instant::now());
            } else {
                tv.send(&clock).unwrap();
                tv.flush().unwrap();
            }
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    assert_eq!(starts, 1);
    std::fs::write(format!("{name}.sizes"), sizes.join("\n")).unwrap();
    times.extend(end.map(|end| end.to_string()));
    std::fs::write(format!("{name}.times"), times.join("\n")).unwrap();
    titles
}
