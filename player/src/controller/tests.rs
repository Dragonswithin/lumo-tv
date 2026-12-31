// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::{library::Library, sample::Sample};

fn sec(n: u64) -> Duration {
    Duration::from_secs(n)
}
fn film(now: Instant, direct: bool) -> Controller {
    let mut s = Sample::default();
    let id = s.search("Blue").unwrap().remove(0).id;
    let mut title = s.title(&id).unwrap();
    title.item.length = sec(24);
    title.item.position = sec(6);
    let mut c = Controller::new(
        Start {
            video_only: false,
            title,
            from: Duration::ZERO,
            selected: Selection::default(),
        },
        7,
        4,
        now,
    );
    assert!(matches!(
        c.next_event(),
        Some(Event::Tell(News::Film(Film {
            state: State::Opening,
            ..
        })))
    ));
    assert!(matches!(
        c.next_event(),
        Some(Event::Open {
            number: 7,
            convert: false,
            ..
        })
    ));
    c.opened(7, direct, false);
    c.packet(Message::new(7, Kind::Start, 0));
    c.hear(&Message::new(7, Kind::VideoTaken, 0), now);
    c
}
fn ready(c: &mut Controller, now: Instant, to: i64) {
    c.hear(&Message::new(c.number(), Kind::VideoReady, 0), now);
    c.hear(&Message::new(c.number(), Kind::Clock, to * 1_000_000), now);
}
fn saves(c: &mut Controller) -> Vec<(Moment, Duration)> {
    c.events
        .drain(..)
        .filter_map(|e| match e {
            Event::Save(m, t) => Some((m, t)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_display_decides_the_first_picture_and_what_to_save() {
    let now = Instant::now();
    let mut c = film(now, true);
    c.hear(&Message::new(7, Kind::Clock, 500_000), now);
    assert_eq!(c.film().state, State::Opening);
    c.hear(&Message::new(7, Kind::VideoReady, 0), now);
    c.hear(&Message::new(7, Kind::Clock, 49_999), now);
    assert_eq!(c.film().state, State::Opening);
    c.hear(&Message::new(7, Kind::Clock, 50_000), now);
    assert_eq!(c.film().state, State::Plays);
    assert!(!c.accepts(&Message::new(7, Kind::Picture, 1_050_001)));
    c.hear(&Message::new(7, Kind::Clock, 10_050_000), now + REPORT);
    c.hear(&Message::new(7, Kind::Held, 10_100_000), now + REPORT);
    assert_eq!(c.film().state, State::Waits);
    c.order(Order::Pause, now + REPORT);
    c.tick(now + sec(600));
    assert_eq!(c.film().state, State::Paused);
    c.order(Order::Play, now + sec(601));
    c.order(Order::Stop, now + sec(602));
    assert_eq!(c.taken(), 7);
    let ms = Duration::from_millis;
    assert_eq!(
        saves(&mut c),
        [
            (Moment::Begins, ms(50)),
            (Moment::Plays, ms(10050)),
            (Moment::Paused, ms(10100)),
            (Moment::Plays, ms(10100)),
            (Moment::Ends, ms(10100))
        ]
    );
}

#[test]
fn a_pause_updates_the_title_and_server_when_the_clock_finally_holds() {
    let now = Instant::now();
    let mut c = film(now, true);
    let ms = Duration::from_millis;
    c.hear(&Message::new(7, Kind::VideoReady, 0), now);
    c.hear(&Message::new(7, Kind::Clock, 7_210_000), now);
    c.order(Order::Pause, now);
    assert_eq!(
        saves(&mut c),
        [(Moment::Begins, ms(7210)), (Moment::Paused, ms(7210))]
    );
    // A clock already in flight can say the same as the first Held.
    // Neither this reply nor a repeated Held warrants an extra report.
    c.hear(&Message::new(7, Kind::Clock, 7_342_000), now + ms(132));
    assert!(saves(&mut c).is_empty());
    for delay in [133, 233, 333] {
        c.hear(&Message::new(7, Kind::Held, 7_342_000), now + ms(delay));
    }
    let held: Vec<_> = c
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Tell(News::Film(film)) if film.state == State::Paused => Some(film.position),
            _ => None,
        })
        .collect();
    assert_eq!(held, [ms(7342)]);
    c.order(Order::Stop, now + sec(1));
    assert_eq!(
        saves(&mut c),
        [(Moment::Paused, ms(7342)), (Moment::Ends, ms(7342))]
    );
}

#[test]
fn pause_without_clock_movement_and_a_late_hold_after_play_are_quiet() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 4);
    c.order(Order::Pause, now);
    c.hear(&Message::new(7, Kind::Held, 4_000_000), now);
    c.order(Order::Play, now);
    c.hear(&Message::new(7, Kind::Held, 4_040_000), now);
    assert_eq!(
        saves(&mut c),
        [
            (Moment::Begins, sec(4)),
            (Moment::Paused, sec(4)),
            (Moment::Plays, sec(4)),
        ]
    );
}

#[test]
fn a_paused_jump_waits_for_its_own_picture_and_disregards_the_previous_end() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 8);
    c.order(Order::Pause, now);
    c.order(Order::Seek(sec(3)), now);
    assert_eq!(c.film().taken, 5);
    assert!(matches!(c.events.back(),Some(Event::Seek{number:8,to}) if *to==sec(3)));
    c.packet(Message::new(8, Kind::Start, 3_000_000));
    assert!(matches!(c.events.back(),Some(Event::Wire(m)) if m.kind==Kind::Pause && m.number==8));
    c.hear(&Message::new(7, Kind::VideoDrained, 0), now);
    c.hear(&Message::new(8, Kind::Held, 3_000_000), now);
    assert_eq!(c.film().state, State::Opening);
    c.hear(&Message::new(8, Kind::VideoReady, 0), now);
    c.hear(&Message::new(8, Kind::Held, 3_000_000), now);
    assert_eq!(c.film().taken, 6);
    assert_eq!(c.film().state, State::Paused);
    assert_eq!(
        saves(&mut c),
        [
            (Moment::Begins, sec(8)),
            (Moment::Paused, sec(8)),
            (Moment::Paused, sec(3))
        ]
    );
}

#[test]
fn cancelled_seeks_never_overwrite_the_last_picture_or_revive_the_old_stream() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 9);
    c.order(Order::Seek(sec(20)), now);
    c.order(Order::Stop, now);
    c.hear(&Message::new(8, Kind::VideoReady, 0), now);
    c.packet(Message::new(8, Kind::Start, 20_000_000));
    assert!(
        matches!(c.events.back(),Some(Event::Over{finished:false,position,..}) if *position==sec(9))
    );
    assert!(
        c.events
            .iter()
            .any(|e| matches!(e,Event::Wire(m) if m.kind==Kind::Stop && m.number==7))
    );
    assert_eq!(saves(&mut c).last().unwrap(), &(Moment::Ends, sec(9)));
    let mut c = film(now, true);
    c.order(Order::Stop, now);
    assert!(matches!(c.events.back(),Some(Event::Over{position,..}) if *position==sec(6)));
    assert!(saves(&mut c).is_empty());
}

#[test]
fn the_initial_stream_can_already_have_used_its_video_conversion() {
    let now = Instant::now();
    let mut c = film(now, false);
    c.opened(7, false, true);
    c.hear(&Message::new(7, Kind::VideoRefused, 0), now);
    assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
    assert!(matches!(
        c.events.back(),
        Some(Event::Over {
            finished: false,
            ..
        })
    ));
}

fn change() -> DecoderLimit {
    DecoderLimit {
        previous: Some([320, 180]),
        next: [720, 1280],
        at: 4_000_000,
    }
}

#[test]
fn conversion_restores_shape_at_the_picture_and_after_seeking_across_the_cut() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 3);
    c.unsupported_sequence(7, change(), now);
    for (number, from, delivered, expected) in [
        (8, 3, [320, 180], true),
        (9, 6, [320, 180], true),
        (10, 1, [320, 180], true),
        (11, 5, [606, 1080], false),
    ] {
        if number > 8 {
            c.order(Order::Seek(sec(from)), now);
        }
        c.packet(Message::new(number, Kind::Start, from as i64 * 1_000_000));
        c.packet(Message::of_shape(number, delivered));
        c.events.clear();
        if from < 4 {
            for pts in [3_999_999, 4_083_000, 4_042_000] {
                c.packet(Message::new(number, Kind::Picture, pts));
            }
            assert_eq!(c.events.len(), 3);
            c.events.clear();
        }
        let at = from.max(4) as i64 * 1_000_000;
        c.packet(Message::new(number, Kind::Picture, at));
        c.packet(Message::new(number, Kind::Picture, at + 41_667));
        if expected {
            assert!(matches!(c.next_event(),Some(Event::Wire(m)) if m.shape() == Some([608,1080])));
        }
        assert!(
            matches!(c.next_event(), Some(Event::Wire(m)) if m.kind == Kind::Picture && m.pts == at)
        );
        assert_eq!(c.events.len(), 1);
    }
    assert_eq!(change().refit([600, 400]), None);
    assert_eq!(
        DecoderLimit {
            next: [1920, 1080],
            ..change()
        }
        .refit([320, 180]),
        None
    );
}

#[test]
fn a_conversion_can_round_or_omit_the_change_time() {
    let mut refit = Refit {
        at: 3_999_700,
        size: [608, 1080],
        later: None,
    };
    assert!(!refit.due(3_999_000, sec(3)));
    assert!(refit.due(4_000_000, sec(3)));
    assert!(!refit.due(4_083_000, sec(3)));
    assert!(!refit.due(4_042_000, sec(3)));
    assert!(refit.due(4_125_000, sec(3)));
}

#[test]
fn a_late_sequence_change_converts_once_from_the_held_picture_and_keeps_the_tracks() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 9);
    c.title.selected = Selection {
        sound: Some(2),
        subtitles: Some(3),
    };
    c.order(Order::Pause, now);
    let held = Duration::from_millis(9130);
    c.hear(&Message::new(7, Kind::Held, 9_130_000), now);
    c.unsupported_sequence(7, change(), now);
    assert!(
        matches!(c.events.back(), Some(Event::Open { number: 8, wish, convert: true })
        if wish.from == held && wish.sound == Some(2))
    );
    assert_eq!(c.selection().subtitles, Some(3));
    assert_eq!(saves(&mut c).last(), Some(&(Moment::Ends, held)));
    c.hear(&Message::new(7, Kind::Failed, 0), now);
    c.packet(Message::new(8, Kind::Start, 9_130_000));
    assert!(matches!(c.events.back(), Some(Event::Wire(m)) if m.kind == Kind::Pause));
    c.hear(&Message::new(8, Kind::VideoReady, 0), now);
    c.hear(&Message::new(8, Kind::Held, 9_130_000), now);
    assert_eq!(c.film().state, State::Paused);
    c.unsupported_sequence(7, change(), now);
    assert_eq!(c.film().state, State::Paused);
    c.unsupported_sequence(8, change(), now);
    assert!(
        matches!(c.events.back(), Some(Event::Over { position, finished: false, .. })
        if *position == held)
    );
    assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
}

#[test]
fn a_sequence_change_before_a_seek_is_visible_uses_the_requested_position() {
    let now = Instant::now();
    let mut c = film(now, false);
    ready(&mut c, now, 9);
    c.order(Order::Seek(sec(18)), now);
    c.packet(Message::new(8, Kind::Start, 18_000_000));
    c.hear(&Message::new(8, Kind::VideoReady, 0), now);
    c.unsupported_sequence(8, change(), now);
    assert!(
        matches!(c.events.back(), Some(Event::Open { number: 9, wish, convert: true })
        if wish.from == sec(18))
    );
    c.order(Order::Stop, now);
    assert!(
        matches!(c.events.back(), Some(Event::Over { position, finished: false, .. })
        if *position == sec(9))
    );
}

#[test]
fn an_unexplained_failure_on_an_active_decoder_never_requests_conversion() {
    for kind in [Kind::Failed, Kind::VideoRefused] {
        let now = Instant::now();
        let mut c = film(now, true);
        ready(&mut c, now, 4);
        c.hear(&Message::new(7, kind, 0), now);
        assert!(matches!(
            c.events.back(),
            Some(Event::Over {
                finished: false,
                ..
            })
        ));
        assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
    }
}

#[test]
fn a_seek_on_a_running_stream_and_a_refusal_each_reopen_once() {
    let now = Instant::now();
    let mut c = film(now, false);
    ready(&mut c, now, 3);
    c.order(Order::Seek(sec(16)), now);
    assert!(
        matches!(c.events.back(),Some(Event::Open{number:8,wish,convert:false}) if wish.from==sec(16))
    );
    assert_eq!(
        saves(&mut c),
        [(Moment::Begins, sec(3)), (Moment::Ends, sec(3))]
    );
    c.packet(Message::new(8, Kind::Start, 16_000_000));
    c.hear(&Message::new(8, Kind::VideoRefused, 0), now);
    assert!(matches!(
        c.events.back(),
        Some(Event::Open {
            number: 9,
            convert: true,
            ..
        })
    ));
    c.packet(Message::new(9, Kind::Start, 16_000_000));
    c.hear(&Message::new(9, Kind::VideoRefused, 0), now);
    let why = c.events.iter().rev().find_map(|event| match event {
        Event::Tell(News::Nothing(why)) => why.as_deref(),
        _ => None,
    });
    assert_eq!(why, Some(REFUSED));
    assert!(matches!(
        c.events.back(),
        Some(Event::Over {
            finished: false,
            ..
        })
    ));
    assert_eq!(
        c.events
            .iter()
            .filter(|e| matches!(e, Event::Open { .. }))
            .count(),
        1
    );
}

#[test]
fn captions_follow_the_display_and_clear_on_seek() {
    let now = Instant::now();
    let mut c = film(now, true);
    c.select(
        Selection {
            sound: None,
            subtitles: Some(3),
        },
        now,
    );
    let text = "00:00:01,000 --> 00:00:02,000\nGuide";
    let id = c.id().to_owned();
    c.captions(&id, 4, Subtitles::read(text));
    ready(&mut c, now, 1);
    assert!(c.lines.is_empty());
    c.captions(&id, 3, Subtitles::read(text));
    assert_eq!(c.lines, ["Guide"]);
    c.hear(&Message::new(7, Kind::Held, 1_100_000), now + sec(4));
    assert_eq!(c.lines, ["Guide"]);
    c.order(Order::Seek(sec(8)), now + sec(4));
    assert!(c.lines.is_empty());
    c.packet(Message::new(8, Kind::Start, 8_000_000));
    ready(&mut c, now + sec(5), 9);
    assert!(c.lines.is_empty());
}

#[test]
fn losses_follow_measured_sections_and_exclude_retries_and_old_packets() {
    let now = Instant::now();
    let mut c = film(now, true);
    for n in [-1, i64::MAX] {
        c.hear(&Message::new(7, Kind::LeftOut, n), now);
        assert_eq!(c.dropped(), None);
    }
    // An opening with no visible pictures contributes nothing.
    c.order(Order::Seek(sec(2)), now);
    c.packet(Message::new(8, Kind::Start, 2_000_000));
    ready(&mut c, now, 3);
    assert_eq!(c.dropped(), None);
    for (n, total) in [(0, 0), (4, 4), (3, 4), (4, 4)] {
        c.hear(&Message::new(8, Kind::LeftOut, n), now);
        assert_eq!(c.dropped(), Some(total));
    }
    c.order(Order::Seek(sec(5)), now);
    c.packet(Message::new(9, Kind::Start, 5_000_000));
    ready(&mut c, now, 6);
    c.hear(&Message::new(8, Kind::LeftOut, 60), now);
    assert_eq!(c.dropped(), None);
    c.hear(&Message::new(9, Kind::LeftOut, 2), now);
    assert_eq!(c.dropped(), Some(6));

    // An older Base cannot supply totals for a section already played.
    let mut c = film(now, true);
    ready(&mut c, now, 1);
    c.order(Order::Seek(sec(5)), now);
    c.packet(Message::new(8, Kind::Start, 5_000_000));
    ready(&mut c, now, 6);
    c.hear(&Message::new(8, Kind::LeftOut, 2), now);
    assert_eq!(c.dropped(), None);
}

#[test]
fn a_drain_needs_a_complete_movie_and_a_stalled_server_has_an_end() {
    let now = Instant::now();
    for (seconds, finished) in [(20, false), (24, true)] {
        let mut c = film(now, true);
        ready(&mut c, now, 1);
        c.hear(&Message::new(7, Kind::LeftOut, 3), now);
        c.packet(Message::new(7, Kind::VideoEnd, seconds * 1_000_000));
        c.hear(&Message::new(7, Kind::Clock, seconds * 1_000_000), now);
        assert!(!c.done);
        c.hear(&Message::new(7, Kind::VideoDrained, 0), now);
        assert_eq!(c.dropped(), Some(3));
        assert!(matches!(c.events.back(),Some(Event::Over{finished:done,..}) if *done==finished));
    }
    let mut c = film(now, false);
    c.tick(now + STUCK);
    assert!(matches!(
        c.events.back(),
        Some(Event::Over {
            finished: false,
            ..
        })
    ));
}

#[test]
fn the_new_picture_precedes_its_first_subtitle_after_a_jump() {
    let now = Instant::now();
    let mut c = film(now, true);
    c.select(
        Selection {
            sound: None,
            subtitles: Some(7),
        },
        now,
    );
    let id = c.id().to_string();
    c.captions(
        &id,
        7,
        Subtitles::read("00:00:08,000 --> 00:00:10,000\nMoon"),
    );
    ready(&mut c, now, 1);
    c.order(Order::Seek(sec(8)), now);
    c.packet(Message::new(8, Kind::Start, 8_000_000));
    c.events.clear();
    ready(&mut c, now, 9);
    let messages: Vec<_> = c
        .events
        .into_iter()
        .filter_map(|e| match e {
            Event::Tell(news) => Some(news),
            _ => None,
        })
        .collect();
    assert!(
        matches!(messages.as_slice(),[News::Film(f),News::Subtitle(lines)] if f.taken==5 && lines==&["Moon"])
    );
}

#[test]
fn a_caption_failure_only_matters_for_the_selected_track_and_title() {
    let now = Instant::now();
    let mut c = film(now, true);
    c.select(
        Selection {
            sound: None,
            subtitles: Some(3),
        },
        now,
    );
    let id = c.id().to_string();
    c.events.clear();
    c.missing_captions("another", 3);
    c.missing_captions(&id, 4);
    assert!(c.events.is_empty());
    c.missing_captions(&id, 3);
    assert!(matches!(c.next_event(), Some(Event::Tell(News::Notice(_)))));
    assert!(matches!(c.next_event(),Some(Event::Tell(News::Film(f))) if f.captions==Some(false)));
    c.captions(
        &id,
        3,
        Subtitles::read("00:00:01,000 --> 00:00:03,000\nMoon"),
    );
    assert!(matches!(c.next_event(),Some(Event::Tell(News::Film(f))) if f.captions==Some(true)));
    c.missing_captions(&id, 3);
    assert!(c.events.is_empty());
}

#[test]
fn caption_control_restores_the_track_and_does_not_restart_the_picture() {
    let now = Instant::now();
    let mut c = film(now, true);
    let id = c.id().to_owned();
    ready(&mut c, now, 1);
    assert_eq!(c.film.captions, Some(false));
    c.order(Order::Pause, now);
    c.events.clear();
    c.order(Order::Captions(true), now);
    assert_eq!(c.film.captions, None);
    assert_eq!(c.selection().subtitles, Some(3));
    let words = || Subtitles::read("00:00:01,000 --> 00:00:03,000\nHello");
    c.captions(&id, 3, words());
    assert_eq!(c.film.captions, Some(true));
    assert_eq!(c.lines, ["Hello"]);
    let count = c.events.len();
    c.order(Order::Captions(true), now);
    assert_eq!(c.events.len(), count + 1);
    assert!(matches!(c.events.back(),Some(Event::Tell(News::Film(f))) if f.taken==7));
    c.select(
        Selection {
            sound: None,
            subtitles: Some(4),
        },
        now,
    );
    assert_eq!(c.film.captions, None);
    c.captions(&id, 4, words());
    c.order(Order::Captions(false), now);
    assert!(c.lines.is_empty());
    c.captions(&id, 4, words());
    assert!(c.lines.is_empty());
    assert_eq!(c.film.captions, Some(false));
    c.order(Order::Captions(true), now);
    assert_eq!(c.selection().subtitles, Some(4));
    c.captions(&id, 4, Subtitles::read("only a title"));
    assert_eq!(c.film.captions, Some(false));
    c.order(Order::Captions(true), now);
    c.captions(&id, 4, words());
    assert_eq!(c.lines, ["Hello"]);
    assert_eq!(c.film.captions, Some(true));
    assert_eq!(c.film.state, State::Paused);
    assert!(
        c.events
            .iter()
            .all(|e| matches!(e, Event::Tell(_) | Event::Captions { .. }))
    );
}

#[test]
fn subtitles_in_the_picture_open_the_film_again_at_the_same_place() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 6);
    let choose = |c: &mut Controller, subtitles| {
        c.events.clear();
        let sound = None;
        c.select(Selection { sound, subtitles }, now);
        let open = c.events.iter().find_map(|event| match event {
            Event::Open { wish, convert, .. } => Some((wish.from, wish.drawn, *convert)),
            Event::Captions { track, .. } => Some((Duration::ZERO, Some(*track), false)),
            _ => None,
        });
        (open, c.film.captions, c.film.state)
    };
    let opens = |from, drawn, convert, captions| {
        (
            Some((sec(from), drawn, convert)),
            Some(captions),
            State::Opening,
        )
    };
    assert_eq!(choose(&mut c, Some(5)), opens(6, Some(5), false, true));
    assert!(c.text_ready);
    // The server had to convert the picture for them.
    c.opened(8, false, true);
    c.packet(Message::new(8, Kind::Start, 6_000_000));
    c.hear(&Message::new(8, Kind::VideoTaken, 0), now);
    ready(&mut c, now, 7);
    assert_eq!(
        (c.stream.clock.is_some(), c.film.captions),
        (true, Some(true))
    );
    // Off gives the original back. The control of the remote does the same as the page.
    assert_eq!(choose(&mut c, None), opens(7, None, false, false));
    c.opened(9, true, false);
    c.packet(Message::new(9, Kind::Start, 7_000_000));
    c.hear(&Message::new(9, Kind::VideoTaken, 0), now);
    ready(&mut c, now, 8);
    let taken = c.film.taken;
    c.order(Order::Captions(true), now);
    assert_eq!(c.selection().subtitles, Some(5));
    // It counts as done with the first picture that has them.
    assert_eq!((c.film.state, c.film.taken), (State::Opening, taken));
    c.packet(Message::new(10, Kind::Start, 8_000_000));
    c.hear(&Message::new(10, Kind::VideoTaken, 0), now);
    ready(&mut c, now, 9);
    assert_eq!(c.film.taken, taken + 1);
    // From these to text, the film also starts again, and the text comes by itself.
    c.events.clear();
    choose(&mut c, Some(3));
    let count = |is_it: fn(&Event) -> bool| c.events.iter().filter(|e| is_it(e)).count();
    assert_eq!(count(|e| matches!(e, Event::Open { .. })), 1);
    assert_eq!(count(|e| matches!(e, Event::Captions { track: 3, .. })), 1);
}

#[test]
fn caption_control_is_absent_without_a_readable_track() {
    let now = Instant::now();
    let mut start = film(now, true).title;
    start
        .title
        .tracks
        .retain(|track| track.medium == Medium::Subtitles);
    for track in &mut start.title.tracks {
        track.language = Some("ell".into());
    }
    // The server can draw these.
    let c = Controller::new(start.clone(), 2, 0, now);
    assert_eq!((c.caption_track, c.film.captions), (Some(5), Some(false)));
    start.title.tracks.retain(|track| !track.is_drawn);
    for _ in 0..2 {
        let mut c = Controller::new(start.clone(), 2, 0, now);
        assert_eq!(c.film.captions, None);
        c.order(Order::Captions(true), now);
        assert_eq!(c.selection().subtitles, None);
        assert!(!c.events.iter().any(|e| matches!(e, Event::Captions { .. })));
        start.title.tracks.clear();
    }
}

#[test]
fn a_server_assisted_jump_uses_only_the_current_target_and_one_retry() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 3);
    c.title.selected.sound = Some(2);
    c.order(Order::Seek(sec(17)), now);
    c.order(Order::Seek(sec(21)), now);
    c.unsupported_jump(8, now);
    assert_eq!(c.number(), 9);
    c.unsupported_jump(9, now);
    assert!(
        matches!(c.events.back(),Some(Event::Open{number:10,wish,convert:true})
        if wish.from==sec(21) && wish.sound==Some(2))
    );
    assert_eq!(
        saves(&mut c),
        [(Moment::Begins, sec(3)), (Moment::Ends, sec(3))]
    );
    c.packet(Message::new(10, Kind::Start, 21_000_000));
    c.hear(&Message::new(10, Kind::VideoRefused, 0), now);
    assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
    assert!(
        matches!(c.events.back(),Some(Event::Over{position,finished:false,..}) if *position==sec(3))
    );
}

#[test]
fn a_lost_delivery_keeps_the_last_held_picture_tracks_and_conversion() {
    let now = Instant::now();
    let mut c = film(now, false);
    c.opened(7, false, true);
    ready(&mut c, now, 3);
    c.title.selected = Selection {
        sound: Some(1),
        subtitles: Some(4),
    };
    c.order(Order::Pause, now);
    c.hear(&Message::new(7, Kind::Held, 3_215_000), now);
    let at = Duration::from_millis(3215);
    c.interrupted(6, now);
    assert_eq!(c.number(), 7);
    c.interrupted(7, now);
    assert!(
        matches!(c.events.back(), Some(Event::Open { number: 8, wish, convert: true })
        if wish.from == at && wish.sound == Some(1))
    );
    assert_eq!(c.selection().subtitles, Some(4));
    assert_eq!(saves(&mut c).last(), Some(&(Moment::Ends, at)));
    c.interrupted(7, now);
    c.hear(&Message::new(7, Kind::Clock, 4_000_000), now);
    c.packet(Message::new(8, Kind::Start, 3_215_000));
    assert!(matches!(c.events.back(), Some(Event::Wire(m)) if m.kind == Kind::Pause));
    c.hear(&Message::new(8, Kind::VideoReady, 0), now);
    c.hear(&Message::new(8, Kind::Held, 3_215_000), now);
    assert_eq!(c.film().state, State::Paused);
    assert_eq!(c.film().position, at);
    c.order(Order::Play, now);
    c.hear(&Message::new(8, Kind::Clock, 7_000_000), now);
    c.interrupted(8, now);
    assert!(
        matches!(c.events.back(), Some(Event::Over { position, finished: false, .. })
        if *position == sec(7))
    );
    assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
}

#[test]
fn a_lost_delivery_before_a_jump_is_visible_preserves_the_target_and_conversion_budget() {
    let now = Instant::now();
    let mut c = film(now, false);
    ready(&mut c, now, 3);
    c.order(Order::Seek(sec(15)), now);
    c.opened(8, false, false);
    c.packet(Message::new(8, Kind::Start, 15_000_000));
    c.interrupted(8, now);
    assert!(
        matches!(c.events.back(), Some(Event::Open { number: 9, wish, convert: false })
        if wish.from == sec(15))
    );
    c.packet(Message::new(9, Kind::Start, 15_000_000));
    c.hear(&Message::new(9, Kind::VideoRefused, 0), now);
    assert!(
        matches!(c.events.back(), Some(Event::Open { number: 10, wish, convert: true })
        if wish.from == sec(15))
    );
    c.interrupted(10, now);
    assert!(
        matches!(c.events.back(), Some(Event::Over { position, finished: false, .. })
        if *position == sec(3))
    );
}

#[test]
fn an_early_clean_stream_end_reopens_only_after_its_last_picture() {
    let now = Instant::now();
    for converted in [false, true] {
        let mut c = film(now, false);
        c.opened(7, false, converted);
        ready(&mut c, now, 4);
        c.events.clear();
        c.packet(Message::new(7, Kind::VideoEnd, 5_000_000));
        assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
        c.hear(&Message::new(7, Kind::Clock, 4_975_000), now);
        c.hear(&Message::new(7, Kind::VideoDrained, 0), now);
        assert!(
            matches!(c.events.back(), Some(Event::Open { number: 8, wish, convert })
            if wish.from == Duration::from_millis(4975) && *convert == converted)
        );
        assert_eq!(saves(&mut c), [(Moment::Ends, Duration::from_millis(4975))]);
        c.hear(&Message::new(7, Kind::VideoDrained, 0), now);
        c.packet(Message::new(8, Kind::Start, 4_975_000));
        ready(&mut c, now, 9);
        c.packet(Message::new(8, Kind::VideoEnd, 9_000_000));
        c.hear(&Message::new(8, Kind::VideoDrained, 0), now);
        assert!(
            matches!(c.events.back(), Some(Event::Over{finished:false,position,..}) if *position==sec(9))
        );
        assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
    }
}

#[test]
fn a_clean_short_stream_and_a_read_failure_share_the_same_retry() {
    let now = Instant::now();
    let mut c = film(now, false);
    ready(&mut c, now, 3);
    c.interrupted(7, now);
    assert_eq!(c.number(), 8);
    c.opened(8, false, true);
    c.packet(Message::new(8, Kind::Start, 3_000_000));
    ready(&mut c, now, 7);
    c.events.clear();
    c.packet(Message::new(8, Kind::VideoEnd, 7_000_000));
    c.hear(&Message::new(8, Kind::VideoDrained, 0), now);
    assert!(
        matches!(c.events.back(), Some(Event::Over{finished:false,position,..}) if *position==sec(7))
    );
    assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
}

#[test]
fn the_display_delay_does_not_lengthen_a_film_or_a_bookmark() {
    let now = Instant::now();
    for late_end in [false, true] {
        let mut c = film(now, true);
        c.film.length = Some(sec(18));
        ready(&mut c, now, 11);
        c.events.clear();
        let end = Message::new(7, Kind::VideoEnd, 18_000_000);
        if !late_end {
            c.packet(end);
        }
        c.hear(&Message::new(7, Kind::Clock, 18_233_000), now);
        if late_end {
            c.packet(Message::new(7, Kind::VideoEnd, 18_000_000));
        }
        assert_eq!(c.film().position, sec(18));
        c.hear(&Message::new(7, Kind::VideoDrained, 0), now);
        assert!(matches!(
            c.events.back(), Some(Event::Over { position, finished: true, .. }) if *position == sec(18)
        ));
        assert_eq!(saves(&mut c), [(Moment::Ends, sec(18))]);
    }
}

#[test]
fn the_display_delay_does_not_skip_part_of_a_resumed_stream() {
    let now = Instant::now();
    let mut c = film(now, false);
    ready(&mut c, now, 3);
    c.events.clear();
    c.packet(Message::new(7, Kind::VideoEnd, 5_000_000));
    c.hear(&Message::new(7, Kind::Clock, 5_233_000), now + REPORT);
    c.hear(&Message::new(7, Kind::VideoDrained, 0), now + REPORT);
    assert!(matches!(
        c.events.back(), Some(Event::Open { number: 8, wish, .. }) if wish.from == sec(5)
    ));
    assert_eq!(
        saves(&mut c),
        [(Moment::Plays, sec(5)), (Moment::Ends, sec(5))]
    );
}

#[test]
fn an_unseen_jump_does_not_cut_the_last_bookmark_to_the_new_stream_end() {
    let now = Instant::now();
    let mut c = film(now, true);
    ready(&mut c, now, 19);
    c.events.clear();
    c.order(Order::Seek(sec(2)), now);
    c.packet(Message::new(8, Kind::Start, 2_000_000));
    c.packet(Message::new(8, Kind::VideoEnd, 6_000_000));
    c.order(Order::Stop, now);
    assert_eq!(saves(&mut c), [(Moment::Ends, sec(19))]);
}

#[test]
fn a_stream_drain_does_not_guess_about_length_or_a_stalled_decoder() {
    let now = Instant::now();
    for (length, clock, end, complete) in [
        (None, 8, 8, true),
        (Some(sec(24)), 22, 22, true),
        (Some(sec(24)), 24, 24, true),
        (Some(sec(24)), 4, 8, false),
        (Some(sec(24)), 23, 7, false),
    ] {
        let mut c = film(now, false);
        c.film.length = length;
        ready(&mut c, now, clock);
        c.events.clear();
        c.packet(Message::new(7, Kind::VideoEnd, end * 1_000_000));
        c.hear(&Message::new(7, Kind::VideoDrained, 0), now);
        assert!(matches!(c.events.back(), Some(Event::Over{finished,..}) if *finished==complete));
        assert!(!c.events.iter().any(|e| matches!(e, Event::Open { .. })));
    }
}

#[test]
fn the_base_hears_which_parts_somebody_may_jump_over() {
    let mut s = Sample::default();
    let id = s.search("Blue").unwrap().remove(0).id;
    let title = s.title(&id).unwrap();
    let skips = title.skips.clone();
    assert_eq!(skips.len(), 1);
    let start = Start {
        video_only: false,
        title,
        from: Duration::ZERO,
        selected: Selection::default(),
    };
    let mut c = Controller::new(start, 7, 4, Instant::now());
    let Some(Event::Tell(news)) = c.next_event() else {
        panic!()
    };
    let Some(News::Film(film)) = News::read(&news.line()) else {
        panic!()
    };
    assert_eq!(film.skips, skips);
}

#[test]
fn a_minute_of_playback_renews_exactly_one_stream_retry() {
    let now = Instant::now();
    for (elapsed, renew) in [(59_999_999, false), (60_000_000, true)] {
        let mut c = film(now, false);
        c.film.length = Some(sec(7200));
        c.opened(7, false, true);
        ready(&mut c, now, 4);
        c.interrupted(7, now);
        c.opened(8, false, true);
        c.packet(Message::new(8, Kind::Start, 4_000_000));
        ready(&mut c, now, 34);
        // Do not count a repeated clock, a later correction, old
        // delivery messages or time spent paused.
        c.hear(&Message::new(8, Kind::Clock, 34_000_000), now);
        c.hear(&Message::new(8, Kind::Clock, 31_000_000), now);
        c.hear(&Message::new(7, Kind::Clock, 140_000_000), now);
        c.order(Order::Pause, now);
        c.hear(&Message::new(8, Kind::Held, 34_250_000), now);
        c.order(Order::Play, now + sec(300));
        c.order(Order::Seek(sec(1800)), now + sec(300));
        c.opened(9, false, true);
        c.packet(Message::new(9, Kind::Start, 1_800_000_000));
        ready(&mut c, now + sec(301), 1801);
        let at = 1_800_000_000 + elapsed - 30_000_000;
        c.hear(&Message::new(9, Kind::Clock, at), now + sec(330));
        c.events.clear();
        c.interrupted(9, now + sec(330));
        assert_eq!(c.done, !renew);
        if renew {
            assert!(matches!(c.events.back(),
                Some(Event::Open { number:10, wish, convert:true }) if wish.from == sec(1830)));
            c.interrupted(10, now + sec(331));
            assert!(c.done, "repeated loss without progress must still stop");
        }
        assert!(matches!(
            c.events.back(),
            Some(Event::Over {
                finished: false,
                ..
            })
        ));
    }
}

#[test]
fn the_format_is_that_of_the_messages_and_goes_out_with_the_clock() {
    use lumo_line::cast::video::Code;
    let now = Instant::now();
    let told = |c: &mut Controller| {
        let mut films = c.events.drain(..).filter_map(|e| match e {
            Event::Tell(News::Film(film)) => Some(film.format),
            _ => None,
        });
        films.next_back()
    };
    for converted in [false, true] {
        let mut c = film(now, !converted);
        c.opened(7, !converted, converted);
        ready(&mut c, now, 6);
        assert_eq!(told(&mut c), Some(None));
        c.packet(Message::of_code_since(7, 7, Code::H264));
        c.packet(Message::of_shape(7, [1920, 804]));
        c.packet(Message::new(7, Kind::Picture, 6_100_000));
        // Nothing of its own, only the next word of the clock.
        assert_eq!(told(&mut c), None);
        c.hear(&Message::new(7, Kind::Clock, 6_100_000), now);
        let format = told(&mut c).flatten().unwrap();
        assert_eq!(format.heading().as_deref(), Some("1080p SDR"));
        let way = if converted {
            Way::Converted
        } else {
            Way::Original
        };
        assert_eq!(format.way, Some(way));
        c.hear(&Message::new(7, Kind::Clock, 6_200_000), now);
        assert_eq!(told(&mut c), None);
        // The same file goes on elsewhere, and a new conversion can be anything.
        c.order(Order::Seek(sec(20)), now);
        assert_eq!(told(&mut c).unwrap().is_some(), !converted);
    }
}

#[test]
fn sound_that_the_server_makes_is_not_as_it_is() {
    use lumo_line::cast::video::Code;
    let mut c = film(Instant::now(), true);
    for track in &mut c.title.title.tracks {
        track.is_original = false;
    }
    c.packet(Message::of_code_since(7, 7, Code::Hevc));
    assert_eq!(c.format().unwrap().way, Some(Way::NewSound));
    c.title.title.only_picture = true;
    assert_eq!(c.format().unwrap().way, None);
}
