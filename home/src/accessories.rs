// SPDX-License-Identifier: GPL-2.0-or-later
//! App-only input. Reports cannot synthesize a Home key, reach a settings
//! handler or change focus. A new foreground app gets a new delivery ticket.
//! This module has no radio, network, logging or persistence.
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Keyboard,
    Mouse,
    XboxBle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Report {
    Keyboard {
        modifiers: u8,
        usages: [u8; 6],
    },
    Mouse {
        buttons: u8,
        dx: i8,
        dy: i8,
        wheel: i8,
    },
    Gamepad {
        sticks: [u16; 4],
        triggers: [u16; 2],
        hat: u8,
        buttons: u16,
        share: bool,
    },
}

impl Profile {
    /// The GATT report reference carries the ID outside the value.
    /// Match the report map first. Never infer a profile from length alone.
    pub fn parse(self, bytes: &[u8]) -> Option<Report> {
        match (self, bytes) {
            (Self::Keyboard, [modifiers, 0, usages @ ..]) if usages.len() == 6 => {
                // Rollover and keyboard error reports do not describe held keys.
                if usages.iter().any(|&k| (1..=3).contains(&k) || k > 101) {
                    return None;
                }
                for (i, k) in usages.iter().enumerate() {
                    if *k != 0 && usages[..i].contains(k) {
                        return None;
                    }
                }
                Some(Report::Keyboard {
                    modifiers: *modifiers,
                    usages: usages.try_into().ok()?,
                })
            }
            (Self::Mouse, [buttons, dx, dy, wheel])
                if *buttons < 8 && !bytes[1..].contains(&0x80) =>
            {
                // The virtual pointer declares a logical range of -127..127.
                Some(Report::Mouse {
                    buttons: *buttons,
                    dx: *dx as i8,
                    dy: *dy as i8,
                    wheel: *wheel as i8,
                })
            }
            (Self::XboxBle, raw) if raw.len() == 16 => {
                let word = |i: usize| u16::from_le_bytes([raw[i], raw[i + 1]]);
                let triggers = [word(8), word(10)];
                if triggers.iter().any(|&v| v > 1023) || raw[12] > 8 || raw[15] > 1 {
                    return None;
                }
                Some(Report::Gamepad {
                    sticks: [word(0), word(2), word(4), word(6)],
                    triggers,
                    hat: raw[12],
                    buttons: word(13),
                    share: raw[15] == 1,
                })
            }
            _ => None,
        }
    }
}

impl Report {
    fn neutral(self) -> bool {
        match self {
            Self::Keyboard { modifiers, usages } => modifiers == 0 && usages == [0; 6],
            Self::Mouse { buttons, .. } => buttons == 0,
            Self::Gamepad {
                sticks,
                triggers,
                hat,
                buttons,
                share,
            } => {
                hat == 0
                    && buttons == 0
                    && !share
                    && triggers.iter().all(|&v| v <= 32)
                    && sticks.iter().all(|&v| v.abs_diff(32768) <= 4096)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    profile: Profile,
    link: u64,
    focus: u64,
}

#[derive(Clone, Copy, Default)]
struct Device {
    link: u64,
    connected: bool,
    armed: bool,
}

/// One per application host. Only the host grants focus, never a peripheral.
/// The launcher, pairing UI and other system screens have no app receiver.
#[derive(Default)]
pub struct Router {
    devices: [Device; 3],
    generation: u64,
    foreground: bool,
}

impl Router {
    pub fn focus(&mut self, has_receiver: bool) {
        self.generation += 1;
        self.foreground = has_receiver;
        for device in &mut self.devices {
            device.armed = false;
        }
    }

    pub fn connection(&mut self, profile: Profile, connected: bool) {
        let slot = &mut self.devices[profile as usize];
        slot.link += 1;
        slot.connected = connected;
        slot.armed = false;
    }

    pub fn ticket(&self, profile: Profile) -> Option<Ticket> {
        let device = self.devices[profile as usize];
        (self.foreground && device.connected).then_some(Ticket {
            profile,
            link: device.link,
            focus: self.generation,
        })
    }

    /// Ignore held controls until a neutral report on each new focus or link.
    pub fn deliver(&mut self, ticket: Ticket, packet: &[u8]) -> Option<Report> {
        if self.ticket(ticket.profile) != Some(ticket) {
            return None;
        }
        let device = &mut self.devices[ticket.profile as usize];
        let Some(report) = ticket.profile.parse(packet) else {
            device.armed = false;
            return None;
        };
        if !device.armed {
            device.armed = report.neutral();
            return None;
        }
        Some(report)
    }
}
