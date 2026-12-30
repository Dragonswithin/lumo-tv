// SPDX-License-Identifier: GPL-2.0-or-later
//! Music with a clock that the test says itself, and once with the whole path from the sample to the
//! socket of the TV.
use super::*;
use crate::{library::Library, sample::Sample};

const S: i64 = 1_000_000;

fn sec(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The songs of this album: 221, 252, 178 and 320 s.
fn album(at: usize) -> Queue {
    let mut sample = Sample::default();
    let id = sample.search("Low Water").unwrap().remove(0).id;
    let mut queue = Queue::new(&sample.list(&id).unwrap(), None).unwrap();
    queue.at = at;
    queue
}

fn events(music: &mut Music) -> Vec<Event> {
    std::iter::from_fn(|| music.next_event()).collect()
}

fn saves(events: &[Event]) -> Vec<(Moment, u64)> {
    let save = |event: &Event| match event {
        Event::Save(moment, position) => Some((*moment, position.as_secs())),
        _ => None,
    };
    events.iter().filter_map(save).collect()
}

/// Which songs it has asked for, and whether each is for later.
fn asked(music: &Music, events: &[Event]) -> Vec<(usize, u64, bool)> {
    let song = |event: &Event| match event {
        Event::Song {
            id, from, ahead, ..
        } => {
            let at = music.queue.songs.iter().position(|song| song.id == *id);
            Some((at.unwrap(), from.as_secs(), *ahead))
        }
        _ => None,
    };
    events.iter().filter_map(song).collect()
}

/// The same for all events until now.
fn asked_now(music: &mut Music) -> Vec<(usize, u64, bool)> {
    let events = events(music);
    asked(music, &events)
}

fn say(music: &mut Music, kind: Kind, at: i64, now: Instant) {
    let message = Message::new(music.number(), kind, at);
    music.hear(&message, now);
}

fn send(music: &mut Music, kind: Kind, at: i64) {
    let message = Message::new(music.number(), kind, at);
    music.packet(message);
}

/// One that somebody has heard for a second.
fn begun(at: usize, now: Instant) -> Music {
    let mut music = Music::new(album(at), 7, 4, now);
    assert_eq!(music.film().state, State::Opening);
    send(&mut music, Kind::Start, 0);
    say(&mut music, Kind::Clock, S, now);
    assert_eq!(music.film().state, State::Plays);
    let events = events(&mut music);
    assert_eq!(asked(&music, &events), [(at, 0, false)]);
    assert_eq!(saves(&events), [(Moment::Begins, 1)]);
    music
}

#[test]
fn an_album_is_one_stream_and_the_server_hears_of_each_song() {
    let now = Instant::now();
    let mut music = begun(2, now);
    let first = music.film().item;
    assert!(music.film().seekable);
    assert_eq!(music.film().next.as_deref(), Some("The Long Way Round"));
    // The next song is asked for once, and not too early.
    say(&mut music, Kind::Clock, 157 * S, now);
    let before = events(&mut music);
    assert_eq!(asked(&music, &before), []);
    say(&mut music, Kind::Clock, 158 * S, now);
    say(&mut music, Kind::Clock, 159 * S, now);
    let soon = events(&mut music);
    assert_eq!(asked(&music, &soon), [(3, 0, true)]);
    music.ready();
    send(&mut music, Kind::SoundEnd, 178 * S);
    let border = events(&mut music);
    assert!(matches!(border[..], [Event::Follow { number: 7, at }] if at == 178 * S));
    // Its data is there, but the TV still plays the one before.
    send(&mut music, Kind::Frame, 178 * S);
    say(&mut music, Kind::Clock, 177 * S, now);
    assert_eq!(music.film().title, "Tide Table");
    say(&mut music, Kind::Clock, 180 * S, now);
    let film = music.film().clone();
    assert_eq!(
        (&*film.title, film.position),
        ("The Long Way Round", sec(2))
    );
    assert_eq!((film.length, film.next), (Some(sec(320)), None));
    assert_eq!(music.song(), Some(3));
    assert_ne!(music.film().item, first);
    let turned = events(&mut music);
    assert_eq!(saves(&turned), [(Moment::Ends, 178), (Moment::Begins, 0)]);
    // Only the last song has an end for the TV.
    send(&mut music, Kind::SoundEnd, 498 * S);
    let end = events(&mut music);
    assert!(matches!(&end[..], [Event::Wire(m)] if m.kind == Kind::SoundEnd && m.pts == 498 * S));
    say(&mut music, Kind::Clock, 498 * S, now);
    assert!(!music.done);
    say(&mut music, Kind::Clock, 498 * S + S / 4, now);
    let over = events(&mut music);
    assert_eq!(saves(&over), [(Moment::Ends, 320)]);
    assert!(matches!(
        over.last(),
        Some(Event::Over { finished: true, .. })
    ));
}

#[test]
fn a_song_that_does_not_open_is_left_out() {
    let now = Instant::now();
    let mut music = begun(1, now);
    say(&mut music, Kind::Clock, 240 * S, now);
    send(&mut music, Kind::SoundEnd, 252 * S);
    music.refused("gone");
    let tried = events(&mut music);
    assert_eq!(asked(&music, &tried), [(2, 0, true), (3, 0, true)]);
    music.ready();
    assert!(matches!(events(&mut music)[..], [Event::Follow { .. }]));
    say(&mut music, Kind::Clock, 253 * S, now);
    assert_eq!(music.film().title, "The Long Way Round");

    // Nothing else opens. What plays goes on to its end, and that is no failure.
    let mut music = begun(0, now);
    say(&mut music, Kind::Clock, 220 * S, now);
    send(&mut music, Kind::SoundEnd, 221 * S);
    for _ in 0..MISSES {
        assert!(!music.done && music.is_ahead());
        music.refused("gone");
    }
    assert!(!music.is_ahead());
    say(&mut music, Kind::Clock, 222 * S, now);
    let over = events(&mut music);
    assert!(matches!(
        over[over.len() - 2],
        Event::Tell(News::Nothing(None))
    ));
    // The first one of all is different: there is nothing to hear.
    let mut music = Music::new(album(0), 1, 0, now);
    music.refused("gone");
    let over = events(&mut music);
    let why =
        |event: &Event| matches!(event, Event::Tell(News::Nothing(Some(why))) if why == "gone");
    assert!(over.iter().any(why));
}

#[test]
fn next_and_previous_go_through_the_list() {
    let now = Instant::now();
    let mut music = begun(1, now);
    music.order(Order::Next, now);
    let next = events(&mut music);
    assert_eq!(saves(&next), [(Moment::Ends, 1)]);
    assert_eq!(asked(&music, &next), [(2, 0, false)]);
    let film = music.film().clone();
    assert_eq!((&*film.title, film.state), ("Tide Table", State::Opening));
    assert_eq!((film.taken, music.number()), (5, 8));
    // A clock of the stream before says nothing about this one.
    music.hear(&Message::new(7, Kind::Clock, 9 * S), now);
    assert_eq!(music.film().state, State::Opening);
    send(&mut music, Kind::Start, 0);
    say(&mut music, Kind::Clock, 30 * S, now);
    events(&mut music);
    for (at, position) in [(2, 0), (1, 0), (0, 0), (0, 0)] {
        music.order(Order::Previous, now);
        let back = events(&mut music);
        assert_eq!(asked(&music, &back), [(at, position, false)]);
    }
    music.choose(3, now);
    let last = events(&mut music);
    assert_eq!(asked(&music, &last), [(3, 0, false)]);
    music.choose(4, now);
    assert!(events(&mut music).is_empty());
    music.order(Order::Next, now);
    let over = events(&mut music);
    assert!(matches!(
        over.last(),
        Some(Event::Over { finished: true, .. })
    ));
}

#[test]
fn a_pause_holds_the_place_and_asks_for_nothing() {
    let now = Instant::now();
    let mut music = begun(2, now);
    say(&mut music, Kind::Clock, 100 * S, now);
    events(&mut music);
    music.order(Order::Pause, now);
    say(&mut music, Kind::Held, 165 * S, now);
    say(&mut music, Kind::Held, 165 * S, now + sec(1));
    music.tick(now + sec(3600));
    let held = events(&mut music);
    assert_eq!(saves(&held), [(Moment::Paused, 100), (Moment::Paused, 165)]);
    assert!(asked(&music, &held).is_empty());
    let wire: Vec<_> = held
        .iter()
        .filter(|e| matches!(e, Event::Wire(_)))
        .collect();
    assert!(matches!(wire[..], [Event::Wire(m)] if m.kind == Kind::Pause));
    // The server has closed the connection by now. The same place opens again, but only once.
    let current = music.number();
    music.interrupted(current.wrapping_sub(1), now + sec(3600));
    assert!(events(&mut music).is_empty());
    music.interrupted(current, now + sec(3600));
    let again = events(&mut music);
    assert_eq!(asked(&music, &again), [(2, 165, false)]);
    send(&mut music, Kind::Start, 165 * S);
    say(&mut music, Kind::Held, 165 * S, now + sec(3601));
    assert_eq!(music.film().state, State::Paused);
    music.order(Order::Play, now + sec(3602));
    music.broken("lost", now + sec(3602));
    assert!(music.done);
}

#[test]
fn a_seek_leaves_what_was_opened_for_later() {
    let now = Instant::now();
    let mut music = begun(2, now);
    say(&mut music, Kind::Clock, 170 * S, now);
    music.ready();
    events(&mut music);
    music.order(Order::Seek(sec(10)), now);
    let back = events(&mut music);
    assert_eq!(asked(&music, &back), [(2, 10, false)]);
    assert!(!music.is_ahead());
    send(&mut music, Kind::Start, 10 * S);
    say(&mut music, Kind::Clock, 9 * S, now);
    assert_eq!(music.film().state, State::Opening);
    say(&mut music, Kind::Clock, 11 * S, now);
    let film = music.film();
    assert_eq!((film.position, film.taken), (sec(11), 5));
    let heard = events(&mut music);
    assert_eq!(saves(&heard), [(Moment::Begins, 11), (Moment::Plays, 11)]);
    // Beyond the end is the end, and the song still has something to play.
    music.order(Order::Seek(sec(9999)), now);
    let end = events(&mut music);
    assert_eq!(asked(&music, &end), [(2, 177, false)]);
}

#[test]
fn tags_that_are_wrong_about_the_length_stop_nothing() {
    let now = Instant::now();
    let mut music = begun(2, now);
    // The tag says 178 s. The sound goes on, and so does the data.
    for at in 170..190 {
        say(&mut music, Kind::Clock, at * S, now + sec(at as u64));
        assert!(music.accepts(&Message::new(7, Kind::Frame, (at + 1) * S)));
        assert!(!music.accepts(&Message::new(7, Kind::Frame, (at + 2) * S)));
        music.tick(now + sec(at as u64));
    }
    assert_eq!(music.film().position, sec(178));
    music.ready();
    send(&mut music, Kind::SoundEnd, 190 * S);
    say(&mut music, Kind::Clock, 191 * S, now + sec(191));
    assert_eq!(music.film().position, sec(1));
    // The next one is much shorter than it says. The one after it does not come too late for that.
    let mut music = begun(1, now);
    send(&mut music, Kind::SoundEnd, 5 * S);
    let events = events(&mut music);
    assert_eq!(asked(&music, &events), [(2, 0, true)]);
}

#[test]
fn music_that_does_not_move_ends_with_a_reason() {
    let now = Instant::now();
    let mut music = Music::new(album(0), 1, 0, now);
    music.tick(now + sec(29));
    assert!(!music.done);
    music.tick(now + STUCK);
    assert!(music.done);
    // A clock that stops a little before the end is no reason to complain.
    let mut music = begun(3, now);
    send(&mut music, Kind::SoundEnd, 2 * S);
    music.tick(now + PATIENCE);
    let over = events(&mut music);
    assert!(matches!(
        over.last(),
        Some(Event::Over { finished: true, .. })
    ));
}

#[test]
fn an_album_goes_to_the_tv_without_a_gap() {
    use crate::{feed::song::Song, playback::Program, transport::Transport};
    use lumo_line::cast::media::Link;
    use std::os::unix::net::UnixStream;

    let mut sample = Sample::default();
    let id = sample.search("Second Wind").unwrap().remove(0).id;
    let mut songs = sample.list(&id).unwrap();
    // The sample is silent for as long as it says, and nobody has to wait for that.
    let mut transport = Transport::new().unwrap();
    let (movie, base) = UnixStream::pair().unwrap();
    let mut base = Link::new(base).unwrap();
    songs.truncate(2);
    let queue = Queue::new(&songs, None).unwrap();
    let begin = Instant::now();
    transport
        .start(movie, Program::Music(queue), begin)
        .unwrap();
    let mut frames: Vec<i64> = Vec::new();
    let (mut starts, mut end) = (0, None);
    let mut titles: Vec<String> = Vec::new();
    let mut is_over = false;
    while !is_over {
        assert!(
            begin.elapsed() < sec(30),
            "stuck after {} frames",
            frames.len()
        );
        transport.run(Instant::now());
        while let Some(event) = transport.next_event() {
            match event {
                Event::Song {
                    number, id, from, ..
                } => {
                    let song = Song::open(&mut sample, &id, from, number);
                    transport.loaded_song(number, song);
                }
                Event::Save(moment, position) => sample.report(moment, position).unwrap(),
                Event::Tell(News::Film(film)) if titles.last() != Some(&film.title) => {
                    titles.push(film.title);
                }
                Event::Over { finished, .. } => is_over = finished,
                _ => {}
            }
        }
        // The end closes the connection.
        while let Ok(Some(message)) = base.take() {
            match message.kind {
                Kind::Start => starts += 1,
                Kind::Frame => frames.push(message.pts),
                Kind::SoundEnd => end = Some(message.pts),
                _ => {}
            }
        }
        // It plays as fast as the data comes.
        let at = end.map_or(*frames.last().unwrap_or(&0), |end| end + S);
        let clock = Message::new(1, Kind::Clock, at);
        if transport.playing().is_some() {
            base.send(&clock).unwrap();
            base.flush().unwrap();
        }
    }
    assert_eq!(
        (starts, titles),
        (1, vec!["Kite Season".into(), "Upstairs".into()])
    );
    // A frame lasts 21333⅓ µs, and the border between the songs is no exception.
    let steps = frames.windows(2).map(|pair| pair[1] - pair[0]);
    assert!(
        steps
            .into_iter()
            .all(|step| (21_333..=21_334).contains(&step))
    );
    let seconds = end.unwrap() as f64 / S as f64;
    assert!((seconds - (205. + 187.)).abs() < 0.1, "{seconds}");
    assert!(
        songs
            .iter()
            .all(|song| sample.item(&song.id).unwrap().is_seen)
    );
}

/// "The Salt Road" is one file with three chapters, and "Long Winter" three files.
fn book(name: &str) -> Queue {
    let mut sample = Sample::default();
    let home = sample.home().unwrap().folders;
    let shelf = home.iter().find(|folder| folder.name == "Books").unwrap();
    let books = sample.list(&shelf.id).unwrap();
    let book = books.iter().find(|book| book.name == name).unwrap();
    Queue::new(&sample.list(&book.id).unwrap(), None).unwrap()
}

#[test]
fn absolute_zero_stays_in_this_chapter_and_old_controls_expire_on_change() {
    let now = Instant::now();
    let queue = Queue {
        at: 1,
        from: sec(2),
        ..book("The Salt Road")
    };
    let mut music = Music::new(queue, 7, 0, now);
    let first = music.film().item;
    music.order(Order::SeekHere(Duration::ZERO), now);
    assert_eq!(music.song(), Some(1));
    assert_eq!(music.film().position, Duration::ZERO);
    assert_eq!(music.film().item, first);
    music.order(Order::Next, now);
    let second = music.film().item;
    assert!(second > first);
    music.order(Order::Previous, now);
    assert_eq!(music.song(), Some(1));
    assert!(music.film().item > second);
}

#[test]
fn chapters_in_one_file_need_no_other_stream() {
    let now = Instant::now();
    let queue = Queue {
        at: 1,
        from: sec(2_360),
        ..book("The Salt Road")
    };
    let mut music = Music::new(queue, 7, 0, now);
    // The file begins 1830 s before this chapter.
    assert_eq!(asked_now(&mut music), [(1, 4_190, false)]);
    let film = music.film().clone();
    assert_eq!(
        (film.kind, film.position),
        (player::Content::Chapter, sec(2_360))
    );
    assert_eq!(
        (&*film.title, &*film.about),
        ("The Narrows", "Ines Hart · The Salt Road")
    );
    send(&mut music, Kind::Start, 4_190 * S);
    say(&mut music, Kind::Clock, 4_190 * S, now);
    assert_eq!(music.film().state, State::Opening);
    say(&mut music, Kind::Clock, 4_191 * S, now);
    assert_eq!(saves(&events(&mut music)), [(Moment::Begins, 4_191)]);
    say(&mut music, Kind::Clock, 4_203 * S, now);
    let film = music.film().clone();
    assert_eq!(
        (&*film.title, film.position, film.next),
        ("Landfall", sec(3), None)
    );
    let border = events(&mut music);
    assert_eq!((asked(&music, &border), saves(&border)), (vec![], vec![]));
    assert!(
        border
            .iter()
            .any(|event| matches!(event, Event::Tell(News::Film(_))))
    );
    // Ten seconds back lead into the chapter before, and the next ones too.
    music.order(Order::Seek(Duration::ZERO), now);
    let film = music.film().clone();
    assert_eq!(
        (&*film.title, film.position, film.taken),
        ("The Narrows", sec(2_363), 1)
    );
    let back = events(&mut music);
    assert_eq!(asked(&music, &back), [(1, 4_193, false)]);
    assert_eq!(saves(&back), [(Moment::Ends, 4_203)]);
    // Somebody who stops now has heard Landfall last.
    music.order(Order::Stop, now);
    let landfall = music.queue.songs[2].id.clone();
    assert!(matches!(events(&mut music).last(),
        Some(Event::Over { id, position, finished: false }) if *id == landfall && *position == sec(3)));
}

#[test]
fn the_beginning_of_a_book_has_nothing_before_it() {
    let now = Instant::now();
    let mut music = Music::new(book("The Salt Road"), 7, 0, now);
    send(&mut music, Kind::Start, 0);
    say(&mut music, Kind::Clock, 5 * S, now);
    events(&mut music);
    music.order(Order::Seek(Duration::ZERO), now);
    assert_eq!(asked_now(&mut music), [(0, 0, false)]);
    assert_eq!(music.film().title, "Cast Off");
    // From further in, zero is the beginning of the chapter and nothing else.
    music.choose(1, now);
    send(&mut music, Kind::Start, 0);
    say(&mut music, Kind::Clock, (1_830 + 20) * S, now);
    events(&mut music);
    music.order(Order::Seek(Duration::ZERO), now);
    assert_eq!(asked_now(&mut music), [(1, 1_830, false)]);
    // Nobody has heard anything of this one.
    let mut other = Music::new(book("The Salt Road"), 9, 0, now);
    other.order(Order::Stop, now);
    let events = events(&mut other);
    assert!(matches!(events.last(), Some(Event::Over { id, .. }) if id.is_empty()));
}

#[test]
fn chapters_in_many_files_follow_like_songs() {
    let now = Instant::now();
    let mut music = Music::new(book("Long Winter"), 7, 0, now);
    send(&mut music, Kind::Start, 0);
    say(&mut music, Kind::Clock, 1_481 * S, now);
    assert_eq!(asked_now(&mut music), [(0, 0, false), (1, 0, true)]);
    music.ready();
    send(&mut music, Kind::SoundEnd, 1_500 * S);
    say(&mut music, Kind::Clock, 1_502 * S, now);
    let film = music.film().clone();
    assert_eq!((&*film.title, film.position), ("Thaw", sec(2)));
    let border = events(&mut music);
    assert_eq!(saves(&border), [(Moment::Ends, 1_500), (Moment::Begins, 0)]);
}

#[test]
fn usb_samples_have_the_same_lead_limit_as_compressed_frames() {
    let music = begun(0, Instant::now());
    for kind in [Kind::Frame, Kind::Sound] {
        let at = music.heard + micros(AHEAD);
        assert!(music.accepts(&Message::new(music.number(), kind, at)));
        assert!(!music.accepts(&Message::new(music.number(), kind, at + 1)));
    }
    assert!(music.accepts(&Message::new(music.number(), Kind::SoundEnd, 4 * S)));
}
