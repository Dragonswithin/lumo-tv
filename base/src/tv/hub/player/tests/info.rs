// SPDX-License-Identifier: GPL-2.0-or-later
//! Info over a film: what the decoder gets stands there for a moment, and the film never notices.
use super::*;
use lumo_line::player::format::{Format, Range};

fn news(state: State, seconds: u64, size: Option<[u16; 2]>) -> News {
    let News::Film(film) = report(state, seconds, 0) else {
        unreachable!()
    };
    let format = size.map(|size| Format {
        size: Some(size),
        range: Some(Range::Sdr),
        ..Format::default()
    });
    News::Film(Film { format, ..film })
}

/// The heading over the film, and whether the controls are there at all.
fn shown(tv: &mut Tv, now: Instant) -> (Option<String>, bool) {
    while let Some(next) = tv.movie_deadline().filter(|next| *next <= now) {
        tv.pass(next);
    }
    let bar = tv.player_picture().unwrap().bar;
    let heading = bar.as_ref().and_then(|film| film.format?.heading());
    (heading, bar.is_some())
}

#[test]
fn info_shows_the_format_until_a_key_or_the_time_hides_it() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let (mut tv, ticket) = playing(start);
    let uhd = Some([3840, 2160]);
    tv.player_news(ticket, news(State::Plays, 0, uhd), start);
    // The controls at the start say nothing about it.
    assert_eq!(shown(&mut tv, at(1)), (None, true));
    let there = || (Some("4K SDR".to_owned()), true);
    press(&mut tv, Key::Info, at(1));
    assert_eq!(shown(&mut tv, at(6)), there());
    assert_eq!(shown(&mut tv, at(7)), (None, false));
    for key in [Key::Info, Key::Back] {
        press(&mut tv, Key::Info, at(10));
        assert_eq!(shown(&mut tv, at(10)), there());
        press(&mut tv, key, at(11));
        assert_eq!(shown(&mut tv, at(11)), (None, false), "{key:?}");
    }
    assert_eq!(tv.player_order(), None);
    // The server makes something else of the film from here on.
    press(&mut tv, Key::Info, at(20));
    tv.player_news(ticket, news(State::Plays, 20, Some([1920, 1080])), at(21));
    assert_eq!(shown(&mut tv, at(21)), (Some("1080p SDR".into()), true));
    // Another key does what it always does.
    press(&mut tv, Key::Ok, at(22));
    assert_eq!(tv.player_order(), Some(Control::Pause));
}

#[test]
fn info_over_a_film_that_stands_only_takes_the_format_away() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let (mut tv, ticket) = playing(start);
    tv.player_news(ticket, news(State::Paused, 5, Some([1280, 720])), start);
    press(&mut tv, Key::Info, at(1));
    assert_eq!(shown(&mut tv, at(6)), (Some("720p SDR".into()), true));
    assert_eq!(shown(&mut tv, at(7)), (None, true));
    // Without anything to hide, Back ends the film as before.
    press(&mut tv, Key::Back, at(8));
    assert_eq!(tv.player_order(), Some(Control::Stop));
}

#[test]
fn an_unknown_format_leaves_info_with_the_controls() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let (mut tv, ticket) = playing(start);
    tv.player_news(ticket, news(State::Plays, 0, None), start);
    press(&mut tv, Key::Info, at(5));
    assert_eq!(shown(&mut tv, at(6)), (None, true));
    press(&mut tv, Key::Back, at(7));
    assert_eq!(tv.player_order(), Some(Control::Stop));
}
