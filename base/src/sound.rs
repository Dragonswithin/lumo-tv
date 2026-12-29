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
//! Dolby Digital Plus conversion is disabled in `format`. A receiver that cannot take Plus gets
//! stereo. The experimental converter depends on a value in the stream (the "converter SNR
//! offset" in ETSI TS 102 366, annex E) that the next film may lack. `route` checks the output
//! before switching away from stereo.
//!
//! `set_tone` changes all other settings, and `tone` says what they mean. Volume and mute
//! are only for the speakers, and for the analog socket if it is to follow them. The
//! optical socket has the full level all the time, because the device behind it has a
//! volume of its own.
//!
//! The Cast player has a chain of its own, see `media::audio`, and shares everything behind it. It
//! says with `prepare_player` what it plays. The player can pass through Dolby Digital. Plus
//! currently uses stereo. Enabled plain outputs can stay on but muted from `wake_player` to `player_rests`
//! whenever `player` does not let them be heard. So nothing waits for them.
//!
//! A step that a chip refuses is reported and left out. There is one exception: deep bass
//! can break the speakers, so they stay silent while what plays does not go through the filter
//! of `high_pass`. The sockets play it.
//!
//! Every method can block, most of them for up to 0.4 seconds, so the thread that owns this
//! value should do nothing that the keys or the sign of life have to wait for.
use crate::amplifier::Amplifier;
use crate::bus::Bus;
use crate::chip::{Call, Chip};
use crate::format::{Format, Formats, Heard};
use crate::input::{Input, Path};
use crate::memory::Shared;
use crate::note;
use crate::registers::{self, Register};
use crate::tone::subject::VOLUME;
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

pub(crate) use chain::{DECODER, MIX, PLAIN_RATE, PLAYER, texts};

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

const UNPROTECTED: &str = "sound: no filter, so no speakers";

/// Keep measuring the display while a music track plays. A change in
/// the background page must not interrupt audio to resync with it.
#[derive(Default)]
struct PictureDelay {
    measured: u32,
    music: bool,
}

impl PictureDelay {
    /// The output path still applies its hold time and the user's lip sync.
    fn for_sound(&self) -> u32 {
        if self.music { 0 } else { self.measured }
    }

    /// Whether the outputs need new orders. During music the measurement
    /// is for the next film, including small corrections.
    fn update(&mut self, time: Duration, playing: bool) -> bool {
        let ms = time.as_millis().min(u128::from(LONGEST)) as u32;
        if !self.music && playing && ms.abs_diff(self.measured) < SMALL {
            return false;
        }
        self.measured = ms;
        !self.music
    }
}

/// Compressed sound can pass the digital mute. Only a decoded,
/// plain signal on both sides of a change may use the warm path.
fn warm(outputs: Outputs, current: Format, wanted: Format) -> Outputs {
    if current.is_compressed() || wanted.is_compressed() {
        outputs.without(Outputs::DIGITAL)
    } else {
        outputs
    }
}

pub struct Sound {
    chip: Arc<Chip>,
    chain: Chain,
    /// Missing if it did not answer. The sockets work without it.
    amplifier: Option<Amplifier>,
    doors: Doors,
    /// See `hands_on_dolby`.
    dolby: Register<u32>,
    /// The ways of the chosen input, and what their outputs were told.
    ways: Option<Ways>,
    told: Vec<Order>,
    tone: Tone,
    volume: u8,
    muted: bool,
    /// Whether a sound bar plays the sound, and what it can play, once it has said so.
    sound_bar: bool,
    known: Option<Formats>,
    delay: PictureDelay,
    /// What arrived at the last look.
    form: u32,
    /// What the chain plays.
    format: Format,
    /// The player is the only source while the TV shows its own input.
    inside: bool,
    /// Quarter decibels by which the player's sound is quieter than it arrives.
    lowered: u32,
    /// Without an error, the speakers get the sound of the last look without its deep bass.
    filter: Result<()>,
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
            .inspect_err(|error| note!("sound: no speakers: {error}"))
            .ok();
        let arriving = registers::arriving()?;
        let dolby = registers::dolby_output()?;
        let doors = Doors::start(chip.clone(), amplifier.clone(), optical_mute, arriving)?;
        let sound = Self {
            chain,
            chip,
            amplifier,
            doors,
            dolby,
            ways: None,
            told: Vec::new(),
            tone,
            volume: 0,
            muted: false,
            sound_bar: false,
            known: None,
            delay: PictureDelay::default(),
            form: NOTHING,
            format: Format::Stereo,
            inside: false,
            lowered: 0,
            filter: Err(ErrorKind::NotConnected.into()),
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
        // The phone can select the current input again during a movie.
        if input.path() == Path::Inside && self.inside && self.ways.is_some() {
            return;
        }
        self.silence();
        if input.path() == Path::Inside {
            self.inside = true;
            self.format = Format::Stereo;
            // No HDMI data reaches the decoder here. The socket's compressed
            // sound indication must not interrupt the TV's own samples.
            self.doors.select_player();
            if let Err(error) = self.chain.stop() {
                note!("no sound for the player: {error}");
                return;
            }
        } else {
            self.play(Format::Stereo);
        }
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
        self.doors.close(Outputs::ALL, self.ways);
        self.lowered = 0;
        self.inside = false;
        self.delay.music = false;
        if let Some(ways) = self.ways.take() {
            self.disconnect(ways);
            self.told.clear();
        }
    }

    /// Look at the chosen socket. Call this a few times per second and say whether it
    /// has a picture.
    pub fn follow(&mut self, picture: bool) {
        if self.inside {
            // The decoder can begin at any time to make Dolby Digital.
            if self.makes_dolby() {
                self.turn();
            }
            return;
        }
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
        // The next film may not allow what this one did, and only a new start shows that. In the
        // pause between them nobody hears it.
        let ends = format.is_none() && self.makes_dolby() && self.hands_on_dolby();
        let next = format.unwrap_or(self.format);
        if next != self.format || ends {
            if self.format == Format::Stereo && !rang && self.doors.open() != Outputs::NONE {
                note!("sound: {next} was not silenced at once");
            }
            self.gate = Gate::default();
            self.turn();
            self.play(next);
            self.tell();
        }
        let look = match format {
            Some(_) => Look::Sound,
            None if picture && form == NOTHING => Look::Pause,
            None => Look::Unfit,
        };
        let before = self.lacks_filter();
        if look == Look::Sound && self.format.is_compressed() {
            self.filter = self.chain.protect();
        }
        self.gate.look(look, Instant::now());
        if let Err(error) = &self.filter
            && self.lacks_filter()
            && !before
        {
            note!("{UNPROTECTED}: {error}");
        }
        self.turn();
    }

    /// Whether the speakers have to stay silent while the sockets play.
    fn lacks_filter(&self) -> bool {
        self.gate.open && self.format.is_played() && self.filter.is_err()
    }

    /// Do not open a player or change the playback clock until HDMI has
    /// relinquished both outputs and they are muted.
    pub(crate) fn player_chip(&self) -> Result<Arc<Chip>> {
        if !self.inside || self.ways.is_none() || self.gate.open {
            return Err(Error::other("player does not own the sound outputs"));
        }
        Ok(self.chip.clone())
    }

    /// Called with the outputs closed, after the player has opened its effects. Its sound has this
    /// format and leaves its decoder with this sampling rate. It has to be so many quarter decibels
    /// quieter than it is.
    pub(crate) fn prepare_player(&mut self, format: Format, rate: u32, quieter: u32) {
        if format != self.format {
            note!("sound: {format} from the player");
        }
        self.format = format;
        self.lowered = quieter;
        self.chain.set(&self.tone.effects(self.volume));
        self.filter = self.chain.prepare(rate);
        if let Err(error) = &self.filter {
            note!("{UNPROTECTED}: {error}");
        }
    }

    /// Cast has a volume of its own, and nobody can change the level of compressed sound before it
    /// is decoded. The speakers and both sockets follow it.
    pub(crate) fn lower_player(&mut self, quieter: u32) {
        if quieter != self.lowered {
            self.lowered = quieter;
            self.chain.lower_player(quieter);
            // Sound that leaves as it arrived cannot get quieter, so stereo takes its place. Before it
            // comes back, stereo has its full level again.
            self.turn();
        }
    }

    /// Choose the delay before opening the outputs. A picture can
    /// arrive after a sound-only start. In that case the player holds
    /// the sound again while preparing the display.
    pub(crate) fn sync_player(&mut self, with_picture: bool) {
        let music = !with_picture;
        if self.inside && self.delay.music != music {
            self.delay.music = music;
            self.quietly(Outputs::ALL, Self::tell);
        }
    }

    /// These outputs may be powered while muted. On a change of
    /// format, check both what is connected and what will be sent.
    fn ready_outputs(&self) -> Outputs {
        let wanted = self.wanted();
        warm(self.audible(wanted), self.leaves(), wanted)
    }

    pub(crate) fn wake_player(&self) {
        if self.inside && self.ways.is_some() {
            self.doors.wake(self.ready_outputs());
        }
    }

    /// The player's chain has just started or gone on, with its clock still held, or it is about to
    /// stop. The outputs stay on then, because most of the time something follows: the rest of the
    /// movie after a pause, another place in it or the next one. `player_rests` ends that.
    pub(crate) fn player(&mut self, playing: bool) {
        if playing && self.lowered != 0 {
            self.chain.lower_player(self.lowered);
        }
        if self.inside && self.ways.is_some() && self.gate.open != playing {
            self.gate.open = playing;
            self.turn();
        }
    }

    /// Nothing has followed the player's last movie, so its outputs go off.
    pub(crate) fn player_rests(&self) {
        if self.inside && !self.gate.open {
            self.doors.close(Outputs::ALL, self.ways);
        }
    }

    /// The player's clock is about to wait for more of its movie. The doors would need longer to shut
    /// and to open again than most such waits last, and nobody feeds the movie in that time. So they
    /// stay open: the chain itself fades out what it has begun, sends silence, and fades in again.
    /// Sound that leaves as it arrived has no fade, and nobody knows what a device makes of the gap.
    pub(crate) fn player_waits(&mut self) {
        if self.leaves().is_compressed() {
            self.player(false);
        }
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
            leaves: self.leaves(),
        })
    }

    /// The form in which the digital signal leaves, by the way that is connected.
    fn leaves(&self) -> Format {
        match self.ways.map(|ways| ways.optical) {
            None | Some(Way::PlayedToOptical) => Format::Stereo,
            Some(Way::HandedOnToOptical) => Format::DolbyDigital,
            Some(_) => self.format,
        }
    }

    /// The form in which it should leave. Whether it is there in that form is another question.
    fn wanted(&self) -> Format {
        let digital = self.tone.digital;
        match self.inside {
            true if self.lowered != 0 => Format::Stereo,
            true => digital.sent_from_inside(self.known, self.format),
            false => digital.sent(self.known, self.format),
        }
    }

    /// Whether the decoder has to make Dolby Digital of what arrives.
    fn makes_dolby(&self) -> bool {
        self.wanted().is_compressed() && self.wanted() != self.format
    }

    /// Whether the main processor has had Dolby Digital to hand on since the start of the chain.
    /// The firmware starts the output for it with the first piece and stops it with the chain. In
    /// between it runs on without pieces too, and no register tells the difference. So a film that
    /// loses the value while it plays is silent there until the next pause.
    fn hands_on_dolby(&self) -> bool {
        self.dolby.read() >> 31 == 1
    }

    /// Set the chain up for this format. The outputs have to be closed.
    fn play(&mut self, format: Format) {
        if format != self.format {
            note!("sound: {format}");
        }
        self.format = format;
        self.doors.decoded(format.is_compressed());
        self.chain.restart(format);
        // The decoder of compressed sound has not said its rate yet. `follow` asks for it.
        self.filter = match format.is_compressed() {
            true => Err(ErrorKind::NotConnected.into()),
            false => self.chain.prepare(PLAIN_RATE),
        };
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
        let pause = if self.tone.moves(&before) {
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

    /// The same display delay governs the last picture and its sound. Use the
    /// upper bound when the audio device is absent or has no measurement yet.
    pub fn picture_delay(sound: Option<&Self>) -> Duration {
        let ms = sound
            .map(|s| s.delay.measured)
            .filter(|&ms| ms != 0)
            .unwrap_or(LONGEST);
        Duration::from_millis(ms.into())
    }

    /// Say how long the picture takes from its socket to the panel, because the sound has
    /// to wait for it. That depends on the form of the picture and on its settings.
    pub fn picture_takes(&mut self, time: Duration) {
        let playing = self.doors.open() != Outputs::NONE;
        let previous = self.delay.measured;
        if self.delay.update(time, playing) {
            if playing {
                let ms = self.delay.measured;
                note!("sound: pausing to change picture delay from {previous} to {ms} ms");
            }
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
        if !self.leaves().is_compressed() {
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
        // The player's sound comes by the clock of its movie, whatever format it has.
        let format = if self.inside {
            Format::Stereo
        } else {
            self.format
        };
        let orders = (self.tone).orders(ways, self.volume, self.delay.for_sound(), format);
        let orders = complete(orders, ways);
        for &(way, subject, value) in &orders {
            if !self.told.contains(&(way, subject, value)) {
                self.set(way, subject, value);
            }
        }
        self.told = orders;
    }

    /// Connect the way on which the digital signal has to leave now, if it is another one.
    ///
    /// The mute of the audio processor does not hold compressed sound back. So a way for that is
    /// only connected while the gate is open.
    fn route(&mut self) {
        let Some(ways) = self.ways else { return };
        let is_there = !self.makes_dolby() || self.hands_on_dolby();
        let optical = ways.sending(match self.gate.open && is_there {
            true => self.wanted(),
            false => Format::Stereo,
        });
        if optical == ways.optical {
            return;
        }
        self.doors.close(Outputs::DIGITAL, self.ways);
        self.call(processor::DISCONNECT, &[ways.optical as u32]);
        self.call(processor::CONNECT, &[optical as u32]);
        self.set(optical, subject::MUTE, 1);
        self.ways = Some(Ways { optical, ..ways });
        self.tell();
    }

    /// Open or close the outputs as the state asks for.
    fn turn(&mut self) {
        self.route();
        match self.gate.open {
            true => self.doors.turn_to(self.audible(self.leaves()), self.ways),
            // See `player`.
            false if self.inside => self.doors.doze(self.ready_outputs(), self.ways),
            false => self.doors.close(Outputs::ALL, self.ways),
        }
    }

    /// The outputs for sound that leaves in this form.
    fn audible(&self, leaves: Format) -> Outputs {
        let variable = self.tone.analog == Analog::Variable;
        let speakers = match self.tone.speakers {
            Speakers::Auto => !self.sound_bar,
            Speakers::On => true,
            Speakers::Off => false,
        };
        let played = self.format.is_played();
        Outputs {
            speakers: played && self.filter.is_ok() && !self.muted && speakers,
            digital: played || leaves.is_compressed(),
            // Nobody can ask the device there, so it needs the word of a person.
            optical: match leaves.is_compressed() {
                true => self.tone.digital.untouched(None).has(leaves),
                false => played,
            },
            analog: played && !(self.muted && variable),
        }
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

/// These orders, and the full level for the outputs to which `Tone` gives no volume. The audio
/// processor may still have the one that something before this program has given it, and it takes a
/// new one only on a connected way.
fn complete(orders: [Order; 6], ways: Ways) -> Vec<Order> {
    // What leaves as it arrived has no volume.
    let others = [ways.speakers, Way::PlayedToOptical];
    let used = others.into_iter().filter(|way| ways.all().contains(way));
    let volumes = used.map(|way| (way, VOLUME, 0));
    orders.into_iter().chain(volumes).collect()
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
pub(crate) fn share(chip: &Chip, words: &[u32]) -> Result<Shared> {
    let piece = chip.shared(words.len())?;
    for (i, word) in words.iter().enumerate() {
        piece.set(i, *word);
    }
    Ok(piece)
}

/// Leave a piece to the processors for good, because they use it even after this program
/// has ended. A start of the program costs 1.8 KB of 22 MB.
fn keep(piece: Shared) -> &'static Shared {
    Box::leak(Box::new(piece))
}

#[cfg(test)]
mod tests {
    use super::Look::{Pause, Sound, Unfit};
    use super::*;

    /// The volumes of all outputs in quarter decibels, for a TV whose analog socket is at volume 50.
    fn volumes(ways: Ways) -> Vec<(Way, i32)> {
        let tone = Tone {
            analog: Analog::Variable,
            ..Tone::STANDARD
        };
        let orders = tone.orders(ways, 50, 0, Format::Stereo);
        let orders = complete(orders, ways).into_iter();
        let volumes = orders.filter(|order| order.1 == VOLUME);
        volumes.map(|(way, _, value)| (way, value as i32)).collect()
    }

    #[test]
    fn every_output_hears_its_volume_whatever_it_was_told_before() {
        let ways = Ways::from(Input::CAST);
        let Ways {
            speakers,
            optical,
            analog,
            ..
        } = ways;
        let all = [(analog, -100), (speakers, 0), (optical, 0)];
        assert_eq!(volumes(ways), all);
        // Dolby Digital that leaves as it arrived has none.
        let untouched = Ways {
            optical: Way::HandedOnToOptical,
            ..ways
        };
        assert_eq!(volumes(untouched), all[..2]);
    }

    #[test]
    fn a_compressed_path_never_warms_and_disabled_outputs_stay_off() {
        let pcm = Format::Stereo;
        let ac3 = Format::DolbyDigital;
        for (current, next) in [(pcm, ac3), (ac3, ac3), (ac3, pcm)] {
            assert_eq!(warm(Outputs::DIGITAL, current, next), Outputs::NONE);
            assert_eq!(
                warm(Outputs::ALL, current, next),
                Outputs::ALL.without(Outputs::DIGITAL)
            );
        }
        assert_eq!(warm(Outputs::DIGITAL, pcm, pcm), Outputs::DIGITAL);
        assert_eq!(warm(Outputs::NONE, pcm, pcm), Outputs::NONE);
    }

    #[test]
    fn a_music_track_ignores_changes_to_the_display_until_the_next_film() {
        let mut delay = PictureDelay::default();
        assert!(delay.update(Duration::from_millis(246), false));
        assert_eq!(delay.for_sound(), 246);
        delay.music = true;
        for ms in [85, 106, 110] {
            assert!(!delay.update(Duration::from_millis(ms), true));
            assert_eq!(delay.for_sound(), 0);
        }
        delay.music = false;
        assert_eq!(delay.for_sound(), 110);
        assert!(!delay.update(Duration::from_millis(111), true));
        assert_eq!(delay.for_sound(), 110);
        assert!(delay.update(Duration::MAX, true));
        assert_eq!(delay.for_sound(), LONGEST);
    }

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
