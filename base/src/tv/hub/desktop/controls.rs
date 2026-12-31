// SPDX-License-Identifier: GPL-2.0-or-later
//! The keyboard and the mouse of the desktop, and the touchpad of a phone, which is a second
//! mouse there. `Tv::hid_report` asks here first for each report from USB or Bluetooth, and
//! `touchpad` beside `hid.rs` brings the phone's movements at their time. `typing` adds what
//! somebody types on the phone. While somebody sees the desktop and nothing of the TV covers it,
//! the desktop gets the report itself, in `Reports`, and `desktop.rs` beside `main.rs`
//! sends it on in the same turn of the main loop. Nothing here keeps, counts or prints a key.
//!
//! These always stay with the TV: Hub, Menu, Mute and the volume, and every key of the remote.
//! So whoever has only the remote, or a desktop that hangs, gets out. The remote's arrows
//! and OK also reach the desktop, which is enough to answer a question in a window.
//!
//! Without a keyboard and a mouse a page says so before the desktop opens. It gives way as
//! soon as one of them is there.
use super::sheet::{self, Step};
use super::{Key, Tv, typing};
use crate::controller::Press;
use crate::hid::{Button, Event, Local};
use crate::refresh::PICTURE;
use crate::settings::general::BLUETOOTH;
use lumo_line::desktop::Ask;
use lumo_line::hid::Input;
use lumo_line::page::Page;
use lumo_line::radio::{Kind, Link};
use std::collections::VecDeque;
use std::time::Instant;

/// Linux numbers of the left and the right mouse button.
const BUTTONS: [u16; 2] = [272, 273];

/// What the desktop has to hear next, in its order. Only a long text of a phone takes more
/// than one turn of the main loop. It has its own Debug because a key must never get into a
/// message.
#[derive(Clone, Default)]
pub(super) struct Reports {
    pub(super) waiting: VecDeque<Ask>,
    /// When the rest of a text goes on.
    pub(super) more_at: Option<Instant>,
    /// The buttons that a phone has pressed there and not released.
    touched: [bool; 2],
}

impl Reports {
    fn add(&mut self, report: Input) {
        self.waiting.push_back(Ask::Input(report));
    }
}

impl std::fmt::Debug for Reports {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Reports")
    }
}

pub(super) fn page(has_radio: bool) -> Page {
    let connect = match has_radio {
        true => {
            "Connect them over USB, or pair them in the menu under Bluetooth. Desktop then opens by itself."
        }
        false => "Connect them over USB. Desktop then opens by itself.",
    };
    sheet::page(
        "Desktop needs a keyboard and a mouse",
        &[
            ("later", "Not Now", connect),
            (
                "open",
                "Open Anyway",
                "You can look at Desktop and leave it with Back or Home.",
            ),
        ],
    )
}

impl Tv {
    /// Whether a keyboard or a mouse is connected over USB.
    pub(crate) fn wired_controls(&mut self, attached: bool) {
        self.desktop.is_wired = attached;
    }

    /// A paired one that rests counts too: it comes back when somebody touches it.
    fn has_controls(&self) -> bool {
        self.desktop.is_wired
            || self.radio_enabled()
                && self.radio_state().is_some_and(|state| {
                    state.devices.iter().any(|device| {
                        matches!(device.kind, Kind::Keyboard | Kind::Mouse)
                            && matches!(device.link, Link::Connected | Link::Asleep)
                    })
                })
    }

    /// Somebody has chosen the card.
    pub(in crate::tv::hub) fn choose_desktop(&mut self, now: Instant) {
        if self.desktop.run.is_some() || self.has_controls() {
            return self.open_desktop(now);
        }
        let has_radio = self.parts.contains(&&BLUETOOTH);
        if let Some(visit) = &mut self.hub {
            visit.show_step(Step::NoControls { has_radio });
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    /// The desktop that somebody has chosen, after the page about its keyboard.
    pub(super) fn open_awaited_desktop(&mut self, now: Instant) {
        if let Some(visit) = &mut self.hub {
            visit.leave_sheet();
            self.open_desktop(now);
        }
    }

    /// Call it whenever time passes. Every new device wakes the main loop.
    pub(in crate::tv::hub) fn await_controls(&mut self, now: Instant) {
        let sheet = self.hub.as_ref().and_then(|visit| visit.sheet.as_ref());
        if sheet.is_some_and(|sheet| matches!(sheet.step, Step::NoControls { .. }))
            && self.screen_on()
            && self.has_controls()
        {
            self.open_awaited_desktop(now);
        }
    }

    /// Not before its first picture, so that Back on a keyboard can still stop an opening.
    pub(in crate::tv) fn desktop_has_keys(&self) -> bool {
        let run = self.desktop.run.as_ref();
        run.is_some_and(|run| run.until.is_none())
            && self.desktop.leaving.is_none()
            && self.desktop_shown()
            && self.hub_ready()
            && !self.library_open()
    }

    /// Whether the desktop gets this report, or nobody because it only answered the warning
    /// that the TV turns off soon. Otherwise the TV takes it.
    pub(in crate::tv) fn desktop_takes(&mut self, local: Local, now: Instant) -> bool {
        if !self.desktop_has_keys() {
            return false;
        }
        let is_use = match (local.report, local.event) {
            (Input::Controller { .. }, _) => return false,
            (
                _,
                Some(Event::Key(
                    Key::Home | Key::Menu | Key::Mute | Key::Louder | Key::Quieter,
                    Press::Down,
                )),
            ) => return false,
            // Its programs repeat a key themselves until they hear of the release.
            (Input::Key { value: 2, .. }, _) => return true,
            // Always, also of a key that the TV took. The desktop ignores the release of a
            // key that isn't down, and without it a key could stay down there.
            (Input::Key { value: 0, .. } | Input::Cancel, _) => false,
            _ => true,
        };
        let is_motion = matches!(local.report, Input::Motion { .. });
        if !is_use || !self.only_keeps_on(is_motion, now) {
            self.desktop.reports.add(local.report);
        }
        true
    }

    /// Somebody uses the desktop. Whether that only answered the warning.
    pub(super) fn only_keeps_on(&mut self, is_motion: bool, now: Instant) -> bool {
        if !is_motion {
            self.interrupt_launch(now);
        }
        if let Some(visit) = &mut self.hub {
            visit.forget_shortcut();
        }
        let is_answer = self.app_activity(now);
        if is_answer {
            self.say("The TV stays on.", now);
        }
        is_answer
    }

    /// One step of a phone's touchpad, while the desktop has the keys. The second button is
    /// a right click here and not Back. A key held on a keyboard stays down.
    pub(in crate::tv) fn touch_in_desktop(&mut self, event: Event, now: Instant) {
        let (report, button) = match event {
            Event::Motion { dx: 0, dy: 0 } => return,
            Event::Motion { dx, dy } => (Input::Motion { dx, dy }, None),
            Event::Wheel { x, y } => (Input::Wheel { x, y }, None),
            Event::Button(button @ (Button::Left | Button::Right), Press::Down) => {
                let at = usize::from(button == Button::Right);
                let code = BUTTONS[at];
                (Input::Key { code, value: 1 }, Some(at))
            }
            // The touchpad has already noted what is up now.
            _ => return self.release_touch(),
        };
        if self.only_keeps_on(matches!(report, Input::Motion { .. }), now) {
            return;
        }
        if let Some(at) = button
            && std::mem::replace(&mut self.desktop.reports.touched[at], true)
        {
            let code = BUTTONS[at];
            let up = Input::Key { code, value: 0 };
            self.desktop.reports.add(up);
        }
        self.desktop.reports.add(report);
    }

    /// Release in the desktop what the phone doesn't hold any more, for whatever reason. That
    /// is no `Input::Cancel`, which means there that the TV has taken the keys back.
    fn release_touch(&mut self) {
        for (at, code) in BUTTONS.into_iter().enumerate() {
            if self.desktop.reports.touched[at] && !self.touchpad.holds(at) {
                self.desktop.reports.touched[at] = false;
                self.desktop.reports.add(Input::Key { code, value: 0 });
            }
        }
    }

    /// A key of the remote that a keyboard has too.
    pub(super) fn tap_in_desktop(&mut self, key: Key) {
        let code = match key {
            Key::Up => 103,
            Key::Left => 105,
            Key::Right => 106,
            Key::Down => 108,
            Key::Ok => 28,
            _ => return,
        };
        if self.desktop_has_keys() {
            for value in [1, 0] {
                self.desktop.reports.add(Input::Key { code, value });
            }
        }
    }

    /// For the desktop that `desktop_wish` has just described.
    pub fn desktop_reports(&mut self, now: Instant) -> Vec<Ask> {
        if !self.desktop_has_keys() {
            // It lets go of everything itself when it loses the keys. What waits is dropped.
            self.desktop.reports = Reports::default();
            return Vec::new();
        }
        self.release_touch();
        let reports = &mut self.desktop.reports;
        let mut typed = 0;
        let end = reports.waiting.iter().position(|ask| {
            typed += usize::from(matches!(ask, Ask::Type(_)));
            typed > typing::AT_ONCE
        });
        reports.more_at = end.map(|_| now + PICTURE);
        let end = end.unwrap_or(reports.waiting.len());
        reports.waiting.drain(..end).collect()
    }
}

#[cfg(test)]
mod tests;
