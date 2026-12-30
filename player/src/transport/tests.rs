// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::library::{Library, Moment};
use crate::pages::{Queue, Start};
use crate::sample::Sample;
use lumo_line::cast::media::{Kind, Message};
use lumo_line::player::State;

fn say(peer: &mut Link, number: u32, kind: Kind, ms: i64) {
    assert!(peer.send(&Message::new(number, kind, ms * 1000)).unwrap());
}

#[test]
fn back_from_a_moving_or_paused_film_saves_once_before_the_song_begins() {
    for pause in [false, true] {
        let mut library = Sample::default();
        let film = library.search("Blue Hour").unwrap().remove(0);
        let title = library.title(&film.id).unwrap();
        let start = Start {
            video_only: false,
            title,
            from: Duration::ZERO,
            selected: Selection::default(),
        };
        let now = Instant::now();
        let mut tv = Transport::new().unwrap();
        let (socket, peer) = UnixStream::pair().unwrap();
        let mut screen = Link::new(peer).unwrap();
        tv.start(socket, start, now).unwrap();
        assert!(matches!(tv.next_event(), Some(Event::Tell(News::Film(_)))));
        let Some(Event::Open { number, wish, .. }) = tv.next_event() else {
            panic!("no movie requested")
        };
        // Sample has a real bookmark but no movie bytes. Script the reader's
        // opening and first packet, then use the normal TV link and clocks.
        library.open(&wish).unwrap();
        let controller = &mut tv.current.as_mut().unwrap().controller;
        controller.opened(number, true, false);
        controller.packet(Message::new(number, Kind::Start, 0));
        tv.events();
        assert_eq!(screen.take().unwrap().unwrap().kind, Kind::Start);
        say(&mut screen, number, Kind::VideoTaken, 0);
        say(&mut screen, number, Kind::VideoReady, 0);
        say(&mut screen, number, Kind::Clock, 100);
        say(&mut screen, number, Kind::Clock, 7510);
        tv.run(now);
        if pause {
            tv.order(Order::Pause, now);
            assert_eq!(screen.take().unwrap().unwrap().kind, Kind::Pause);
            say(&mut screen, number, Kind::Held, 7620);
            tv.run(now);
            assert_eq!(tv.playing().unwrap().film().state, State::Paused);
        }
        let stopped = Duration::from_millis(if pause { 7620 } else { 7510 });
        tv.order(Order::Stop, now);
        assert_eq!(screen.take().unwrap().unwrap().kind, Kind::Stop);
        assert!(tv.playing().is_none());

        // Start immediately, even before the worker consumes the last
        // film reports. The song's open must follow the film's end.
        let song = library.search("Street Recording").unwrap().remove(0);
        let queue = Queue::new(std::slice::from_ref(&song), None).unwrap();
        let (socket, peer) = UnixStream::pair().unwrap();
        let mut sound = Link::new(peer).unwrap();
        tv.start(socket, Program::Music(queue), now).unwrap();
        let mut starts = 0;
        let mut opens = 0;
        let mut over = Vec::new();
        let mut reports = Vec::new();
        let mut advancing = false;
        loop {
            while let Some(event) = tv.next_event() {
                match event {
                    Event::Song {
                        number: n,
                        id,
                        from,
                        ahead,
                    } => {
                        opens += 1;
                        assert_eq!(id, song.id);
                        assert_ne!(n, number);
                        assert!(!ahead);
                        assert_eq!(reports.last(), Some(&(Moment::Ends, stopped)));
                        tv.loaded_song(n, Song::open(&mut library, &id, from, n));
                    }
                    Event::Save(moment, position) => {
                        library.report(moment, position).unwrap();
                        reports.push((moment, position));
                    }
                    Event::Over {
                        id,
                        position,
                        finished,
                    } => over.push((id, position, finished)),
                    Event::Tell(_) => {}
                    _ => panic!("unexpected transport request"),
                }
            }
            if advancing {
                break;
            }
            assert!(now.elapsed() < Duration::from_secs(5));
            while let Some(m) = sound.take().unwrap() {
                if m.kind == Kind::Start {
                    starts += 1;
                } else if m.kind == Kind::Frame && m.pts >= 200_000 {
                    say(&mut sound, m.number, Kind::Clock, 100);
                    say(&mut sound, m.number, Kind::Clock, 200);
                    advancing = true;
                    break;
                }
            }
            let files: Vec<_> = tv.files().chain([sound.as_fd()]).collect();
            lumo_line::wait(&files, Duration::from_millis(2)).unwrap();
            tv.run(now);
        }
        assert_eq!(over, [(film.id.clone(), stopped, false)]);
        assert_eq!(library.item(&film.id).unwrap().position, stopped);
        assert_eq!((opens, starts), (1, 1));
        let changes: Vec<_> = reports
            .into_iter()
            .filter(|(m, _)| *m != Moment::Paused)
            .collect();
        let began = (Moment::Begins, Duration::from_millis(100));
        assert_eq!(changes, [began, (Moment::Ends, stopped), began]);
        let playing = tv.playing().unwrap();
        assert_eq!(playing.id(), song.id);
        assert_eq!(playing.film().state, State::Plays);
        assert_eq!(playing.film().position, Duration::from_millis(200));
    }
}
