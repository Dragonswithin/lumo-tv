// SPDX-License-Identifier: GPL-2.0-or-later
//! The way of the sound from a socket to the speakers, the optical and the analog socket.
//!
//! The picture processor takes the sound out of HDMI-1 to HDMI-4, and the frame
//! converter that of HDMI-5. Both hand it to the audio processor, which is wired by the
//! plan in `wiring`. From there the `chain` in the main processor takes it, plays it in
//! time and gives it back for the outputs. The speakers are behind the `amplifier`, and
//! `doors` opens and closes all outputs.
//!
//! `Sound::start` sets all of this up, silent. `choose` changes the socket and belongs
//! before the change of the picture, so that the old sound fades out first. `follow`
//! fades the new sound in once it arrives and out when the picture goes away. While a
//! picture is there, the outputs stay open even without sound, because a computer stops
//! and starts its sound all the time, and the beginning of each would be lost.
//!
//! The chain plays one `Format` at a time, and `follow` sets it up again when another one
//! arrives. That takes about half a second without sound. While the chain is set up for
//! stereo, compressed sound would be a noise, so `doors` shuts the outputs without waiting for
//! `follow`. `silence` does that for the time in which this program has ended.
//!
//! A device at the optical socket and a sound bar at the return channel can get compressed
//! sound as it arrived, if they can play it. `format::Digital` decides that, and `route`
//! connects the way for it. Both get the same signal. So if only the sound bar can play it,
//! the optical socket is switched off meanwhile. `heard` says what arrives and what becomes of it.
//!
//! `set_tone` changes all other settings, and `tone` says what they mean. Volume and mute
//! are only for the speakers, and for the analog socket if it is to follow them. The
//! optical socket has the full level all the time, because the device behind it has a
//! volume of its own.
//!
//! A step that a chip refuses is reported and left out. There is one exception: deep bass
//! can break the speakers, so without the filter of `high_pass` they stay silent.
//!
//! Every method can block, most of them for up to 0.4 seconds, so the thread that owns this
//! value should do nothing that the keys or the sign of life have to wait for.
use crate::amplifier::Amplifier;
use crate::bus::Bus;
use crate::chip::{Call, Chip};
use crate::format::{Format, Formats, Heard};
use crate::input::Input;
use crate::memory::Shared;
use crate::note;
use crate::registers;
use crate::tone::{Analog, Order, Speakers, Tone, louder, quieter};
use crate::wiring::{self, Way, Ways};
use chain::Chain;
use doors::{Doors, Outputs};
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod chain;
mod doors;
mod high_pass;

/// Functions of the audio processor.
mod processor {
    use crate::chip::Call;
    pub const INIT: Call = Call::sound("SlaveRoutine_Thal_Sound_Init");
    pub const CONNECT: Call = Call::sound("SlaveRoutine_Thal_Sound_Connect");
    pub const DISCONNECT: Call = Call::sound("SlaveRoutine_Thal_Sound_Disconnect");
    /// Take a way, a subject, and as the fourth value the setting of that subject.
    pub const SET: Call = Call::sound("SlaveRoutine_Thal_Sound_Set");
    pub const GET: Call = Call::sound("SlaveRoutine_Thal_Sound_Get");
}

/// Subjects of `SET` and `GET`. `tone` has more of them.
mod subject {
    pub const MUTE: u32 = 0;
    /// What arrives: `NOTHING` or a number for each format, see `Format::heard`.
    pub const FORM: u32 = 0x2200;
    /// The line that `FORM` is about, a `wiring::Line`. It counts for all ways, and connecting
    /// a way does not change it.
    pub const LINE: u32 = 0x2101;
    /// How to take what arrives. It counts for all ways.
    pub const TAKE: u32 = 0x2201;
    /// The number of the plan.
    pub const PLAN: u32 = 0x4002;
}

const NOTHING: u32 = 0;
/// The audio processor did not say it.
const UNKNOWN: u32 = u32::MAX;
/// For `TAKE`: a mark at the sound that says "not fit to be played" does not count. It is
/// meant for compressed sound, but a device can also set it for plain sound, which would then
/// be silent as if nothing arrived. Compressed sound shows in `FORM` without the mark too.
const WITHOUT_MARK: u32 = 7;
/// For `TAKE`: the receiver behind `LINE` is on. While it is off, `FORM` says `NOTHING`
/// whatever arrives. Nothing else says whether it is on, so each choice of a socket says so.
const LISTEN: u32 = 1;
/// The answer of the audio processor when it has a plan already.
const PLANNED: u32 = 0x6_0003;

/// Sound has to arrive for this long before it is let through.
const STEADY: Duration = Duration::from_millis(200);
/// Milliseconds. An M60-D1 needs up to 137 for a picture at 60 Hz. At 24 Hz it would be 213 if
/// its converter keeps as many pictures, which nobody has measured. More than `LONGEST` is a
/// wrong answer. A change of less than `SMALL`, one picture at 60 Hz, is not worth a pause of
/// the sound.
const LONGEST: u32 = 250;
const SMALL: u32 = 16;

pub struct Sound {
    chip: Arc<Chip>,
    chain: Chain,
    /// Missing if it did not answer, or if its speakers are not protected from deep bass. The
    /// sockets work without it.
    amplifier: Option<Amplifier>,
    doors: Doors,
    /// The ways of the chosen input, and what their outputs were told.
    ways: Option<Ways>,
    told: Vec<Order>,
    tone: Tone,
    volume: u8,
    muted: bool,
    /// Whether a sound bar plays the sound, and what it can play, once it has said so.
    sound_bar: bool,
    known: Option<Formats>,
    /// Milliseconds that the picture takes from its socket to the panel.
    picture: u32,
    /// What arrived at the last look.
    form: u32,
    /// What the chain plays.
    format: Format,
    gate: Gate,
}

/// What a look at the chosen socket has found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// Sound that the chain plays.
    Sound,
    /// A picture without sound.
    Pause,
    /// No picture, or sound that the chain does not play.
    Unfit,
}

/// Decides from the looks whether the chosen socket may be heard.
#[derive(Default)]
struct Gate {
    open: bool,
    /// Since when there is sound.
    since: Option<Instant>,
}

impl Gate {
    fn look(&mut self, look: Look, now: Instant) {
        self.since = (look == Look::Sound).then(|| self.since.unwrap_or(now));
        let steady = self.since.is_some_and(|since| now - since >= STEADY);
        self.open = steady || (self.open && look != Look::Unfit);
    }
}

/// Shut the optical socket and the speakers from another process, after this program has ended.
/// The chips play on without it, and compressed sound that begins then would be a noise until
/// the next start. The analog socket and the return channel stay open for that time, because
/// only the audio processor can shut them, and it may be what the program has ended from.
pub fn silence() {
    report(
        "optical socket",
        registers::optical_mute().map(|mute| mute.write(1)),
    );
    let amplifier = Bus::open().and_then(|bus| Amplifier::silence(Arc::new(bus)));
    report("speakers", amplifier);
}

impl Sound {
    /// Set the sound up, silent. It fails if no sound is possible at all.
    pub fn start(chip: Arc<Chip>, bus: Arc<Bus>) -> Result<Self> {
        let optical_mute = registers::optical_mute()?;
        optical_mute.write(1);
        let amplifier = Amplifier::silence(bus);
        // This also begins the clocks for the amplifier.
        plan(&chip)?;
        let amplifier = amplifier.and_then(Amplifier::start);
        let tone = Tone::STANDARD;
        let chain = Chain::open(chip.clone(), &tone.effects(0))?;
        let amplifier = amplifier
            .and_then(|amplifier| chain.protect().map(|()| amplifier))
            .inspect_err(|error| note!("sound: no speakers: {error}"))
            .ok();
        let arriving = registers::arriving()?;
        let doors = Doors::start(chip.clone(), amplifier.clone(), optical_mute, arriving)?;
        let sound = Self {
            chain,
            chip,
            amplifier,
            doors,
            ways: None,
            told: Vec::new(),
            tone,
            volume: 0,
            muted: false,
            sound_bar: false,
            known: None,
            picture: 0,
            form: NOTHING,
            format: Format::Stereo,
            gate: Gate::default(),
        };
        // An earlier start of this program may have left some of them connected.
        for way in Way::all() {
            sound.call(processor::DISCONNECT, &[way as u32]);
        }
        sound.set(Way::ChipToSpeakers, subject::TAKE, WITHOUT_MARK);
        Ok(sound)
    }

    /// Change to another socket. It is silent until `follow` finds sound there.
    pub fn choose(&mut self, input: Input) {
        self.silence();
        self.play(Format::Stereo);
        let ways = Ways::from(input);
        self.ways = Some(ways);
        self.set(ways.speakers, subject::LINE, ways.line as u32);
        self.set(ways.speakers, subject::TAKE, LISTEN);
        for way in ways.all() {
            self.call(processor::CONNECT, &[way as u32]);
        }
        for way in [ways.optical, ways.analog] {
            self.set(way, subject::MUTE, 1);
        }
        self.tell();
    }

    /// Fade out and leave the socket.
    pub fn silence(&mut self) {
        self.gate = Gate::default();
        self.turn();
        if let Some(ways) = self.ways.take() {
            self.disconnect(ways);
            self.told.clear();
        }
    }

    /// Look at the chosen socket. Call this a few times per second and say whether it
    /// has a picture.
    pub fn follow(&mut self, picture: bool) {
        let form = match self.ways {
            Some(ways) if picture => self.form(ways),
            _ => NOTHING,
        };
        let format = Format::heard(form);
        let news = std::mem::replace(&mut self.form, form) != form;
        if news && form != NOTHING && format.is_none() {
            note!("sound: silent, because form {form:#x} arrives");
        }
        let rang = self.doors.rang();
        if rang {
            self.gate = Gate::default();
            self.told.clear();
            self.tell();
        }
        if let Some(format) = format
            && format != self.format
        {
            if self.format == Format::Stereo && !rang && self.doors.open() != Outputs::NONE {
                note!("sound: {format} was not silenced at once");
            }
            self.gate = Gate::default();
            self.turn();
            self.play(format);
            self.tell();
        }
        let look = match format {
            Some(_) => Look::Sound,
            None if picture && form == NOTHING => Look::Pause,
            None => Look::Unfit,
        };
        self.gate.look(look, Instant::now());
        self.turn();
    }

    /// Whether there is sound that cannot be heard yet, so that `follow` should not wait for
    /// long.
    pub fn is_coming(&self) -> bool {
        self.gate.since.is_some() && !self.gate.open
    }

    /// The sound that is there. It stays the same through pauses.
    pub fn heard(&self) -> Option<Heard> {
        self.gate.open.then(|| Heard {
            format: self.format,
            handed_on: self.hands_on(),
        })
    }

    /// Whether the digital signal leaves as it arrived.
    fn hands_on(&self) -> bool {
        (self.ways).is_some_and(|ways| ways.optical != Way::PlayedToOptical)
    }

    /// Set the chain up for this format. The outputs have to be closed.
    fn play(&mut self, format: Format) {
        if format != self.format {
            note!("sound: {format}");
        }
        self.format = format;
        self.doors.decoded(format.is_compressed());
        self.chain.restart(format);
    }

    /// Set the volume of the speakers, 0 to 100.
    pub fn volume(&mut self, volume: u8) {
        let before = std::mem::replace(&mut self.volume, volume);
        if let Some(amplifier) = &self.amplifier {
            report("volume", amplifier.volume(quieter(volume)));
        }
        if louder(volume) != louder(before) {
            self.chain.set(&[louder(volume)]);
        }
        self.tell();
    }

    /// Silence the speakers, or let them be heard again.
    pub fn mute(&mut self, muted: bool) {
        self.muted = muted;
        self.turn();
    }

    /// Say whether a sound bar plays the sound of the TV, and what it can play, once it has
    /// said so. The speakers are silent then, unless the settings want them in any case. The
    /// sockets go on.
    pub fn sound_bar(&mut self, plays: bool, known: Option<Formats>) {
        self.sound_bar = plays;
        self.known = known;
        self.turn();
    }

    /// Use other settings from now on. The sound pauses only for a change that would click
    /// otherwise.
    pub fn set_tone(&mut self, tone: Tone) {
        let before = std::mem::replace(&mut self.tone, tone);
        let changes = self.tone.changes(&before);
        let pause = if self.tone.lip_sync != before.lip_sync {
            Outputs::ALL
        } else if self.tone.jumps(&before) {
            Outputs::SPEAKERS
        } else {
            Outputs::NONE
        };
        self.quietly(pause, |sound| {
            sound.chain.set(&changes);
            sound.chain.glide(sound.tone.glide(&before));
            sound.tell();
        });
        self.turn();
    }

    /// Say how long the picture takes from its socket to the panel, because the sound has
    /// to wait for it. That depends on the form of the picture and on its settings.
    pub fn picture_takes(&mut self, time: Duration) {
        let time = (time.as_millis() as u32).min(LONGEST);
        if self.doors.open() == Outputs::NONE || time.abs_diff(self.picture) >= SMALL {
            self.picture = time;
            self.quietly(Outputs::ALL, Self::tell);
        }
    }

    /// Do something that would click while some outputs are silent.
    ///
    /// The mute is enough for sound that is played here. The device at the optical socket gets
    /// silence then. Without any signal it would have to find a new one, and a sound bar has
    /// answered that with a loud snap. Compressed sound that leaves as it arrived passes the mute.
    fn quietly(&mut self, outputs: Outputs, work: impl FnOnce(&mut Self)) {
        let open = self.doors.open();
        if !self.hands_on() {
            let hushed = open.without(open.without(outputs));
            self.doors.hush(hushed, self.ways);
            work(self);
            return self.doors.go_on(hushed, self.ways);
        }
        self.doors.turn_to(open.without(outputs), self.ways);
        work(self);
        self.doors.turn_to(open, self.ways);
    }

    /// Tell the outputs what is new for them.
    fn tell(&mut self) {
        let Some(ways) = self.ways else { return };
        let orders = (self.tone).orders(ways, self.volume, self.picture, self.format);
        for order in orders {
            let (way, subject, value) = order;
            if !self.told.contains(&order) {
                self.set(way, subject, value);
            }
        }
        self.told = orders.to_vec();
    }

    /// Connect the way on which the digital signal has to leave now, if it is another one.
    ///
    /// The mute of the audio processor does not hold compressed sound back that leaves as it
    /// arrived. So the way for that is only connected while the gate is open.
    fn route(&mut self) {
        let Some(ways) = self.ways else { return };
        let sent = self.tone.digital.untouched(self.known);
        let optical = match self.gate.open && sent.has(self.format) {
            true => ways.untouched(self.format),
            false => Way::PlayedToOptical,
        };
        if optical == ways.optical {
            return;
        }
        let others = self.doors.open().without(Outputs::DIGITAL);
        self.doors.turn_to(others, self.ways);
        self.call(processor::DISCONNECT, &[ways.optical as u32]);
        self.call(processor::CONNECT, &[optical as u32]);
        self.set(optical, subject::MUTE, 1);
        self.ways = Some(Ways { optical, ..ways });
        self.tell();
    }

    /// Open or close the outputs as the state asks for.
    fn turn(&mut self) {
        self.route();
        let variable = self.tone.analog == Analog::Variable;
        let speakers = match self.tone.speakers {
            Speakers::Auto => !self.sound_bar,
            Speakers::On => true,
            Speakers::Off => false,
        };
        let untouched = self.hands_on();
        let played = self.gate.open && self.format.is_played();
        let goal = Outputs {
            speakers: played && !self.muted && speakers,
            digital: played || untouched,
            // Nobody can ask the device there, so it needs the word of a person.
            optical: match untouched {
                true => self.tone.digital.untouched(None).has(self.format),
                false => played,
            },
            analog: played && !(self.muted && variable),
        };
        self.doors.turn_to(goal, self.ways);
    }

    fn form(&self, ways: Ways) -> u32 {
        let question = [ways.speakers as u32, subject::FORM, 0];
        match ask(&self.chip, processor::GET, &question) {
            Ok([0, form]) => form,
            _ => UNKNOWN,
        }
    }

    fn disconnect(&self, ways: Ways) {
        for way in ways.all() {
            self.call(processor::DISCONNECT, &[way as u32]);
        }
    }

    fn set(&self, way: Way, subject: u32, value: u32) {
        set(&self.chip, way, subject, value);
    }

    fn call(&self, function: Call, values: &[u32]) {
        call(&self.chip, function, values);
    }
}

/// Tell the audio processor something about a way.
fn set(chip: &Chip, way: Way, subject: u32, value: u32) {
    call(
        chip,
        processor::SET,
        &[way as u32, subject, 0, value, 0, 0, 0],
    );
}

fn call(chip: &Chip, function: Call, values: &[u32]) {
    let done = ask(chip, function, values).and_then(|answer| match answer[0] {
        0 => Ok(()),
        code => Err(Error::other(format!("refused with {code:#x}"))),
    });
    report(&format!("{function:x?} {values:x?}"), done);
}

fn report<T>(what: &str, done: Result<T>) {
    if let Err(error) = done {
        note!("sound: {what}: {error}");
    }
}

/// The result and the first value of an answer.
fn ask(chip: &Chip, function: Call, values: &[u32]) -> Result<[u32; 2]> {
    let answer = chip.call(function, values)?;
    let mut answer = answer.values().iter().copied();
    let result = answer.next().ok_or(ErrorKind::UnexpectedEof)?;
    Ok([result, answer.next().unwrap_or(0)])
}

/// Give the audio processor its plan. It takes one only once after the TV was switched
/// on, so an earlier start of this program may have done it.
fn plan(chip: &Chip) -> Result<()> {
    let plan = wiring::plan();
    let piece = share(chip, &plan)?;
    // The third value turns on notices to a function that Lumo does not have. Without it
    // the firmware would call an address that it never set.
    let init = [0, 0, 1, piece.address(), plan.len() as u32 * 4];
    match ask(chip, processor::INIT, &init)? {
        [0, _] => {
            keep(piece);
            Ok(())
        }
        [PLANNED, _] => {
            let [_, number] = ask(chip, processor::GET, &[0, subject::PLAN, 0])?;
            if number != wiring::NUMBER {
                note!("sound: plan {number} stays until the TV starts again");
            }
            Ok(())
        }
        [code, _] => Err(Error::other(format!("the plan is refused with {code:#x}"))),
    }
}

/// Copy words into the memory of the processors.
fn share(chip: &Chip, words: &[u32]) -> Result<Shared> {
    let piece = chip.shared(words.len())?;
    for (i, word) in words.iter().enumerate() {
        piece.set(i, *word);
    }
    Ok(piece)
}

/// Leave a piece to the processors for good, because they use it even after this program
/// has ended. A start of the program costs 1.8 KB of 22 MB.
fn keep(piece: Shared) -> u32 {
    let address = piece.address();
    std::mem::forget(piece);
    address
}

#[cfg(test)]
mod tests {
    use super::Look::{Pause, Sound, Unfit};
    use super::*;

    /// What the gate does with looks that are 100 ms apart.
    fn looks<const N: usize>(gate: &mut Gate, start: Instant, looks: [Look; N]) -> [bool; N] {
        let mut now = start;
        looks.map(|look| {
            gate.look(look, now);
            now += Duration::from_millis(100);
            gate.open
        })
    }

    #[test]
    fn sound_is_heard_once_it_is_steady_and_through_pauses() {
        let (mut gate, start) = (Gate::default(), Instant::now());
        let found = [Sound, Pause, Sound, Sound, Sound, Pause, Pause, Sound];
        let heard = [false, false, false, false, true, true, true, true];
        assert_eq!(looks(&mut gate, start, found), heard);
    }

    #[test]
    fn a_lost_picture_and_sound_that_nothing_plays_end_it_at_once() {
        let (mut gate, start) = (Gate::default(), Instant::now());
        assert_eq!(looks(&mut gate, start, [Sound; 3]), [false, false, true]);
        let later = start + Duration::from_millis(300);
        gate.look(Unfit, later);
        assert!(!gate.open);
        // The next sound has to be steady again.
        assert_eq!(looks(&mut gate, later, [Sound; 3]), [false, false, true]);
        let silent = looks(&mut Gate::default(), start, [Unfit; 5]);
        assert_eq!(silent, [false; 5]);
    }
}
