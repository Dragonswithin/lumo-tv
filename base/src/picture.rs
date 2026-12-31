// SPDX-License-Identifier: GPL-2.0-or-later
//! The way of the picture from a socket, or from a program in the TV, to the panel.
//!
//! HDMI-1 to HDMI-4 end at the picture processor, which hands one picture to the frame
//! converter. HDMI-5 ends at the converter itself. The converter also gets the layer
//! that Lumo draws on, puts it on top and drives the panel.
//!
//! Chromecast has no socket. The processor then has no source and hands on the layer that
//! `lumo-cast` draws on. That picture is always steady, so it goes the same way as any other
//! one, see `OWN`. A movie from the TV's own decoder comes below that layer as soon as there is
//! one, see `expect_movie`. The first one needs the chips in another mode, with another line between
//! them, and stays behind the cover until that is ready. All others only change what the chips know
//! about size and rate. Everybody else hears what the movie is, and between movies what the page is.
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
//! the start, `dolby` what the processor needs for Dolby Vision, `arrival` a signal of which
//! no picture comes, `link` the line between the chips, `look` the picture settings, `light`
//! how bright the room is, `fit` the size on the screen, `panel` the cover, the lamps and the
//! power, `retimer` the help for HDMI-1, `movie` what comes from the TV's own decoder,
//! `noise_store` how much of the memory is left for that, `cards` what the sockets tell
//! their devices, and `resting` that HDMI-5 also does that beside another source.
//! Every method can block, `follow` for a second and `switch_off` for longer than that.
//! One thread should own this value and do nothing that the keys or the sign of life
//! have to wait for.
use crate::arrival::Arrival;
use crate::bus::Bus;
use crate::cable::Cable;
use crate::chip::Processor;
use crate::chips::Chips;
use crate::controller::Controller;
use crate::dolby;
use crate::edid::{self, Promise};
use crate::factory::White;
use crate::fit::{Fit, Frame};
use crate::input::{Input, Path};
use crate::light::Light;
use crate::link::{Colors, Link};
use crate::look::{Look, Looks, Mode};
use crate::media::Work;
use crate::memory::Shared;
use crate::note;
use crate::panel::{self, Panel};
use crate::retimer::Retimer;
use crate::setup;
use crate::signal::{self, Hdr, Seen, Signal};
use crate::silent::Silent;
use crate::socket_colors::SocketColors;
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

mod cards;
mod movie;
mod noise_store;
mod resting;

use cards::Cards;
use movie::Movie;
use noise_store::{Load, NoiseStore};
use resting::Resting;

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
    /// Whether the receiver behind HDMI-5 has a steady clock.
    pub const CLOCK: u16 = 0x051c;
    pub const LAYER_SOURCE: u16 = 0x050f;
    /// The format of a picture at one of its inputs, see `NO_FORMAT`.
    pub const FORMAT: u16 = 0x0527;
    pub const VOLTAGE: u16 = 0x053f;
    pub const LAMPS: u16 = 0x060f;
    /// Whether the picture from the main chip uses all values between black and white, and
    /// whether its colors are RGB. The converter uses this from the next contrast and the next
    /// brightness on.
    pub const LEVELS: u16 = 0x102e;
    /// In which form the device on HDMI-5 sends its colors, and which ones, see `SocketColors`.
    pub const COLOR_FORM: u16 = 0x103e;
    pub const COLOR_SET: u16 = 0x103f;
}

/// The words of the longest answer, that of `chip::SIGNAL`.
const ANSWER: usize = 5;
/// The number of a free place for `chip::PLACE`.
const FREE: u32 = 7;
/// The number of the TV's own decoder for `chip::SOURCE`. Without a movie nothing comes from there,
/// so this is also how to take away a socket.
const DECODER: u32 = 9;
/// The picture without a source: what `cast/src/screen.rs` draws and how often the processor
/// shows it.
pub(crate) const OWN: Signal = Signal {
    width: 1920,
    height: 1080,
    interlaced: false,
    rate: 60,
    hdr: None,
};
/// The black picture that Lumo gives the decoder by itself, see `media::blank`. The display goes on
/// with its size, so it is small. The rate is that of the page, and the line runs with that. No
/// movie is known in this form, so whatever looks like this is Lumo's own.
pub(crate) const BLANK: Signal = Signal {
    width: 640,
    height: 360,
    ..OWN
};
/// The first answer of `chip::COLORS` for a form in which neighbors share a color, and the one
/// for RGB with 8 bits.
const SHARED: u32 = 6;
const RGB: u32 = 0;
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
/// So many pictures after the start of a signal, it is known whether it is Dolby Vision. The
/// processor needs three pictures to read the description that is hidden in them, and says it with
/// the next one or the one after that. The others are a reserve.
const RECOGNITION: u32 = 8;
/// How long a device usually needs for a picture after its socket was chosen.
const ARRIVAL: Duration = Duration::from_secs(5);
/// How long the picture processor may need for its own start. The converter needs longer, so
/// nobody waits for this.
const READY: Duration = Duration::from_secs(5);
/// How long the converter works on a new picture after the cover is gone. It keeps a question
/// waiting until then, in the TV for up to 1.4 seconds, and the sound with it.
const BUSY: Duration = Duration::from_millis(1500);
/// Start with a measured delay until the converter can answer. Internal
/// 24 and 25 fps films use 48 and 50 Hz. At these rates the converter
/// holds 5.1 pictures and adds 10 ms at 50 Hz. Starting both at 85 ms
/// would force the sound to pause for a correction during the first film.
fn usual_delay(rate: u16, is_quick: bool) -> u16 {
    match rate {
        _ if is_quick => 10,
        1..=25 => 130,
        26..=30 => 137,
        48 => 5100 / rate,
        50 => 5100 / rate + 10,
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
    movie: Movie,
    noise_store: NoiseStore,
    stage: Stage,
    /// Whether the log has the colors of this picture, see `describe_colors`.
    has_told_colors: bool,
    /// The converter has time for questions again.
    calm: Instant,
    /// The last answers of the converter about its own time for a picture, in milliseconds. It
    /// depends on the rate and on low latency.
    delays: BTreeMap<(u16, bool), u16>,
    levels: Levels,
    panel: Panel,
    /// Whether a step of `panel` got lost.
    lost: bool,
    /// What the settings ask of the sockets, and what those have.
    promise: Promise,
    cards: Cards,
    /// Whether the cable of the chosen socket carries that.
    cable: Cable,
    /// What a device on that socket gets that sends nothing, and which sockets have a device.
    silent: Silent,
    plugged: Sockets,
    /// What HDMI-5 needs while something else is on the screen.
    resting: Resting,
    /// Whether the processor is ready for Dolby Vision, so that HDMI-1 to HDMI-4 promise it.
    dolby_vision: bool,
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
        let answer = chips.chip.shared(movie::ANSWER)?;
        let words = chips.chip.shared(Frame::WORDS)?;
        let mut noise_store = NoiseStore::new(&chips)?;
        // A base before this one can have left it off. Low latency has to come after that.
        noise_store.give_back(&chips);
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
            movie: Movie::default(),
            noise_store,
            stage: Stage::Searching(Instant::now()),
            has_told_colors: false,
            calm: Instant::now(),
            delays: BTreeMap::new(),
            levels: Levels::default(),
            panel: Panel::default(),
            lost: false,
            promise,
            cards: Cards::new(promise),
            cable: Cable::default(),
            silent: Silent::default(),
            plugged: Sockets::default(),
            resting: Resting::default(),
            dolby_vision: false,
        };
        picture.chips.call(chip::LAYER_APART, &[1]);
        picture.cover();
        setup::set_up_processor(&picture.chips);
        picture.set_up_dolby_vision();
        picture.link.open(&picture.chips);
        picture.follow_mode();
        picture.chips.call(chip::SOURCE, &[DECODER, 0, 0]);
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

    /// Get the processor ready for Dolby Vision, if this TV can show it. That has to happen before
    /// it gets its first source. The sockets promise the kind already. If this fails, they have to
    /// take that back, and a device sends HDR10.
    fn set_up_dolby_vision(&mut self) {
        if !dolby::is_possible() {
            return;
        }
        match dolby::set_up(&self.chips.chip) {
            Ok(()) => self.dolby_vision = true,
            Err(error) => {
                note!("picture: no Dolby Vision: {error}");
                self.renew_cards();
            }
        }
    }

    /// Let HDMI-1 to HDMI-4 promise what counts now. All their devices start again with it.
    fn renew_cards(&self) {
        let cards = edid::for_controller(self.promise.sound, self.dolby_vision);
        if let Err(error) = self.controller.renew_cards(cards) {
            note!("HDMI-1 to HDMI-4: {error}");
        }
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
        self.resting.plugged_in(Instant::now());
        setup::end_logo(&self.chips);
    }

    /// Change to another socket. The screen is black until `follow` finds a picture. The device there
    /// sees a TV that has just been plugged in, because the chips hide the TV for a moment. That
    /// also helps if the socket was chosen already.
    pub fn choose(&mut self, input: Input) {
        if std::mem::take(&mut self.ahead) && self.input == Some(input) {
            return;
        }
        self.cover();
        self.noise_store.give_back(&self.chips);
        self.input = Some(input);
        self.search();
        // The new source takes a second. The converter can get ready meanwhile.
        self.movie.choose(input.path() == Path::Inside);
        self.follow_mode();
        self.chips.tell(converter::FORMAT, &NO_FORMAT);
        match input.path() {
            Path::Chip(source) => {
                self.leave_socket();
                self.listen_to(source);
                self.chips.run(&self.link.expect(source));
            }
            Path::Converter => {
                self.chips.call(chip::SOURCE, &[0, 0, 0]);
                // The converter does nothing for a source that it has already.
                self.leave_socket();
                self.take_from(true);
                self.resting.chosen();
            }
            Path::Inside => {
                self.leave_socket();
                self.chips.call(chip::SOURCE, &[DECODER, 0, 0]);
            }
        }
        let now = Instant::now();
        self.arrival = Arrival::new(now);
        let socket = Some(input).filter(|input| input.is_socket());
        self.silent.choose(socket, now);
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
        self.chips.call(chip::SOURCE, &[DECODER, 0, 0]);
        self.link.start_again();
        self.listen_to(source);
        self.arrival.start_again(Instant::now());
    }

    /// Let the converter show the main chip's picture or its own socket. Lumo's layer
    /// has to be named again with it. The receiver of the socket goes on beside the other picture, see
    /// `resting`. It has to be off before it is shown, because the converter only prepares it
    /// together with its power.
    fn take_from(&mut self, socket: bool) {
        self.from_socket = socket;
        if socket {
            setup::keep_socket_on(&self.chips, false);
        }
        let source = if socket { FROM_SOCKET } else { FROM_CHIP };
        self.chips.tell(converter::SOURCE, &source);
        if !socket {
            setup::keep_socket_on(&self.chips, true);
        }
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
        let before = self.noise_store.for_display(look);
        let next = self.noise_store.for_display(self.look(signal));
        let changes = next.changes(signal, (&before, picture), &self.white);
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
        // A page and all movies cross the line in the same way once it is ready.
        let is_inside = input.path() == Path::Inside;
        if timing(signal) != timing(before) && !is_inside {
            return false;
        }
        if is_inside {
            self.link.resize(&self.chips, signal);
            self.calm = Instant::now() + BUSY;
        }
        self.change(input.path(), signal, (self.look(before), before));
        self.signal = now;
        true
    }

    /// Bring the chips into the modes of the look, and the picture to its place.
    fn set_modes(&mut self, path: Path, signal: Signal) {
        let mut look = self.look(signal);
        self.colors = self.colors_for(path, &look, signal);
        look.full_color = self.colors == Colors::Kept;
        // The processor needs half a second for another form of the colors, and they are
        // wrong until the converter has heard about it.
        let colors = self.link.color(path, self.colors);
        let hide = self.stage == Stage::Shown && !colors.is_empty();
        if hide {
            self.cover();
        }
        // Both use one switch in the processor, so the store has to be back before.
        if self
            .modes
            .as_ref()
            .is_none_or(|old| look.low_latency != old.low_latency)
        {
            self.noise_store.give_back(&self.chips);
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

    /// Which form of the colors this picture gets on this way with this look.
    fn colors_for(&self, path: Path, look: &Look, signal: Signal) -> Colors {
        let keep = match path {
            Path::Converter => look.full_color,
            // It only looks as if every pixel had a color, because it is packed.
            Path::Chip(_) if signal.hdr == Some(Hdr::DolbyVision) => false,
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
        self.form().is_some_and(|form| form < SHARED)
    }

    /// The form in which the device sends its colors, the first number of `chip::COLORS`.
    fn form(&self) -> Option<u32> {
        match self.chips.chip.call(chip::COLORS, &[]) {
            Ok(answer) => answer.values().first().copied(),
            Err(error) => {
                note!("picture: the colors: {error}");
                None
            }
        }
    }

    /// Whether the TV's own decoder has a movie or gets one now, and where its picture belongs, see
    /// `media::Player::frame`. It goes there at once. The settings for the size of a picture are
    /// for the sockets, and the next one from there gets its own place again.
    pub fn expect_movie(&mut self, is_there: bool, frame: Option<Frame>) {
        self.movie.expect(is_there);
        if let Some(frame) = frame.filter(|_| self.is_inside()) {
            self.place(frame);
        }
    }

    /// Whether the chips would have to change for the first movie after the choice of this input.
    pub fn is_new_to_movies(&self, input: Input) -> bool {
        input.path() == Path::Inside && !self.movie.is_known()
    }

    /// What the processor sees of that movie now.
    pub fn movie(&self) -> Option<Signal> {
        self.movie.signal().filter(|_| self.is_inside())
    }

    /// Whether that movie is on the screen, without any cover.
    pub fn shows_movie(&self) -> bool {
        self.stage == Stage::Shown && self.movie().is_some() && self.movie.is_open()
    }

    /// The decoder knows the load before its first picture is on screen. Keep the
    /// short path across a seek, but return it when another source gets the screen.
    pub(crate) fn leave_memory(&mut self, work: Option<Work>) -> bool {
        let expected = self.is_inside() && self.movie.is_expected();
        let signal = self.movie().unwrap_or(OWN);
        let load = work.map(|work| Load::new(&work, signal, self.shows_movie()));
        let filter = self.look(self.signal.unwrap_or(OWN)).signal_noise;
        self.noise_store
            .follow(&self.chips, load, expected, filter, self.is_quick());
        self.noise_store.is_off()
    }

    /// Whether the chips have low latency.
    fn is_quick(&self) -> bool {
        (self.modes.as_ref()).is_some_and(|look| look.low_latency)
    }

    fn is_inside(&self) -> bool {
        self.input.map(Input::path) == Some(Path::Inside)
    }

    /// The page of Chromecast alone needs another mode and fewer lanes than a movie, see `movie`.
    /// Nothing can be seen while that changes.
    fn fit_line(&mut self) {
        if self.movie.needs_other_mode() {
            self.cover();
            self.search();
            self.chips.tell(converter::FORMAT, &NO_FORMAT);
            self.follow_mode();
            self.chips.call(chip::SOURCE, &[DECODER, 0, 0]);
        }
    }

    /// Bring both chips into the mode for what is chosen, and the line, if that comes from inside
    /// the TV. The mode of the processor has to be there before the new source. If it hears about it
    /// with a movie from the decoder already there, it sends a line that nobody can read. So it has
    /// no source while that changes, and the owner gives it the new one after this.
    fn follow_mode(&mut self) {
        let is_inside = self.is_inside();
        if self.movie.needs_other_mode() {
            if is_inside {
                self.chips.call(chip::SOURCE, &[0, 0, 0]);
            }
            self.movie.change_mode(&self.chips);
        }
        if is_inside {
            self.chips.run(&self.link.own(self.movie.needs_all_lanes()));
        }
    }

    /// What everybody else hears: the picture on the screen and its input. A movie that is on its way
    /// does not take away the picture of Chromecast.
    fn heard(&self) -> Option<(Input, Signal)> {
        let is_shown = self.stage == Stage::Shown;
        let signal = if self.is_inside() {
            (is_shown || self.movie.needs_all_lanes()).then(|| self.movie.name())
        } else {
            self.signal.filter(|_| is_shown)
        };
        self.input.zip(signal)
    }

    /// Say once how both chips take a movie. The sound has to wait for that time.
    fn describe_movie(&mut self) {
        if !self.movie.is_news(Instant::now()) {
            return;
        }
        let seen = self.chips.converter.ask(converter::SIGNAL, &[0]);
        let seen = seen.map(|answer| match Signal::from_converter(&answer) {
            Some(signal) => signal.to_string(),
            None => format!("{answer:02x?}"),
        });
        match (seen, self.delay()) {
            (Ok(seen), Ok(time)) => note!("the converter sees {seen}, {time:?} to the screen"),
            (Err(error), _) | (_, Err(error)) => note!("picture: the movie: {error}"),
        }
    }

    /// Say once for each picture on HDMI-5 what its device says about the colors.
    fn describe_colors(&mut self, input: Input) {
        if std::mem::replace(&mut self.has_told_colors, true) {
            return;
        }
        let ask = |question| self.chips.converter.ask(question, &[]);
        let answers = ask(converter::COLOR_FORM)
            .and_then(|form| ask(converter::COLOR_SET).map(|set| (form, set)));
        match answers {
            Ok((form, set)) => match SocketColors::from_converter(&form, &set) {
                Some(colors) => note!("{input}: {colors}"),
                None => note!("{input}: unknown colors, {form:02x?} and {set:02x?}"),
            },
            Err(error) => note!("{input}: the colors: {error}"),
        }
    }

    fn place(&mut self, frame: Frame) {
        if self.frame == Some(frame) {
            return;
        }
        for (i, word) in frame.words().into_iter().enumerate() {
            self.words.set(i, word);
        }
        let begun = Instant::now();
        self.chips.call(chip::PLACE, &[FREE, self.words.address()]);
        note!("picture: a new place took {:?}", begun.elapsed());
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
    pub fn switch_off(&mut self) -> bool {
        self.darken();
        let steps = self.panel.switch_off();
        let sent = self.chips.run(&steps) || self.chips.run(&steps);
        sleep(panel::SWITCHING_OFF);
        sent
    }

    /// Make the screen black and leave the socket.
    pub fn darken(&mut self) {
        self.cover();
        self.noise_store.give_back(&self.chips);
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
        self.has_told_colors = false;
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
    /// The one on the screen can still be a wrong one, too. Chromecast keeps its picture while a
    /// movie is on its way, see `heard`.
    pub fn is_coming(&self) -> bool {
        match self.stage {
            Stage::Shown => self.link.is_in_doubt(),
            _ if self.heard().is_some() => false,
            _ if self.cable.is_trying() => true,
            _ => self.is_in_use() && self.arrival.has_hope(Instant::now()),
        }
    }

    /// Whether the converter is still busy with the picture on the screen. A question would hold
    /// up everything then. While a picture is searched the answer is no, so that this cannot go
    /// on for long with a device that starts again and again.
    pub fn is_busy(&self) -> bool {
        self.stage == Stage::Shown && Instant::now() < self.calm
    }

    /// Whether the picture is on the screen and the converter is done with it.
    pub fn has_settled(&self) -> bool {
        self.stage == Stage::Shown && !self.is_busy()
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
        if self.is_inside() {
            self.fit_line();
        }
        let seen = match self.measure() {
            Ok(seen) => seen,
            Err(error) => {
                // Nothing speaks against the picture on the screen then. If a chip never answers
                // again, `pulse` or the main program finds out.
                note!("picture: no measurement: {error}");
                return self.heard();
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
            return self.heard();
        }
        let input = self.input?;
        let Some(signal) = now else {
            self.help(input);
            return self.heard();
        };
        match self.stage {
            Stage::Searching(since) if self.is_early(input.path(), signal, since) => {}
            Stage::Searching(_) => {
                self.prepare(input.path(), signal);
                self.stage = Stage::Waiting;
            }
            Stage::Waiting => {}
            Stage::Shown => self.look_after(input, signal),
        }
        let is_new_line = self.link.is_changing();
        if self.stage == Stage::Waiting && self.link.settled(&self.chips, input.path()) {
            self.uncover();
            self.stage = Stage::Shown;
            self.calm = Instant::now() + BUSY;
            // Nothing moves and nobody hears anything before a movie begins, so a question that
            // waits for the converter's work does no harm. The movie begins after its answer.
            if is_new_line && self.movie().is_some() {
                let open = Instant::now();
                self.link.look(&self.chips, signal, false);
                note!("the converter needs {:?} for the movie", open.elapsed());
            }
        }
        self.heard()
    }

    /// Whether it is too early for this signal to count, which is the same since then. A Dolby
    /// Vision picture looks like any other one in RGB first, and with few pictures per second that
    /// lasts longer than `STEADY`. Without the wait, its packed colors would be on the screen.
    fn is_early(&self, path: Path, signal: Signal, since: Instant) -> bool {
        // A page or movie from inside the TV does not have to become steady.
        if path == Path::Inside {
            return false;
        }
        let time = since.elapsed();
        let may_be_packed =
            || matches!(path, Path::Chip(_)) && !signal.is_hdr() && self.form() == Some(RGB);
        time < STEADY || self.dolby_vision && time < recognition(signal.rate) && may_be_packed()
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
            && self.cable.hidden().is_none()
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
        let steps = self
            .noise_store
            .for_display(self.look(signal))
            .steps(signal, &self.white);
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
            if self.colors != self.colors_for(path, &self.look(signal), signal) {
                self.set_modes(path, signal);
            }
            // Or with other values for black and white.
            self.follow_levels(signal);
        }
        if path == Path::Converter && !self.is_busy() {
            self.describe_colors(input);
        }
        if path == Path::Inside && !self.is_busy() {
            self.describe_movie();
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
    /// wait for it. The settings of the picture change this too. While the converter is busy, or
    /// the picture is still on its way, its last answer for such a picture counts.
    pub fn delay(&mut self) -> Result<Duration> {
        let is_busy = !self.has_settled();
        let rate = match self.signal.map_or(0, |signal| signal.rate) {
            rate if self.is_inside() => movie::rate_on_the_line(rate),
            rate => rate,
        };
        let is_quick = self.is_quick();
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
        let passes_chip = match self.input.map(Input::path) {
            Some(Path::Chip(_)) => true,
            Some(Path::Inside) => self.movie().is_some(),
            _ => false,
        };
        let chip = if passes_chip {
            let answer = self.chips.chip.call(chip::DELAY, &[0])?;
            u64::from(*answer.values().first().ok_or(ErrorKind::UnexpectedEof)?)
        } else {
            0
        };
        if rate == 48 && self.movie().is_some() {
            let visible = self.shows_movie();
            note!(
                "film delay: processor {chip} ms, converter {converter} ms, busy {is_busy}, visible {visible}"
            );
        }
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
                let is_shut = self.stage != Stage::Shown;
                self.movie
                    .look(&self.chips, &self.answer, is_shut, Instant::now())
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

/// The time of so many pictures, see `RATES`.
fn time_of(pictures: u32, rate: u16) -> Duration {
    let (slowest, usual) = RATES;
    Duration::from_secs(1) * pictures / u32::from(rate.clamp(slowest, usual))
}

/// How long the picture stays covered after a change of the form of its colors.
fn wrong_colors(rate: u16) -> Duration {
    time_of(WRONG_COLORS, rate)
}

/// How long the processor may need to recognize Dolby Vision.
fn recognition(rate: u16) -> Duration {
    time_of(RECOGNITION, rate)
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
    fn estimate_the_doubled_film_rates_until_the_converter_answers() {
        for (film, ms) in [(24, 106), (25, 112), (30, 85)] {
            let rate = movie::rate_on_the_line(film);
            assert_eq!(usual_delay(rate, false), ms);
            assert_eq!(usual_delay(rate, true), 10);
        }
        for rate in [0, 31, 47, 49, 51, 59] {
            assert_eq!(usual_delay(rate, false), 85);
        }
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

    #[test]
    fn only_a_slow_signal_waits_longer_because_it_can_be_dolby_vision() {
        for rate in [24, 25, 30, 50, 60, 120] {
            // Five pictures, and as much as `follow` may come too late.
            let needed = Duration::from_millis(5000 / u64::from(rate));
            assert!(recognition(rate).max(STEADY) >= needed + Duration::from_millis(33));
            assert_eq!(recognition(rate) > STEADY, rate <= 30, "{rate}");
        }
        assert!(recognition(0) < Duration::from_millis(400));
    }
}
