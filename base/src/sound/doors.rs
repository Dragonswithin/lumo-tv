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
//! What stands behind a switch needs some time after it, and a device at the optical socket has to
//! find the signal again. So an output can also be on and muted. `wake` turns it on as soon as
//! somebody knows that it will open, and `doze` closes it only that far.
//!
//! In an emergency there is none. A device can change from plain to compressed sound at any
//! moment, and compressed sound that is played as plain sound is a noise at full level.
//! `Tone::orders` keeps every sound inside for long enough to notice that and to shut all doors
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
use std::time::{Duration, Instant};

/// The time between two looks. `tone::SHUTTING` counts with it and with the few milliseconds
/// that the orders take. All looks together take 1 to 2 percent of one processor in the
/// emulator.
const LOOK: Duration = Duration::from_millis(5);

/// After this, the mute of the audio processor has silenced what comes to it. The emulator does
/// that at once. A TV could take a few milliseconds, and nobody has measured it.
const MUTING: Duration = Duration::from_millis(5);

/// The bits with which the audio processor says that compressed sound arrives on the line that
/// `Sound` has chosen. The lower five are the kind of a piece, and the upper one follows with the
/// second piece. Plain sound has none of them, and a device without sound has none either. All of
/// this was read on a TV, and `tone::SHUTTING` has how long it took there from the first piece until
/// all doors were shut. What a TV shows for a device that only marks its sound as compressed is not
/// known. The pieces follow anyway, so nobody waits for that.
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

    /// Those that are also among the others.
    fn among(self, others: Self) -> Self {
        self.without(self.without(others))
    }

    /// Whether a switch stands behind one of them.
    fn have_a_switch(self) -> bool {
        self.speakers || self.optical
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
    /// All that are on. Those that are not open are muted.
    on: Outputs,
    /// When a switch was turned on last.
    since: Option<Instant>,
    /// Last speaker switch in either direction. Emergency shutdown
    /// always wins, but a quick stop or restart must let it settle.
    speaker_switch: Option<Instant>,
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

    /// Only after the previous input closed and before connecting the
    /// player's outputs. There is no HDMI poll to acknowledge its alarm
    /// while the player owns the sound chain.
    pub fn select_player(&self) {
        let mut state = self.0.lock();
        debug_assert_eq!(state.on, Outputs::NONE);
        state.watch.select_player();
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
        self.0.fade(outputs.among(state.open), ways, true);
    }

    /// Only the player can warm muted outputs. If the speakers were
    /// just disabled, their normal opening will wait for them.
    pub fn wake(&self, mut outputs: Outputs) {
        let mut state = self.0.lock();
        if state.watch.decoded && state.watch.admits(self.0.arriving.read()) {
            if !state.before_switch(outputs, true, Instant::now()).is_zero() {
                outputs.speakers = false;
            }
            self.0.turn_on(&mut state, outputs);
        }
    }

    /// Mute everything at once. Only outputs that are still wanted
    /// and can be safely muted may stay powered during a pause.
    pub fn doze(&self, keep: Outputs, ways: Option<Ways>) {
        self.hush(self.open(), ways);
        self.0.turn_off(Outputs::ALL.without(keep)).open = Outputs::NONE;
    }

    pub fn close(&self, outputs: Outputs, ways: Option<Ways>) {
        self.hush(outputs.among(self.open()), ways);
        let mut state = self.0.turn_off(outputs);
        state.open = state.open.without(outputs);
    }

    /// Open these outputs and close the others. They share the time that the amplifier needs.
    pub fn turn_to(&self, goal: Outputs, ways: Option<Ways>) {
        let shared = &self.0;
        self.close(Outputs::ALL.without(goal), ways);
        let opening = goal.without(self.open());
        if opening != Outputs::NONE
            && let Some(wait) = shared.admit(opening, ways)
        {
            sleep(wait);
            // Not those that were shut in the meantime.
            let state = shared.lock();
            shared.fade(opening.among(state.open), ways, true);
        }
    }
}

impl State {
    fn before_switch(&self, change: Outputs, on: bool, now: Instant) -> Duration {
        if change.speakers
            && self.on.speakers != on
            && let Some(last) = self.speaker_switch
        {
            RISE.saturating_sub(now.saturating_duration_since(last))
        } else {
            Duration::ZERO
        }
    }

    /// How long these outputs, which are on, still need until they can be heard. The return channel
    /// and the analog socket have no switch, so there is nothing to wait for.
    fn need(&self, outputs: Outputs, now: Instant) -> Duration {
        match self.since {
            Some(since) if outputs.have_a_switch() => {
                RISE.saturating_sub(now.saturating_duration_since(since))
            }
            _ => Duration::ZERO,
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Release the lock while waiting. The guard must be able to
    /// cut off a dangerous HDMI signal at any point.
    fn ready(&self, outputs: Outputs, on: bool) -> MutexGuard<'_, State> {
        loop {
            let state = self.lock();
            let left = state.before_switch(outputs, on, Instant::now());
            if left.is_zero() {
                return state;
            }
            drop(state);
            sleep(left);
        }
    }

    fn turn_off(&self, outputs: Outputs) -> MutexGuard<'_, State> {
        let mut state = self.ready(outputs, false);
        let closing = outputs.among(state.on);
        self.switch(&mut state, closing, false);
        state.on = state.on.without(outputs);
        state
    }

    /// Turn on what stands behind these outputs, unless that would be a noise, and say how long it
    /// still needs.
    fn admit(&self, outputs: Outputs, ways: Option<Ways>) -> Option<Duration> {
        let mut state = self.ready(outputs, true);
        let arriving = self.arriving.read();
        match state.watch.opening(arriving) {
            Admission::Open => {}
            Admission::Wait => return None,
            Admission::Report => {
                // Logging must never keep the emergency guard from
                // closing another output. Reuse this admission's read.
                drop(state);
                let format = arriving & 0xffff;
                note!("sound: format guard still holds outputs closed, incoming {format:#x}");
                return None;
            }
        }
        self.turn_on(&mut state, outputs);
        state.open = state.open.with(outputs);
        state.ways = ways;
        self.opened.notify_one();
        Some(state.need(outputs, Instant::now()))
    }

    /// Turn on those of these outputs that are off.
    fn turn_on(&self, state: &mut State, outputs: Outputs) {
        let more = outputs.without(state.on);
        if more.have_a_switch() {
            self.switch(state, more, true);
            state.since = Some(Instant::now());
        }
        state.on = state.on.with(more);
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
        self.switch(state, Outputs::ALL, false);
        self.fade(Outputs::ALL, state.ways, false);
        if let Some(ways) = state.ways {
            sleep(MUTING);
            for way in [ways.optical, ways.analog, ways.speakers] {
                set(&self.chip, way, DELAY, 0);
            }
        }
        state.open = Outputs::NONE;
        state.on = Outputs::NONE;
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
    fn switch(&self, state: &mut State, outputs: Outputs, on: bool) {
        if outputs.optical {
            self.optical_mute.write((!on).into());
        }
        if let (true, Some(amplifier)) = (outputs.speakers, &self.amplifier) {
            report("switch", amplifier.output(on));
            state.speaker_switch = Some(Instant::now());
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Admission {
    Open,
    Wait,
    Report,
}

/// Decides what would be a noise.
#[derive(Debug, Default)]
struct Watch {
    /// Compressed sound goes to its decoder.
    decoded: bool,
    /// The doors were shut, and `Sound` does not know it yet.
    rang: bool,
    /// Saturates so a stuck input can never trigger a log flood.
    refusals: u8,
}

impl Watch {
    fn select_player(&mut self) {
        self.decoded = true;
        self.rang = false;
        self.refusals = 0;
    }

    fn is_noise(&self, arriving: u32) -> bool {
        // Repeated disagreement with the slower format check does
        // not prove that the next packet is plain sound.
        !self.decoded && arriving & COMPRESSED != 0
    }

    // One refusal is normal during a format change. Log only the
    // second in a row, even if the sound controller keeps acknowledging.
    fn opening(&mut self, arriving: u32) -> Admission {
        if self.admits(arriving) {
            self.refusals = 0;
            return Admission::Open;
        }
        self.refusals = self.refusals.saturating_add(1);
        if self.refusals == 2 {
            Admission::Report
        } else {
            Admission::Wait
        }
    }

    /// Whether a door may open. The sound was as the chain expects it for some time.
    fn admits(&mut self, arriving: u32) -> bool {
        if self.is_noise(arriving) {
            self.rang = true;
        }
        !self.rang
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_early_stop_or_restart_does_not_cycle_the_speakers_too_fast() {
        let now = Instant::now();
        for on in [false, true] {
            let state = State {
                speaker_switch: Some(now),
                on: Outputs {
                    speakers: on,
                    ..Outputs::NONE
                },
                ..State::default()
            };
            assert_eq!(state.before_switch(Outputs::ALL, on, now), Duration::ZERO);
            assert_eq!(
                state.before_switch(Outputs::DIGITAL, !on, now),
                Duration::ZERO
            );
            assert_eq!(state.before_switch(Outputs::SPEAKERS, !on, now), RISE);
            assert_eq!(
                state.before_switch(Outputs::ALL, !on, now + FADE),
                RISE - FADE
            );
            assert_eq!(
                state.before_switch(Outputs::ALL, !on, now + RISE),
                Duration::ZERO
            );
        }
    }

    #[test]
    fn only_a_switch_takes_time_and_what_has_passed_counts() {
        let now = Instant::now();
        let state = State {
            since: Some(now),
            ..State::default()
        };
        let need = |outputs| {
            let after = |ms| state.need(outputs, now + Duration::from_millis(ms));
            [0, 65, 165, 900].map(|ms| after(ms).as_millis())
        };
        assert_eq!(need(Outputs::ALL), [165, 100, 0, 0]);
        assert_eq!(need(Outputs::SPEAKERS), [165, 100, 0, 0]);
        let return_channel = Outputs {
            digital: true,
            ..Outputs::NONE
        };
        assert_eq!(need(return_channel), [0; 4]);
    }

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
    fn an_alarm_belongs_to_the_input_that_triggered_it() {
        let mut watch = Watch::default();
        assert!(!watch.admits(DOLBY));
        watch.decoded = true;
        assert!(
            !watch.admits(DOLBY),
            "a format change cannot clear an alarm"
        );
        watch.select_player();
        assert!(watch.admits(DOLBY), "HDMI no longer feeds the player");
        watch.decoded = false;
        assert!(!watch.admits(DOLBY), "back on HDMI, protection still works");
        assert!(!watch.admits(PLAIN), "still waiting for acknowledgement");
    }

    #[test]
    fn repeated_compressed_input_cannot_disable_the_stereo_guard() {
        let mut watch = Watch::default();
        // Even a stuck status word must not make the next Dolby or DTS
        // packet eligible for a plain stereo output.
        for arriving in [DOLBY, DTS, u32::MAX] {
            for _ in 0..512 {
                assert!(!watch.admits(arriving));
                assert!(std::mem::take(&mut watch.rang));
            }
            assert!(!watch.admits(arriving));
            assert!(!watch.admits(PLAIN), "wait for acknowledgement");
            assert!(std::mem::take(&mut watch.rang));
            assert!(watch.admits(PLAIN));
            assert!(watch.is_noise(FIRST_PIECE));
        }
    }

    #[test]
    fn report_one_repeat_until_a_safe_open_or_source_change() {
        let mut watch = Watch::default();
        for _ in 0..2 {
            for n in 1..=512 {
                let expected = if n == 2 {
                    Admission::Report
                } else {
                    Admission::Wait
                };
                assert_eq!(watch.opening(DOLBY), expected);
                assert!(std::mem::take(&mut watch.rang));
            }
            assert_eq!(watch.opening(PLAIN), Admission::Open);
        }
        assert_eq!(watch.opening(DTS), Admission::Wait);
        watch.select_player();
        watch.decoded = false;
        assert_eq!(watch.opening(DTS), Admission::Wait);
        assert_eq!(watch.opening(PLAIN), Admission::Report);
        assert!(std::mem::take(&mut watch.rang));
        assert_eq!(watch.opening(PLAIN), Admission::Open);
    }

    #[test]
    fn a_new_source_never_inherits_permission_to_skip_format_checks() {
        let mut watch = Watch::default();
        for _ in 0..5 {
            assert!(!watch.admits(DOLBY));
            assert!(std::mem::take(&mut watch.rang));
        }
        watch.select_player();
        assert!(watch.admits(DOLBY));
        watch.decoded = false;
        assert!(!watch.admits(DTS));
        assert!(std::mem::take(&mut watch.rang));
        assert!(watch.admits(PLAIN));
    }
}
