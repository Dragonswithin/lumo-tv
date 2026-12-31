// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks of a movie without a chip: when its clock starts, waits and ends, what its sender hears, and
//! which sound still waits.
use super::super::sound_queue::SoundQueue;
use super::super::unheard::tests::{dolby, plain};
use super::*;
use lumo_line::cast::video::vp9::samples::key;
use std::os::unix::net::UnixStream;

#[test]
fn covered_avc_reports_the_hold_and_resumes_at_the_same_position() {
    let mut movie = Movie::new(7, 0, false);
    let (a, b) = UnixStream::pair().unwrap();
    let mut link = Link::new(a).unwrap();
    let mut replies = Link::new(b).unwrap();
    let start = Instant::now();
    movie.code = Code::H264;
    movie.is_ready = true;
    movie.stage = Stage::Playing {
        since: start,
        from: 0,
    };
    let mut look = |ms, visible| {
        let now = start + Duration::from_millis(ms);
        movie.on_display = visible;
        movie
            .follow(&mut link, &mut Decoder::new(None), None, now, Turn::start())
            .unwrap();
        let m = replies.take().unwrap().unwrap();
        (m.kind, m.pts)
    };
    assert_eq!(look(200, true), (Kind::Clock, 200_000));
    assert_eq!(look(320, false), (Kind::Held, 320_000));
    assert_eq!(look(440, false), (Kind::Held, 320_000));
    assert_eq!(look(555, true), (Kind::Clock, 320_000));
    assert_eq!(look(655, true), (Kind::Clock, 420_000));
    assert_eq!(movie.waited, Duration::from_millis(235));
}

#[test]
fn cover_only_holds_after_a_visible_playing_picture() {
    let now = Instant::now();
    let mut cover = Cover::default();
    assert!(!cover.waits(false, true, now));
    assert!(!cover.waits(true, false, now));
    assert!(!cover.waits(true, true, now));
    assert!(cover.waits(true, false, now));
    assert!(!cover.waits(true, true, now + Duration::from_millis(210)));
    assert!(cover.waits(true, false, now + Duration::from_secs(3)));
    // A pause or input change cancels the wait. Starting covered
    // again does not arm a second wait.
    assert!(!cover.waits(false, false, now + Duration::from_secs(3)));
    assert!(!cover.waits(true, false, now + Duration::from_secs(4)));
}

#[test]
fn cover_timeout_needs_a_fresh_picture_before_another_hold() {
    let now = Instant::now();
    let at = |t| now + Duration::from_millis(t);
    let mut cover = Cover::default();
    assert!(!cover.waits(true, true, at(0)));
    assert!(cover.waits(true, false, at(90)));
    assert!(cover.waits(true, false, at(589)));
    assert!(!cover.waits(true, false, at(590)));
    assert!(!cover.waits(true, false, at(3000)));
    assert!(!cover.waits(true, true, at(3010)));
    assert!(cover.waits(true, false, at(3020)));
}

#[test]
fn only_the_first_sound_at_the_held_origin_can_take_a_lead() {
    let mut movie = Movie::new(4, 0, false);
    assert_eq!(movie.sound_lead(), Some(Lead::Title));
    movie.stage = Stage::Filling(Instant::now());
    assert_eq!(movie.sound_lead(), Some(Lead::Title));
    movie.samples_sent = 1024;
    assert_eq!(movie.sound_lead(), None);
    movie.samples_sent = 0;
    movie.first = 3;
    assert_eq!(movie.sound_lead(), Some(Lead::Seek));
    movie.first = 4;
    movie.stage = Stage::Short(Instant::now());
    assert_eq!(movie.sound_lead(), None);
    movie.stage = Stage::Playing {
        since: Instant::now(),
        from: 0,
    };
    assert_eq!(movie.sound_lead(), None);
    let mut seek = Movie::new(4, 2_000_000, false);
    assert_eq!(seek.sound_lead(), Some(Lead::Seek));
    seek.position += 1;
    assert_eq!(seek.sound_lead(), None);
}

#[test]
fn software_title_draws_while_the_clock_is_held() {
    let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut link = Link::new(a).unwrap();
    let mut replies = Link::new(b).unwrap();
    let mut decoder = Decoder::new(None);
    let mut movie = Movie::new(11, 0, false);
    movie.expect_pictures(Code::H264, None, &mut decoder);
    movie.refused = true;
    let mut ready = Message::new(11, Kind::VideoReady, 0);
    let before = Instant::now();
    assert!(
        movie
            .put(&mut ready, &mut decoder, None, Turn::start())
            .unwrap()
    );
    let Stage::Filling(at) = movie.stage else {
        panic!()
    };
    assert!(at >= before + Duration::from_millis(250));
    assert!(at <= Instant::now() + Duration::from_millis(250));
    movie
        .follow(&mut link, &mut decoder, None, before, Turn::start())
        .unwrap();
    assert_eq!(
        replies.take().unwrap(),
        Some(Message::new(11, Kind::Held, 0))
    );
    assert!(
        movie
            .put(&mut ready, &mut decoder, None, Turn::start())
            .unwrap()
    );
    assert!(matches!(movie.stage, Stage::Filling(due) if due == at));
    movie
        .follow(
            &mut link,
            &mut decoder,
            None,
            at - Duration::from_millis(1),
            Turn::start(),
        )
        .unwrap();
    assert_eq!(replies.take().unwrap(), None);
    for ms in [0, 40] {
        movie
            .follow(
                &mut link,
                &mut decoder,
                None,
                at + Duration::from_millis(ms),
                Turn::start(),
            )
            .unwrap();
        assert_eq!(
            replies.take().unwrap(),
            Some(Message::new(11, Kind::Clock, (ms * 1000) as i64))
        );
    }
}

#[test]
fn software_title_preserves_seeks_pauses_and_other_decoders() {
    for case in 0..10 {
        let mut movie = Movie::new(7, 0, false);
        let mut decoder = Decoder::new(None);
        movie.expect_pictures(Code::H264, None, &mut decoder);
        movie.refused = true;
        let at = Instant::now();
        movie.stage = Stage::Filling(at);
        let mut ready = Message::new(7, Kind::VideoReady, 0);
        match case {
            0 => movie.first = 1,
            1 => movie.origin = 1_000_000,
            2 => movie.paused = true,
            3 => movie.away = true,
            4 => movie.code = Code::Hevc,
            5 => movie.refused = false,
            6 => movie.position = 50_000,
            7 => ready.pts = 33_333,
            8 => movie.answer = Some(Kind::VideoRefused),
            _ => movie.stage = Stage::Playing { since: at, from: 0 },
        }
        let previous = movie.answer;
        let stage = movie.stage;
        assert!(
            movie
                .put(&mut ready, &mut decoder, None, Turn::start())
                .unwrap()
        );
        assert!(movie.stage == stage);
        assert_eq!(movie.answer, previous);
        assert_eq!(movie.track, VideoTrack::Present);
    }
}

#[test]
fn a_software_picture_needs_sync_even_after_the_receiver_stops_waiting() {
    let mut movie = Movie::new(1, 0, false);
    let mut decoder = Decoder::new(None);
    assert_eq!(movie.track, VideoTrack::Absent);
    movie.expect_pictures(Code::H264, None, &mut decoder);
    assert_eq!(movie.track, VideoTrack::Expected);
    let mut ready = Message::new(1, Kind::VideoReady, 0);
    assert!(
        movie
            .put(&mut ready, &mut decoder, None, Turn::start())
            .unwrap()
    );
    assert_eq!(movie.track, VideoTrack::Present);
    assert_eq!(Movie::new(2, 0, false).track, VideoTrack::Absent);
}

#[test]
fn ending_waits_for_submission_decode_and_the_display_without_blocking() {
    let mut end = Ending::default();
    let now = Instant::now();
    let delay = Duration::from_millis(166);
    // Stream with nine inputs still awaiting decode at the end of its clock.
    assert!(!end.finished(now, false, [588, 588], delay).unwrap());
    assert!(!end.finished(now, true, [597, 588], delay).unwrap());
    let next = now + STANDING / 2;
    assert!(!end.finished(next, true, [597, 590], delay).unwrap());
    let last = next + STANDING / 2;
    assert!(!end.finished(last, true, [597, 597], delay).unwrap());
    let due = last + delay + Duration::from_micros(EARLY as u64);
    assert!(
        !end.finished(due - Duration::from_micros(1), true, [597, 597], delay)
            .unwrap()
    );
    assert!(end.finished(due, true, [597, 597], delay).unwrap());
}

#[test]
fn ending_does_not_time_out_during_a_pause_or_leak_into_a_seek() {
    let mut movie = Movie::new(5, 0, false);
    let now = Instant::now();
    let delay = Sound::picture_delay(None);
    movie.end = Some(Ending::default());
    let waiting = |m: &mut Movie, when| m.end.as_mut().unwrap().finished(when, true, [3, 2], delay);
    assert!(!waiting(&mut movie, now).unwrap());
    movie.pause(true, None, Turn::start()).unwrap();
    movie.pause(false, None, Turn::start()).unwrap();
    assert!(!waiting(&mut movie, now + 2 * STANDING).unwrap());
    assert!(waiting(&mut movie, now + 3 * STANDING).unwrap());
    assert!(Movie::new(6, 200_000, false).end.is_none());
}

#[test]
fn ending_accepts_a_stationary_count_after_the_marker_and_last_progress() {
    let now = Instant::now();
    let delay = Sound::picture_delay(None);
    // End counts on the panel for two HEVC streams and two VP8 streams.
    for counts @ [written, done] in [[480, 479], [482, 481], [240, 239], [240, 238]] {
        let mut end = Ending::default();
        assert!(!end.finished(now, false, counts, delay).unwrap());
        let submitted = now + STANDING;
        assert!(
            !end.finished(submitted, true, [written, done - 1], delay)
                .unwrap()
        );
        let progress = submitted + STANDING / 2;
        assert!(!end.finished(progress, true, counts, delay).unwrap());
        let due = progress + STANDING;
        assert!(
            !end.finished(due - Duration::from_micros(1), true, counts, delay)
                .unwrap()
        );
        assert!(end.finished(due, true, counts, delay).unwrap());
    }
}

#[test]
fn ending_cannot_turn_a_stalled_decoder_into_a_complete_film() {
    let now = Instant::now();
    for counts in [
        [240, 237],
        [480, 436],
        [480, 435],
        [597, 588],
        [480, 1],
        [2, 0],
    ] {
        let mut end = Ending::default();
        assert!(!end.finished(now, true, counts, Duration::ZERO).unwrap());
        assert_eq!(
            end.finished(now + STANDING, true, counts, Duration::ZERO)
                .unwrap_err()
                .kind(),
            ErrorKind::TimedOut
        );
    }
    let mut end = Ending::default();
    assert!(!end.finished(now, true, [240, 237], Duration::ZERO).unwrap());
    // Late progress to within the measured allowance gets a new wait.
    assert!(
        !end.finished(now + STANDING, true, [240, 238], Duration::ZERO)
            .unwrap()
    );
    assert!(
        end.finished(now + 2 * STANDING, true, [240, 238], Duration::ZERO)
            .unwrap()
    );
}

#[test]
fn ending_still_times_out_before_submission_or_without_a_single_picture() {
    let now = Instant::now();
    for (accepted, counts) in [(false, [10, 9]), (true, [10, 0])] {
        let mut end = Ending::default();
        let mut check = |t| end.finished(t, accepted, counts, Duration::ZERO);
        assert!(!check(now).unwrap());
        assert_eq!(
            check(now + STANDING).unwrap_err().kind(),
            ErrorKind::TimedOut
        );
    }
    // A count that did not move while the end marker was waiting must
    // get its own full second once that marker is accepted.
    let mut end = Ending::default();
    assert!(!end.finished(now, false, [8, 7], Duration::ZERO).unwrap());
    assert!(
        !end.finished(now + STANDING, true, [8, 7], Duration::ZERO)
            .unwrap()
    );
    assert!(
        end.finished(now + 2 * STANDING, true, [8, 7], Duration::ZERO)
            .unwrap()
    );
}

#[test]
fn an_expired_turn_cannot_start_a_clock_or_announce_a_stale_position() {
    let mut movie = Movie::new(5, 0, false);
    let (a, b) = UnixStream::pair().unwrap();
    let mut sender = Link::new(a).unwrap();
    let mut reader = Link::new(b).unwrap();
    let now = Instant::now();
    let expired = Turn::elapsed_for_test(STALLED);
    movie.stage = Stage::Filling(now);
    let result = movie.follow(&mut sender, &mut Decoder::new(None), None, now, expired);
    assert_eq!(result.unwrap_err().kind(), ErrorKind::TimedOut);
    assert_eq!(movie.stage, Stage::Filling(now));
    movie.play(None, now, Turn::start()).unwrap();
    assert!(
        movie
            .follow(
                &mut sender,
                &mut Decoder::new(None),
                None,
                now + REPORT,
                expired
            )
            .is_err()
    );
    assert!(reader.take().unwrap().is_none());
}

#[test]
fn another_form_of_sound_lets_the_one_before_play_out_but_never_waits_for_pictures() {
    let mut movie = Movie::new(7, 0, false);
    let now = Instant::now();
    movie.unheard.keep(dolby(0));
    movie.supply.sound(32_000, now);
    // Nothing of it plays yet.
    assert!(!movie.plays_out());
    movie.stage = Stage::Playing {
        since: now,
        from: 0,
    };
    assert!(movie.plays_out());
    // The clock runs on, however little of it is left.
    assert!(!movie.supply.is_short(31_000));
    movie.position = 32_000;
    assert!(!movie.plays_out());
    // The clock waits, and the pictures for which it does come behind the other form.
    (movie.position, movie.stage) = (0, Stage::Short(now));
    movie.supply.picture(100_000, 1, 0, now);
    assert!(!movie.plays_out());
    movie.supply.picture(700_000, 1, 0, now);
    assert!(movie.plays_out());
    movie.paused = true;
    assert!(!movie.plays_out());
}

#[test]
fn a_movie_that_means_nothing_without_dolby_vision_does_not_start_without_it() {
    let mut movie = Movie::new(1, 0, false);
    movie.code = Code::Hevc;
    let slice = [0, 0, 1, 0x26, 1, 0xaf];
    let described = |sort| [&slice[..], &[0, 0, 1, 0x7c, 1, 0x19, 8, 9, sort]].concat();
    // Nobody has told the processor about the panel here.
    let refusal = movie.form(&described(0)).unwrap_err();
    assert_eq!(refusal.kind(), ErrorKind::Unsupported);
    let ordinary = Form::from(Code::Hevc);
    assert_eq!(movie.form(&described(8)).unwrap(), ordinary);
    assert_eq!(movie.form(&slice).unwrap(), ordinary);
}

#[test]
fn a_switch_to_or_from_profile_five_needs_a_different_decoder_setup() {
    let hdr = [0, 0, 1, 0x26, 1, 0xaf];
    let with_light = |profile| [&hdr[..], &[0, 0, 1, 0x7c, 1, 0x19, 8, 9, profile, 0x80]].concat();
    let vision = with_light(0);
    let compatible = with_light(8);
    for (described, next) in [
        (false, &vision[..]),
        (true, &hdr[..]),
        (true, &compatible[..]),
    ] {
        for ready in [false, true] {
            let mut movie = Movie::new(1, 0, false);
            movie.code = Code::Hevc;
            let turn = Turn::start();
            let first = if described { &vision[..] } else { &hdr[..] };
            assert!(
                movie
                    .accepts_hevc_picture(described, first, 0, turn)
                    .unwrap()
            );
            movie.is_ready = ready;
            let result = movie.accepts_hevc_picture(described, next, 41_667, turn);
            if ready {
                assert_eq!(result.unwrap_err().kind(), ErrorKind::Unsupported);
                assert!(!movie.refused);
            } else {
                assert!(!result.unwrap());
                assert_eq!(movie.answer, Some(Kind::VideoRefused));
            }
        }
    }
    let mut next = Movie::new(2, 0, false);
    for data in [&hdr[..], &compatible[..], &hdr[..]] {
        assert!(
            next.accepts_hevc_picture(false, data, 0, Turn::start())
                .unwrap()
        );
    }
}

#[test]
fn vision_rate_refuses_before_ready_and_stops_a_later_switch() {
    for ready in [false, true] {
        let mut movie = Movie::new(7, 0, false);
        movie.is_ready = ready;
        let turn = Turn::start();
        for i in 0..90 {
            assert!(
                movie
                    .accepts_hevc_picture(true, &[], i * 33_333, turn)
                    .unwrap()
            );
        }
        let mut result = Ok(true);
        for i in 0..8 {
            result = movie.accepts_hevc_picture(true, &[], 3_000_000 + i * 16_667, turn);
            if result.is_err() || movie.refused {
                break;
            }
        }
        if ready {
            assert_eq!(result.unwrap_err().kind(), ErrorKind::Unsupported);
            assert!(!movie.refused);
        } else {
            assert!(!result.unwrap());
            assert!(movie.refused);
            assert_eq!(movie.answer, Some(Kind::VideoRefused));
        }
        // A new stream after a seek or a new title has no earlier timestamps.
        let mut next = Movie::new(8, 0, false);
        assert!(
            next.accepts_hevc_picture(true, &[], 3_120_000, turn)
                .unwrap()
        );
        assert!(!next.refused);
    }
}

#[test]
fn a_movie_that_comes_too_slowly_waits_and_goes_on_from_the_same_place() {
    let mut movie = Movie::new(6, 40_000, false);
    let (a, b) = UnixStream::pair().unwrap();
    let mut sender = Link::new(a).unwrap();
    let mut reader = Link::new(b).unwrap();
    let mut look = |movie: &mut Movie, now| {
        let turn = Turn::start();
        movie.follow(&mut sender, &mut Decoder::new(None), None, now, turn)?;
        let answers = std::iter::from_fn(|| reader.take().unwrap());
        Ok::<_, Error>(answers.map(|m| (m.kind, m.pts)).collect::<Vec<_>>())
    };
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    // The sound is there, but too little of it to begin.
    movie.supply.sound(240_000, at(0));
    movie.stage = Stage::Filling(start);
    assert_eq!(look(&mut movie, at(0)).unwrap(), [(Kind::Held, 40_000)]);
    movie.supply.sound(440_000, at(100));
    assert_eq!(look(&mut movie, at(100)).unwrap(), [(Kind::Clock, 40_000)]);
    assert_eq!(look(&mut movie, at(200)).unwrap(), [(Kind::Clock, 140_000)]);
    // Nothing has come for a while. It stops before the last of the sound is over.
    assert_eq!(look(&mut movie, at(400)).unwrap(), [(Kind::Held, 340_000)]);
    assert_eq!(movie.stage, Stage::Short(at(400)));
    movie.supply.sound(600_000, at(8900));
    assert_eq!(look(&mut movie, at(9000)).unwrap(), [(Kind::Held, 340_000)]);
    // A pause of the sender goes on as long as it wants.
    movie.pause(true, None, Turn::start()).unwrap();
    movie.supply.sound(680_000, at(9050));
    assert_eq!(look(&mut movie, at(9100)).unwrap(), [(Kind::Held, 340_000)]);
    movie.pause(false, None, Turn::start()).unwrap();
    assert_eq!(
        look(&mut movie, at(9200)).unwrap(),
        [(Kind::Clock, 340_000)]
    );
    // The rest plays to its end.
    movie.supply.end_of_sound();
    assert_eq!(
        look(&mut movie, at(9600)).unwrap(),
        [(Kind::Clock, 740_000)]
    );
    assert_eq!(movie.waits, 2);
}

#[test]
fn the_sender_hears_how_many_pictures_nobody_saw_once_and_only_if_it_wants_to() {
    for (losses, news) in [
        (None, None),
        (Some(Losses::default()), Some(7)),
        (Some(Losses::player()), Some(7)),
    ] {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut sender, mut reader) = (Link::new(a).unwrap(), Link::new(b).unwrap());
        let mut movie = Movie::new(2, 0, false);
        movie.losses = losses;
        if let Some(losses) = &mut movie.losses {
            losses.look(7, true);
        }
        let now = Instant::now();
        movie.play(None, now, Turn::start()).unwrap();
        for look in [now, now + REPORT] {
            let decoder = &mut Decoder::new(None);
            (movie.follow(&mut sender, decoder, None, look, Turn::start())).unwrap();
        }
        let answers = std::iter::from_fn(|| reader.take().unwrap());
        let heard: Vec<_> = answers.filter(|m| m.kind != Kind::Clock).collect();
        let expected = news.map(|count| Message::new(2, Kind::LeftOut, count));
        assert_eq!(heard, Vec::from_iter(expected));
    }
}

#[test]
fn repeated_clock_replies_fail_only_with_unplayed_pcm() {
    let mut movie = Movie::new(1, 0, false);
    let now = Instant::now();
    movie.play(None, now, Turn::start()).unwrap();
    movie.unheard.keep(plain(0, vec![0; 3840]));
    movie.check_pcm(now).unwrap();
    movie.check_pcm(now + STALLED - REPORT).unwrap();
    movie.position = 1_000;
    movie.check_pcm(now + STALLED).unwrap();
    movie.check_pcm(now + 2 * STALLED - REPORT).unwrap();
    let error = movie.check_pcm(now + 2 * STALLED).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    movie.position = 20_000;
    movie.check_pcm(now + 3 * STALLED).unwrap();
    movie.check_pcm(now + 5 * STALLED).unwrap();
    assert!(movie.pcm_progress.is_none());
}

#[test]
fn only_a_late_decoder_that_finishes_nothing_for_a_second_stands_still() {
    let now = Instant::now();
    let mut progress = None;
    let mut look = |finished, at| stands_still(&mut progress, finished, now + at);
    assert!(!look(Some(18), Duration::ZERO));
    assert!(!look(Some(18), STANDING - REPORT));
    // One more, however late it is.
    assert!(!look(Some(19), STANDING));
    assert!(!look(Some(19), 2 * STANDING - REPORT));
    // It has caught up, or the movie was held.
    assert!(!look(None, 2 * STANDING));
    assert!(!look(Some(19), 4 * STANDING));
    assert!(look(Some(19), 5 * STANDING));
}

#[test]
fn a_seek_in_an_odd_movie_costs_no_second_wait_and_the_next_movie_gets_its_try() {
    let mut decoder = Decoder::new(None);
    let mut answer = |number, first| {
        let mut movie = Movie::new(number, 0, false);
        movie.expect_pictures(Code::Hevc, first, &mut decoder);
        let video = movie.open_video(&[], &mut decoder, None, Turn::start());
        // As if the decoder had been open for two seconds without a picture.
        decoder.distrust(movie.first, false);
        video.err().unwrap().to_string()
    };
    // This computer has none, and every first try finds that out.
    assert_eq!(answer(5, Some(5)), "there is no decoder");
    assert_eq!(answer(6, Some(5)), "it had no picture before");
    assert_eq!(answer(7, Some(5)), "it had no picture before");
    assert_eq!(answer(8, Some(8)), "there is no decoder");
    // An app does not say which of its streams are one movie, so each of them gets its try.
    assert_eq!(answer(9, None), "there is no decoder");
    assert_eq!(answer(10, None), "there is no decoder");
}

#[test]
fn only_cast_keeps_these_measured_avc_cases_on_the_chip() {
    let mut movie = Movie::new(3, 0, false);
    for (coded, references) in [
        ([1440, 1088], 10),
        ([1552, 960], 15),
        ([1552, 960], 16),
        ([1600, 960], 16),
        ([1664, 960], 14),
        ([1536, 1008], 16),
    ] {
        let set = Sequence {
            coded,
            visible: coded,
            references,
            pixel: None,
            timed: true,
        };
        movie.from_cast = false;
        assert!(!movie.accepts_avc(set));
        movie.from_cast = true;
        assert!(movie.accepts_avc(set), "{coded:?} with {references}");
    }
    // A close width or a different reference count has no such result.
    for (coded, references) in [
        ([1440, 1088], 11),
        ([1552, 960], 14),
        ([1600, 960], 15),
        ([1664, 960], 15),
        ([1536, 1024], 16),
        ([1568, 960], 16),
        ([1920, 1088], 10),
        ([1920, 1088], 13),
        ([1920, 1040], 16),
    ] {
        let set = Sequence {
            coded,
            visible: coded,
            references,
            pixel: None,
            timed: true,
        };
        assert!(!movie.accepts_avc(set), "{coded:?} with {references}");
    }
}

#[test]
fn a_late_h264_parameter_set_cannot_overrun_the_reference_stores() {
    // The same generated 1080p header as the shared reader's 16-reference fixture.
    let mut picture = Message::new(3, Kind::Picture, 0);
    picture.data = vec![
        0, 0, 0, 1, 103, 100, 0, 51, 172, 76, 34, 3, 192, 17, 63, 46, 2,
    ];
    for ready in [false, true] {
        let mut movie = Movie::new(3, 0, false);
        let mut decoder = Decoder::new(None);
        movie.expect_pictures(Code::H264, None, &mut decoder);
        // A stale shape should not admit a new sequence.
        movie.announce_shape([1280, 720]);
        movie.is_ready = ready;
        let result = movie.put(&mut picture, &mut decoder, None, Turn::start());
        if ready {
            let error = result.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Unsupported);
            assert!(error.to_string().contains("16 reference pictures"));
        } else {
            assert!(result.unwrap() && movie.refused);
            assert_eq!(movie.answer, Some(Kind::VideoRefused));
            assert!(
                movie
                    .put(&mut picture, &mut decoder, None, Turn::start())
                    .unwrap()
            );
        }
        assert!(movie.video.is_none());
    }
}

#[test]
fn an_unsupported_shape_change_stops_before_the_first_new_packet() {
    // The display still shows the old part. The test has no decoder.
    // It must not even open one or queue bytes from the new part.
    for (code, size) in [
        (Code::Hevc, [2160, 3840]),
        (Code::Vp9, [3840, 2400]),
        (Code::H264, [1080, 1920]),
        (Code::Vp8, [2560, 1440]),
    ] {
        for ready in [false, true] {
            let mut movie = Movie::new(1, 0, false);
            let mut decoder = Decoder::new(None);
            movie.expect_pictures(code, None, &mut decoder);
            movie.announce_shape([1920, 1080]);
            movie.shapes.note(0);
            movie.is_ready = ready;
            movie.announce_shape(size);
            assert!(movie.check_limits().is_ok());
            let mut packet = Message::new(1, Kind::Picture, 8_000_000);
            packet.data = vec![0, 0, 1, 9];
            let answer = movie.put(&mut packet, &mut decoder, None, Turn::start());
            if ready {
                let err = answer.unwrap_err();
                assert_eq!(err.kind(), ErrorKind::Unsupported);
                assert!(err.to_string().contains("incoming"), "{err}");
                assert!(!movie.refused);
            } else {
                assert!(answer.unwrap());
                assert_eq!(movie.answer, Some(Kind::VideoRefused));
            }
            assert_eq!(movie.shapes.at(7_999_999), [1920, 1080]);
            assert!(movie.video.is_none() && movie.backlog.is_empty());
            assert_eq!(packet.data, [0, 0, 1, 9]);
        }
    }
}

#[test]
fn the_size_in_the_headers_decides_and_not_the_shape_on_the_screen() {
    // Sequence headers that x264 and x265 made for a gray picture, with the shape of the dots.
    const SILO: &[u8] = &[
        0, 0, 1, 103, 66, 192, 40, 218, 1, 224, 25, 254, 127, 252, 12, 144, 12, 140, 64, 0, 0, 3,
        0, 64, 0, 0, 12, 3, 198, 12, 168,
    ];
    const CAMERA: &[u8] = &[
        0, 0, 1, 103, 66, 192, 40, 218, 1, 104, 8, 159, 151, 14, 16, 0, 0, 3, 0, 16, 0, 0, 3, 3, 0,
        241, 131, 42,
    ];
    const LARGE: &[u8] = &[
        0, 0, 1, 103, 66, 192, 50, 218, 0, 139, 2, 38, 192, 68, 0, 0, 3, 0, 4, 0, 0, 3, 0, 192, 60,
        96, 202, 128,
    ];
    const NARROW: &[u8] = &[
        0, 0, 1, 103, 66, 192, 50, 218, 0, 139, 2, 38, 255, 192, 0, 64, 0, 132, 0, 0, 3, 0, 4, 0,
        0, 3, 0, 192, 60, 96, 202, 128,
    ];
    const WIDE_HEVC: &[u8] = &[
        0, 0, 1, 66, 1, 1, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 150, 160, 1, 224, 32, 6,
        65, 101, 149, 149, 41, 48, 188, 57, 160, 32, 0, 0, 3, 0, 32, 0, 0, 3, 3, 1,
    ];
    const NARROW_HEVC: &[u8] = &[
        0, 0, 1, 66, 1, 1, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 150, 160, 0, 128, 8, 0,
        135, 22, 89, 89, 82, 147, 11, 255, 192, 3, 192, 4, 26, 2, 0, 0, 3, 0, 2, 0, 0, 3, 0, 48,
        16,
    ];
    let [vp9, large_vp9] = [[1920, 1080], [3840, 2400]].map(key);
    // A key picture in VP8 of 1920x1080. The page wants it wider.
    let vp8 = [0x10, 0, 0, 0x9d, 0x01, 0x2a, 0x80, 0x07, 0x38, 0x04];
    for (code, head, shape, visible, fits) in [
        (Code::H264, SILO, [1922, 804], [1920, 804], true),
        (Code::H264, CAMERA, [1920, 1080], [1440, 1080], true),
        (Code::H264, LARGE, [2224, 1088], [2224, 1088], false),
        // Too wide for the decoder, though it would look narrow.
        (Code::H264, NARROW, [1112, 1088], [2224, 1088], false),
        (Code::Hevc, WIDE_HEVC, [4096, 1280], [3840, 1600], true),
        (Code::Hevc, NARROW_HEVC, [3840, 2160], [4096, 2160], false),
        (Code::Vp9, &vp9, [4096, 1080], [1920, 1080], true),
        (Code::Vp9, &large_vp9, [1920, 1080], [3840, 2400], false),
        (Code::Vp8, &vp8, [2560, 1080], [1920, 1080], true),
    ] {
        let what = format!("{code:?} {visible:?} as {shape:?}");
        let mut movie = Movie::new(1, 0, false);
        movie.expect_pictures(code, None, &mut Decoder::new(None));
        movie.announce_shape(shape);
        // The display hears about it before the decoder, from the same headers.
        assert_eq!(movie.announce(head), fits, "{what}");
        assert_eq!(movie.check_incoming_size(head).is_ok(), fits, "{what}");
        assert_eq!(movie.shapes.size_at(0), Some(visible), "{what}");
        assert_eq!(movie.shapes.at(0), shape, "{what}");
        assert_eq!(movie.check_limits().is_ok(), fits, "{what}");
        // The same without any word about the shape.
        let mut silent = Movie::new(1, 0, false);
        silent.expect_pictures(code, None, &mut Decoder::new(None));
        assert_eq!(silent.check_incoming_size(head).is_ok(), fits, "{what}");
    }
}

#[test]
fn the_last_announcement_applies_without_borrowing_the_previous_rate() {
    let mut movie = Movie::new(1, 0, false);
    movie.expect_pictures(Code::Vp9, None, &mut Decoder::new(None));
    assert!(movie.check_incoming_size(&[]).is_ok());
    movie.announce_shape([1920, 1080]);
    movie.shapes.note(0);
    for i in 0..8 {
        movie.pace.note(i * 16_667);
    }
    assert_eq!(movie.pace.rate(), Some(60));
    movie.announce_shape([4096, 3840]);
    assert!(movie.check_incoming_size(&[]).is_err());
    // Replace an announcement that never supplied a picture.
    movie.announce_shape([3840, 2160]);
    assert!(movie.check_incoming_size(&[]).is_ok());
    assert_eq!(movie.shapes.at(0), [1920, 1080]);
    movie.shapes.note(8_000_000);
    assert_eq!(movie.shapes.pending(), None);
    assert_eq!(movie.shapes.at(7_999_999), [1920, 1080]);
    assert_eq!(movie.shapes.at(8_000_000), [3840, 2160]);
}

#[test]
fn each_code_has_its_own_limits() {
    let mut movie = Movie::new(1, 0, false);
    movie.expect_pictures(Code::Vp9, Some(5), &mut Decoder::new(None));
    // Nobody knows anything about the pictures yet, and then only their size.
    assert!(movie.check_limits().is_ok());
    movie.announce_shape([3840, 2160]);
    assert!(movie.check_limits().is_ok());
    (0..8).for_each(|i| movie.pace.note(i * 16_667));
    let error = movie.check_limits().unwrap_err().to_string();
    assert_eq!(error, "3840 x 2160, 60 per second, Vp9");
    movie.announce_shape([2560, 1440]);
    assert!(movie.check_limits().is_ok());
    movie.announce_shape([3840, 2160]);
    movie.code = Code::Hevc;
    assert!(movie.check_limits().is_ok());
    // Too large at any rate.
    movie.announce_shape([4096, 2160]);
    movie.pace = Pace::default();
    assert!(movie.check_limits().is_err());
    movie.code = Code::H264;
    for size in [[4096, 2160], [1080, 1920]] {
        movie.announce_shape(size);
        assert!(movie.check_limits().is_err());
    }
    // The decoder may still try more pictures per second.
    movie.announce_shape([1920, 1080]);
    (0..8).for_each(|i| movie.pace.note(i * 8_333));
    for code in [Code::H264, Code::Vp8] {
        movie.code = code;
        assert!(movie.check_limits().is_ok());
    }
}

#[test]
fn preroll_pause_and_another_input_do_not_count_toward_a_pcm_stall() {
    let mut movie = Movie::new(1, 0, false);
    let now = Instant::now();
    movie.unheard.keep(plain(0, vec![0; 3840]));
    movie.stage = Stage::Filling(now + PREROLL);
    movie.check_pcm(now).unwrap();
    assert!(movie.pcm_progress.is_none());
    movie.play(None, now + PREROLL, Turn::start()).unwrap();
    movie.check_pcm(now + PREROLL).unwrap();
    movie.pause(true, None, Turn::start()).unwrap();
    movie.check_pcm(now + 2 * STALLED).unwrap();
    assert!(movie.pcm_progress.is_none());
    movie.pause(false, None, Turn::start()).unwrap();
    movie.check_pcm(now + 3 * STALLED).unwrap();
    assert_eq!(
        movie.pcm_progress,
        Some((movie.position, now + 3 * STALLED))
    );
    // A complete pause and resume without a report must also reset.
    movie.pause(true, None, Turn::start()).unwrap();
    movie.pause(false, None, Turn::start()).unwrap();
    assert!(movie.pcm_progress.is_none());
    movie.check_pcm(now + 4 * STALLED).unwrap();
    movie
        .visibility(false, &mut Decoder::new(None), None, Turn::start())
        .unwrap();
    movie.check_pcm(now + 6 * STALLED).unwrap();
    assert!(movie.pcm_progress.is_none());
}

#[test]
fn the_first_decoded_frame_starts_a_clock_without_a_chip() {
    let (a, b) = UnixStream::pair().unwrap();
    let (mut sender, mut reader) = (Link::new(a).unwrap(), Link::new(b).unwrap());
    let mut movie = Movie::new(1, 700_000, false);
    movie
        .follow(
            &mut sender,
            &mut Decoder::new(None),
            None,
            Instant::now(),
            Turn::start(),
        )
        .unwrap();
    assert!(reader.take().unwrap().is_none());
    let mut ready = Message::new(1, Kind::VideoReady, 0);
    assert!(
        movie
            .put(&mut ready, &mut Decoder::new(None), None, Turn::start())
            .unwrap()
    );
    let Stage::Filling(at) = movie.stage else {
        panic!("expected preroll")
    };
    movie
        .follow(
            &mut sender,
            &mut Decoder::new(None),
            None,
            at - PREROLL,
            Turn::start(),
        )
        .unwrap();
    assert!(reader.take().unwrap().is_none());
    movie
        .follow(
            &mut sender,
            &mut Decoder::new(None),
            None,
            at,
            Turn::start(),
        )
        .unwrap();
    assert_eq!(
        reader.take().unwrap(),
        Some(Message::new(1, Kind::Clock, 700_000))
    );
    movie
        .follow(
            &mut sender,
            &mut Decoder::new(None),
            None,
            at + REPORT,
            Turn::start(),
        )
        .unwrap();
    assert_eq!(
        reader.take().unwrap(),
        Some(Message::new(1, Kind::Clock, 730_000))
    );
    assert!(movie.audio.is_none());
}

#[test]
fn silent_video_skips_the_time_spent_on_another_input_or_paused() {
    let mut movie = Movie::new(3, 400_000, false);
    let now = Instant::now();
    movie.play(None, now, Turn::start()).unwrap();
    movie
        .hold(true, None, now + Duration::from_millis(123), Turn::start())
        .unwrap();
    assert_eq!(movie.position, 523_000);
    movie
        .hold(false, None, now + Duration::from_secs(2), Turn::start())
        .unwrap();
    movie
        .measure(now + Duration::from_millis(2010), Turn::start())
        .unwrap();
    assert_eq!(movie.position, 533_000);
    assert!(movie.audio.is_none());
}

#[test]
fn after_a_pause_the_clock_only_runs_at_once_if_nothing_came_too_late() {
    let now = Instant::now();
    for (ahead, is_late) in [(20_000, true), (500_000, false)] {
        let mut movie = Movie::new(3, 0, false);
        movie.play(None, now, Turn::start()).unwrap();
        movie.hold(true, None, now, Turn::start()).unwrap();
        let pts = movie.position + ahead;
        movie.supply.picture(pts, 1, movie.position, now);
        movie.hold(false, None, now, Turn::start()).unwrap();
        assert_eq!(movie.stage == Stage::Short(now), is_late);
        assert_eq!(movie.waits, u32::from(is_late));
        // It goes on when enough has come. There is no decoder here to wait for.
        assert!(!movie.goes_on(now));
        movie.supply.picture(pts + 700_000, 1, movie.position, now);
        assert!(movie.goes_on(now));
    }
}

#[test]
fn a_paused_seek_or_replay_has_its_own_origin_and_never_wraps() {
    let mut movie = Movie::new(5, i64::MAX - 10_000, false);
    let now = Instant::now();
    movie.play(None, now, Turn::start()).unwrap();
    movie
        .measure(now + Duration::from_millis(20), Turn::start())
        .unwrap();
    assert_eq!(movie.position, i64::MAX);
    let mut replay = Movie::new(6, 0, false);
    replay.pause(true, None, Turn::start()).unwrap();
    replay
        .visibility(false, &mut Decoder::new(None), None, Turn::start())
        .unwrap();
    replay
        .visibility(true, &mut Decoder::new(None), None, Turn::start())
        .unwrap();
    assert!(replay.held());
    assert_eq!(replay.position, 0);
    assert_eq!(replay.stage, Stage::Empty);
}

#[test]
fn reorder_at_the_end_of_a_paused_seek_still_needs_a_picture() {
    let mut preroll = Preroll::default();
    // Last group of an AVC film. The second of the three B pictures
    // also serves as a reference. The other two are skipped.
    preroll.note(23, true);
    preroll.note(24, false); // 9.958 s, after the seek to 9.950 s
    preroll.note(25, true); // 9.875 s
    assert_eq!(preroll.before_first(false), Some(25));
    assert_eq!(preroll.before_first(true), Some(24));

    // A later picture in decode order goes through unchanged.
    preroll.note(26, false);
    assert_eq!(preroll.before_first(true), Some(25));
}

#[test]
fn hidden_or_skipped_inputs_cannot_turn_preroll_into_a_visible_picture() {
    let mut preroll = Preroll::default();
    assert_eq!(preroll.before_first(false), Some(0));
    assert_eq!(preroll.before_first(true), None);
    preroll.note(12, true);
    preroll.note(12, false);
    assert_eq!(preroll.before_first(true), None);
    preroll.note(13, false);
    assert_eq!(preroll.before_first(true), Some(12));
    let mut fresh = Preroll::default();
    fresh.note(1, false);
    assert_eq!(fresh.before_first(true), Some(0));
}

/// Stand in only for the chip's two queues and the input of Opening::follow.
/// Every call still crosses Movie::put or Movie::follow_opening.
#[derive(Default)]
pub(super) struct TestOutput {
    pub(super) described: bool,
    full: bool,
    writes: usize,
    pub(super) beginning: Option<Beginning>,
    /// The open sound of a movie, without its chain.
    pub(super) sound: Option<SoundQueue>,
}

impl TestOutput {
    pub(super) fn put(&mut self, data: &mut Vec<u8>) -> bool {
        self.writes += 1;
        if std::mem::take(&mut self.full) {
            // The other queue already took the light description. Only
            // the slice comes back when the picture queue has room.
            data.truncate(SLICE.len());
            return false;
        }
        true
    }
}

const SLICE: &[u8] = &[0, 0, 1, 0x26, 1, 0xaf];
const LIGHT: &[u8] = &[0, 0, 1, 0x7c, 1, 0x19, 8, 9, 0, 0x80];

#[test]
fn picture_delivery_stops_a_change_of_light_before_the_queue() {
    let mut decoder = Decoder::new(None);
    let mut movie = Movie::new(1, 0, false);
    movie.expect_pictures(Code::Hevc, None, &mut decoder);
    movie.output = Some(TestOutput::default());
    movie.is_ready = true;
    let mut packet = Message::new(1, Kind::Picture, 0);
    packet.data = SLICE.to_vec();
    assert!(
        movie
            .put(&mut packet, &mut decoder, None, Turn::start())
            .unwrap()
    );
    packet.pts = 41_667;
    packet.data = [SLICE, LIGHT].concat();
    let error = movie
        .put(&mut packet, &mut decoder, None, Turn::start())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert_eq!(movie.output.unwrap().writes, 1);
}

#[test]
fn picture_delivery_retries_only_the_slice_and_checks_the_next_picture() {
    let mut decoder = Decoder::new(None);
    let mut movie = Movie::new(1, 0, false);
    movie.expect_pictures(Code::Hevc, None, &mut decoder);
    movie.output = Some(TestOutput {
        described: true,
        full: true,
        ..TestOutput::default()
    });
    movie.is_ready = true;
    let mut packet = Message::new(1, Kind::Picture, 0);
    packet.data = [SLICE, LIGHT].concat();
    assert!(
        !movie
            .put(&mut packet, &mut decoder, None, Turn::start())
            .unwrap()
    );
    assert_eq!(packet.data, SLICE);
    assert!(
        movie
            .put(&mut packet, &mut decoder, None, Turn::start())
            .unwrap()
    );
    packet.pts = 41_667;
    packet.data = SLICE.to_vec();
    let error = movie
        .put(&mut packet, &mut decoder, None, Turn::start())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert_eq!(movie.output.unwrap().writes, 2);
}

#[test]
fn picture_delivery_counts_a_reordered_picture_at_the_end_of_a_seek() {
    let mut decoder = Decoder::new(None);
    let mut movie = Movie::new(1, 9_950_000, false);
    movie.output = Some(TestOutput::default());
    movie.paused = true;
    movie.preroll.note(23, true);
    movie.preroll.note(24, false);
    movie.preroll.note(25, true);
    for (complete, old) in [(false, 25), (true, 24)] {
        movie.is_complete = complete;
        let now = Instant::now();
        movie
            .follow_opening(Opening::new(now), &mut decoder, None, now, Turn::start())
            .unwrap();
        let start = movie.output.as_mut().unwrap().beginning.take().unwrap();
        assert_eq!(start.old, old);
        assert!(!start.is_empty);
    }
}
