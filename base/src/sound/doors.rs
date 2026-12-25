// SPDX-License-Identifier: GPL-2.0-or-later
//! The doors of the sound: what opens and closes its outputs.
//!
//! An output must not click. So a door has a mute that fades and a switch behind it, and
//! `turn_to` uses them one after the other, which takes some time. The optical socket and the
//! return channel to a sound bar carry the same signal. They share the mute, and only the
//! socket has a switch. Compressed sound that leaves as it arrived passes the mute, so
//! `Sound::route` holds it back from the return channel.
//!
//! `hush` and `go_on` only use the mute, for a change that takes a moment while sound is playing.
//! The device at the optical socket keeps its signal then.
//!
//! In an emergency there is none. A device can change from plain to compressed sound at any
//! moment, and compressed sound that is played as plain sound is a noise at full level.
//! `tone::HELD` keeps every sound inside for long enough to notice that and to shut all doors
//! before it gets out. `Sound` looks too rarely for this and can be busy with a chip for a
//! second. So while a door is open, a thread of its own looks at what arrives. After an
//! emergency the doors stay shut until `Sound` has asked with `rang` and then opens them again.
//! While the compressed sound has a decoder, there is nothing to watch, see `decoded`.
//!
//! The lock is only held for a look and for the orders to the chips, never for a fade of the
//! speakers. A door opens under the lock and after another look, so the two threads cannot
//! cross each other.
use super::{report, set, subject};
use crate::amplifier::{Amplifier, FADE, RISE};
use crate::chip::Chip;
use crate::note;
use crate::registers::Register;
use crate::tone::subject::DELAY;
use crate::wiring::Ways;
use std::io::Result;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::Duration;

/// The time between two looks. `tone::HELD` counts with it and with the one or two milliseconds
/// that the orders take. All looks together take 1 to 2 percent of one processor in the
/// emulator.
const LOOK: Duration = Duration::from_millis(5);

/// After this, the mute of the audio processor has silenced what comes to it. The emulator does
/// that at once. A TV could take a few milliseconds, and nobody has measured it.
const MUTING: Duration = Duration::from_millis(5);

/// The bits with which the audio processor says that compressed sound arrives on the line that
/// `Sound` has chosen. The lower five are the kind of a piece, and the upper one follows with the
/// second piece. Plain sound has none of them, and a device without sound has none either. All of
/// this was read on a TV. How long the kind takes after the first words was only timed there with
/// `subject::FORM`, see `tone::NOTICING`. What a TV shows for a device that only marks its sound
/// as compressed is not known. The pieces follow anyway, so nobody waits for that.
const COMPRESSED: u32 = 0x3f;

/// Some of the outputs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outputs {
    pub speakers: bool,
    /// The digital signal. This is enough for the return channel.
    pub digital: bool,
    /// The optical socket, which sends the digital signal.
    pub optical: bool,
    pub analog: bool,
}

impl Outputs {
    pub const NONE: Self = Self {
        speakers: false,
        digital: false,
        optical: false,
        analog: false,
    };
    pub const ALL: Self = Self {
        speakers: true,
        digital: true,
        optical: true,
        analog: true,
    };
    pub const SPEAKERS: Self = Self {
        speakers: true,
        ..Self::NONE
    };
    pub const DIGITAL: Self = Self {
        digital: true,
        optical: true,
        ..Self::NONE
    };

    pub fn without(self, others: Self) -> Self {
        Self {
            speakers: self.speakers && !others.speakers,
            digital: self.digital && !others.digital,
            optical: self.optical && !others.optical,
            analog: self.analog && !others.analog,
        }
    }

    fn with(self, others: Self) -> Self {
        Self::ALL.without(Self::ALL.without(self).without(others))
    }
}

pub struct Doors(Arc<Shared>);

struct Shared {
    chip: Arc<Chip>,
    amplifier: Option<Amplifier>,
    /// 1 silences the optical socket.
    optical_mute: Register<u16>,
    arriving: Register<u32>,
    state: Mutex<State>,
    opened: Condvar,
}

#[derive(Default)]
struct State {
    /// The outputs that can be heard, or will be in a moment.
    open: Outputs,
    /// The ways that lead to them.
    ways: Option<Ways>,
    watch: Watch,
}

impl Doors {
    /// Take over the outputs, which have to be silent, and start the thread.
    pub fn start(
        chip: Arc<Chip>,
        amplifier: Option<Amplifier>,
        optical_mute: Register<u16>,
        arriving: Register<u32>,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            chip,
            amplifier,
            optical_mute,
            arriving,
            state: Mutex::default(),
            opened: Condvar::new(),
        });
        let doors = Self(shared.clone());
        std::thread::Builder::new()
            .name("doors".into())
            .spawn(move || shared.guard())?;
        Ok(doors)
    }

    /// The outputs that can be heard.
    pub fn open(&self) -> Outputs {
        self.0.lock().open
    }

    /// Whether the doors were shut in an emergency since the last call. Only after this do
    /// they open again. The audio processor has forgotten the times of the sound then.
    pub fn rang(&self) -> bool {
        std::mem::take(&mut self.0.lock().watch.rang)
    }

    /// Say whether the chain takes compressed sound. Then that is no noise, and plain sound is
    /// none either, because the decoder leaves it out. Use this while all doors are closed.
    pub fn decoded(&self, compressed: bool) {
        self.0.lock().watch.decoded = compressed;
    }

    /// Mute these outputs for a moment and wait until they are silent. They stay open.
    pub fn hush(&self, outputs: Outputs, ways: Option<Ways>) {
        if outputs != Outputs::NONE {
            self.0.fade(outputs, ways, false);
            sleep(FADE);
        }
    }

    /// Let them be heard again, but not those that were shut in the meantime.
    pub fn go_on(&self, outputs: Outputs, ways: Option<Ways>) {
        let state = self.0.lock();
        let still = outputs.without(outputs.without(state.open));
        self.0.fade(still, ways, true);
    }

    /// Open these outputs and close the others. They share the time that the amplifier needs.
    pub fn turn_to(&self, goal: Outputs, ways: Option<Ways>) {
        let shared = &self.0;
        let now = self.open();
        let (closing, opening) = (now.without(goal), goal.without(now));
        if closing != Outputs::NONE {
            shared.fade(closing, ways, false);
            sleep(FADE);
            let mut state = shared.lock();
            shared.switch(closing, false);
            state.open = state.open.without(closing);
        }
        if opening != Outputs::NONE && shared.admit(opening, ways) {
            sleep(RISE);
            // Not those that were shut in the meantime.
            let state = shared.lock();
            let still = opening.without(opening.without(state.open));
            shared.fade(still, ways, true);
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Turn on what stands behind these outputs, unless that would be a noise.
    fn admit(&self, outputs: Outputs, ways: Option<Ways>) -> bool {
        let mut state = self.lock();
        if !state.watch.admits(self.arriving.read()) {
            return false;
        }
        self.switch(outputs, true);
        state.open = state.open.with(outputs);
        state.ways = ways;
        self.opened.notify_one();
        true
    }

    /// The work of the thread.
    fn guard(&self) {
        let mut state = self.lock();
        loop {
            if state.open == Outputs::NONE || state.watch.decoded {
                let woken = self.opened.wait(state);
                state = woken.unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let arriving = self.arriving.read();
            if state.watch.is_noise(arriving) {
                self.shut(&mut state);
                let arriving = arriving & 0xffff;
                note!("sound: silent at once, because {arriving:#x} arrives");
            }
            drop(state);
            sleep(LOOK);
            state = self.lock();
        }
    }

    /// Silence everything, the quickest way first. The optical socket is silent with the
    /// first order. The third also reaches a sound bar at the return channel, but not what waits
    /// behind the mute already. So that is thrown away. `Sound` has to set the times again.
    fn shut(&self, state: &mut State) {
        self.switch(Outputs::ALL, false);
        self.fade(Outputs::ALL, state.ways, false);
        if let Some(ways) = state.ways {
            sleep(MUTING);
            for way in [ways.optical, ways.analog, ways.speakers] {
                set(&self.chip, way, DELAY, 0);
            }
        }
        state.open = Outputs::NONE;
        state.watch.rang = true;
    }

    /// Fade outputs in or out. The two sockets do that in the audio processor.
    fn fade(&self, outputs: Outputs, ways: Option<Ways>, audible: bool) {
        if let Some(ways) = ways {
            for (chosen, way) in [
                (outputs.digital, ways.optical),
                (outputs.analog, ways.analog),
            ] {
                if chosen {
                    set(&self.chip, way, subject::MUTE, (!audible).into());
                }
            }
        }
        if let (true, Some(amplifier)) = (outputs.speakers, &self.amplifier) {
            report("fade", amplifier.fade(audible));
        }
    }

    /// Switch what stands behind the outputs.
    fn switch(&self, outputs: Outputs, on: bool) {
        if outputs.optical {
            self.optical_mute.write((!on).into());
        }
        if let (true, Some(amplifier)) = (outputs.speakers, &self.amplifier) {
            report("switch", amplifier.output(on));
        }
    }
}

/// Decides what would be a noise.
#[derive(Debug, Default)]
struct Watch {
    /// Compressed sound goes to its decoder.
    decoded: bool,
    /// The doors were shut, and `Sound` does not know it yet.
    rang: bool,
    /// How many times in a row the doors stayed shut against the word of the audio processor.
    refused: u8,
}

impl Watch {
    /// `Sound` only opens a door after the audio processor has called the sound plain for some
    /// time. It looks at the same bits for that. If both disagree this often, this program
    /// looks at the wrong place, and a TV without any sound would be worse than one without
    /// this watch.
    const MOST: u8 = 5;

    fn is_noise(&self, arriving: u32) -> bool {
        !self.decoded && arriving & COMPRESSED != 0 && self.refused < Self::MOST
    }

    /// Whether a door may open. The sound was as the chain expects it for some time.
    fn admits(&mut self, arriving: u32) -> bool {
        if self.is_noise(arriving) {
            self.rang = true;
            self.refused += 1;
            if self.refused == Self::MOST {
                note!("sound: {arriving:#x} is not what arrives, so nobody looks for noise");
            }
        } else if self.refused < Self::MOST {
            self.refused = 0;
        }
        !self.rang
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Read on a TV, which says everything twice, in both halves.
    const PLAIN: u32 = 0x0200_0200;
    const NO_SOUND: u32 = 0x0100_0100;
    const FIRST_PIECE: u32 = 0x0201_0201;
    const DOLBY: u32 = 0x0221_0221;
    const DTS: u32 = 0x022d_022d;

    #[test]
    fn compressed_sound_is_a_noise() {
        let watch = Watch::default();
        // No TV has shown a kind alone yet, but it would mean the same.
        for noise in [FIRST_PIECE, DOLBY, DTS, FIRST_PIECE ^ PLAIN] {
            assert!(watch.is_noise(noise), "{noise:#x}");
        }
        for quiet in [PLAIN, NO_SOUND, 0] {
            assert!(!watch.is_noise(quiet), "{quiet:#x}");
        }
    }

    #[test]
    fn nothing_is_a_noise_for_the_decoder() {
        let mut watch = Watch {
            decoded: true,
            ..Watch::default()
        };
        assert!([DOLBY, PLAIN].iter().all(|now| !watch.is_noise(*now)));
        assert!(watch.admits(DOLBY));
    }

    #[test]
    fn a_door_stays_shut_until_somebody_has_asked() {
        let mut watch = Watch::default();
        assert!(!watch.admits(DOLBY));
        assert!(!watch.admits(PLAIN), "nobody has asked yet");
        assert!(std::mem::take(&mut watch.rang));
        assert!(watch.admits(PLAIN));
    }

    #[test]
    fn a_wrong_place_does_not_silence_the_tv_for_good() {
        let mut watch = Watch::default();
        let mut tries = 0;
        while !watch.admits(u32::MAX) {
            watch.rang = false;
            tries += 1;
        }
        assert_eq!(tries, 5);
        assert!(!watch.is_noise(u32::MAX));
        // A single time says nothing.
        let mut watch = Watch::default();
        for _ in 0..20 {
            assert!(!watch.admits(DOLBY));
            watch.rang = false;
            assert!(watch.admits(PLAIN));
        }
        assert!(watch.is_noise(DOLBY));
    }
}
