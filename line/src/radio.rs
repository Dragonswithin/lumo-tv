// SPDX-License-Identifier: GPL-2.0-or-later
//! Private socket between Base and its optional Bluetooth child. Only
//! session-local numbers cross this socket, never addresses or bond data.
//! Do not log this stream or expose it through any other interface.
use crate::hid::Input;
use std::fmt::Write;

pub mod end;

pub const MAX_LINE: usize = 4096;
pub const SAVED: usize = 3;
pub const NEARBY: usize = 8;

#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    Search,
    Pair(u8),
    Confirm(bool),
    Remove(u8),
    Reconnect(u8),
    Rename { slot: u8, name: String },
    Cancel,
    Stop,
}

#[derive(Clone, PartialEq, Eq)]
pub enum News {
    Input(u8, Input),
    State(State),
    Passkey(u32),
    ClearPasskey,
    Legacy(u8),
    Count(u32),
    Listening(u16),
    MouseGap(u32),
    /// A new pairing that did not work, for Base's log.
    Unpaired(Unpaired),
}

/// How far a new pairing had come.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Connecting,
    Securing,
    Reading,
    Subscribing,
}
const STEPS: [(Step, &str); 4] = [
    (Step::Connecting, "connecting"),
    (Step::Securing, "securing"),
    (Step::Reading, "reading its services"),
    (Step::Subscribing, "subscribing"),
];

/// Why a new pairing failed. No name, address or key.
#[derive(Clone, PartialEq, Eq)]
pub struct Unpaired {
    pub step: Step,
    pub end: String,
    /// The controller's error code, or 0 if it gave none.
    pub hci: u8,
    /// The pairing protocol's reason, or 0.
    pub smp: u8,
    /// The TV tries once more by itself.
    pub again: bool,
}

impl std::fmt::Display for Unpaired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let step = STEPS[self.step as usize].1;
        write!(f, "pairing failed while {step}: {}", self.end)?;
        write!(
            f,
            ", controller 0x{:02x}, pairing 0x{:02x}",
            self.hci, self.smp
        )?;
        if self.again {
            f.write_str(", trying once more")?;
        }
        Ok(())
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct State {
    pub searching: bool,
    pub devices: Vec<Device>,
    pub issue: Option<Issue>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Device {
    pub slot: u8,
    pub kind: Kind,
    pub name: String,
    pub battery: Option<u8>,
    pub link: Link,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    Mouse,
    Controller,
    Remote,
    Unknown,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Nearby,
    Connecting,
    Connected,
    Asleep,
    Rejected,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    Busy,
    Full,
    Failed,
    Unsupported,
    Storage,
}

/// One locally displayed line. Discard controls and formatting that can
/// change the direction of the rest of the menu or inject another line.
pub fn label(text: &str) -> String {
    text.chars().filter(|c|!c.is_control() && !matches!(c,
        '\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
        .take(48).collect::<String>().trim().to_string()
}

impl Command {
    pub fn line(&self) -> String {
        match self {
            Self::Search => "search".into(),
            Self::Pair(i) => format!("pair {i}"),
            Self::Confirm(true) => "confirm".into(),
            Self::Confirm(false) => "refuse".into(),
            Self::Rename { slot, name } => format!("rename {slot} {}", label(name)),
            Self::Remove(i) => format!("remove {i}"),
            Self::Reconnect(i) => format!("reconnect {i}"),
            Self::Cancel => "cancel".into(),
            Self::Stop => "stop".into(),
        }
    }
    pub fn read(line: &str) -> Option<Self> {
        if line.len() > MAX_LINE || line.chars().any(char::is_control) {
            return None;
        }
        if let Some(rest) = line.strip_prefix("rename ") {
            let (slot, name) = rest.split_once(' ').unwrap_or((rest, ""));
            let slot = slot.parse::<u8>().ok()?;
            return ((slot as usize) < SAVED).then(|| Self::Rename {
                slot,
                name: label(name),
            });
        }
        Some(match line {
            "search" => Self::Search,
            "confirm" => Self::Confirm(true),
            "refuse" => Self::Confirm(false),
            "cancel" => Self::Cancel,
            "stop" => Self::Stop,
            _ => {
                let (word, index) = line.split_once(' ')?;
                let i = index.parse::<u8>().ok()?;
                match (word, i as usize) {
                    ("pair", n) if (SAVED..SAVED + NEARBY).contains(&n) => Self::Pair(i),
                    ("remove", n) if n < SAVED => Self::Remove(i),
                    ("reconnect", n) if n < SAVED => Self::Reconnect(i),
                    _ => return None,
                }
            }
        })
    }
}

const KINDS: [Kind; 5] = [
    Kind::Keyboard,
    Kind::Mouse,
    Kind::Controller,
    Kind::Remote,
    Kind::Unknown,
];
const LINKS: [Link; 5] = [
    Link::Nearby,
    Link::Connecting,
    Link::Connected,
    Link::Asleep,
    Link::Rejected,
];
const ISSUES: [Issue; 5] = [
    Issue::Busy,
    Issue::Full,
    Issue::Failed,
    Issue::Unsupported,
    Issue::Storage,
];

impl News {
    pub fn line(&self) -> String {
        match self {
            Self::Count(n) => format!("count {n}"),
            Self::Listening(n) => format!("listen {n}"),
            Self::MouseGap(us) => format!("gap {us}"),
            Self::Unpaired(u) => format!(
                "unpaired {} {} {} {} {}",
                u.step as u8,
                u.hci,
                u.smp,
                u8::from(u.again),
                u.end
            ),
            Self::Legacy(i) => format!("legacy {i}"),
            Self::Passkey(n) => format!("display {n}"),
            Self::ClearPasskey => "clear".into(),
            Self::Input(i, event) => match event {
                Input::Cancel => format!("release {i}"),
                Input::Key { code, value } => format!("key {i} {code} {value}"),
                Input::Motion { dx, dy } => format!("motion {i} {dx} {dy}"),
                Input::Wheel { x, y } => format!("wheel {i} {x} {y}"),
                Input::Controller {
                    sticks: [a, b, c, d],
                    triggers: [l, r],
                    buttons,
                    hat,
                    share,
                } => format!("pad {i} {a} {b} {c} {d} {l} {r} {buttons} {hat} {share}"),
            },
            Self::State(state) => {
                let mut s = format!(
                    "state {} {}",
                    state.searching,
                    state.issue.map_or(0, |e| e as u8 + 1)
                );
                for d in &state.devices {
                    let _ = write!(
                        s,
                        "\t{} {} {} {} {}",
                        d.slot,
                        d.kind as u8,
                        d.link as u8,
                        d.battery.unwrap_or(255),
                        label(&d.name)
                    );
                }
                s
            }
        }
    }

    pub fn read(line: &str) -> Option<Self> {
        if line.len() > MAX_LINE {
            return None;
        }
        if let Some(list) = line.strip_prefix("state ") {
            let mut list = list.split('\t');
            let (searching, issue) = list.next()?.split_once(' ')?;
            let mut state = State {
                searching: searching.parse().ok()?,
                ..State::default()
            };
            if issue != "0" {
                state.issue = Some(*ISSUES.get(issue.parse::<usize>().ok()?.checked_sub(1)?)?);
            }
            for item in list {
                let mut parts = item.splitn(5, ' ');
                let slot = parts.next()?.parse::<u8>().ok()?;
                if slot as usize >= SAVED + NEARBY || state.devices.iter().any(|d| d.slot == slot) {
                    return None;
                }
                let kind = *KINDS.get(parts.next()?.parse::<usize>().ok()?)?;
                let link = *LINKS.get(parts.next()?.parse::<usize>().ok()?)?;
                let battery = match parts.next()?.parse::<u8>().ok()? {
                    255 => None,
                    n @ 0..=100 => Some(n),
                    _ => return None,
                };
                let name = parts.next()?;
                if label(name) != name {
                    return None;
                }
                state.devices.push(Device {
                    slot,
                    kind,
                    link,
                    battery,
                    name: name.into(),
                });
            }
            return Some(Self::State(state));
        }
        if line == "clear" {
            return Some(Self::ClearPasskey);
        }
        let (what, args) = line.split_once(' ')?;
        if what == "count" {
            return Some(Self::Count(args.parse().ok()?));
        }
        if what == "listen" {
            return Some(Self::Listening(args.parse().ok().filter(|n| *n <= 1000)?));
        }
        if what == "unpaired" {
            let mut parts = args.splitn(5, ' ');
            let step = STEPS.get(parts.next()?.parse::<usize>().ok()?)?.0;
            let hci = parts.next()?.parse().ok()?;
            let smp = parts.next()?.parse().ok()?;
            let again = match parts.next()? {
                "0" => false,
                "1" => true,
                _ => return None,
            };
            let end = parts.next()?;
            return (label(end) == end).then(|| {
                Self::Unpaired(Unpaired {
                    step,
                    end: end.into(),
                    hci,
                    smp,
                    again,
                })
            });
        }
        if what == "gap" {
            return Some(Self::MouseGap(args.parse().ok()?));
        }
        if what == "display" {
            return Some(Self::Passkey(args.parse().ok().filter(|&n| n < 1_000_000)?));
        }
        let mut parts = args.split(' ');
        let i = parts.next()?.parse::<u8>().ok()?;
        if what == "legacy" {
            return ((i as usize) < SAVED + NEARBY && parts.next().is_none())
                .then_some(Self::Legacy(i));
        }
        if i as usize >= SAVED {
            return None;
        }
        let mut number = || parts.next()?.parse::<u16>().ok();
        let event = match what {
            "release" => Input::Cancel,
            "key" => Input::Key {
                code: number()?,
                value: parts.next()?.parse().ok().filter(|v| (0..=2).contains(v))?,
            },
            "motion" => Input::Motion {
                dx: parts.next()?.parse().ok()?,
                dy: parts.next()?.parse().ok()?,
            },
            "wheel" => Input::Wheel {
                x: parts.next()?.parse().ok()?,
                y: parts.next()?.parse().ok()?,
            },
            "pad" => Input::Controller {
                sticks: [number()?, number()?, number()?, number()?],
                triggers: [
                    number().filter(|&n| n <= 1023)?,
                    number().filter(|&n| n <= 1023)?,
                ],
                buttons: number().filter(|&n| n <= 0x7fff)?,
                hat: parts.next()?.parse().ok().filter(|&n| n <= 8)?,
                share: parts.next()?.parse().ok()?,
            },
            _ => return None,
        };
        parts.next().is_none().then_some(Self::Input(i, event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_messages_round_trip_without_debug_output() {
        for command in [
            Command::Pair(3),
            Command::Cancel,
            Command::Reconnect(2),
            Command::Confirm(false),
            Command::Search,
            Command::Stop,
            Command::Remove(1),
        ] {
            assert!(Command::read(&command.line()) == Some(command));
        }
        for msg in [
            News::State(State {
                searching: true,
                devices: vec![
                    Device {
                        slot: 0,
                        kind: Kind::Controller,
                        name: "Game controller".into(),
                        battery: Some(0),
                        link: Link::Rejected,
                    },
                    Device {
                        slot: 3,
                        kind: Kind::Unknown,
                        name: String::new(),
                        battery: None,
                        link: Link::Nearby,
                    },
                ],
                issue: Some(Issue::Busy),
            }),
            News::Input(1, Input::Motion { dx: -320, dy: 501 }),
            News::Input(
                0,
                Input::Controller {
                    sticks: [0, 0, 0, 65535],
                    triggers: [0, 1023],
                    buttons: 0x7fff,
                    hat: 8,
                    share: true,
                },
            ),
            News::Input(2, Input::Cancel),
            News::Input(2, Input::Wheel { x: 1, y: -21 }),
            News::ClearPasskey,
            News::Legacy(4),
            News::Count(0),
            News::Listening(250),
            News::MouseGap(8125),
            News::Unpaired(Unpaired {
                step: Step::Reading,
                end: "no link".into(),
                hci: 0x3e,
                smp: 0,
                again: true,
            }),
        ] {
            assert!(News::read(&msg.line()) == Some(msg));
        }
    }

    #[test]
    fn aliases_fit_the_local_display_and_never_add_commands() {
        let message = Command::Rename {
            slot: 1,
            name: "  Living\nRoom\u{202e} ".into(),
        };
        assert!(message.line() == "rename 1 LivingRoom");
        assert!(
            Command::read("rename 1")
                == Some(Command::Rename {
                    slot: 1,
                    name: String::new()
                })
        );
        assert!(Command::read("rename 3 Lab").is_none());
        assert!(Command::read("rename 0 Lab\nstop").is_none());
        assert!(label(&"é".repeat(49)).chars().count() == 48);
    }

    #[test]
    fn reject_unknown_slots_invalid_ranges_and_extra_data() {
        for invalid in [
            "remove 3",
            "pair 1",
            "pair 11",
            "reconnect 0 1",
            "confirm 1",
            "search ",
        ] {
            assert!(Command::read(invalid).is_none());
        }
        for invalid in [
            "legacy 11",
            "motion 3 0 1",
            "motion 0 1 2 3",
            "release 3",
            "display 1000000",
            "pad 0 1 1 1 1 1024 0 0 1 true",
            "state false 6",
            "state false 0\t0 1 2 101 Lab",
            "state true 0\t3 1 0 255 Lab\t3 1 0 255 Lab",
            "state true 0\t3 1 0 255 Lab\nstop",
        ] {
            assert!(News::read(invalid).is_none());
        }
    }
}
