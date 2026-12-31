// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo's own picture: what a person can see of the TV's state.
//!
//! `Screen` owns the `layer` and everything that is drawn on it. The main loop hands it
//! the state with `look_at` after each event, and calls `show` whenever the next picture is
//! due. `scene` decides what of the state is on the screen, and `view` how it looks.
//!
//! If the layer takes no picture, the TV goes on without one and tries again. The keys
//! and the inputs work without it.
#[cfg(all(test, not(feature = "menu-gpu")))]
mod ready;
mod timing;

use crate::canvas::Canvas;
use crate::graphics::Graphics;
use crate::input::Input;
use crate::keyboard::Keyboard;
use crate::language::{self, speak};
use crate::layer::Layer;
use crate::note;
use crate::tv::Tv;
use crate::view::{Choice, Scene, Socket, State, View, Volume};
use crate::worker::Display;
use std::io::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};
pub(crate) use timing::Timing;

/// How long to wait before another try with the layer.
const AGAIN: Duration = Duration::from_millis(200);

pub struct Screen {
    layer: Layer,
    canvas: Canvas,
    graphics: Graphics,
    wake: Arc<dyn Fn() + Send + Sync>,
    local: Option<(u64, Display)>,
    view: View,
    /// What is on the screen, and the keyboard over it.
    scene: Scene,
    scene_cost: crate::pace::Cost,
    keyboard: Option<Keyboard>,
    /// Whether the TV still waits for its first picture.
    welcome: bool,
    failed: bool,
}

impl Screen {
    /// Take the layer and show it, empty.
    pub fn open(wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let mut layer = Layer::open()?;
        let mut canvas = Canvas::new();
        layer.update(&mut canvas)?;
        layer.show(true)?;
        let wake = Arc::new(wake);
        let ready = wake.clone();
        Ok(Self {
            layer,
            canvas,
            graphics: Graphics::new(move || ready()),
            wake,
            local: None,
            view: View::new(),
            scene: Scene::default(),
            scene_cost: crate::pace::Cost::default(),
            keyboard: None,
            welcome: true,
            failed: false,
        })
    }

    /// The way for the turned films of this visit to Player. It ends with the visit.
    pub fn local(&mut self, visit: u64) -> Display {
        let display = Display::new(self.wake.clone());
        self.local = Some((visit, display.clone()));
        display
    }

    /// Take over the state after anything in it can have changed. A page of the menu takes
    /// as long to put together as to draw, so this is not a part of every picture.
    pub fn look_at(&mut self, tv: &Tv) {
        let start = Instant::now();
        self.welcome &= tv.signal().is_none() && !tv.trouble();
        let next = speak(tv.language(), || scene(tv, self.welcome));
        if next.page.is_some() != self.scene.page.is_some() {
            self.graphics.panel.cancel();
        }
        self.scene = next;
        self.keyboard = tv.keyboard().cloned();
        self.view.cursor(tv.pointer());
        self.view
            .radio_code(tv.menu().and_then(|m| m.radio_code(tv)));
        #[cfg(feature = "bluetooth-setup")]
        self.view.setup(tv.setup_picture());
        self.scene_cost.add(start.elapsed());
    }

    /// Show it as it should look by now. Returns when to call this again if nothing else
    /// happens. While something moves, it waits for the panel, see `Layer::update`.
    pub fn show(&mut self, now: Instant, tv: &mut Tv) -> Option<Instant> {
        tv.timing.scene = self.scene_cost;
        let (canvas, keyboard) = (&mut self.canvas, self.keyboard.as_ref());
        if self
            .local
            .as_ref()
            .is_some_and(|(id, _)| tv.player_visit() != Some(*id))
        {
            self.local = None;
        }
        let local = self
            .local
            .as_ref()
            .and_then(|(_, display)| display.current());
        // Stop and seek end the stream before Player's next page is here.
        // Until then the last picture is still in the decoder, on its side,
        // so the canvas goes on covering it.
        if local.is_some()
            || !self
                .scene
                .hub
                .as_ref()
                .and_then(|h| h.player.as_ref())
                .is_some_and(|p| p.visible)
        {
            self.view.local(local.is_some());
        }
        // Qualification takes longer than an opening animation. Warm
        // the optional renderer over a picture, before the first key.
        let settings =
            (tv.signal().is_some() || self.scene.page.is_some() || self.view.menu_visible())
                && self.scene.hub.is_none()
                && keyboard.is_none()
                && self.scene.pin.is_none()
                && !self.view.radio_prompt()
                && !tv.hub_selected()
                && tv.web_visit().is_none()
                && !tv.is_asleep()
                && tv.input().is_socket();
        self.graphics
            .prepare_panel(settings, self.layer.on_canvas());
        let start = Instant::now();
        // What moves is drawn as it should be when the panel takes this picture.
        let time = self.layer.pace.begin(now);
        let next = speak(tv.language(), || {
            self.view.draw_with(canvas, &self.scene, keyboard, time)
        });
        let next = self.layer.pace.drawn(next);
        let draw = start.elapsed();
        self.graphics.controls.clone_from(&self.view.controls);
        // Keep the CPU scene current even when the panel is moving on
        // the GPU. Any new overlay or late frame can use it immediately.
        if let Some(wake) = self.graphics.panel.show(
            || self.view.menu_slide(),
            |slot| {
                let start = Instant::now();
                let shown = self.layer.graphics(slot).map(|()| true);
                tv.timing.panel = self.layer.pace.panel();
                tv.timing
                    .exchange(timing::Path::Motion, draw, start, Instant::now(), shown)
            },
        ) {
            tv.timing.follow(now, Some(now), None);
            self.failed = false;
            return Some(wake);
        }
        if tv.signal().is_none() && !self.view.menu_visible() {
            self.graphics.prepare_panel(false, false);
        }
        let frame = match &local {
            Some((_, sample)) => sample.as_ref().filter(|_| self.view.sees_local()),
            None => self.view.graphics(),
        };
        let visit = local.as_ref().map(|(id, _)| *id).or_else(|| tv.web_visit());
        // The panel gets dark at once with the TV, so no page moves away before that.
        let turn = self.view.turn().filter(|_| !tv.is_asleep());
        let rows = self.view.rows();
        let idle = next.is_none()
            && turn.is_none()
            && frame.is_none()
            && keyboard.is_none()
            && !tv.hub_selected()
            && tv.web_visit().is_none()
            && self.scene == Scene::default();
        let result = self.graphics.update(visit, frame, now, |slot| {
            let path = match slot {
                None => timing::Path::Canvas,
                Some(_) if frame.is_some_and(|f| f.video().is_some()) => timing::Path::Video,
                Some(_) => timing::Path::Motion,
            };
            let start = Instant::now();
            let shown = match slot {
                Some(slot) => self.layer.graphics(slot).map(|()| true),
                None => match turn {
                    Some(side) => self.layer.turn(canvas, side, rows),
                    None => self.layer.update_at(canvas, idle),
                },
            };
            tv.timing.panel = self.layer.pace.panel();
            tv.timing.exchange(path, draw, start, Instant::now(), shown)
        });
        let again = self.layer.again().then(Instant::now);
        let next = again.or(next);
        // A Web transition advances on flip reports, independent of the
        // native view's next timer. Completion ends its burst immediately.
        let pending = frame.map(|f| f.video().is_none() && matches!(result, Ok((false, _))));
        tv.timing.follow(now, next, pending);
        // An earlier movie picture may have reached the layer even
        // while the current scene is still waiting for its own draw.
        if let (Some((_, display)), Some((id, _))) = (&self.local, &local) {
            display.report(*id, self.graphics.status, result.is_err());
        } else {
            tv.web_graphics(self.graphics.status);
        }
        match result {
            Ok((shown, wake)) => {
                self.failed = false;
                #[cfg(feature = "bluetooth-setup")]
                if shown
                    && frame.is_none()
                    && self.layer.is_mostly_there()
                    && self.view.setup_asks()
                {
                    tv.setup_drawn(Instant::now());
                }
                if shown
                    && self.layer.is_mostly_there()
                    && (frame.is_some() || !self.view.has_video())
                {
                    acknowledge(tv, &self.view, &self.scene, keyboard);
                }
                // Only the unused lower frame gets one Settings page. It
                // never becomes visible without comparing the actual scene.
                let next = next.into_iter().chain(wake).min();
                if idle
                    && next.is_none()
                    && tv.screen_on()
                    && tv.input().is_socket()
                    && self.layer.can_clear_below()
                {
                    let wake = self.layer.clear_below(now, canvas, |blank| {
                        speak(tv.language(), || {
                            let page = crate::menu::Menu::open(now).page(tv);
                            View::new().draw(
                                blank,
                                &Scene {
                                    page: Some(page),
                                    ..Scene::default()
                                },
                                now,
                            );
                        });
                    });
                    tv.timing.panel = self.layer.pace.panel();
                    return wake;
                }
                next
            }
            Err(error) => {
                // Never wrap a new producer onto a slot that a failed
                // handoff might have left on screen.
                self.graphics.prepare_panel(false, false);
                if !self.failed {
                    note!("the screen layer: {error}");
                    self.failed = true;
                }
                Some(now + AGAIN)
            }
        }
    }
}

/// Only the frontmost control can acknowledge a successful draw.
pub fn acknowledge(tv: &mut Tv, view: &View, scene: &Scene, keyboard: Option<&Keyboard>) {
    tv.pointer_frame(view, scene);
    if let Some(keyboard) = keyboard {
        if view.hub_keyboard_shown() {
            tv.player_editor_shown(scene, keyboard);
        }
    } else if view.hub_uncovered() {
        tv.presented(scene);
    }
}

/// What of the state is on the screen, in the language of `language::speak`. If two things would be in the same place, `view`
/// decides which one waits.
pub fn scene(tv: &Tv, welcome: bool) -> Scene {
    if tv.is_asleep() {
        return Scene::default();
    }
    let hub = tv.hub_frame().map(Box::new);
    let trouble = tv.input() != Input::APP && tv.trouble() && tv.signal().is_none();
    Scene {
        welcome: welcome && hub.is_none(),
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
            hub: tv.has_hub().then_some(tv.hub_selected()),
            has_cast: tv.has_cast(),
        }),
        // The words about the trouble already name the input.
        label: (tv.input() != Input::APP && tv.shows_label() && !trouble)
            .then(|| socket(tv, tv.input())),
        hub,
        trouble: trouble.then(|| socket(tv, tv.input())),
        notice: tv.notice().map(language::tell),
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
        purpose: tv.settings().chosen_for(input).filter(|_| chosen),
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
