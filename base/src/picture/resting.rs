// SPDX-License-Identifier: GPL-2.0-or-later
//! HDMI-5 while something else is on the screen.
//!
//! The converter has the card of this socket (see `edid`) and answers its device. When it gets
//! another source, it switches the whole receiver off and leaves the plug in. A computer that starts
//! then finds a TV that does not answer, and stays without a picture. So `Picture::take_from` lets the
//! receiver go on with `setup::keep_socket_on`, an order that does nothing else.
//!
//! `Resting` keeps count of what is left to do after that:
//! - `setup::plug_in` starts a clock in the converter that switches the receiver off after five
//!   seconds. Then it needs the order once more.
//! - While the socket is on the screen and its device has no power, the converter takes the plug away,
//!   and it stays away when something else is chosen. Only `setup::plug_in` brings it back. The
//!   converter hears nothing else for 0.8 seconds then, so this waits until the other picture is
//!   there.
//!
//! All of this was read in the converter's program. Nobody has seen on a TV yet that the receiver
//! stays on beside another source for longer than the five seconds.
//!
//! `picture::cards` gives the orders. While HDMI-5 is on the screen, the converter does all of it by
//! itself.
use std::time::{Duration, Instant};

/// When the clock of `setup::plug_in` has ended for sure.
const CLOCK: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// `setup::plug_in`
    PlugIn,
    /// `setup::keep_socket_on`
    KeepOn,
}

/// Where the plug is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Plug {
    #[default]
    In,
    /// In, except if the device has lost its power at the last moment. So it is put in once more when
    /// there is no device that could notice.
    Unsure,
    Out,
}

#[derive(Debug, Default)]
pub struct Resting {
    plug: Plug,
    /// When the converter has started its clock.
    clock: Option<Instant>,
}

impl Resting {
    /// Something else has been chosen instead of HDMI-5. `has_device` says whether a device there had
    /// power.
    pub fn left(&mut self, has_device: bool) {
        *self = Self {
            plug: match has_device {
                true => Plug::Unsure,
                false => Plug::Out,
            },
            clock: None,
        };
    }

    /// The converter has just done `setup::plug_in`.
    pub fn plugged_in(&mut self, now: Instant) {
        *self = Self {
            plug: Plug::In,
            clock: Some(now),
        };
    }

    /// HDMI-5 is on the screen again.
    pub fn chosen(&mut self) {
        *self = Self::default();
    }

    /// Take the next look. `has_device` says whether a device on HDMI-5 has power now, and `is_calm`
    /// that no picture is on its way. The answer is what the converter has to do now.
    pub fn look(&mut self, has_device: bool, is_calm: bool, now: Instant) -> Option<Order> {
        let is_out = match self.plug {
            Plug::In => false,
            Plug::Unsure => !has_device,
            Plug::Out => true,
        };
        if is_out && is_calm {
            self.plugged_in(now);
            return Some(Order::PlugIn);
        }
        self.clock.take_if(|clock| now - *clock >= CLOCK)?;
        Some(Order::KeepOn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Look once per second, and write down all orders and their seconds.
    fn follow(
        resting: &mut Resting,
        begin: Instant,
        has_device: impl Fn(u64) -> bool,
    ) -> Vec<(u64, Order)> {
        (0..100)
            .filter_map(|second| {
                let now = begin + Duration::from_secs(second);
                Some((second, resting.look(has_device(second), true, now)?))
            })
            .collect()
    }

    #[test]
    fn a_device_with_power_notices_nothing() {
        let mut resting = Resting::default();
        assert_eq!(follow(&mut resting, Instant::now(), |_| true), []);
        resting.left(true);
        assert_eq!(follow(&mut resting, Instant::now(), |_| true), []);
        resting.left(false);
        resting.chosen();
        assert_eq!(follow(&mut resting, Instant::now(), |_| false), []);
    }

    #[test]
    fn the_receiver_goes_on_after_the_clock_of_a_new_card() {
        let now = Instant::now();
        let mut resting = Resting::default();
        resting.plugged_in(now);
        assert_eq!(follow(&mut resting, now, |_| false), [(6, Order::KeepOn)]);
    }

    #[test]
    fn the_plug_comes_back_after_a_device_was_turned_off() {
        let now = Instant::now();
        let mut resting = Resting::default();
        resting.left(true);
        // The computer is turned off after 20 seconds, and on again after 60.
        let done = follow(&mut resting, now, |second| !(20..60).contains(&second));
        assert_eq!(done, [(20, Order::PlugIn), (26, Order::KeepOn)]);
    }

    #[test]
    fn an_empty_socket_gets_its_plug_once_the_other_picture_is_there() {
        let now = Instant::now();
        let mut resting = Resting::default();
        resting.left(false);
        assert_eq!(resting.look(false, false, now), None);
        // A computer that has got its power in the meantime needs the plug just as much.
        let done = follow(&mut resting, now, |_| true);
        assert_eq!(done, [(0, Order::PlugIn), (6, Order::KeepOn)]);
    }
}
