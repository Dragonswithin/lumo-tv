// SPDX-License-Identifier: GPL-2.0-or-later
//! The keyboard and the mouse of the desktop. `Tv::hid_report` asks here first for each report
//! from USB or Bluetooth. While somebody sees the desktop and nothing of the TV covers it,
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
use super::{Key, Tv};
use crate::controller::Press;
use crate::hid::{Event, Local};
use crate::settings::general::BLUETOOTH;
use lumo_line::hid::Input;
use lumo_line::page::Page;
use lumo_line::radio::{Kind, Link};
use std::time::Instant;

/// What the desktop has to hear next, at most what one turn of the main loop brings. It has
/// its own Debug because a key must never get into a message.
#[derive(Clone, Default)]
pub(super) struct Reports(Vec<Input>);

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
    pub(super) fn desktop_has_keys(&self) -> bool {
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
        if is_use {
            self.touchpad.clear();
            if !matches!(local.report, Input::Motion { .. }) {
                self.interrupt_launch(now);
            }
            if let Some(visit) = &mut self.hub {
                visit.forget_shortcut();
            }
            if self.app_activity(now) {
                self.say("The TV stays on.", now);
                return true;
            }
        }
        self.desktop.reports.0.push(local.report);
        true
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
            let press = [1, 0].map(|value| Input::Key { code, value });
            self.desktop.reports.0.extend(press);
        }
    }

    /// For the desktop that `desktop_wish` has just described.
    pub fn desktop_reports(&mut self) -> Vec<Input> {
        std::mem::take(&mut self.desktop.reports.0)
    }
}

#[cfg(test)]
mod tests;
