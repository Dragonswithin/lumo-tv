// SPDX-License-Identifier: GPL-2.0-or-later
//! Local input belongs to the visible controls. Only a fresh motion can
//! point at a row. A redraw, timeout or a key on another remote never can.
use super::{Key, Order, Tv};
use crate::controller::Press;
use crate::hid::{Button, Event, Local};
use crate::view::{Scene, Target, Targets, View};
use crate::{HEIGHT, WIDTH};
use std::time::{Duration, Instant};

mod touchpad;
pub(super) use touchpad::Touchpad;

const STAYS: Duration = Duration::from_secs(3);
// A resting mouse can drift by a few pixels. Keep fine positioning
// available as soon as the pointer is visible.
const WAKE_DISTANCE: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Mouse,
    Touchpad,
}

#[derive(Clone, Debug)]
pub(super) struct Pointer {
    x: i32,
    y: i32,
    pub(super) until: Option<Instant>,
    source: Source,
    drift: [i32; 2],
    down: Option<Target>,
    targets: Targets,
    wheel: [i32; 2],
    next_seek: Option<Instant>,
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            x: WIDTH as i32 / 2,
            y: HEIGHT as i32 / 2,
            until: None,
            source: Source::Mouse,
            drift: [0; 2],
            down: None,
            targets: vec![],
            wheel: [0; 2],
            next_seek: None,
        }
    }
}

impl Pointer {
    pub(super) fn hide(&mut self) {
        self.until = None;
        self.release();
    }

    fn release(&mut self) {
        self.drift = [0; 2];
        self.down = None;
        self.wheel = [0; 2];
    }

    // Only the device that pressed may complete the click. Don't mix
    // wheel fractions or resting drift between unrelated controllers.
    fn take(&mut self, source: Source, event: Event) -> bool {
        if source != self.source {
            if self.down.is_some() || matches!(event, Event::Cancel | Event::Button(_, Press::Up)) {
                return false;
            }
            self.release();
            self.source = source;
        }
        true
    }

    pub(super) fn expire(&mut self, now: Instant) {
        if self.until.is_some_and(|end| now >= end) {
            self.hide();
        }
    }

    fn target(&self) -> Option<Target> {
        self.targets.iter().rev().find_map(|(a, t)| {
            ((a.x..a.right()).contains(&self.x) && (a.y..a.bottom()).contains(&self.y))
                .then_some(*t)
        })
    }

    // Count net travel, so slow deliberate motion works and alternating
    // reports cancel. Ignore jitter before it can affect focus or timers.
    fn motion(&mut self, dx: i32, dy: i32) -> Option<Event> {
        if self.until.is_some() {
            return Some(Event::Motion { dx, dy });
        }
        let dx = self.drift[0].saturating_add(dx);
        let dy = self.drift[1].saturating_add(dy);
        if dx.saturating_pow(2).saturating_add(dy.saturating_pow(2)) < WAKE_DISTANCE.pow(2) {
            self.drift = [dx, dy];
            return None;
        }
        self.drift = [0; 2];
        Some(Event::Motion { dx, dy })
    }

    // Fine wheels can send several small reports for a single notch.
    // Limit a burst to one navigation per picture, with no delayed actions.
    fn roll(&mut self, x: i32, y: i32) -> Option<Key> {
        for (i, d) in [x, y].into_iter().enumerate() {
            self.wheel[i] = self.wheel[i].saturating_add(d);
        }
        let [x, y] = self.wheel;
        self.wheel = [x % 120, y % 120];
        match (x / 120, y / 120) {
            (_, 1..) => Some(Key::Up),
            (_, ..=-1) => Some(Key::Down),
            (1.., _) => Some(Key::Right),
            (..=-1, _) => Some(Key::Left),
            _ => None,
        }
    }
}

impl Tv {
    fn accepts_pointer(&self) -> bool {
        self.screen_on()
            && self.pin.is_none()
            && self.keyboard().is_none()
            && (self.choice.is_some()
                || self
                    .menu
                    .as_ref()
                    .is_some_and(|m| !m.is_hidden() && m.is_list())
                || self.menu.is_none()
                    && self.hub.is_some()
                    && self.web_visit().is_none()
                    && !self.desktop_shown())
    }

    pub(crate) fn pointer(&self) -> Option<(i32, i32)> {
        self.pointer.until?;
        self.accepts_pointer()
            .then_some((self.pointer.x, self.pointer.y))
    }

    pub(crate) fn pointer_frame(&mut self, view: &View, scene: &Scene) {
        self.touchpad.presented(self.pointer(), Instant::now);
        if !self.accepts_pointer() {
            self.pointer.hide();
            self.pointer.targets.clear();
            return;
        }
        view.targets(scene, &mut self.pointer.targets);
        if self.pointer.down != self.pointer.target() {
            self.pointer.down = None;
        }
    }

    fn point_at(&mut self, target: Target, click: bool, now: Instant) -> bool {
        match target {
            Target::Input(card) if self.choice.is_some() && self.cards().contains(&card) => {
                self.open(card, false, now);
                true
            }
            Target::Menu(depth, row, identity) if self.choice.is_none() => {
                let Some(menu) = self.menu.as_ref() else {
                    return false;
                };
                let page = crate::language::speak(self.language(), || menu.page(self));
                if page.depth != depth || page.identity(row) != Some(identity) {
                    return false;
                }
                self.menu
                    .as_mut()
                    .is_some_and(|m| m.point_to(depth, row, now))
            }
            Target::Row(ticket, i) if click && self.hub_ready() => self.point_to_row(ticket, i),
            Target::Media(ticket) if click && self.hub_ready() => self.hub_ticket == ticket,
            _ => false,
        }
    }

    /// The keyboard reports its own repeats. Never arm the independent
    /// repeat timer for a local press, even if the receiver is pulled out.
    fn local_tap(&mut self, key: Key, now: Instant) -> Option<Order> {
        let order = self.press_key(key, now);
        self.release();
        order
    }

    fn edit_local(&mut self, event: Event, now: Instant) -> Option<Order> {
        self.pointer.hide();
        let finish = if let Some(m) = &mut self.menu {
            m.local_entry(event, now)
        } else if self.player_keyboard().is_some() {
            self.player_edit(event, now)
        } else {
            self.web_edit(event, now)
        };
        if finish {
            self.local_tap(Key::Ok, now)
        } else {
            None
        }
    }

    fn roll(&mut self, x: i32, y: i32, now: Instant) -> Option<Order> {
        // A free-spinning wheel can send a burst long after a touch.
        // Ignore it during the quarter-second guard, even partial steps.
        let movie = self.film_has_keys();
        if movie && self.pointer.next_seek.is_some_and(|t| now < t) {
            self.pointer.wheel = [0; 2];
            return None;
        }
        let key = self.pointer.roll(x, y)?;
        if movie {
            self.pointer.wheel = [0; 2];
            self.pointer.next_seek = Some(now + Duration::from_millis(250));
        }
        self.pointer.down = None;
        if self.menu.is_none() && self.choice.is_none() && self.hub.is_some() {
            let key = match key {
                Key::Up | Key::Left if self.film_has_keys() => Key::Rewind,
                Key::Down | Key::Right if self.film_has_keys() => Key::Forward,
                _ => key,
            };
            return self.act_in_hub(key, true, now);
        }
        let key = if self.choice.is_some() {
            if matches!(key, Key::Down | Key::Right) {
                Key::Right
            } else {
                Key::Left
            }
        } else if matches!(key, Key::Down | Key::Right) {
            Key::Down
        } else {
            Key::Up
        };
        self.act(key, None, now)
    }

    /// One report of a keyboard, a mouse or another local device. While the
    /// optional desktop has them, it gets nearly all of their reports itself.
    pub fn hid_report(&mut self, local: Local, now: Instant) -> Option<Order> {
        if self.desktop_takes(local, now) {
            return None;
        }
        self.hid(local.event?, now)
    }

    /// One event from a local device. There is no text buffer outside
    /// the editor, and no delivery behind a pairing prompt.
    pub fn hid(&mut self, event: Event, now: Instant) -> Option<Order> {
        if self.library_hid(event, now) {
            return None;
        }
        self.hid_from(Source::Mouse, event, now)
    }

    fn hid_from(&mut self, source: Source, event: Event, now: Instant) -> Option<Order> {
        use Press::{Down, Held, Up};
        self.pointer.expire(now);
        if matches!(
            event,
            Event::Cancel | Event::Motion { .. } | Event::Wheel { .. } | Event::Button(..)
        ) && !self.pointer.take(source, event)
        {
            return None;
        }
        if event == Event::Cancel {
            if source == Source::Touchpad {
                self.pointer.release();
            } else {
                self.pointer.hide();
            }
            return None;
        }
        if self.asleep || self.pin.is_some() && event != Event::Key(Key::Back, Down) {
            return None;
        }
        let pointer = self.accepts_pointer();
        let web = self.web_visit().is_some() && self.hub_ready() && !self.is_typing();
        let event = match event {
            Event::Key(_, Up) | Event::Motion { dx: 0, dy: 0 } | Event::Wheel { x: 0, y: 0 } => {
                return None;
            }
            Event::Key(Key::Sleep | Key::Power | Key::On | Key::Off, _) => return None,
            Event::Key(k, Held) if !matches!(k, Key::Up | Key::Down | Key::Left | Key::Right) => {
                return None;
            }
            Event::Key(Key::PlayPause, _) if self.is_open() && !self.film_has_keys() => {
                return None;
            }
            Event::Motion { dx, dy } if pointer => self.pointer.motion(dx, dy)?,
            Event::Button(Button::Back | Button::Right, Down) if web => Event::Key(Key::Back, Down),
            Event::Motion { .. } | Event::Button(..) if !pointer => return None,
            Event::Button(Button::Left, Down) if self.pointer.until.is_none() => return None,
            Event::Button(Button::Left, Up) if self.pointer.down.is_none() => return None,
            Event::Button(Button::Left, Down | Up)
            | Event::Button(Button::Back | Button::Right, Down) => event,
            Event::Button(..) => return None,
            Event::Wheel { .. } if !pointer && !web => return None,
            Event::Next | Event::Previous if !self.film_has_keys() => return None,
            Event::Boundary { end: true } if !self.is_typing() => return None,
            Event::Text(_) | Event::Delete | Event::Backspace if !self.is_typing() => return None,
            _ => event,
        };
        if source == Source::Mouse {
            self.touchpad.clear();
        }
        if matches!(
            event,
            Event::Button(..) | Event::Wheel { .. } | Event::Next | Event::Previous
        ) && self.interrupt_launch(now)
            && matches!(event, Event::Button(Button::Left, _))
        {
            self.pointer.down = None;
            return None;
        }
        if let Some(visit) = &mut self.hub {
            visit.forget_shortcut();
        }
        if self.app_activity(now) {
            self.pointer.hide();
            self.say("The TV stays on.", now);
            return None;
        }
        if self.is_typing()
            && matches!(
                event,
                Event::Text(_)
                    | Event::Boundary { .. }
                    | Event::Delete
                    | Event::Backspace
                    | Event::Key(Key::Back | Key::Ok | Key::Left | Key::Right, _)
            )
        {
            return self.edit_local(event, now);
        }
        match event {
            Event::Motion { dx, dy } => {
                let p = &mut self.pointer;
                let (x, y) = (p.x, p.y);
                p.x = p.x.saturating_add(dx).clamp(0, WIDTH as i32 - 1);
                p.y = p.y.saturating_add(dy).clamp(0, HEIGHT as i32 - 1);
                if source == Source::Touchpad {
                    let travel = u64::from(x.abs_diff(p.x) + y.abs_diff(p.y));
                    self.touchpad.travel = self.touchpad.travel.saturating_add(travel);
                    self.touchpad.changed |= travel != 0;
                } else {
                    self.touchpad.changed = false;
                }
                p.until = Some(now + STAYS);
                if p.target() != p.down {
                    p.down = None;
                }
                if let Some(target) = p.target() {
                    self.point_at(target, false, now);
                }
            }
            Event::Button(Button::Left, Down) => {
                self.pointer.down = self.pointer.target();
            }
            Event::Button(Button::Left, Up) => {
                let target = self.pointer.down.take()?;
                if self.pointer.target() == Some(target) && self.point_at(target, true, now) {
                    let order = self.local_tap(Key::Ok, now);
                    if self.accepts_pointer() {
                        self.pointer.until = Some(now + STAYS);
                    }
                    return order;
                }
            }
            Event::Button(Button::Back | Button::Right, Down) => {
                return self.local_tap(Key::Back, now);
            }
            Event::Wheel { x, y } => return self.roll(x, y, now),
            Event::Boundary { end: false } => return self.local_tap(Key::Home, now),
            Event::Key(k, _) => return self.local_tap(k, now),
            Event::Tab { reverse } => {
                return self.local_tap(if reverse { Key::Up } else { Key::Down }, now);
            }
            Event::Next | Event::Previous => {
                self.pointer.hide();
                self.change_track(event == Event::Next, now);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;
    use crate::input::{Card, Input};
    use crate::screen::scene;
    use crate::settings::Settings;
    use Press::{Down, Up};

    pub(super) fn render(tv: &mut Tv, now: Instant) {
        let mut view = View::new();
        let mut canvas = Canvas::new();
        let scene = scene(tv, false);
        for millis in [0, 300, 600, 900] {
            view.draw(&mut canvas, &scene, now + Duration::from_millis(millis));
        }
        tv.pointer_frame(&view, &scene);
    }

    fn point(tv: &mut Tv, find: impl Fn(Target) -> bool, now: Instant) {
        let area = tv.pointer.targets.iter().find(|(_, t)| find(*t)).unwrap().0;
        tv.hid(
            Event::Motion {
                dx: area.x + area.width / 2 - tv.pointer.x,
                dy: area.y + area.height / 2 - tv.pointer.y,
            },
            now,
        );
    }

    #[test]
    fn only_motion_can_hover_and_a_hidden_click_cannot_choose() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.hid(Event::Key(Key::Menu, Down), now);
        render(&mut tv, now);
        let focus = |t: &Tv| t.menu().unwrap().page(t).focus;
        let second = |t| matches!(t, Target::Menu(0, Some(1), _));
        point(&mut tv, second, now);
        assert_eq!(focus(&tv), Some(1));
        tv.pass(now + STAYS);
        assert!(tv.pointer().is_none());
        tv.press(Key::Down, now + STAYS);
        tv.release();
        render(&mut tv, now + STAYS);
        for e in [
            Event::Motion { dx: 0, dy: 0 },
            Event::Motion { dx: 3, dy: 0 },
            Event::Motion { dx: -3, dy: 1 },
            Event::Button(Button::Left, Down),
            Event::Button(Button::Left, Up),
        ] {
            tv.hid(e, now + STAYS);
        }
        assert!(tv.pointer().is_none());
        assert_eq!(focus(&tv), Some(2));
        assert_eq!(tv.menu().unwrap().page(&tv).depth, 0);
        tv.hid(Event::Wheel { x: 0, y: 60 }, now + STAYS);
        assert_eq!(focus(&tv), Some(2));
        tv.hid(Event::Wheel { x: 0, y: 60 }, now + STAYS);
        assert_eq!(focus(&tv), Some(1));
    }

    #[test]
    fn four_pixels_wake_the_pointer_then_one_pixel_moves_it() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.hid(Event::Key(Key::Menu, Down), now);
        let (x, y) = (tv.pointer.x, tv.pointer.y);
        let motion = |dx, dy| Event::Motion { dx, dy };
        tv.hid(motion(3, 0), now);
        tv.hid(Event::Cancel, now);
        for _ in 0..3 {
            tv.hid(motion(1, 0), now);
            assert!(tv.pointer().is_none());
        }
        tv.hid(motion(1, 0), now);
        assert_eq!(tv.pointer(), Some((x + 4, y)));
        tv.hid(motion(0, -1), now);
        assert_eq!(tv.pointer(), Some((x + 4, y - 1)));
        tv.hid(motion(-2, 2), now + STAYS);
        assert!(tv.pointer().is_none());
        tv.hid(motion(-1, 1), now + STAYS);
        assert_eq!(tv.pointer(), Some((x + 1, y + 2)));
        tv.hid(motion(i32::MIN, i32::MAX), now + 2 * STAYS);
        assert_eq!(tv.pointer(), Some((0, HEIGHT as i32 - 1)));
    }

    #[test]
    fn removal_cancels_click_and_a_new_click_selects_the_card() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.press(Key::Input, now);
        render(&mut tv, now);
        let input = Input::hdmi(2).unwrap();
        point(&mut tv, |t| t == Target::Input(Card::Socket(input)), now);
        let button = |p| Event::Button(Button::Left, p);
        for e in [button(Down), Event::Cancel, button(Up)] {
            assert!(tv.hid(e, now).is_none());
        }
        assert_ne!(tv.input(), input);
        tv.hid(Event::Motion { dx: 4, dy: 0 }, now);
        tv.hid(button(Down), now);
        assert_eq!(tv.hid(button(Up), now), Some(Order::Show(input)));
        assert!(tv.pointer().is_none());
    }

    #[test]
    fn no_wake_repeats_or_power_from_an_accessory() {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        for k in [Key::Off, Key::Sleep, Key::Power] {
            assert!(tv.hid(Event::Key(k, Down), now).is_none());
        }
        tv.hid(Event::Key(Key::Menu, Down), now);
        tv.hid(Event::Key(Key::Down, Down), now);
        tv.pass(now + Duration::from_secs(1));
        assert_eq!(tv.menu().unwrap().page(&tv).focus, Some(1));
        assert!(tv.held.is_none());
        tv.press(Key::Off, now);
        tv.hid(Event::Key(Key::Home, Down), now);
        assert!(tv.is_asleep());
    }
}
