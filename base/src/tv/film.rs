// SPDX-License-Identifier: GPL-2.0-or-later
//! A film in an app of Lumo Hub.
//!
//! The chips show one input. While an app has a film, that is `Input::APP`. The input that a person
//! has chosen waits behind it: it stays in `Tv::input` with its name, its settings and its PIN, and
//! comes back when the film is over or the app closes. So a phone and the cards never see an input
//! that nobody can choose, and the menu changes the picture settings that the film has, too.
//!
//! The page of the app stays on the screen all the time and has a hole where the film is, see
//! `view::Hub`. The base takes the connection of an app only if `Tv::web_may_play` agrees.
//! `worker::News::Film` says when a film comes and goes, and `follow_film` gives the order for it.
use super::{Order, Tv};
use crate::input::Input;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Film {
    /// The chips have one from an app.
    is_there: bool,
    /// They have the order to show it.
    pub is_shown: bool,
}

impl Tv {
    /// The input that the chips show.
    pub fn shown(&self) -> Input {
        match self.film.is_shown {
            true => Input::APP,
            false => self.input,
        }
    }

    /// An app has a film now, or none any more. This is `worker::News::Film`.
    pub fn film(&mut self, is_there: bool) {
        self.film.is_there = is_there;
    }

    /// Whether `follow_film` has an order to give.
    pub(super) fn film_waits(&self) -> bool {
        let wanted = self.film.is_there && (self.web_visit().is_some() || self.player_has_media());
        wanted != self.film.is_shown
    }

    /// Let the film take the place of the input, or let the input come back.
    pub(super) fn follow_film(&mut self, now: Instant) -> Option<Order> {
        if !self.film_waits() {
            return None;
        }
        self.film.is_shown = !self.film.is_shown;
        self.leave_picture(now);
        Some(Order::Show(self.shown()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Path;
    use crate::keys::Key;
    use crate::look::Mode;
    use crate::signal::Signal;

    const FILM: Signal = Signal {
        width: 1920,
        height: 1080,
        interlaced: false,
        rate: 60,
        hdr: None,
    };

    fn app() -> (Tv, Instant) {
        let now = Instant::now();
        (Tv::with_app(now), now)
    }

    #[test]
    fn a_film_takes_the_place_of_the_input_until_it_is_over() {
        let (mut tv, now) = app();
        let input = tv.input();
        assert_eq!((tv.shown(), tv.pass(now)), (input, None));
        tv.film(true);
        assert!(tv.next().is_some_and(|next| next <= Instant::now()));
        assert_eq!(tv.pass(now), Some(Order::Show(Input::APP)));
        assert_eq!((tv.shown(), tv.input()), (Input::APP, input));
        assert!(tv.hub_frame().unwrap().film && tv.signal().is_none());
        tv.picture(Some(FILM), now);
        // Neither the film nor its picture is a reason to give another order.
        assert_eq!(tv.pass(now), None);
        tv.film(false);
        assert_eq!(tv.pass(now), Some(Order::Show(input)));
        assert_eq!((tv.shown(), tv.signal()), (input, None));
        assert!(!tv.hub_frame().unwrap().film);
    }

    #[test]
    fn leaving_the_app_brings_the_chosen_input_back_once() {
        for key in [
            Key::Exit,
            Key::Socket(Input::HDMI_1),
            Key::Socket(Input::ALL[2]),
        ] {
            let (mut tv, now) = app();
            let before = tv.input();
            tv.film(true);
            tv.pass(now);
            let pressed = tv.press(key, now);
            let orders = [pressed, tv.pass(now), tv.pass(now)];
            let shown: Vec<_> = orders.into_iter().flatten().collect();
            let next = if let Key::Socket(input) = key {
                input
            } else {
                before
            };
            assert_eq!(shown, [Order::Show(next)], "{key:?}");
            // The end of the film arrives later. It changes nothing any more.
            tv.film(false);
            assert_eq!((tv.shown(), tv.pass(now)), (next, None));
        }
    }

    #[test]
    fn somebody_who_casts_gets_the_screen_from_a_film_in_an_app() {
        // The input behind the app is a socket, or Chromecast already.
        for input in [Input::HDMI_1, Input::CAST] {
            let (mut tv, now) = app();
            let terms = &crate::settings::cast::GOOGLE_TERMS;
            tv.found(vec![&crate::settings::general::HUB, terms]);
            tv.settings.set(terms, input, 1);
            tv.input = input;
            tv.film(true);
            assert_eq!(tv.pass(now), Some(Order::Show(Input::APP)));
            let orders = [tv.casts(true, true, now), tv.pass(now), tv.pass(now)];
            let shown: Vec<_> = orders.into_iter().flatten().collect();
            assert_eq!(shown, [Order::Show(Input::CAST)], "{input:?}");
            tv.film(false);
            assert_eq!((tv.shown(), tv.pass(now)), (Input::CAST, None));
            // After the cast there is Lumo Hub over the input from before, without the app.
            assert_eq!(tv.casts(false, false, now), None);
            let later = now + std::time::Duration::from_secs(6);
            let orders = [tv.pass(later), tv.pass(later)];
            let shown: Vec<_> = orders.into_iter().flatten().collect();
            let back: &[_] = match input {
                Input::CAST => &[],
                _ => &[Order::Show(input)],
            };
            assert_eq!((shown.as_slice(), tv.shown()), (back, input));
            assert!(tv.hub.is_some() && tv.web_visit().is_none());
        }
    }

    #[test]
    fn a_movie_from_the_net_leaves_the_picture_mode_alone() {
        let movie = |width, height, rate| Signal {
            width,
            height,
            rate,
            ..FILM
        };
        // The input behind the app is a socket, or it is Chromecast itself.
        for input in [Input::HDMI_1, Input::CAST] {
            let (mut tv, now) = app();
            tv.input = input;
            tv.film(input != Input::CAST);
            tv.pass(now);
            assert_eq!(tv.shown().path(), Path::Inside);
            for movie in [
                // A film with 24 pictures, and one without its black bars.
                movie(1920, 1080, 24),
                movie(3840, 1606, 24),
                // What YouTube sends over a fast and over a slow network.
                movie(2560, 1440, 60),
                movie(426, 240, 30),
            ] {
                tv.picture(Some(movie), now);
                let mode = tv.looks().of(movie, 100).mode;
                let title = tv.settings().mode_title(input);
                assert_eq!((mode, &*title), (Mode::Standard, "Standard"), "{movie}");
                assert_eq!(tv.settings().chosen_for(input), None);
            }
        }
        // From a socket the same picture is a film.
        let (mut tv, now) = app();
        let film = movie(1920, 1080, 24);
        tv.picture(Some(film), now);
        assert_eq!(tv.looks().of(film, 100).mode, Mode::Calibrated);
    }

    #[test]
    fn a_film_does_not_wake_a_tv_that_goes_off() {
        let (mut tv, now) = app();
        tv.film(true);
        tv.pass(now);
        assert!(tv.press(Key::Power, now).is_some());
        assert_eq!((tv.shown(), tv.pass(now)), (tv.input(), None));
        tv.film(false);
        assert_eq!(tv.pass(now), None);
    }
}
