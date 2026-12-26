// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo's own picture: what a person can see of the TV's state.
//!
//! `Screen` owns the `layer` and everything that is drawn on it. The main loop hands it
//! the state with `look_at` after each event, and calls `show` whenever the next picture is
//! due. `scene` decides what of the state is on the screen, and `view` how it looks.
//!
//! If the layer takes no picture, the TV goes on without one and tries again. The keys
//! and the inputs work without it.
use crate::canvas::Canvas;
use crate::input::Input;
use crate::keyboard::Keyboard;
use crate::layer::Layer;
use crate::note;
use crate::tv::Tv;
use crate::view::{Choice, Scene, Socket, State, View, Volume};
use std::io::Result;
use std::time::{Duration, Instant};

/// How long to wait before another try with the layer.
const AGAIN: Duration = Duration::from_millis(200);

pub struct Screen {
    layer: Layer,
    canvas: Canvas,
    view: View,
    /// What is on the screen, and the keyboard over it.
    scene: Scene,
    keyboard: Option<Keyboard>,
    /// Whether the TV still waits for its first picture.
    welcome: bool,
    failed: bool,
}

impl Screen {
    /// Take the layer and show it, empty.
    pub fn open() -> Result<Self> {
        let mut layer = Layer::open()?;
        let mut canvas = Canvas::new();
        layer.update(&mut canvas)?;
        layer.show(true)?;
        Ok(Self {
            layer,
            canvas,
            view: View::new(),
            scene: Scene::default(),
            keyboard: None,
            welcome: true,
            failed: false,
        })
    }

    /// Take over the state after anything in it can have changed. A page of the menu takes
    /// as long to put together as to draw, so this is not a part of every picture.
    pub fn look_at(&mut self, tv: &Tv) {
        self.welcome &= tv.signal().is_none() && !tv.trouble();
        self.scene = scene(tv, self.welcome);
        self.keyboard = tv.keyboard().cloned();
    }

    /// Show it as it should look by now. Returns when to call this again if nothing else
    /// happens. While something moves, it waits for the panel, up to 17 ms.
    pub fn show(&mut self, now: Instant) -> Option<Instant> {
        let (canvas, keyboard) = (&mut self.canvas, self.keyboard.as_ref());
        let next = self.view.draw_with(canvas, &self.scene, keyboard, now);
        match self.layer.update(&mut self.canvas) {
            Ok(_) => {
                self.failed = false;
                next
            }
            Err(error) => {
                if !self.failed {
                    note!("the screen layer: {error}");
                    self.failed = true;
                }
                Some(now + AGAIN)
            }
        }
    }
}

/// What of the state is on the screen. If two things would be in the same place, `view`
/// decides which one waits.
pub(crate) fn scene(tv: &Tv, welcome: bool) -> Scene {
    if tv.is_asleep() {
        return Scene::default();
    }
    let trouble = tv.trouble() && tv.signal().is_none();
    Scene {
        welcome,
        volume: tv
            .level()
            .volume
            .filter(|_| tv.shows_volume())
            .map(|level| Volume {
                level,
                muted: tv.level().muted,
            }),
        choice: tv.choice().map(|choice| Choice {
            sockets: tv
                .visible_sockets()
                .map(|input| socket(tv, input))
                .collect(),
            chosen: tv.input(),
            focus: choice.focus,
            has_cast: tv.has_cast(),
        }),
        // The words about the trouble already name the input.
        label: (tv.shows_label() && !trouble).then(|| socket(tv, tv.input())),
        trouble: trouble.then(|| socket(tv, tv.input())),
        notice: tv.notice().map(Into::into),
        pin: tv.pin().map(Into::into),
        page: tv
            .menu()
            .filter(|menu| !menu.is_hidden())
            .map(|menu| menu.page(tv)),
        terms: tv
            .menu()
            .is_some_and(|menu| !menu.is_hidden() && menu.asks_for_terms(tv)),
    }
}

fn socket(tv: &Tv, input: Input) -> Socket {
    let chosen = input == tv.input();
    let state = match tv.signal().filter(|_| chosen) {
        Some(signal) => State::Picture(signal),
        None if tv.connected(input) == Some(false) => State::Empty,
        None if chosen && tv.trouble() => State::Asleep,
        None => State::Connected,
    };
    Socket {
        input,
        name: tv.shown_name(input),
        state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Key;
    use crate::settings::Settings;
    use crate::signal::Signal;

    fn hdmi(number: u8) -> Input {
        Input::hdmi(number).unwrap()
    }

    fn signal() -> Signal {
        Signal {
            width: 1920,
            height: 1080,
            interlaced: false,
            rate: 60,
            hdr: None,
        }
    }

    /// A TV with devices on HDMI-1 and HDMI-3.
    fn tv() -> (Tv, Instant) {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read("hdmi1.name_input = Player\n"), now);
        tv.plugged([true, false, true, false, false], now);
        (tv, now)
    }

    /// Let enough time pass for everything that goes away by itself.
    fn rest(tv: &mut Tv, now: Instant) {
        let end = now + Duration::from_secs(60);
        while let Some(next) = tv.next().filter(|next| *next < end) {
            tv.pass(next);
        }
    }

    #[test]
    fn a_picture_that_nobody_touches_stays_free() {
        let (mut tv, now) = tv();
        tv.picture(Some(signal()), now);
        rest(&mut tv, now);
        assert_eq!(scene(&tv, false), Scene::default());
    }

    #[test]
    fn the_choice_tells_what_every_socket_has() {
        let (mut tv, now) = tv();
        tv.picture(Some(signal()), now);
        tv.press(Key::Input, now);
        let sockets = scene(&tv, false).choice.unwrap().sockets;
        let states: Vec<_> = sockets.iter().map(|socket| socket.state).collect();
        let (empty, connected) = (State::Empty, State::Connected);
        let expected = [State::Picture(signal()), empty, connected, empty, empty];
        assert_eq!(states, expected);
        assert_eq!(sockets[0].name.as_deref(), Some("Player"));
        assert_eq!(sockets[1].name, None);
    }

    /// With question marks for a name nobody knows which input it is.
    #[test]
    fn an_input_whose_name_the_tv_cannot_write_has_the_one_of_its_socket() {
        let names = "hdmi1.name_input = 任天堂\nhdmi2.name_input = Küche\n";
        let mut tv = Tv::new(Settings::read(names), Instant::now());
        let now = Instant::now();
        assert_eq!(scene(&tv, false).label.unwrap().name, None);
        tv.press(Key::Input, now);
        let sockets = scene(&tv, false).choice.unwrap().sockets;
        let names = sockets.iter().map(|socket| socket.name.as_deref());
        let expected = [None, Some("Küche"), None, None, None];
        assert_eq!(names.collect::<Vec<_>>(), expected);
        assert!(tv.about_input(false).starts_with("HDMI-1"));
        // Phones get the name as it is.
        assert_eq!(tv.settings().input_name(hdmi(1)), Some("任天堂"));
    }

    #[test]
    fn a_name_does_not_say_its_socket_again() {
        let names = "hdmi1.name_input = HDMI-1 Player\nhdmi2.name_input = hdmi 2\n\
                     hdmi3.name_input = HDMI3: PC\nhdmi4.name_input = HDMI 4K Box\n\
                     hdmi5.name_input = HDMI-4 Console\n";
        let mut tv = Tv::new(Settings::read(names), Instant::now());
        tv.press(Key::Input, Instant::now());
        let sockets = scene(&tv, false).choice.unwrap().sockets;
        let names = sockets.iter().map(|socket| socket.name.as_deref());
        let expected = [
            Some("Player"),
            None,
            Some("PC"),
            // The last two say something else.
            Some("HDMI 4K Box"),
            Some("HDMI-4 Console"),
        ];
        assert_eq!(names.collect::<Vec<_>>(), expected);
        assert_eq!(tv.settings().input_name(hdmi(1)), Some("HDMI-1 Player"));
    }

    #[test]
    fn a_device_names_its_socket_until_somebody_else_does() {
        let names = "hdmi1.name_input = Film box\nhdmi2.name_input = HDMI-2\n";
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(names), now);
        tv.pass(now);
        for (address, socket) in [(4, 1), (8, 2), (11, 3)] {
            tv.hear(&[address << 4 | 15, 0x84, socket << 4, 0, 4], now);
            tv.hear(&[&[address << 4, 0x47], &b"Chromecast"[..]].concat(), now);
        }
        tv.press(Key::Input, now);
        let sockets = scene(&tv, false).choice.unwrap().sockets;
        let names = sockets.iter().map(|socket| socket.name.as_deref());
        let own = Some("Chromecast");
        let expected = [Some("Film box"), own, own, None, None];
        assert_eq!(names.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_missing_picture_gets_words_instead_of_a_label() {
        for (input, state) in [(3, State::Asleep), (2, State::Empty)] {
            let (mut tv, now) = tv();
            tv.picture(Some(signal()), now);
            tv.press(Key::Socket(hdmi(input)), now);
            tv.release();
            let changing = scene(&tv, false);
            assert!(changing.label.is_some() && changing.trouble.is_none());
            rest(&mut tv, now);
            tv.press(Key::Info, now);
            let missing = scene(&tv, false);
            assert_eq!(missing.label, None);
            assert_eq!(missing.trouble.unwrap().state, state);
        }
    }

    #[test]
    fn the_menu_and_a_notice_are_on_the_screen() {
        let (mut tv, now) = tv();
        tv.picture(Some(signal()), now);
        tv.press(Key::Menu, now);
        tv.press(Key::Sleep, now);
        let scene = scene(&tv, false);
        assert_eq!(scene.page.map(|page| page.title).as_deref(), Some("Menu"));
        assert!(scene.notice.unwrap().contains("30 minutes"));
        assert_eq!(scene.label, None);
    }
}
