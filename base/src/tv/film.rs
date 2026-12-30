// SPDX-License-Identifier: GPL-2.0-or-later
//! A film in an app of Lumo Hub.
//!
//! Lumo Hub and all its apps share one hardware input. A film changes
//! which part of the app's picture is transparent, never the source.
use super::Tv;
use crate::input::Input;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Film {
    is_there: bool,
    pub is_shown: bool,
}

impl Tv {
    /// The input that the chips show.
    pub fn shown(&self) -> Input {
        self.input
    }

    /// An app has a film now, or none any more. This is `worker::News::Film`.
    pub fn film(&mut self, is_there: bool) {
        self.film.is_there = is_there;
    }

    pub(super) fn film_active(&self) -> bool {
        self.film.is_there && (self.web_visit().is_some() || self.player_has_media())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Path;
    use crate::keys::Key;
    use crate::look::Mode;
    use crate::signal::Signal;
    use crate::tv::Order;
    use std::time::Instant;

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
    fn an_app_never_changes_the_hubs_hardware_input() {
        let (mut tv, now) = app();
        assert_eq!((tv.input(), tv.shown()), (Input::APP, Input::APP));
        tv.film(true);
        assert!(tv.next().is_some_and(|next| next <= Instant::now()));
        assert_eq!(tv.pass(now), None);
        assert!(tv.hub_frame().unwrap().film);
        tv.picture(Some(FILM), now);
        tv.film(false);
        assert_eq!(tv.pass(now), None);
        assert_eq!(tv.shown(), Input::APP);
        assert!(!tv.hub_frame().unwrap().film);
    }

    #[test]
    fn leaving_the_app_never_selects_a_socket_by_itself() {
        for key in [
            Key::Exit,
            Key::Home,
            Key::Back,
            Key::Socket(Input::HDMI_1),
            Key::Socket(Input::ALL[2]),
        ] {
            let (mut tv, now) = app();
            tv.film(true);
            tv.pass(now);
            let next = match key {
                Key::Socket(input) => input,
                _ => Input::APP,
            };
            assert_eq!(
                tv.press(key, now),
                (next != Input::APP).then_some(Order::Show(next))
            );
            assert_eq!(tv.pass(now), None);
            tv.film(false);
            assert_eq!((tv.shown(), tv.pass(now)), (next, None));
            assert_eq!(tv.hub_selected(), next == Input::APP);
        }
    }

    #[test]
    fn a_cast_returns_to_the_hub_without_an_intermediate_input() {
        let (mut tv, now) = app();
        let terms = &crate::settings::cast::GOOGLE_TERMS;
        tv.found(vec![&crate::settings::general::HUB, terms]);
        tv.settings.set(terms, Input::APP, 1);
        tv.film(true);
        assert_eq!(tv.pass(now), None);
        assert_eq!(tv.casts(true, true, now), Some(Order::Show(Input::CAST)));
        tv.film(false);
        assert_eq!((tv.shown(), tv.pass(now)), (Input::CAST, None));
        assert_eq!(tv.casts(false, false, now), None);
        let later = now + std::time::Duration::from_secs(6);
        assert_eq!(tv.pass(later), Some(Order::Show(Input::APP)));
        assert_eq!(tv.pass(later), None);
        assert!(tv.hub_selected() && tv.web_visit().is_none());
    }

    #[test]
    fn movies_and_the_socket_keep_their_own_modes() {
        let (mut tv, now) = app();
        let movie = Signal { rate: 24, ..FILM };
        tv.film(true);
        tv.pass(now);
        for signal in [
            movie,
            Signal {
                width: 3840,
                height: 1606,
                ..movie
            },
            Signal {
                width: 2560,
                height: 1440,
                ..FILM
            },
            Signal {
                width: 426,
                height: 240,
                rate: 30,
                ..FILM
            },
        ] {
            tv.picture(Some(signal), now);
            assert_eq!(tv.shown().path(), Path::Inside);
            assert_eq!(tv.looks().of(signal, 100).mode, Mode::Standard);
            assert_eq!(tv.settings().chosen_for(Input::APP), None);
        }
        assert_eq!(
            tv.press(Key::Socket(Input::HDMI_1), now),
            Some(Order::Show(Input::HDMI_1))
        );
        tv.picture(Some(movie), now);
        assert_eq!(tv.looks().of(movie, 100).mode, Mode::Calibrated);
    }

    #[test]
    fn playback_without_a_signal_suspends_auto_off_until_the_app_stops() {
        use std::time::Duration;
        let (mut tv, now) = app();
        // The app is ready. No phone input, video signal or visible panel
        // transition should be needed for the sound to keep playing.
        let ticket = tv.web_visit().unwrap();
        tv.film(true);
        tv.pass(now);
        assert!(tv.hub_frame().unwrap().film);
        assert!(tv.signal().is_none());
        // Check the no-signal deadline itself. A test browser has no
        // renderer, so it also has an independent first-frame deadline.
        assert!(tv.timers.next(tv.settings()).is_none());
        let stop = now + Duration::from_secs(1);
        tv.web_stopped(ticket, stop);
        tv.film(false);
        tv.pass(stop);
        assert_eq!(
            tv.timers.next(tv.settings()),
            Some(stop + Duration::from_secs(9 * 60))
        );
        assert_eq!(
            tv.pass(stop + Duration::from_secs(10 * 60)),
            Some(Order::Off)
        );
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
