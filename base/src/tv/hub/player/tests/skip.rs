// SPDX-License-Identifier: GPL-2.0-or-later
//! The intro of an episode: when the offer to jump over it stands on the screen, and that OK pauses
//! at all other times.
use super::*;
use lumo_line::player::skip::{Part, Skip};

const INTRO: Skip = Skip {
    part: Part::Intro,
    from: Duration::from_secs(30),
    to: Duration::from_secs(60),
};

fn news(state: State, seconds: u64, taken: u64) -> News {
    let News::Film(film) = report(state, seconds, taken) else {
        unreachable!()
    };
    News::Film(Film {
        skips: vec![INTRO],
        ..film
    })
}

/// Everything until then happens at its own time, as the base sleeps until the next deadline.
fn until(tv: &mut Tv, end: Instant) -> Option<Part> {
    while let Some(next) = tv.movie_deadline().filter(|next| *next <= end) {
        tv.pass(next);
    }
    tv.player_picture().unwrap().skip.map(|s| s.part)
}

#[test]
fn ok_jumps_over_an_intro_only_while_the_screen_says_so() {
    let start = Instant::now();
    let at = |tenths: u64| start + Duration::from_millis(tenths * 100);
    let (mut tv, ticket) = playing(start);
    tv.player_news(ticket, news(State::Plays, 20, 0), start);
    assert_eq!(until(&mut tv, at(99)), None);
    // The controls are away, and the offer does not bring them back.
    assert_eq!(until(&mut tv, at(100)), Some(Part::Intro));
    assert_eq!(tv.player_picture().unwrap().bar, None);
    assert_eq!(until(&mut tv, at(199)), Some(Part::Intro));
    assert_eq!(until(&mut tv, at(200)), None);
    press(&mut tv, Key::Ok, at(210));
    assert_eq!(tv.player_order(), Some(Control::Pause));
    tv.player_news(ticket, news(State::Paused, 41, 1), at(210));
    assert_eq!(until(&mut tv, at(250)), None);
    press(&mut tv, Key::Ok, at(250));
    assert_eq!(tv.player_order(), Some(Control::Play));
    tv.player_news(ticket, news(State::Plays, 41, 2), at(250));
    assert_eq!(until(&mut tv, at(251)), Some(Part::Intro));
    press(&mut tv, Key::Ok, at(260));
    assert_eq!(tv.player_order(), Some(Control::Seek(INTRO.to)));
    // Until the picture is there, a second OK cannot jump again.
    assert_eq!(until(&mut tv, at(261)), None);
    tv.player_news(ticket, news(State::Plays, 60, 3), at(270));
    assert_eq!(until(&mut tv, at(280)), None);
}

#[test]
fn the_controls_bring_the_offer_back_until_the_intro_is_nearly_over() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let (mut tv, ticket) = playing(start);
    tv.player_news(ticket, news(State::Plays, 30, 0), start);
    assert_eq!(until(&mut tv, at(9)), Some(Part::Intro));
    tv.player_news(ticket, news(State::Plays, 41, 0), at(11));
    assert_eq!(until(&mut tv, at(11)), None);
    press(&mut tv, Key::Info, at(12));
    assert_eq!(until(&mut tv, at(15)), Some(Part::Intro));
    assert_eq!(until(&mut tv, at(17)), None);
    press(&mut tv, Key::Info, at(25));
    assert_eq!(until(&mut tv, at(27)), Some(Part::Intro));
    // 2 s before its end.
    assert_eq!(until(&mut tv, at(28)), None);
    // The button for a pause never jumps.
    tv.player_news(ticket, news(State::Plays, 35, 0), at(29));
    assert_eq!(until(&mut tv, at(30)), Some(Part::Intro));
    press(&mut tv, Key::PlayPause, at(30));
    assert_eq!(tv.player_order(), Some(Control::Pause));
}

#[test]
fn ok_before_the_intro_prompt_reaches_the_panel_still_pauses() {
    let now = Instant::now();
    let (mut tv, ticket) = playing(now);
    let before = scene(&tv, false);
    tv.player_news(ticket, news(State::Plays, 31, 0), now);
    assert_eq!(until(&mut tv, now), Some(Part::Intro));
    // The film is visible but the previous draw did not have Skip Intro.
    tv.presented(&before);
    tv.press(Key::Ok, now);
    assert_eq!(tv.player_order(), Some(Control::Pause));
}

#[test]
fn an_expired_prompt_or_a_changed_destination_cannot_trigger_a_jump() {
    let start = Instant::now();
    let (mut tv, ticket) = playing(start);
    tv.player_news(ticket, news(State::Plays, 31, 0), start);
    tv.presented(&scene(&tv, false));
    // No timer has fired yet, but the ten-second invitation has elapsed.
    tv.press(Key::Ok, start + Duration::from_secs(11));
    assert_eq!(tv.player_order(), Some(Control::Pause));

    let (mut tv, ticket) = playing(start);
    tv.player_news(ticket, news(State::Plays, 31, 0), start);
    let stale = scene(&tv, false);
    tv.presented(&stale);
    let News::Film(mut revised) = news(State::Plays, 32, 0) else {
        unreachable!()
    };
    revised.skips[0].to += Duration::from_secs(1);
    tv.player_news(ticket, News::Film(revised), start);
    tv.presented(&stale);
    tv.press(Key::Ok, start);
    assert_eq!(tv.player_order(), Some(Control::Pause));
}

#[test]
fn play_pause_still_selects_a_menu_or_input_over_a_film() {
    let now = Instant::now();
    for key in [Key::Menu, Key::Input] {
        let (mut tv, ticket) = playing(now);
        tv.player_news(ticket, news(State::Plays, 34, 0), now);
        assert_eq!(tv.meaning(Key::PlayPause), Key::PlayPause);
        press(&mut tv, key, now);
        assert_eq!(tv.meaning(Key::PlayPause), Key::Ok);
        assert!(tv.player_order().is_none());
    }
}
