// SPDX-License-Identifier: GPL-2.0-or-later
//! One virtual keyboard and pointer in the compositor, made from `lumo_line::hid::Input`.
//! The keyboard has the layout that the person has chosen, see `keymap`. What somebody types
//! on a phone goes through the second keyboard in `typing`. Nothing here logs a key.
use crate::keymap::Keymap;
use crate::wire::{KEYBOARD_MANAGER, POINTER_MANAGER, SEAT, Wire};
use crate::{HEIGHT, Input, WIDTH};
use std::io::Result;
use std::path::Path;

pub struct Devices {
    keys: Keymap,
    keyboard: u32,
    pointer: u32,
    down: [bool; 768],
    cursor: [i32; 2],
    wheel: [i32; 2],
}

impl Devices {
    pub fn new(wire: &mut Wire, dir: &Path, layout: &str, variant: &str) -> Result<Self> {
        let pointer = wire.id()?;
        wire.send(POINTER_MANAGER, 0, &[SEAT, pointer])?;
        let keyboard = wire.id()?;
        wire.send(KEYBOARD_MANAGER, 0, &[SEAT, keyboard])?;
        let keys = Keymap::named(wire, keyboard, dir, layout, variant)?;
        let devices = Self {
            keys,
            keyboard,
            pointer,
            down: [false; 768],
            cursor: [960, 540],
            wheel: [0, 0],
        };
        devices.motion(wire, 0)?;
        Ok(devices)
    }

    fn motion(&self, wire: &Wire, time: u32) -> Result<()> {
        wire.send(
            self.pointer,
            1,
            &[
                time,
                self.cursor[0] as u32,
                self.cursor[1] as u32,
                WIDTH,
                HEIGHT,
            ],
        )?;
        wire.send(self.pointer, 4, &[])
    }

    fn key(&mut self, wire: &Wire, time: u32, code: u32, pressed: bool) -> Result<()> {
        let Some(held) = self.down.get_mut(code as usize) else {
            return Ok(());
        };
        if *held == pressed {
            return Ok(());
        }
        *held = pressed;
        let args = [time, code, u32::from(pressed)];
        if (0x110..=0x117).contains(&code) {
            wire.send(self.pointer, 2, &args)?;
            wire.send(self.pointer, 4, &[])
        } else {
            wire.send(self.keyboard, 1, &args)?;
            self.keys
                .update(wire, self.keyboard, code, u32::from(pressed))
        }
    }

    pub fn input(&mut self, wire: &mut Wire, time: u32, input: Input) -> Result<()> {
        match input {
            Input::Motion { dx, dy } => {
                self.cursor[0] = self.cursor[0].saturating_add(dx).clamp(0, WIDTH as i32 - 1);
                self.cursor[1] = self.cursor[1]
                    .saturating_add(dy)
                    .clamp(0, HEIGHT as i32 - 1);
                self.motion(wire, time)
            }
            Input::Wheel { x, y } => {
                // wlroots' v1 virtual pointer has no axis_value120. Keep
                // sub-notch deltas until a complete wheel step is available.
                for (i, delta) in [y.saturating_neg(), x].into_iter().enumerate() {
                    self.wheel[i] += delta.clamp(-120 * 200, 120 * 200);
                    // Base merges reports per picture and caps free-spinning
                    // wheels at one notch in either direction.
                    let steps = (self.wheel[i] / 120).clamp(-1, 1);
                    self.wheel[i] %= 120;
                    if steps == 0 {
                        continue;
                    }
                    wire.send(self.pointer, 5, &[0])?;
                    wire.send(
                        self.pointer,
                        7,
                        &[time, i as u32, (steps * 15 * 256) as u32, steps as u32],
                    )?;
                    wire.send(self.pointer, 4, &[])?;
                }
                Ok(())
            }
            Input::Key {
                code,
                value: v @ (0 | 1),
            } => self.key(wire, time, u32::from(code), v == 1),
            // Wayland clients own repeat while a key is down.
            Input::Key { .. } | Input::Controller { .. } => Ok(()),
            Input::Cancel => {
                self.wheel = [0, 0];
                // Disconnect the pointer rather than turn a lost drag into
                // a release over whichever target currently has focus.
                if self.down[0x110..=0x117].contains(&true) {
                    wire.send(self.pointer, 8, &[])?;
                    self.pointer = wire.id()?;
                    wire.send(POINTER_MANAGER, 0, &[SEAT, self.pointer])?;
                    self.down[0x110..=0x117].fill(false);
                    self.motion(wire, time)?;
                }
                for code in 0..self.down.len() {
                    if self.down[code] {
                        self.key(wire, time, code as u32, false)?;
                    }
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{xkb_state_key_get_one_sym, xkb_state_serialize_mods};
    use crate::wire::test_pair;

    #[test]
    fn personal_layout_modifiers_home_and_cancel() -> Result<()> {
        let dir = std::env::temp_dir();
        for (layout, sym) in [("us", b'y'), ("de", b'z')] {
            let (mut wire, _peer) = test_pair()?;
            let mut input = Devices::new(&mut wire, &dir, layout, "")?;
            let state = input.keys.state();
            // SAFETY: The Devices instance owns this live state.
            assert_eq!(
                unsafe { xkb_state_key_get_one_sym(state, 21 + 8) },
                u32::from(sym)
            );
            for code in [29, 56, 125, 102] {
                input.input(&mut wire, 1, Input::Key { code, value: 1 })?;
            }
            assert!(input.down[102]);
            // SAFETY: Same live state, XKB_STATE_MODS_DEPRESSED.
            assert_eq!(
                unsafe { xkb_state_serialize_mods(state, 1) },
                (1 << 2) | (1 << 3) | (1 << 6)
            );
            input.input(&mut wire, 2, Input::Wheel { x: 20, y: 40 })?;
            assert_eq!(input.wheel, [-40, 20]);
            input.input(&mut wire, 3, Input::Wheel { x: -140, y: 80 })?;
            assert_eq!(input.wheel, [0, 0]);
            input.input(
                &mut wire,
                4,
                Input::Motion {
                    dx: i32::MAX,
                    dy: i32::MIN,
                },
            )?;
            assert_eq!(input.cursor, [1919, 0]);
            input.input(&mut wire, 5, Input::Cancel)?;
            assert!(!input.down.contains(&true));
            // SAFETY: Same live state after key releases.
            assert_eq!(unsafe { xkb_state_serialize_mods(state, 1) }, 0);
        }
        Ok(())
    }
}
