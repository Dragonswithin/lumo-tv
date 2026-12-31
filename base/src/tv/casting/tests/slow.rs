// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks of the sentence for a film that shows no picture, and of what Back does after it. The
//! `Evening` of the other checks is the TV here, too. When a film waits is checked in
//! `media::outcome`.
use super::*;

#[test]
fn a_film_without_a_picture_gets_one_sentence_and_a_way_back() {
    let mut e = Evening::accepted();
    e.press(Key::Socket(hdmi(3)));
    assert_eq!(e.begins(), CAST);
    e.tv.cast_movie(CastMovie::Runs, e.now);
    e.tv.cast_movie(CastMovie::Waits, e.now);
    assert_eq!(e.wait(29.5), []);
    assert_ne!(e.tv.notice(), Some(SLOW_BACK));
    assert_eq!(e.wait(0.5), []);
    assert_eq!(e.tv.notice(), Some(SLOW_BACK));
    let mut late = e.tv.clone();
    assert_eq!(e.wait(300.), []);
    assert_eq!((e.tv.notice(), e.tv.input()), (None, Input::CAST));
    // The app gives up without a word. Back still works.
    e.tv.cast_movie(CastMovie::Ended, e.now);
    assert_eq!(e.press(Key::Back), Some(Order::Show(hdmi(3))));
    // Its first picture takes the sentence and the offer away.
    late.cast_movie(CastMovie::Runs, e.now);
    assert_eq!(late.notice(), None);
    assert_eq!(late.press(Key::Back, e.now), None);
}

#[test]
fn each_try_of_a_film_has_half_a_minute() {
    let mut e = Evening::accepted();
    assert_eq!(e.begins(), CAST);
    for next in [CastMovie::Waits, CastMovie::Runs, CastMovie::Ended] {
        e.tv.cast_movie(CastMovie::Waits, e.now);
        assert_eq!(e.wait(20.), []);
        e.tv.cast_movie(next, e.now);
        assert_eq!(e.wait(20.), []);
        assert_eq!(e.tv.notice(), None);
    }
    // A failure in between has its own sentence, and nothing follows it.
    e.tv.cast_movie(CastMovie::Waits, e.now);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    assert_eq!(e.tv.notice(), Some(BACK));
    assert_eq!(e.wait(31.), []);
    assert_eq!(e.tv.notice(), None);
}

#[test]
fn music_photos_and_a_connected_phone_get_no_sentence() {
    // Music has a stream without pictures. For the others there is none.
    for stream in [Some(CastMovie::Runs), None] {
        let mut e = Evening::accepted();
        assert_eq!(e.begins(), CAST);
        if let Some(movie) = stream {
            e.tv.cast_movie(movie, e.now);
        }
        assert_eq!(e.wait(10.), []);
        for _ in 0..60 {
            assert_eq!(e.wait(10.), []);
            assert_eq!(e.tv.notice(), None);
        }
        assert_eq!(e.press(Key::Back), None);
    }
}

#[test]
fn a_slow_film_offers_back_only_where_the_tv_has_changed_by_itself() {
    let mut chosen = Evening::accepted();
    assert_eq!(chosen.press(Key::Socket(Input::CAST)), CAST);
    assert_eq!(chosen.begins(), None);
    let mut woken = Evening::asleep("");
    assert_eq!(woken.begins(), WAKES);
    for mut e in [chosen, woken] {
        e.tv.cast_movie(CastMovie::Waits, e.now);
        assert_eq!(e.wait(30.), []);
        assert_eq!(e.tv.notice(), Some(SLOW));
        assert_eq!(e.press(Key::Back), None);
        assert_eq!(e.tv.input(), Input::CAST);
    }
}

#[test]
fn nobody_hears_of_a_slow_film_elsewhere_or_in_the_dark() {
    for key in [Key::Socket(hdmi(3)), Key::Power] {
        let mut e = Evening::accepted();
        assert_eq!(e.begins(), CAST);
        e.tv.cast_movie(CastMovie::Waits, e.now);
        e.wait(10.);
        assert!(e.press(key).is_some());
        e.wait(15.);
        assert_eq!(e.tv.notice(), None);
        assert_eq!(e.wait(20.), []);
        assert_eq!(e.tv.notice(), None);
        // The worker can still have had something to say.
        e.tv.cast_movie(CastMovie::Waits, e.now);
        assert_eq!(e.tv.slow_cast_at(), None);
    }
}

#[test]
fn each_sentence_has_its_translations() {
    use crate::language::Language;
    let other = [OFFLINE, RECEIVER];
    for text in ABOUT_FILM.into_iter().chain(other) {
        for language in [Language::Spanish, Language::French] {
            let there = language.translate(text);
            assert!(there.is_some_and(|there| there != text), "{text}");
        }
    }
}
