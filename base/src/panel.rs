// SPDX-License-Identifier: GPL-2.0-or-later
//! The panel: what covers the picture on it, its light and its power.
//!
//! A cover is a black area over the picture, but behind Lumo's own layer. Both chips have
//! one: the picture processor for HDMI-1 to HDMI-4 and the converter for every socket.
//!
//! The converter also switches the panel. A panel needs its power, the picture and the
//! light in this order, and loses them the other way round with a pause after each.
//! Otherwise a trace of the last picture can stay on it. The converter knows the pauses of
//! the panel in this TV, so Lumo only gives the order and waits. It has to do so before the
//! controller takes the power from the whole TV.
//!
//! `Panel` returns the steps and sends nothing itself. Its owner, `picture`, runs them. If one
//! got lost, the screen could stay dark behind a picture, or lit in standby. `again` helps.
use crate::chips::Step;
use std::time::Duration;

/// Functions of the picture processor.
mod chip {
    use crate::chip::Call;
    /// Covers one plane of the picture with a color.
    pub const COVER: Call = Call::picture("SetScreenCoverColor");
}

/// Messages to the converter.
mod converter {
    /// The light behind the panel. "Off" also closes the converter's cover, and "on" opens
    /// it, whatever `COVER` said before.
    pub const LIGHT: u16 = 0x011c;
    /// Ends the light, the picture and the power of the panel. Only a new start of the
    /// converter brings the power back.
    pub const POWER_OFF: u16 = 0x0127;
    pub const COVER: u16 = 0x0402;
}

/// Black in the picture processor's form, and how many planes it can cover.
const BLACK: u32 = 0xff00_0000;
const NOTHING: u32 = 0;
const PLANES: u32 = 4;

/// How long the panel needs until it has no power any more. The converter answers at once
/// and does not say when it is done. Its pauses are 0.1 seconds for the light and 0.7 for the
/// rest, and up to 0.4 before them if the light was just about to go on.
pub const SWITCHING_OFF: Duration = Duration::from_millis(1300);

#[derive(Debug, Default)]
pub struct Panel {
    covered: bool,
    /// What the light has to do since the first `light`.
    lit: Option<bool>,
}

impl Panel {
    /// Hide the picture.
    pub fn cover(&mut self) -> Vec<Step> {
        if std::mem::replace(&mut self.covered, true) {
            return Vec::new();
        }
        paint(BLACK)
    }

    /// Show the picture.
    pub fn uncover(&mut self) -> Vec<Step> {
        self.covered = false;
        paint(NOTHING)
    }

    /// The last cover and the last light once more.
    pub fn again(&self) -> Vec<Step> {
        // The light comes first, because it moves the cover.
        let light = |on: bool| Step::Tell(converter::LIGHT, vec![on.into()]);
        let mut steps: Vec<_> = self.lit.map(light).into_iter().collect();
        steps.extend(paint(if self.covered { BLACK } else { NOTHING }));
        steps
    }

    /// Turn the light on or off, and with it everything that can be seen.
    pub fn light(&mut self, on: bool) -> Vec<Step> {
        self.lit = Some(on);
        let mut steps = vec![Step::Tell(converter::LIGHT, vec![on.into()])];
        if on && self.covered {
            steps.push(converter_cover(BLACK));
        }
        steps
    }

    /// Take everything from the panel, the power last. This needs the time `SWITCHING_OFF`.
    pub fn switch_off(&mut self) -> Vec<Step> {
        let mut steps = self.cover();
        steps.extend(self.light(false));
        steps.push(Step::Tell(converter::POWER_OFF, vec![1]));
        steps
    }
}

fn paint(color: u32) -> Vec<Step> {
    (0..PLANES)
        .map(|plane| Step::Call(chip::COVER, vec![plane, color]))
        .chain([converter_cover(color)])
        .collect()
}

fn converter_cover(color: u32) -> Step {
    Step::Tell(converter::COVER, color.to_be_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The messages to the converter among these steps.
    fn told(steps: Vec<Step>) -> Vec<(u16, Vec<u8>)> {
        let told = steps.into_iter().filter_map(|step| match step {
            Step::Tell(message, data) => Some((message, data)),
            Step::Call(..) => None,
        });
        told.collect()
    }

    const CLOSED: (u16, [u8; 4]) = (0x0402, [0xff, 0, 0, 0]);

    fn closed() -> (u16, Vec<u8>) {
        (CLOSED.0, CLOSED.1.to_vec())
    }

    #[test]
    fn a_cover_is_closed_in_both_chips_and_only_once() {
        let mut panel = Panel::default();
        let steps = panel.cover();
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[3], Step::Call(chip::COVER, vec![3, 0xff00_0000]));
        assert_eq!(told(steps), [closed()]);
        assert!(panel.cover().is_empty());
        assert_eq!(told(panel.uncover()), [(0x0402, vec![0; 4])]);
        assert_eq!(told(panel.cover()), [closed()]);
    }

    #[test]
    fn the_light_does_not_open_a_closed_cover() {
        let mut panel = Panel::default();
        assert_eq!(told(panel.light(true)), [(0x011c, vec![1])]);
        panel.cover();
        assert_eq!(told(panel.light(true)), [(0x011c, vec![1]), closed()]);
        assert_eq!(told(panel.light(false)), [(0x011c, vec![0])]);
        panel.uncover();
        assert_eq!(told(panel.light(true)), [(0x011c, vec![1])]);
    }

    #[test]
    fn no_step_is_lost_for_good() {
        /// The covers of both chips and the light.
        #[derive(Clone, Debug, PartialEq)]
        struct Screen(Vec<u32>, Vec<u8>, bool);
        impl Screen {
            fn take(&mut self, step: Step) {
                match step {
                    Step::Call(_, values) => self.0[values[0] as usize] = values[1],
                    Step::Tell(converter::LIGHT, data) => {
                        self.2 = data == [1];
                        self.1 = if self.2 { NOTHING } else { BLACK }.to_be_bytes().to_vec();
                    }
                    Step::Tell(_, data) => self.1 = data,
                }
            }
        }
        type Order = fn(&mut Panel) -> Vec<Step>;
        let orders: [Order; 4] = [
            |panel| panel.cover(),
            |panel| panel.uncover(),
            |panel| panel.light(true),
            |panel| panel.light(false),
        ];
        // All rows of four orders, each with another one whose steps get lost.
        for row in 0..4usize.pow(4) {
            for lost in 0..4 {
                let nothing = NOTHING.to_be_bytes().to_vec();
                let mut right = Screen(vec![NOTHING; 4], nothing, true);
                let (mut panel, mut wrong) = (Panel::default(), right.clone());
                for (i, order) in (0..4).map(|i| (i, orders[row / 4usize.pow(i) % 4])) {
                    for step in order(&mut panel) {
                        right.take(step.clone());
                        if i != lost {
                            wrong.take(step);
                        }
                    }
                }
                panel.again().into_iter().for_each(|step| wrong.take(step));
                // Behind a dark panel, nobody sees the converter's cover.
                if !right.2 {
                    wrong.1.clone_from(&right.1);
                }
                assert_eq!(wrong, right, "{row} without {lost}");
            }
        }
    }

    #[test]
    fn the_panel_loses_its_light_before_its_power() {
        let mut panel = Panel::default();
        let end = [(0x011c, vec![0]), (0x0127, vec![1])];
        assert_eq!(told(panel.switch_off())[1..], end);
        // It is covered already, and nothing opens that any more.
        assert_eq!(told(panel.switch_off()), end);
    }
}
