// SPDX-License-Identifier: GPL-2.0-or-later
//! The radio and the eyes that a test of Phone Control needs for a first pairing. Only the
//! feature `phone-lab` has this, so no release does. `phone::setup` tests both programs with it.
use super::{Stage, Tv};
use crate::view::SetupPicture;
use std::time::Instant;

impl Tv {
    /// The Bluetooth worker advertises with this address, or it has ended.
    pub fn lab_radio(&mut self, address: Option<[u8; 6]>) {
        match address {
            Some(_) => self.remote_address(address),
            None => self.radio_ended(false),
        }
    }

    /// The screen has drawn what is there.
    pub fn lab_drawn(&mut self, now: Instant) {
        self.setup_drawn(now);
    }

    pub fn lab_shows_code(&self) -> bool {
        matches!(self.setup_picture(), Some(SetupPicture::Code(..)))
    }

    /// The number that a person reads, and whether the TV knows this phone already.
    pub fn lab_question(&self) -> Option<(String, bool)> {
        match self.setup_picture() {
            Some(SetupPicture::Question(number, again)) => {
                Some((String::from_utf8_lossy(&number).into(), again))
            }
            _ => None,
        }
    }

    /// Somebody has allowed it, and the phone has not finished.
    pub fn lab_waits(&self) -> bool {
        matches!(self.setup.stage, Stage::Allowed { .. })
    }

    /// How the last one ended, in English.
    pub fn lab_message(&self) -> Option<&'static str> {
        self.setup_message()
    }
}
