// SPDX-License-Identifier: GPL-2.0-or-later
//! The way of the picture from a socket, or from a program in the TV, to the panel.
//!
//! HDMI-1 to HDMI-4 end at the picture processor, which hands one picture to the frame
//! converter. HDMI-5 ends at the converter itself. The converter also gets the layer
//! that Lumo draws on, puts it on top and drives the panel.
//!
//! Chromecast has no socket. The processor then has no source and hands on the layer that
//! `lumo-cast` draws on. That picture is always steady, so it goes the same way as any other
//! one, see `OWN`.
//!
//! After the TV was switched on, `Picture::start` sets the processor up and lets it look for
//! the first picture at once. The converter needs some seconds for its own start, and
//! `converter_listens` sets it up after that. From then on, `choose` changes the socket behind
//! a black cover, and `follow` opens the cover once the new picture is steady and closes it
//! when the picture goes away. Lumo's own layer is always in front of the cover.
//!
//! The converter answers nothing while it works on a new picture. So nobody asks it until that
//! is over, see `is_busy`, and the sound can begin without a wait.
//!
//! This module decides what happens when. The parts have owners of their own: `setup`
//! the start, `arrival` a signal of which no picture comes, `link` the line between the
//! chips, `look` the picture settings, `light` how bright the room is, `fit` the size on the
//! screen, `panel` the cover, the lamps and the power, and `retimer` the help for HDMI-1.
//! Every method can block, `follow` for a second and `switch_off` for longer than that.
//! One thread should own this value and do nothing that the keys or the sign of life
//! have to wait for.
use crate::arrival::Arrival;
use crate::bus::Bus;
use crate::chip::Processor;
use crate::chips::Chips;
use crate::controller::Controller;
use crate::edid::{self, Promise};
use crate::factory::White;
use crate::fit::{Fit, Frame};
use crate::input::{Input, Path};
use crate::light::Light;
use crate::link::{Colors, Link};
use crate::look::{Look, Looks, Mode};
use crate::memory::Shared;
use crate::note;
use crate::panel::{self, Panel};
use crate::retimer::Retimer;
use crate::setup;
use crate::signal::{self, Seen, Signal};
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Functions of the picture processor.
mod chip {
    use crate::chip::Call;
    /// Writes which sockets have a device to an address.
    pub const PLUGGED: Call = Call::picture("HDMI_GetPortStatus");
    /// How many equal measurements make a steady signal, see `EQUAL`. The processor only takes
    /// this after it has got one of its sockets as the source.
    pub const STEADY: Call = Call::picture("SetHDMISignalStableCountRef");
    pub const SOURCE: Call = Call::picture("SetMPSourceEx");
    /// Writes the measured signal to an address.
    pub const SIGNAL: Call = Call::picture("GetInputerSignal");
    /// In which form a device sends its colors: three numbers each, for 8, 10 and 12 bits, for
    /// RGB, 4:4:4, 4:2:2 and 4:2:0.
    pub const COLORS: Call = Call::picture("GetSignalFormat");
    /// Writes to an address what a device says about the shape of its picture.
    pub const SHAPE: Call = Call::picture("GetAFDParameter");
    /// Gives the picture its place on the screen. Takes a number that says that the place
    /// is a free one, and the address of the words of a `Frame`. The scaler does not work
    /// before the first such order. After it, the place also counts for the next pictures,
    /// whatever their size is. A new place takes half a second.
    pub const PLACE: Call = Call::picture("SetMPStylePlus");
    /// Sends Lumo's layer to the converter on a line of its own.
    pub const LAYER_APART: Call = Call::picture("SetOSD3Channel");
    /// Whether the arriving picture uses all values between black and white. The setting for it
    /// decides that, or the device. This also writes to an address whether the colors that
    /// leave the processor are RGB.
    pub const RANGE: Call = Call::picture("GetLumaRange");
    /// Whether the picture that leaves the processor uses all values. The processor makes every
    /// picture a limited one, apart from one in Dolby Vision.
    pub const RANGE_AFTER: Call = Call::picture("GetOutputLumaRange");
    /// Milliseconds that a picture spends in this processor.
    pub const DELAY: Call = Call::picture("GetCurrentLatency");
    /// Lets the receiver behind HDMI-1 to HDMI-4 start again.
    pub const NEW_RECEIVER: Call = Call::picture("HDMI_ResetPhy");
    /// Sends the sound of the optical socket back through the cable of HDMI-1.
    pub const RETURN_CHANNEL: Call = Call::picture("TurnOnARCAudioPath");
}

/// Messages to the converter.
mod converter {
    /// Milliseconds that a picture spends in the converter, in two bytes.
    pub const DELAY: u16 = 0x01f3;
    pub const SIGNAL: u16 = 0x0506;
    pub const SOURCE: u16 = 0x050e;
    pub const LAYER_SOURCE: u16 = 0x050f;
    /// The format of a picture at one of its inputs, see `NO_FORMAT`.
    pub const FORMAT: u16 = 0x0527;
    pub const VOLTAGE: u16 = 0x053f;
    pub const LAMPS: u16 = 0x060f;
    /// Whether the picture from the main chip uses all values between black and white, and
    /// whether its colors are RGB. The converter uses this from the next contrast and the next
    /// brightness on.
    pub const LEVELS: u16 = 0x102e;
}

/// The words of the longest answer, that of `chip::SIGNAL`.
const ANSWER: usize = 5;
/// The number of a free place for `chip::PLACE`.
const FREE: u32 = 7;
/// The number of no source at all for `chip::SOURCE`.
const NO_SOURCE: u32 = 9;
/// The picture without a source: what `cast/src/screen.rs` draws and how often the processor
/// shows it.
const OWN: Signal = Signal {
    width: 1920,
    height: 1080,
    interlaced: false,
    rate: 60,
    hdr: None,
};
/// The first answer of `chip::COLORS` for a form in which neighbors share a color.
const SHARED: u32 = 6;
/// The word of the answer of `chip::SHAPE` that has the shape in its second byte, and the
/// number of an old one there.
const SHAPE_AT: usize = 8;
const OLD: u8 = 2;
/// The converter's sources: the main chip and HDMI-5.
const FROM_CHIP: [u8; 5] = [5, 0, 0, 0, 0];
const FROM_SOCKET: [u8; 5] = [6, 0, 0, 0, 0];
/// What the converter has to know about the main picture while a new one is on its way: the
/// last format does not count any more. This message has its own number, 3, for the inputs
/// from the main chip.
const NO_FORMAT: [u8; 6] = [3, 0, 0, 0, 0, 0];
/// Lumo's layer always comes from the main chip.
const LAYER: [u8; 69] = {
    let mut layer = [0; 69];
    layer[0] = 1;
    layer
};
/// Keeps the lamps calm while the picture changes. `look` ends this.
const CALM_LAMPS: u8 = 0x11;
/// How long a signal must stay the same before it counts.
const STEADY: Duration = Duration::from_millis(200);
/// So the processor itself only has to compare two measurements, and not eight as usual.
const EQUAL: u32 = 2;
/// How long a device usually needs for a picture after its socket was chosen.
const ARRIVAL: Duration = Duration::from_secs(5);
/// How long the picture processor may need for its own start. The converter needs longer, so
/// nobody waits for this.
const READY: Duration = Duration::from_secs(5);
/// How long the converter works on a new picture after the cover is gone. It keeps a question
/// waiting until then, in the TV for up to 1.4 seconds, and the sound with it.
const BUSY: Duration = Duration::from_millis(1500);
/// What the converter says about its own time for a picture, in milliseconds. A TV has said this
/// for 24, 30, 60 and 120 pictures per second, and with low latency for 60. The rates between them
/// have the value of a neighbor. It only counts until the first answer for such a picture, but the
/// sound may play already then, and a pause for another time would be heard.
fn usual_delay(rate: u16, is_quick: bool) -> u16 {
    match rate {
        _ if is_quick => 10,
        1..=25 => 130,
        26..=30 => 137,
        100.. => 34,
        _ => 85,
    }
}
/// So many pictures after the converter has heard about another form of the colors, none that it
/// took in the wrong way is left. For smooth motion it keeps up to 5.1 pictures, at any rate. The
/// others are a reserve, because nobody knows how soon it follows.
const WRONG_COLORS: u32 = 9;
/// No device sends fewer pictures per second. The reserve is time that the chips need to react,
/// which may not go by pictures, so with more than the second number it does not get shorter.
const RATES: (u16, u16) = (24, 60);

/// Something about each socket, in the order of their numbers.
pub type Sockets = [bool; Input::ALL.len()];
const HDMI_5: usize = 4;

/// What the chosen socket has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// No picture, or one that is the same since then.
    Searching(Instant),
    /// A steady picture, but the line between the chips is not ready.
    Waiting,
    /// The picture is on the screen.
    Shown,
}

/// What the picture processor says about black and white.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Levels {
    /// Whether the arriving picture uses all values between them.
    arriving: bool,
    /// The data of `converter::LEVELS`.
    leaving: [u8; 2],
}

pub struct Picture {
    chips: Chips,
    controller: Arc<Controller>,
    link: Link,
    retimer: Retimer,
    /// The white of this TV.
    white: White,
    /// How bright the room is.
    room: Light,
    looks: Looks,
    /// The look whose modes the chips have, unknown after the start.
    modes: Option<Look>,
    /// The form of the colors on the line that belongs to them.
    colors: Colors,
    /// The place that the picture processor has got.
    frame: Option<Frame>,
    /// The picture processor writes its longer answers here.
    answer: Shared,
    /// It reads the words of a `Frame` here.
    words: Shared,
    input: Option<Input>,
    /// Whether `start` has chosen this input and nobody has asked for it yet.
    ahead: bool,
    /// Whether the converter shows its own socket.
    from_socket: bool,
    /// What the chosen socket has had so far.
    arrival: Arrival,
    signal: Option<Signal>,
    /// Whether it has a timing of computers, as far as the picture processor sees it.
    of_computer: bool,
    stage: Stage,
    /// The converter has time for questions again.
    calm: Instant,
    /// The last answers of the converter about its own time for a picture, in milliseconds. It
    /// depends on the rate and on low latency.
    delays: BTreeMap<(u16, bool), u16>,
    levels: Levels,
    panel: Panel,
    /// Whether a step of `panel` got lost.
    lost: bool,
    promise: Promise,
}

impl Picture {
    /// Set up the processor after the TV was switched on. If somebody will `choose` an input
    /// next, `first` is that input with its looks, and the processor looks for its picture from
    /// now on. `white` is the one of this TV, and `promise` what the sockets tell their devices
    /// already, but HDMI-5 gets it later. The owner has to call `converter_listens` next.
    pub fn start(
        chips: Chips,
        bus: Arc<Bus>,
        controller: Arc<Controller>,
        white: White,
        promise: Promise,
        first: Option<(Input, Looks)>,
    ) -> Result<Self> {
        chips.chip.wait_for(Processor::Picture, READY);
        let answer = chips.chip.shared(ANSWER)?;
        let words = chips.chip.shared(Frame::WORDS)?;
        let mut picture = Self {
            chips,
            link: Link::default(),
            retimer: Retimer::new(bus.clone(), controller.clone()),
            controller,
            white,
            room: Light::new(bus),
            looks: Mode::Standard.looks(),
            modes: None,
            colors: Colors::Shared,
            frame: None,
            answer,
            words,
            input: None,
            ahead: false,
            from_socket: false,
            arrival: Arrival::new(Instant::now()),
            signal: None,
            of_computer: false,
            stage: Stage::Searching(Instant::now()),
            calm: Instant::now(),
            delays: BTreeMap::new(),
            levels: Levels::default(),
            panel: Panel::default(),
            lost: false,
            promise,
        };
        picture.chips.call(chip::LAYER_APART, &[1]);
        picture.cover();
        setup::set_up_processor(&picture.chips);
        picture.link.open(&picture.chips);
        picture.chips.call(chip::SOURCE, &[NO_SOURCE, 0, 0]);
        // The place and the modes of most pictures. Later, somebody would have to wait for them.
        picture.place(Fit::USUAL.frame(16.0 / 9.0));
        if let Some((input, looks)) = first {
            picture.looks = looks;
            if let Path::Chip(_) = input.path() {
                picture.choose(input);
                picture.ahead = true;
            }
        }
        picture.set_usual_modes();
        Ok(picture)
    }

    /// The start of the converter is over, so set it up. `panel` is its number for the panel.
    /// The screen is black after this, and on or off as it was before.
    pub fn converter_listens(&mut self, panel: Option<u8>) {
        let missed = self.chips.converter_listens();
        setup::set_up_converter(&self.chips, panel);
        // The cover is among them.
        self.lost |= !self.chips.run(&missed);
        let picture = self.measure().ok().and_then(Seen::picture);
        self.chips.run(&self.link.begin(picture));
        let promise = self.promise;
        setup::give_card(&self.chips, promise.full_color[HDMI_5], promise.sound);
        self.take_from(false);
        setup::end_logo(&self.chips);
    }

    /// Change to another socket. The screen is black until `follow` finds a picture.
    pub fn choose(&mut self, input: Input) {
        if std::mem::take(&mut self.ahead) && self.input == Some(input) {
            return;
        }
        self.cover();
        self.input = Some(input);
        self.search();
        self.chips.tell(converter::FORMAT, &NO_FORMAT);
        match input.path() {
            Path::Chip(source) => {
                if self.from_socket {
                    self.take_from(false);
                }
                self.listen_to(source);
                self.chips.run(&self.link.expect(source));
            }
            Path::Converter => {
                self.chips.call(chip::SOURCE, &[0, 0, 0]);
                self.take_from(true);
            }
            Path::Inside => {
                if self.from_socket {
                    self.take_from(false);
                }
                self.chips.call(chip::SOURCE, &[NO_SOURCE, 0, 0]);
                self.chips.run(&self.link.own());
            }
        }
        self.arrival = Arrival::new(Instant::now());
    }

    /// Let the processor look for the signal of a source.
    fn listen_to(&self, source: u32) {
        self.chips.call(chip::SOURCE, &[source, 0, 0]);
        self.chips.call(chip::STEADY, &[EQUAL]);
    }

    /// Let the processor forget a signal of which no right picture comes, and begin from the
    /// start with it, see `arrival`.
    fn start_again(&mut self, source: u32) {
        self.cover();
        self.search();
        self.chips.tell(converter::FORMAT, &NO_FORMAT);
        self.chips.call(chip::SOURCE, &[NO_SOURCE, 0, 0]);
        self.link.start_again();
        self.listen_to(source);
        self.arrival.start_again(Instant::now());
    }

    /// Let the sockets promise something else: full color or only what every device can do, and
    /// other sound. A device whose socket changes starts again.
    pub fn promise(&mut self, promise: Promise) {
        let before = std::mem::replace(&mut self.promise, promise);
        let new_sound = promise.sound != before.sound;
        if new_sound {
            note!("the sockets promise {}", promise.sound);
            let cards = edid::for_controller(promise.sound);
            if let Err(error) = self.controller.renew_cards(cards) {
                note!("HDMI-1 to HDMI-4: {error}");
            }
        }
        let colors = before.full_color.into_iter().zip(promise.full_color);
        for (input, (old, new)) in Input::ALL.into_iter().zip(colors) {
            // The controller has the sound of the others.
            if old == new && !(new_sound && input.path() == Path::Converter) {
                continue;
            }
            if old != new {
                note!("{input}: {} color", if new { "full" } else { "simple" });
            }
            if self.input == Some(input) {
                self.cover();
                self.search();
            }
            match input.path() {
                Path::Chip(_) => {
                    if let Err(error) = self.controller.full_color(new) {
                        note!("{input}: {error}");
                    }
                    if !new {
                        self.retimer.forget();
                    }
                    self.chips.call(chip::NEW_RECEIVER, &[1]);
                }
                Path::Converter => {
                    setup::give_card(&self.chips, new, promise.sound);
                    if self.from_socket {
                        // The new card only wakes the socket for a moment, even if its picture
                        // is on the screen. It stays on once it is chosen, and choosing what
                        // is shown already does nothing.
                        self.take_from(false);
                        self.take_from(true);
                    }
                }
                // Not one of the sockets.
                Path::Inside => {}
            }
        }
    }

    /// Let the converter show the main chip's picture or its own socket. Lumo's layer
    /// has to be named again with it.
    fn take_from(&mut self, socket: bool) {
        self.from_socket = socket;
        let source = if socket { FROM_SOCKET } else { FROM_CHIP };
        self.chips.tell(converter::SOURCE, &source);
        self.link.chosen_again();
        self.chips.call(chip::LAYER_APART, &[1]);
        self.chips.tell(converter::LAYER_SOURCE, &LAYER);
        if let Err(error) = self.chips.converter.layer(None, true) {
            note!("picture: the layer: {error}");
        }
    }

    /// Use other picture settings from now on.
    pub fn set_looks(&mut self, looks: Looks) {
        let before = std::mem::replace(&mut self.looks, looks);
        let (path, light) = (self.input.map(Input::path), self.room.now());
        if let (Stage::Waiting | Stage::Shown, Some(signal), Some(path)) =
            (self.stage, self.signal, path)
        {
            self.change(path, signal, (before.of(signal, light), signal));
        }
    }

    /// Tell the chips what is new about this picture. Until now, it was `before`.
    fn change(&mut self, path: Path, signal: Signal, (look, picture): (Look, Signal)) {
        // Another kind of HDR can bring other levels, and the changes need them.
        if let Path::Chip(_) = path {
            self.follow_levels(signal);
        }
        let before = (&look, picture);
        let changes = self.look(signal).changes(signal, before, &self.white);
        self.chips.run(&changes);
        self.set_modes(path, signal);
    }

    /// Some devices go over to HDR and back without a break. Nothing has to start again then,
    /// so the picture stays on the screen. Returns whether `now` is only such a change.
    fn goes_over(&mut self, now: Option<Signal>) -> bool {
        let (Stage::Shown, Some(input), Some((signal, before))) =
            (self.stage, self.input, now.zip(self.signal))
        else {
            return false;
        };
        let timing = |signal| Signal {
            hdr: None,
            ..signal
        };
        if timing(signal) != timing(before) {
            return false;
        }
        self.change(input.path(), signal, (self.look(before), before));
        self.signal = now;
        true
    }

    /// Bring the chips into the modes of the look, and the picture to its place.
    fn set_modes(&mut self, path: Path, signal: Signal) {
        let mut look = self.look(signal);
        self.colors = self.colors_for(path, &look);
        look.full_color = self.colors == Colors::Kept;
        // The processor needs half a second for another form of the colors, and they are
        // wrong until the converter has heard about it.
        let colors = self.link.color(path, self.colors);
        let hide = self.stage == Stage::Shown && !colors.is_empty();
        if hide {
            self.cover();
        }
        self.chips.run(&look.modes(self.modes.as_ref()));
        self.chips.run(&colors);
        let fit = look.fit;
        self.modes = Some(look);
        // Only a source goes through the scaler.
        if let Path::Chip(_) = path {
            self.place(fit.frame(self.shape(signal)));
        }
        if hide {
            sleep(wrong_colors(signal.rate));
            self.uncover();
        }
    }

    /// Bring the chips into the modes of the look before there is a picture. Only few devices
    /// send one in which every pixel can keep its color, so that waits for `set_modes`.
    fn set_usual_modes(&mut self) {
        let mut look = self.looks.usual.clone();
        look.full_color = false;
        self.chips.run(&look.modes(None));
        let line = Path::Chip(Input::FIRST_SOURCE);
        self.chips.run(&self.link.color(line, Colors::Shared));
        self.modes = Some(look);
    }

    /// Which form of the colors the present picture gets on this way with this look.
    fn colors_for(&self, path: Path, look: &Look) -> Colors {
        let keep = match path {
            Path::Converter => look.full_color,
            // Without Game Low Latency, the processor mixes up the colors of a picture that
            // keeps them for every pixel. Those of a film look almost the same.
            Path::Chip(_) => look.full_color && look.low_latency && self.gets_every_color(),
            Path::Inside => false,
        };
        match keep {
            true => Colors::Kept,
            false if self.of_computer => Colors::OfComputers,
            false => Colors::Shared,
        }
    }

    /// Whether the device sends a color for every pixel. Many let neighbors share one to save
    /// data, above all with 4K. Then there is nothing to keep, see `Link::color`.
    fn gets_every_color(&self) -> bool {
        match self.chips.chip.call(chip::COLORS, &[]) {
            Ok(answer) => answer.values().first().is_some_and(|form| *form < SHARED),
            Err(error) => {
                note!("picture: the colors: {error}");
                false
            }
        }
    }

    fn place(&mut self, frame: Frame) {
        if self.frame == Some(frame) {
            return;
        }
        for (i, word) in frame.words().into_iter().enumerate() {
            self.words.set(i, word);
        }
        self.chips.call(chip::PLACE, &[FREE, self.words.address()]);
        self.frame = Some(frame);
    }

    /// The width of a picture by its height, as it has to look.
    fn shape(&self, signal: Signal) -> f32 {
        if signal.has_square_pixels() {
            return f32::from(signal.width) / f32::from(signal.height);
        }
        self.words.set(SHAPE_AT, 0);
        self.chips.call(chip::SHAPE, &[1, self.words.address()]);
        let [_, shape, ..] = self.words.get(SHAPE_AT).to_le_bytes();
        if shape == OLD { 4.0 / 3.0 } else { 16.0 / 9.0 }
    }

    /// How a picture has to look in the present light of the room.
    fn look(&self, signal: Signal) -> Look {
        self.looks.of(signal, self.room.now())
    }

    /// Let the lamps follow the light in the room. Call this a few times per second, but not
    /// while the converter `is_busy`.
    pub fn follow_room(&mut self) {
        let before = self.room.now();
        self.room.follow();
        if let (Stage::Waiting | Stage::Shown, Some(signal)) = (self.stage, self.signal) {
            let before = self.looks.of(signal, before);
            let lamps = self.look(signal).lamps(&before);
            self.chips.run(lamps.as_slice());
        }
    }

    /// Turn the screen on or off, together with Lumo's layer and the light behind it.
    pub fn light(&mut self, on: bool) {
        self.lost |= !self.chips.run(&self.panel.light(on));
    }

    /// End the picture and take the power from the panel, and return when it is gone. Only a
    /// new start of the TV brings it back.
    pub fn switch_off(&mut self) {
        self.darken();
        let steps = self.panel.switch_off();
        if !self.chips.run(&steps) {
            self.chips.run(&steps);
        }
        sleep(panel::SWITCHING_OFF);
    }

    /// Make the screen black and leave the socket.
    pub fn darken(&mut self) {
        self.cover();
        self.input = None;
        self.search();
    }

    /// Whether an input is chosen. After `darken` there is none.
    pub fn is_in_use(&self) -> bool {
        self.input.is_some()
    }

    fn search(&mut self) {
        self.signal = None;
        self.stage = Stage::Searching(Instant::now());
        self.retimer.rest();
    }

    /// Whether the next `follow` should come soon, because a picture is on its way.
    pub fn expects_picture(&self) -> bool {
        match self.stage {
            Stage::Searching(since) => self.input.is_some() && since.elapsed() < ARRIVAL,
            Stage::Waiting => true,
            Stage::Shown => false,
        }
    }

    /// Whether a picture can still come of what the device sends. That takes long if the line
    /// between the chips has to settle first, or if the processor starts again with the signal.
    /// The one on the screen can still be a wrong one, too.
    pub fn is_coming(&self) -> bool {
        match self.stage {
            Stage::Shown => self.link.is_in_doubt(),
            _ => self.is_in_use() && self.arrival.has_hope(Instant::now()),
        }
    }

    /// Whether the converter is still busy with the picture on the screen. A question would hold
    /// up everything then. While a picture is searched the answer is no, so that this cannot go
    /// on for long with a device that starts again and again.
    pub fn is_busy(&self) -> bool {
        self.stage == Stage::Shown && Instant::now() < self.calm
    }

    /// Look at the chosen socket. Call this a few times per second. The answer is the
    /// steady picture that is on the screen, with its socket.
    pub fn follow(&mut self) -> Option<(Input, Signal)> {
        if self.lost {
            self.lost = !self.chips.run(&self.panel.again());
        }
        if self.input != Some(Input::HDMI_1) || self.signal.is_some() {
            self.retimer.finish();
        }
        let seen = match self.measure() {
            Ok(seen) => seen,
            Err(error) => {
                // Nothing speaks against the picture on the screen then. If a chip never answers
                // again, `pulse` or the main program finds out.
                note!("picture: no measurement: {error}");
                let shown = self.input.zip(self.signal);
                return shown.filter(|_| self.stage == Stage::Shown);
            }
        };
        self.arrival.look(seen, Instant::now());
        let now = seen.picture();
        if now != self.signal && !self.goes_over(now) {
            self.cover();
            self.search();
            self.signal = now;
            // The line takes longest, so its change begins before the signal counts.
            if let (Some(signal), Some(Path::Chip(source))) = (now, self.input.map(Input::path)) {
                self.chips.run(&self.link.need(source, signal));
            }
            return None;
        }
        let input = self.input?;
        let Some(signal) = now else {
            self.help(input);
            return None;
        };
        match self.stage {
            Stage::Searching(since) if since.elapsed() < STEADY => {}
            Stage::Searching(_) => {
                self.prepare(input.path(), signal);
                self.stage = Stage::Waiting;
            }
            Stage::Waiting => {}
            Stage::Shown => self.look_after(input, signal),
        }
        if self.stage == Stage::Waiting && self.link.settled(&self.chips, input.path()) {
            self.uncover();
            self.stage = Stage::Shown;
            self.calm = Instant::now() + BUSY;
        }
        (self.stage == Stage::Shown).then_some((input, signal))
    }

    /// Do something about a socket that has no picture yet, if it is time for that.
    fn help(&mut self, input: Input) {
        let now = Instant::now();
        if let Path::Chip(source) = input.path()
            && self.arrival.is_first()
            && self.arrival.is_stuck(now)
        {
            note!("{input}: an unknown signal, the processor starts again with it");
            self.start_again(source);
        } else if input == Input::HDMI_1
            && (self.arrival.needs_others() || self.retimer.is_at_work())
            && self.retimer.help()
        {
            self.arrival.interrupt(now);
        }
    }

    /// Set everything up for a new picture behind the cover.
    fn prepare(&mut self, path: Path, signal: Signal) {
        self.link.set_up(&self.chips, path, signal);
        self.chips.tell(converter::LAMPS, &[CALM_LAMPS]);
        // The steps bring contrast and brightness, which need this. For HDMI-5 the converter only
        // uses the range that is among them, and ignores this.
        self.set_levels(self.levels_now());
        // Nobody sees the lamps now, so they can begin with the light of this moment.
        self.room.follow();
        let steps = self.look(signal).steps(signal, &self.white);
        self.chips.run(&steps);
        self.set_modes(path, signal);
    }

    /// Keep the picture that is on the screen in order.
    fn look_after(&mut self, input: Input, signal: Signal) {
        let path = input.path();
        if let Path::Chip(source) = path {
            let is_first = self.arrival.is_first();
            if !self.is_busy() && self.link.look_after(&self.chips, signal, is_first) {
                note!("{input}: not the right picture, the processor starts again with the signal");
                return self.start_again(source);
            }
            // A program in another shape can begin without another picture size.
            if !signal.has_square_pixels() {
                let fit = self.look(signal).fit;
                self.place(fit.frame(self.shape(signal)));
            }
            // So can a computer with another form of its colors.
            if self.colors != self.colors_for(path, &self.look(signal)) {
                self.set_modes(path, signal);
            }
            // Or with other values for black and white.
            self.follow_levels(signal);
        }
        if path == Path::Inside && !self.is_busy() {
            // No device sends this picture, so there is nothing to start again.
            self.link.look_after(&self.chips, signal, false);
        }
    }

    /// If other values mean black and white than until now, both chips have to hear about it.
    /// They would go on with the old ones.
    fn follow_levels(&mut self, signal: Signal) {
        let levels = self.levels_now();
        if levels != self.levels {
            self.set_levels(levels);
            let look = self.look(signal);
            self.chips.run(&look.black_and_white(signal.hdr));
        }
    }

    /// What the picture processor says about black and white now. Without an answer, the last
    /// one still counts.
    fn levels_now(&self) -> Levels {
        let ask = |function, values: &[u32]| -> Result<bool> {
            let answer = self.chips.chip.call(function, values)?;
            Ok(answer.values().first().is_some_and(|all| *all != 0))
        };
        let levels = || {
            self.answer.set(0, 0);
            let arriving = ask(chip::RANGE, &[self.answer.address()])?;
            let [rgb, ..] = self.answer.get(0).to_le_bytes();
            let leaving = [ask(chip::RANGE_AFTER, &[])?.into(), rgb];
            Ok(Levels { arriving, leaving })
        };
        levels().unwrap_or_else(|error: Error| {
            note!("picture: black and white: {error}");
            self.levels
        })
    }

    /// Tell the converter which values mean black and white in the picture that it gets. That is
    /// not the setting of a person: the processor has already done what the setting asks for.
    fn set_levels(&mut self, levels: Levels) {
        self.levels = levels;
        self.chips.tell(converter::LEVELS, &levels.leaving);
    }

    /// Which sockets have a device, in the order of their numbers.
    pub fn connected(&self) -> Result<Sockets> {
        self.answer.set(0, 0);
        let chips = &self.chips;
        chips.chip.call(chip::PLUGGED, &[self.answer.address()])?;
        let lines = self.answer.get(0);
        let voltage = chips.converter.ask(converter::VOLTAGE, &[])?;
        Ok(Input::ALL.map(|input| match input.path() {
            Path::Chip(source) => lines >> (source - Input::FIRST_SOURCE) & 1 == 1,
            Path::Converter => voltage == [1],
            Path::Inside => true,
        }))
    }

    /// Send the sound of the TV back to the device on HDMI-1, or stop that. `sound_bar` says
    /// when. Returns whether the sound goes there now.
    pub fn return_channel(&self, on: bool) -> bool {
        let done = self.chips.chip.call(chip::RETURN_CHANNEL, &[on.into()]);
        if let Err(error) = &done {
            note!("picture: the return channel, {on}: {error}");
        }
        on && done.is_ok()
    }

    /// How long the picture takes from its socket to the panel, because the sound has to
    /// wait for it. The settings of the picture change this too. While the converter is busy,
    /// its last answer for such a picture counts.
    pub fn delay(&mut self) -> Result<Duration> {
        let is_busy = self.is_busy();
        let rate = self.signal.map_or(0, |signal| signal.rate);
        let is_quick = (self.modes.as_ref()).is_some_and(|look| look.low_latency);
        let usual = usual_delay(rate, is_quick);
        let last = self.delays.entry((rate, is_quick)).or_insert(usual);
        if !is_busy {
            let answer = self.chips.converter.ask(converter::DELAY, &[0])?;
            let [low, high] = answer[..] else {
                return Err(ErrorKind::InvalidData.into());
            };
            *last = u16::from_le_bytes([low, high]);
        }
        let converter = u64::from(*last);
        let chip = match self.input.map(Input::path) {
            Some(Path::Chip(_)) => {
                let answer = self.chips.chip.call(chip::DELAY, &[0])?;
                u64::from(*answer.values().first().ok_or(ErrorKind::UnexpectedEof)?)
            }
            _ => 0,
        };
        Ok(Duration::from_millis(chip + converter))
    }

    fn measure(&mut self) -> Result<Seen> {
        match self.input.map(Input::path) {
            None => Ok(Seen::Nothing),
            Some(Path::Chip(_)) => {
                self.answer.set(0, signal::NOTHING.into());
                let place = self.answer.address();
                self.chips.chip.call(chip::SIGNAL, &[0, place])?;
                let answer = self.answer.read();
                let of_computer = signal::is_of_computers(answer);
                let is_another = of_computer != self.of_computer;
                self.of_computer = of_computer;
                // While the processor changes over to another signal, it holds every call. So
                // the break can pass unseen when a computer goes from DVI to HDMI and the size
                // stays. The colors of the new picture need another form.
                if self.signal.is_some() && is_another {
                    return Ok(Seen::Nothing);
                }
                Ok(Seen::from_chip(answer))
            }
            Some(Path::Inside) => {
                self.of_computer = false;
                Ok(Seen::Picture(OWN))
            }
            Some(Path::Converter) if self.is_busy() => {
                Ok(self.signal.map_or(Seen::Nothing, Seen::Picture))
            }
            Some(Path::Converter) => {
                let signal = self.chips.converter.ask(converter::SIGNAL, &[0])?;
                Ok(Seen::from_converter(&signal))
            }
        }
    }

    fn cover(&mut self) {
        self.lost |= !self.chips.run(&self.panel.cover());
    }

    fn uncover(&mut self) {
        self.lost |= !self.chips.run(&self.panel.uncover());
    }
}

/// How long the picture stays covered after a change of the form of its colors.
fn wrong_colors(rate: u16) -> Duration {
    let (slowest, usual) = RATES;
    Duration::from_secs(1) * WRONG_COLORS / u32::from(rate.clamp(slowest, usual))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_starts_with_the_time_that_a_tv_has_measured() {
        let measured = [(24, 130), (30, 137), (60, 85), (120, 34)];
        for (rate, time) in measured {
            assert_eq!(usual_delay(rate, false), time);
        }
        assert_eq!(usual_delay(60, true), 10);
    }

    #[test]
    fn the_cover_stays_until_the_last_picture_with_wrong_colors_is_gone() {
        for rate in [24, 25, 30, 50, 60, 100, 120] {
            // The converter needs 10 ms more at 50 Hz.
            let extra = if rate == 50 { 10 } else { 0 };
            let in_converter = Duration::from_millis(5100 / u64::from(rate) + extra);
            let covered = wrong_colors(rate);
            assert!(covered > in_converter * 3 / 2, "{rate}: {covered:?}");
        }
        assert_eq!(wrong_colors(60), Duration::from_millis(150));
        assert_eq!(wrong_colors(120), wrong_colors(60));
        // A strange answer of the processor does not hold up the picture.
        assert!(wrong_colors(0) < Duration::from_millis(400));
    }
}
