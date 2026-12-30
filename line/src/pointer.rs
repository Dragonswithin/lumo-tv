// SPDX-License-Identifier: GPL-2.0-or-later
//! A touchpad batch between Phone Control and Base. The local socket takes
//! flat JSON objects. Keep one batch in one field so an invalid tail can
//! never leave half a gesture on the screen.
use std::fmt::Write;

pub const LIMIT: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Motion { dx: i32, dy: i32 },
    Wheel { x: i32, y: i32 },
    Button { button: u8, down: bool },
    Cancel,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Batch {
    pub visit: u32,
    pub seq: u64,
    pub events: Vec<Event>,
}

impl Batch {
    pub fn line(&self) -> String {
        let mut text = format!("{} {}", self.visit, self.seq);
        for event in &self.events {
            match event {
                Event::Motion { dx, dy } => write!(text, " M {dx} {dy}"),
                Event::Wheel { x, y } => write!(text, " W {x} {y}"),
                Event::Button { button, down } => {
                    write!(text, " {} {button}", if *down { "D" } else { "U" })
                }
                Event::Cancel => text.write_str(" X"),
            }
            .unwrap();
        }
        text
    }

    pub fn read(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        let visit = words.next()?.parse().ok()?;
        let seq = words.next()?.parse().ok()?;
        if !(1..=i64::MAX as u64).contains(&seq) {
            return None;
        }
        let mut events = Vec::new();
        while let Some(tag) = words.next() {
            if events.len() == LIMIT {
                return None;
            }
            events.push(match tag {
                "M" | "W" => {
                    let x = words.next()?.parse().ok()?;
                    let y = words.next()?.parse().ok()?;
                    if tag == "M" {
                        Event::Motion { dx: x, dy: y }
                    } else {
                        Event::Wheel { x, y }
                    }
                }
                "D" | "U" => Event::Button {
                    button: match words.next()? {
                        "1" => 1,
                        "2" => 2,
                        _ => return None,
                    },
                    down: tag == "D",
                },
                "X" => Event::Cancel,
                _ => return None,
            });
        }
        Some(Self { visit, seq, events })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_gestures_and_empty_keepalive_fit_one_line() {
        let all =
            "4294967295 9223372036854775807 D 1 M -2147483648 2147483647 U 1 W -1 120 D 2 U 2 X";
        for line in [
            all,
            "0 1",
            &format!("1 2{}", " M -2147483648 -2147483648".repeat(LIMIT)),
        ] {
            let batch = Batch::read(line).unwrap();
            assert!(batch.line() == line);
            assert!(line.len() < 1024);
        }
    }

    #[test]
    fn reject_the_whole_batch_if_any_field_is_bad() {
        for line in [
            "",
            "0",
            "1 0",
            "-1 1",
            "4294967296 1",
            "0 9223372036854775808",
            "0 1 M 3",
            "0 1 M 0 2147483648",
            "0 1 W 1 2.0",
            "0 1 D 3",
            "0 1 U 0",
            "0 1 D 1 X U",
            "0 1 X 1",
            "0 1 wheel 0 0",
            &format!("1 1{}", " X".repeat(LIMIT + 1)),
        ] {
            assert!(Batch::read(line).is_none());
        }
    }
}
