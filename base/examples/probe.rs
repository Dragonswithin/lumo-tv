// SPDX-License-Identifier: GPL-2.0-or-later
//! A lab tool for the bare system in the emulator. It is never part of a TV.
//!
//! It sends single requests through the same modules that `lumo-base` uses, so that one
//! run of the emulator can answer many questions. Each argument is one step:
//!
//! - `call:NAME:V,V`: call a function of the picture processor (`av:` of the other one).
//!   `@N` as a value is the address of N words of shared memory, which are printed, and
//!   `@=A.B.C` the address of these words.
//! - `sound`: set the sound up. After that, `hear:SOCKET` chooses a socket, `follow:MS`
//!   looks after it for a while (`follow:MS:0` as if it had no picture), `volume:0-100`
//!   and `mute:0-1` change the speakers and `silence` leaves the socket. The picture has
//!   to be changed with other steps, and `picture:MS` says how long it takes.
//! - `tone:NAME:VALUE`: change one sound setting: `speakers` (0 Auto, 1 On, 2 Off),
//!   `surround`, `leveling`, `balance`, `lip_sync`, `digital` (0 Auto, 1 PCM, 2 Dolby D,
//!   3 Bitstream), `analog` (0 Fixed, 1 Variable), `mode` (0-4) or `bands` (`8,2,-4,2,8`).
//! - `bar:MS`: talk with a sound bar on HDMI-1 for this time and carry out what comes of it.
//!   With a third part, first use other settings (`all`, `only`, `speakers`, `nobody`), press
//!   a key (`louder`, `quieter`, `hold` for as long as the step takes), ask for `volume:0-100`
//!   or `mute:0-1`, say that a socket is shown (`show:SOCKET`), or go off with it (`leave`).
//! - `tune:NUMBER:VALUE`: set an effect of the sound, or read it if there is no value.
//! - `regs:FIRST:COUNT`: read registers of the audio processor. Zeros are left out.
//! - `arriving`: what this processor says about the sound that arrives, eight times in 40 ms.
//! - `rate:MS`: how many frames per second this processor passes on. The rest of the chain takes
//!   48000, so a device that sends another rate shows whether the processor converts it.
//! - `tell:CMD:HEX`, `ask:CMD:HEX`: a message to the converter.
//! - `set:CHIP:REGISTER:HEX`, `get:CHIP:REGISTER:COUNT`: another chip on the same line.
//! - `mcu:CMD:HEX`: a command for the power controller. Its answers follow.
//! - `cards:SOCKETS`: Lumo's own ID cards into the controller's four places, `cards:1122`
//!   for all sockets. A `0` stands for an empty card. `card5` puts one into the converter
//!   and `card:SOCKET` prints one. `:full` at the end stands for the one with full color, and
//!   `card:SOCKET:surround` for the one with all of the promised sound, too.
//! - `form` (takes the layer), `draw:PICTURE`, `show`, `hide`: the screen layer. `serve`
//!   starts the thread that passes the layer's changes on to the converter.
//! - `supply:ORDER`: an order about the amplifier for the power controller, and what its
//!   cell holds in the time after it.
//! - `die:MS`: end like a crash after this time, in the middle of the steps that follow.
//! - `wait:MS`: a pause.
use lumo_base::WIDTH;
use lumo_base::area::Area;
use lumo_base::bus::Bus;
use lumo_base::canvas::Canvas;
use lumo_base::cec::SOUND_BAR;
use lumo_base::chip::{Call, Chip, Processor};
use lumo_base::controller::{Controller, Message, Talk};
use lumo_base::converter::Converter;
use lumo_base::edid::card;
use lumo_base::format::{Digital, Format, Formats};
use lumo_base::input::Input;
use lumo_base::layer::{Changes, Layer};
use lumo_base::registers;
use lumo_base::sound::Sound;
use lumo_base::sound_bar::{Direction, Order, SoundBar, Wish};
use lumo_base::tone::{self, Analog, Speakers, Tone};
use std::io::{Error, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    let pair = |p: &[u8]| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap();
    digits.chunks(2).map(pair).collect()
}

fn number(text: &str) -> u32 {
    u32::from_str_radix(text, 16).expect("a hexadecimal number")
}

/// Pictures by number: 0 clear, 1 bars, 2 one color, 3 a chessboard with clear fields.
fn picture(kind: u32) -> Canvas {
    let bars = [
        0xffffffff, 0xffffff00, 0xff00ffff, 0xff00ff00, 0xffff00ff, 0xffff0000, 0xff0000ff,
        0xff202020,
    ];
    let mut canvas = Canvas::new();
    canvas.paint(Area::SCREEN, |x, y| match (kind, x as usize, y as usize) {
        (0, ..) => 0,
        (1, x, _) => bars[x * 8 / WIDTH],
        (2, ..) => 0xff184860,
        (_, x, y) if (x / 120 + y / 120) % 2 == 0 => 0,
        (_, x, _) => 0xff000000 + (x as u32 * 255 / WIDTH as u32) * 0x010101,
    });
    canvas
}

struct Lab {
    chip: Option<Arc<Chip>>,
    bus: Option<Arc<Bus>>,
    converter: Option<Arc<Converter>>,
    controller: Option<Controller>,
    layer: Option<Layer>,
    sound: Option<Sound>,
    sound_bar: SoundBar,
    tone: Tone,
}

impl Lab {
    fn chip(&mut self) -> Result<Arc<Chip>> {
        if self.chip.is_none() {
            self.chip = Some(Arc::new(Chip::open()?));
        }
        Ok(self.chip.clone().unwrap())
    }
    fn bus(&mut self) -> Result<Arc<Bus>> {
        if self.bus.is_none() {
            self.bus = Some(Arc::new(Bus::open()?));
        }
        Ok(self.bus.clone().unwrap())
    }
    fn converter(&mut self) -> Result<Arc<Converter>> {
        if self.converter.is_none() {
            let converter = Converter::new(self.bus()?);
            // It takes no orders before it has reacted to a greeting.
            converter.wait_for_start(Duration::from_secs(10))?;
            self.converter = Some(Arc::new(converter));
        }
        Ok(self.converter.clone().unwrap())
    }
    /// Pass the layer's changes on for as long as the lab tool runs.
    fn serve(&mut self) -> Result<()> {
        let (changes, converter) = (Changes::open()?, self.converter()?);
        std::thread::spawn(move || {
            loop {
                let done = changes.wait().and_then(|change| {
                    if change.form {
                        converter.tell(0x0527, &[1, 2, 0x9f, 0x9f, 60, 0])?;
                    }
                    if let Some(visible) = change.visible {
                        converter.tell(0x0413, &[visible.into()])?;
                    }
                    changes.confirm(change)?;
                    Ok(change)
                });
                println!("  layer: {done:?}");
            }
        });
        Ok(())
    }
    /// Call a function. `@N` among the values stands for the address of N words of shared
    /// memory, which follow the answer. `@=A.B` is the same with words to begin with.
    fn call(&mut self, function: Call, values: &str) -> Result<String> {
        let chip = self.chip()?;
        let mut pieces = Vec::new();
        let mut numbers = Vec::new();
        for value in values.split(',').filter(|value| !value.is_empty()) {
            numbers.push(match value.strip_prefix('@') {
                Some(words) => {
                    let given: Vec<_> = match words.strip_prefix('=') {
                        Some(words) => words.split('.').map(number).collect(),
                        None => vec![0; number(words) as usize],
                    };
                    let words = given.len();
                    pieces.push((chip.shared(words)?, words));
                    for (i, value) in given.into_iter().enumerate() {
                        pieces[pieces.len() - 1].0.set(i, value);
                    }
                    pieces[pieces.len() - 1].0.address()
                }
                None => number(value),
            });
        }
        let mut text = format!("{:x?}", chip.call(function, &numbers)?.values());
        for (piece, words) in pieces {
            text += &format!(" at {:x}:", piece.address());
            (0..words).for_each(|i| text += &format!(" {:08x}", piece.get(i)));
        }
        Ok(text)
    }
    fn controller(&mut self) -> Result<&Controller> {
        if self.controller.is_none() {
            self.controller = Some(Controller::open()?);
        }
        Ok(self.controller.as_ref().unwrap())
    }
    /// What the controller says within some milliseconds.
    fn said(&mut self, wait: u64) -> Result<String> {
        std::thread::sleep(Duration::from_millis(wait));
        let mut text = String::new();
        while let Some(message) = self.controller()?.receive()? {
            text += &format!("{message:02x?} ");
        }
        Ok(text)
    }
    fn sound(&mut self) -> Result<&mut Sound> {
        if self.sound.is_none() {
            self.sound = Some(Sound::start(self.chip()?, self.bus()?)?);
        }
        Ok(self.sound.as_mut().unwrap())
    }
    fn change_tone(&mut self, name: &str, value: &str) -> Result<()> {
        let numbers = value.split(',').map(str::parse);
        let numbers: Vec<i8> = numbers
            .collect::<std::result::Result<_, _>>()
            .map_err(Error::other)?;
        let first = numbers[0];
        let place = first as usize;
        let tone = &mut self.tone;
        match name {
            "speakers" => tone.speakers = [Speakers::Auto, Speakers::On, Speakers::Off][place],
            "surround" => tone.surround = first != 0,
            "leveling" => tone.leveling = first != 0,
            "balance" => tone.balance = first,
            "lip_sync" => tone.lip_sync = first as u8,
            "digital" => {
                let all = [
                    Digital::Auto,
                    Digital::Pcm,
                    Digital::DolbyDigital,
                    Digital::Bitstream,
                ];
                tone.digital = all[place];
            }
            "analog" => tone.analog = [Analog::Fixed, Analog::Variable][place],
            "mode" => tone.bands = tone::MODES[place],
            "bands" => tone.bands.copy_from_slice(&numbers),
            _ => return Err(Error::other("no such setting")),
        }
        let tone = self.tone.clone();
        self.sound()?.set_tone(tone);
        Ok(())
    }
    /// Set an effect if there is a value for it, and read it.
    fn tune(&mut self, effect: u32, value: &str) -> Result<String> {
        let chip = self.chip()?;
        let piece = chip.shared(16)?;
        let mut text = String::new();
        let steps = [("Thal_Audio_Set", value), ("Thal_Audio_Get", "aaaaaaaa")];
        for (name, value) in steps.into_iter().filter(|(_, value)| !value.is_empty()) {
            // A request for an effect: its kind, its number and the address of the value.
            for (i, word) in [
                (2, 2),
                (3, effect),
                (4, piece.address() + 32),
                (8, number(value)),
            ] {
                piece.set(i, word);
            }
            let done = chip.call(Call::sound(name), &[piece.address()])?;
            text += &format!("{:x?} ", done.values());
        }
        Ok(text + &format!("{:08x}", piece.get(8)))
    }
    /// Do what the sound bar needs for a while, like the main loop of the TV.
    fn talk(&mut self, time: Duration, wish: &str, value: &str) -> Result<()> {
        let start = Instant::now();
        let bar = &mut self.sound_bar;
        let wanted = |wish| match wish {
            "louder" | "hold" => Some(Wish::Step(Direction::Louder)),
            "quieter" => Some(Wish::Step(Direction::Quieter)),
            "volume" => value.parse().ok().map(Wish::Volume),
            "mute" => Some(Wish::Mute(value != "0")),
            _ => None,
        };
        let mut orders = match wish {
            "all" => bar.set(Talk::Everybody, true, start),
            "only" => bar.set(Talk::SoundBar, true, start),
            "speakers" => bar.set(Talk::Everybody, false, start),
            "nobody" => bar.set(Talk::Nobody, true, start),
            "show" => bar.show(value.parse().ok().and_then(Input::hdmi), start),
            "leave" => bar.leave(),
            _ => wanted(wish).map_or(Vec::new(), |wish| bar.wish(wish, start)),
        };
        let (mut look, mut again, mut sockets) = (start, start, start);
        let connected = self.chip()?.shared(2)?;
        while !orders.is_empty() || start.elapsed() < time {
            let at = start.elapsed().as_millis();
            for order in std::mem::take(&mut orders) {
                println!("  {at} {order:?}");
                match order {
                    Order::Talk(who) => self.controller()?.talk(who)?,
                    Order::Say(say) => self.controller()?.say(&say.bytes(SOUND_BAR))?,
                    Order::Channel(on) => {
                        let value = if on { "1" } else { "0" };
                        self.call(Call::picture("TurnOnARCAudioPath"), value)?;
                        orders.extend(self.sound_bar.channel(on, Instant::now()));
                    }
                    Order::Plays(plays, known) => self.sound()?.sound_bar(plays, known),
                    Order::Level(_) => {}
                }
            }
            let now = Instant::now();
            if now >= look {
                self.sound()?.follow(true);
                look = now + Duration::from_millis(150);
            }
            if now >= sockets {
                let call = Call::picture("HDMI_GetPortStatus");
                self.chip()?.call(call, &[connected.address()])?;
                // HDMI-1 is the third of the four.
                orders = self.sound_bar.plugged(connected.get(0) >> 2 & 1 == 1, now);
                sockets = now + Duration::from_millis(900);
                continue;
            }
            if wish == "hold" && now >= again {
                orders = self.sound_bar.wish(Wish::Hold(Direction::Louder), now);
                again = now + Duration::from_millis(200);
                continue;
            }
            orders = match self.controller()?.receive()? {
                Some(Message::Wire(message)) => {
                    println!("  {at} heard {message:02x?}");
                    self.sound_bar.hear(&message, now)
                }
                Some(Message::Devices(found)) => {
                    println!("  {at} found {found:04x}");
                    self.sound_bar.devices(found, now)
                }
                Some(_) => Vec::new(),
                None => {
                    std::thread::sleep(Duration::from_millis(5));
                    self.sound_bar.pass(now)
                }
            };
        }
        Ok(())
    }
    fn layer(&mut self) -> Result<&mut Layer> {
        if self.layer.is_none() {
            self.layer = Some(Layer::open()?);
        }
        Ok(self.layer.as_mut().unwrap())
    }

    fn step(&mut self, step: &str) -> Result<String> {
        let mut parts = step.split(':');
        let mut next = || parts.next().unwrap_or("");
        let (what, a, b, c) = (next(), next(), next(), next());
        Ok(match what {
            "call" => self.call(Call::picture(a), b)?,
            "av" => self.call(Call::sound(a), b)?,
            "sound" => self.sound().map(|_| "ready".into())?,
            "hear" => {
                let input = Input::hdmi(number(a) as u8).ok_or(Error::other("no such socket"))?;
                self.sound()?.choose(input);
                input.to_string()
            }
            "follow" => {
                let time = Duration::from_millis(a.parse().map_err(Error::other)?);
                let start = Instant::now();
                while start.elapsed() < time {
                    self.sound()?.follow(b != "0");
                    std::thread::sleep(Duration::from_millis(150));
                }
                "followed".into()
            }
            "volume" => {
                self.sound()?.volume(a.parse().map_err(Error::other)?);
                "set".into()
            }
            "bar" => {
                let time = Duration::from_millis(a.parse().map_err(Error::other)?);
                self.talk(time, b, c)?;
                format!("plays: {}", self.sound_bar.plays())
            }
            "mute" => {
                self.sound()?.mute(a != "0");
                "set".into()
            }
            "silence" => {
                self.sound()?.silence();
                "silent".into()
            }
            "picture" => {
                let time = Duration::from_millis(a.parse().map_err(Error::other)?);
                self.sound()?.picture_takes(time);
                "set".into()
            }
            "tone" => self.change_tone(a, b).map(|()| "set".into())?,
            "tune" => self.tune(number(a), b)?,
            "regs" => {
                let read = Call::sound("SlaveRoutine_Thal_Sound_ReadReg");
                let mut text = String::new();
                for register in number(a)..number(a) + number(b) {
                    match self.chip()?.call(read, &[0, register])?.values() {
                        [0, 0, ..] => {}
                        [0, value, ..] => text += &format!("{register:04x}={value:04x} "),
                        other => text += &format!("{register:04x}:{other:x?} "),
                    }
                }
                text
            }
            "arriving" => {
                let register = registers::arriving()?;
                let look = |_| {
                    std::thread::sleep(Duration::from_millis(5));
                    format!("{:08x} ", register.read())
                };
                (0..8).map(look).collect()
            }
            "rate" => {
                let limit = Duration::from_millis(a.parse().map_err(Error::other)?);
                let place = registers::next_sound()?;
                let look = || (place.read(), Instant::now());
                let (mut before, mut units, mut time) = (look(), 0, Duration::ZERO);
                let end = before.1 + limit;
                while before.1 < end {
                    std::thread::sleep(Duration::from_millis(5));
                    let now = look();
                    // At the end of its memory the place goes back to the beginning.
                    if let Some(more) = now.0.checked_sub(before.0) {
                        units += more;
                        time += now.1 - before.1;
                    }
                    before = now;
                }
                // A frame has 16 bits for each of the two sides, so a unit has four of them.
                let rate = f64::from(4 * units) / time.as_secs_f64();
                format!("{rate:.0} frames per second")
            }
            "ready" => {
                let chip = self.chip()?;
                format!(
                    "sound {} picture {}",
                    chip.ready(Processor::Sound)?,
                    chip.ready(Processor::Picture)?
                )
            }
            "tell" => self
                .converter()?
                .tell(number(a) as u16, &hex(b))
                .map(|_| "sent".into())?,
            "ask" => format!("{:02x?}", self.converter()?.ask(number(a) as u16, &hex(b))?),
            "set" => self
                .bus()?
                .write(number(a) as u8, number(b) as u8, &hex(c))
                .map(|_| "set".into())?,
            "get" => {
                let mut data = vec![0; number(c) as usize];
                self.bus()?
                    .read(number(a) as u8, number(b) as u8, &mut data)?;
                format!("{data:02x?}")
            }
            "mcu" => {
                self.controller()?.command(number(a) as u8, &hex(b))?;
                self.said(150)?
            }
            "cards" => {
                let mut said = 0;
                for (place, socket) in a.bytes().enumerate() {
                    let bytes = match socket {
                        b'0' => [0; 256],
                        socket => card(socket - b'0', false, Formats::NONE, false),
                    };
                    for (piece, bytes) in bytes.chunks(16).enumerate() {
                        let mut data = vec![(place * 16 + piece) as u8];
                        data.extend(bytes);
                        data.resize(28, 0);
                        self.controller()?.command(0x68, &data)?;
                        said += self.said(8)?.matches("Answer").count();
                    }
                }
                format!("{said} answers")
            }
            "card" => {
                let surround = b == "surround";
                let formats = Format::COMPRESSED.into_iter().filter(|_| surround);
                let full = b == "full" || surround;
                card(number(a) as u8, full, formats.collect(), surround)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()
            }
            "card5" => {
                let mut data = 256u32.to_le_bytes().to_vec();
                data.extend(card(5, a == "full", Formats::NONE, false));
                self.converter()?.tell(0x0514, &data)?;
                self.converter()?.tell(0x051d, &[])?;
                format!("{}", self.converter()?.ask(0x0515, &[])? == data)
            }
            "form" => self.layer().map(|_| "described".into())?,
            "draw" => {
                let mut picture = picture(number(a));
                let start = Instant::now();
                self.layer()?.update(&mut picture)?;
                format!("drawn in {} ms", start.elapsed().as_millis())
            }
            "serve" => self.serve().map(|_| "serving".into())?,
            "show" => self.layer()?.show(true).map(|_| "shown".into())?,
            "hide" => self.layer()?.show(false).map(|_| "hidden".into())?,
            "supply" => {
                let orders = registers::amplifier_orders()?;
                let start = Instant::now();
                let mut text = format!("{:02x}", orders.read());
                if !a.is_empty() {
                    orders.write(number(a) as u8);
                }
                let mut last = None;
                while start.elapsed() < Duration::from_millis(1500) {
                    let now = orders.read();
                    if last != Some(now) {
                        text += &format!(" {}:{now:02x}", start.elapsed().as_millis());
                        last = Some(now);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                text
            }
            "die" => {
                let time = Duration::from_millis(a.parse().map_err(Error::other)?);
                std::thread::spawn(move || {
                    std::thread::sleep(time);
                    std::process::abort();
                });
                "soon".into()
            }
            "wait" => {
                std::thread::sleep(Duration::from_millis(a.parse().map_err(Error::other)?));
                "waited".into()
            }
            _ => return Err(Error::other("unknown step")),
        })
    }
}

fn main() {
    let mut lab = Lab {
        chip: None,
        bus: None,
        converter: None,
        controller: None,
        layer: None,
        sound: None,
        sound_bar: SoundBar::default(),
        tone: Tone::STANDARD,
    };
    for step in std::env::args().skip(1) {
        let start = Instant::now();
        let done = lab.step(&step).unwrap_or_else(|e| format!("FAILED {e}"));
        println!("{step} -> {done} ({} ms)", start.elapsed().as_millis());
    }
}
