// SPDX-License-Identifier: GPL-2.0-or-later
//! Uses the TV at random: any key, picture, device, setting and message, at any time and in
//! any order. One panic of the base would take the picture away until it has started again,
//! and a state that no key leads out of would be worse.
//!
//! `Household` does what the main loop does, without the chips, the screen layer and the other
//! programs. These promises have to hold after each step:
//!
//! - The chips have what the TV says: the input, the volume, the picture mode, the sound and
//!   the cards of the sockets. Each change has brought the `Order` for it.
//! - The next moment that something is due lies ahead, or the main loop would turn without a
//!   rest. Nothing changes before that moment, or it would come too late.
//! - The settings stay the same when they are written and read again.
//!
//! Now and then it also looks whether everything on the screen can be drawn, whether other
//! programs can read what the TV says about itself, whether Exit frees the picture, and whether
//! Power switches the TV off and on.
//!
//! `lumo_line::dice` has the chance for this.
use crate::canvas::Canvas;
use crate::cec::{Place, Say};
use crate::edid::Promise;
use crate::format::{Format, Heard};
use crate::guest::{Ask, Reply};
use crate::input::Input;
use crate::keys::Key;
use crate::language::{Language, check, speak};
use crate::look::Looks;
use crate::menu::Menu;
use crate::screen::scene;
use crate::settings::cast::{GOOGLE_TERMS, WAKE_FOR_CASTS};
use crate::settings::general::{NETWORK, PHONE_CONTROL, POWER_MODE};
use crate::settings::{Kind, Settings, all};
use crate::signal::{Hdr, Signal};
use crate::tone::Tone;
use crate::tv::{Order, Tv};
use crate::view::View;
use lumo_line::dice::{Dice, rounds};
use lumo_line::page::{self, Page, Question, Row, Value as Field};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How many steps a failure shows.
const KEPT: usize = 40;

/// What people type and what devices are called.
const TEXTS: [&str; 14] = [
    "",
    " ",
    "Player",
    "Game Console",
    "a = b",
    "# no comment",
    "two\nlines = 1",
    "\0\u{7}\t",
    "\"{}\\",
    "Größe",
    "Телевизор",
    "\u{1f4fa}\u{200d}\u{1f4fa}",
    "HDMI-5",
    "The name of a device that somebody has described in many more words than there is room for",
];

/// Everything that `do` can start.
const ACTIONS: [&str; 8] = [
    "timers/blank_screen",
    "picture/picture_mode_edit/save_picture_mode",
    "picture/picture_mode_edit/reset_picture_mode",
    "picture/picture_mode_edit/delete_picture_mode",
    "picture/color_calibration/reset_color_tuner",
    "system/reset_and_admin/service_reset",
    "system/reset_and_admin/factory_reset",
    "nothing/of/this",
];

/// What the chips have been told.
#[derive(Debug, PartialEq)]
struct Chips {
    input: Input,
    volume: (u8, bool),
    looks: Looks,
    tone: Tone,
    cards: Promise,
}

impl Chips {
    fn wanted(tv: &Tv) -> Self {
        Self {
            input: tv.input(),
            volume: (tv.volume(), tv.muted()),
            looks: tv.looks(),
            tone: tv.tone(),
            cards: tv.promise(),
        }
    }
}

/// What a program says that does not do what somebody has chosen.
const REFUSAL: &str = "Not now.";

struct Household {
    dice: Dice,
    tv: Tv,
    chips: Chips,
    now: Instant,
    /// The time of day at `now`, once somebody has said it.
    clock: Option<Duration>,
    /// Questions to other programs that have no answer yet.
    asks: Vec<Ask>,
    canvas: Canvas,
    view: View,
    /// How often the TV was switched on.
    starts: u32,
    /// Whether the TV has called a player because somebody wants to see it.
    has_called: bool,
    done: VecDeque<String>,
}

impl Drop for Household {
    /// Whoever looks for a fault has to know what came before it.
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("{}", Vec::from(std::mem::take(&mut self.done)).join("\n"));
        }
    }
}

impl Household {
    fn new() -> Self {
        let now = Instant::now();
        let tv = Tv::new(Settings::default(), now);
        let mut household = Self {
            dice: Dice::new(),
            chips: Chips::wanted(&tv),
            tv,
            now,
            clock: None,
            asks: Vec::new(),
            canvas: Canvas::new(),
            view: View::new(),
            starts: 0,
            has_called: false,
            done: VecDeque::new(),
        };
        household.start("");
        household
    }

    fn note(&mut self, what: String) {
        self.done.push_back(what);
        if self.done.len() > KEPT {
            self.done.pop_front();
        }
    }

    /// Switch the TV on again. The file has the settings.
    fn start(&mut self, settings: &str) {
        self.note("the TV starts".into());
        let mut settings = Settings::read(settings);
        if self.dice.once_in(2) {
            // Quick Start. Lumo Remote sets it on every TV that it is paired with, and Power
            // then only makes the TV look switched off. Chance alone would seldom try that.
            settings.set(&POWER_MODE, Input::ALL[0], 1);
        }
        self.tv = Tv::new(settings, self.now);
        let mut parts = vec![&NETWORK, &PHONE_CONTROL];
        if self.dice.once_in(2) {
            parts.push(&GOOGLE_TERMS);
        }
        let accepted = i16::from(self.dice.once_in(2));
        self.tv.found(parts);
        // Without Google's program there is nothing to accept.
        self.tv.change(&GOOGLE_TERMS, accepted, self.now);
        if self.dice.once_in(2) {
            self.tv.found_original();
        }
        self.chips = Chips::wanted(&self.tv);
        self.asks.clear();
        self.starts += 1;
        // The chips begin with the sockets, whether they have a device or not.
        self.turn(|tv, now| {
            tv.plugged([false; 5], now);
            None
        });
    }

    fn go_on(&mut self, time: Duration) {
        self.now += time;
        self.clock = self.clock.map(|clock| clock + time);
    }

    /// Everything that the main loop does with an event, until it can rest.
    fn act(&mut self, event: impl FnOnce(&mut Tv, Instant) -> Option<Order>) {
        self.turn(event);
        // Two things can be due at the same time, and `pass` returns one order at a time.
        for _ in 0..2 {
            if self.tv.next().is_some_and(|next| next <= self.now) {
                self.turn(|_, _| None);
            }
        }
        let next = self.tv.next();
        let rests = next.is_none_or(|next| next > self.now);
        assert!(rests, "the main loop never rests");
    }

    fn turn(&mut self, event: impl FnOnce(&mut Tv, Instant) -> Option<Order>) {
        self.tv.tell_time(self.clock, self.now);
        let orders = [event(&mut self.tv, self.now), self.tv.pass(self.now)];
        self.tv.work_for_sound_bar();
        let words = self.tv.words_for_players();
        self.has_called |= words.iter().any(|(_, say)| matches!(say, Say::Call(_)));
        self.asks.extend(self.tv.asks());
        let text = self.tv.settings().text();
        assert_eq!(Settings::read(&text).text(), text);
        for order in orders.into_iter().flatten() {
            let now = Chips::wanted(&self.tv);
            match order {
                Order::Off | Order::Restart | Order::Original { .. } => {
                    return self.start(&text);
                }
                Order::Reset => return self.start(""),
                Order::Show(input) => (self.chips.input, self.chips.looks) = (input, now.looks),
                Order::Volume => self.chips.volume = now.volume,
                Order::Look => self.chips.looks = now.looks,
                Order::Tone => (self.chips.tone, self.chips.cards) = (now.tone, now.cards),
                Order::Cards => self.chips.cards = now.cards,
                Order::Wake(input) => self.chips = Chips { input, ..now },
                Order::Clock(time) => {
                    self.clock = Some(time);
                    self.tv.tell_time(self.clock, self.now);
                }
                Order::Screen(_) | Order::Sleep => {}
            }
        }
        if !self.tv.is_asleep() {
            assert_eq!(self.chips, Chips::wanted(&self.tv));
        }
    }

    fn press(&mut self, key: Key) {
        self.note(format!("{key:?}"));
        self.act(|tv, now| tv.press(key, now));
    }

    fn release(&mut self) {
        self.act(|tv, _| {
            tv.release();
            None
        });
    }

    fn key(&mut self) {
        let mut keys: Vec<_> = (0..=255).filter_map(Key::from_code).collect();
        // These two only come from programs.
        keys.extend([Key::On, Key::Off]);
        let key = *self.dice.pick(&keys);
        self.press(key);
        if self.dice.once_in(5) {
            for _ in 0..self.dice.below(30) {
                self.go_on(Duration::from_millis(110));
                self.act(|tv, now| {
                    tv.hold(now);
                    None
                });
            }
        }
        if !self.dice.once_in(20) {
            self.release();
        }
    }

    /// Somebody looks through the menu, down and into its pages for the most part.
    fn browse(&mut self) {
        if self.tv.menu().is_none() {
            self.press(Key::Menu);
        }
        let ways = [
            Key::Down,
            Key::Down,
            Key::Down,
            Key::Up,
            Key::Ok,
            Key::Ok,
            Key::Ok,
            Key::Right,
            Key::Left,
            Key::Back,
        ];
        for _ in 0..self.dice.below(40) {
            let key = *self.dice.pick(&ways);
            self.press(key);
            self.release();
            while !self.asks.is_empty() && !self.dice.once_in(4) {
                self.guest();
            }
        }
    }

    /// Let the time pass, with a turn of the main loop whenever something is due.
    fn wait(&mut self) {
        let most = *self
            .dice
            .pick(&[1_000, 1_000, 1_000, 20_000, 20_000, 3_600_000, 90_000_000]);
        let time = Duration::from_millis(self.dice.below(most) as u64);
        self.note(format!("{time:?} later"));
        let (end, starts) = (self.now + time, self.starts);
        let mut turns = 0;
        while let Some(next) = self.tv.next().filter(|next| *next <= end) {
            self.expect_nothing_before(next);
            self.go_on(next - self.now);
            self.act(|_, _| None);
            turns += 1;
            if self.starts > starts {
                return;
            }
        }
        self.expect_nothing_before(end);
        self.go_on(end - self.now);
        self.act(|_, _| None);
        let most = 200 + time.as_secs();
        assert!(turns <= most, "{turns} turns in {time:?}");
    }

    /// Between two events the main loop looks at the state only when `Tv::next` is due. So
    /// before that, `Tv::pass` must have nothing to do for the screen or for anybody else.
    ///
    /// One thing may wait for the next sign of life: a TV that has just gone to sleep says
    /// later that the sound bar does not play any more, see `SoundBar::leave`.
    fn expect_nothing_before(&self, next: Instant) {
        let mut early = self.tv.clone();
        let order = early.pass(self.now + (next - self.now) * 99 / 100);
        assert_eq!(order, None, "too late");
        let on_screen = |tv: &Tv| (scene(tv, false), tv.keyboard().cloned());
        assert_eq!(on_screen(&early), on_screen(&self.tv), "too late");
        assert!(early.is_asleep() || early.work_for_sound_bar().is_empty());
        assert_eq!(early.words_for_players(), []);
        assert!(early.asks().is_empty());
    }

    fn picture(&mut self) {
        let sizes = [
            (640, 480),
            (720, 480),
            (1440, 576),
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3840, 1600),
            (3840, 2160),
            (4096, 2160),
        ];
        let (width, height) = *self.dice.pick(&sizes);
        let hdr = [
            None,
            None,
            None,
            Some(Hdr::Hdr10),
            Some(Hdr::Hlg),
            Some(Hdr::DolbyVision),
        ];
        let signal = Signal {
            width,
            height,
            interlaced: self.dice.once_in(5),
            rate: *self.dice.pick(&[24, 25, 30, 50, 60, 100, 120, 144]),
            hdr: *self.dice.pick(&hdr),
        };
        let signal = (!self.dice.once_in(4)).then_some(signal);
        self.note(format!("{signal:?}"));
        self.act(|tv, now| {
            tv.picture(signal, now);
            None
        });
    }

    fn devices(&mut self) {
        let sockets = [(); Input::ALL.len()].map(|()| self.dice.once_in(2));
        let found = self.dice.below(1 << 16) as u16;
        let open = self.dice.once_in(2);
        let what = self.dice.below(6);
        let input = *self.dice.pick(&Input::ALL);
        self.note(format!(
            "devices {what}: {sockets:?} {found:04x} {open} {input}"
        ));
        self.act(|tv, now| {
            match what {
                0 => tv.plugged(sockets, now),
                1 => tv.found_devices(found, now),
                2 => tv.return_channel(open, now),
                3 => return tv.give_up_full_color(input, now),
                4 => tv.doubt_full_color(input, now),
                _ => tv.coming(open, now),
            }
            None
        });
    }

    fn sound(&mut self) {
        let formats = [
            Format::Stereo,
            Format::DolbyDigital,
            Format::DolbyDigitalPlus,
            Format::Dts,
        ];
        let sound = (!self.dice.once_in(3)).then(|| Heard {
            format: *self.dice.pick(&formats),
            leaves: *self.dice.pick(&formats),
        });
        self.note(format!("{sound:?}"));
        self.act(|tv, _| {
            tv.hears(sound);
            None
        });
    }

    /// A sound bar takes over, as far as the settings let it.
    fn sound_bar(&mut self) {
        self.note("a sound bar".into());
        self.act(|tv, now| {
            tv.found_devices(1 << 5, now);
            None
        });
        let level = self.dice.below(256) as u8;
        let words: [&[u8]; 4] = [
            &[0x5f, 0x84, 0x10, 0, 5],
            &[0x50, 0xc0],
            &[0x5f, 0x72, 1],
            &[0x50, 0x7a, level],
        ];
        for message in words {
            self.act(|tv, now| tv.hear(message, now));
            self.go_on(Duration::from_millis(100));
        }
        self.act(|tv, now| {
            tv.return_channel(true, now);
            None
        });
    }

    /// A player says where it is, and then somebody wants to see it.
    fn player(&mut self) {
        let input = *self.dice.pick(&Input::ALL);
        self.note(format!("a player at {input}"));
        self.act(|tv, now| tv.hear(&[0x4f, 0x84, input.number() << 4, 0, 4], now));
        self.act(|tv, now| tv.hear(b"\x40\x47Disc Player", now));
        self.press(Key::Socket(input));
        self.release();
        self.wait();
    }

    /// A device at a socket says something, right or wrong, or calls the TV.
    fn wire(&mut self) {
        let place = [self.dice.below(6) << 4, 0].map(|byte| byte as u8);
        if self.dice.once_in(4) {
            self.note(format!("called from {place:?}"));
            let place = Place::from(place);
            return self.act(|tv, now| match tv.is_asleep() {
                true => tv.wake_for(place, now),
                false => tv.press(Key::Power, now),
            });
        }
        // The sound bar, players and a device without a number, to the TV or to everybody.
        let from = *self.dice.pick(&[0x50, 0x40, 0x80, 0xb0, 0xf0]);
        let to = *self.dice.pick(&[0, 0, 15]);
        let codes = [
            0x00, 0x04, 0x0d, 0x36, 0x47, 0x72, 0x7a, 0x7e, 0x82, 0x84, 0x90, 0xa3, 0xc0, 0xc5,
            0xff,
        ];
        let code = *self.dice.pick(&codes);
        let mut message = vec![
            from | to,
            code,
            place[0],
            place[1],
            self.dice.below(256) as u8,
        ];
        if self.dice.once_in(3) {
            self.dice.damage(&mut message);
        }
        self.note(format!("heard {message:02x?}"));
        self.act(|tv, now| tv.hear(&message, now));
    }

    /// A phone, an assistant or another program of Lumo wants something.
    fn order(&mut self) {
        let settings: Vec<_> = all().collect();
        let setting = *self.dice.pick(&settings);
        let input = *self.dice.pick(&Input::ALL);
        let path = setting
            .path
            .replace('*', &format!("hdmi{}", input.number()));
        let values = self.tv.settings().choices(setting, input);
        let value = match setting.kind {
            Kind::Level(..) => {
                let (lowest, highest) = self.tv.settings().limits(setting);
                let many = (highest - lowest) as usize + 3;
                json!(lowest - 1 + self.dice.below(many) as i16)
            }
            _ if values.is_empty() || self.dice.once_in(20) => json!(self.dice.below(5)),
            _ => json!(self.dice.pick(&values)),
        };
        let text = *self.dice.pick(&TEXTS);
        let keys = [
            "ok", "back", "exit", "menu", "down", "power", "on", "off", "hdmi3",
        ];
        let key = *self.dice.pick(&keys);
        let time = self.dice.below(1 << 31) as u64 * 1000;
        let order = match self.dice.below(16) {
            0..=5 => json!({"order": "set", "path": path, "value": value}),
            6 => json!({"order": "set", "path": "system/cast_name", "value": text}),
            7 => {
                let path = format!("devices/hdmi{}/name_input", input.number());
                json!({"order": "set", "path": path, "value": text})
            }
            8 | 9 => json!({"order": "do", "path": self.dice.pick(&ACTIONS), "value": text}),
            10 => json!({"order": "type", "text": text}),
            11 => json!({"order": "say", "text": text}),
            12 => json!({"order": "pin", "pin": self.dice.pick(&["1234", "", "12a4", "0"])}),
            13 => json!({"order": "time", "ms": time}),
            14 => json!({"order": self.dice.pick(&["hold", "press"]), "key": key}),
            _ => json!({"order": "release"}),
        };
        let mut line = order.to_string().into_bytes();
        if self.dice.once_in(12) {
            self.dice.damage(&mut line);
        }
        let line = String::from_utf8_lossy(&line).into_owned();
        self.note(line.clone());
        let mut answers = Vec::new();
        self.act(|tv, now| {
            let (lines, order) = tv.answer(&line, now);
            answers = lines;
            order
        });
        self.is_readable(&answers);
    }

    /// Something begins on the Cast receiver, or ends there. Only a sender may turn the TV on, and
    /// only if the owner has said yes to all of it.
    fn cast(&mut self) {
        let (on, by_sender) = (!self.dice.once_in(3), !self.dice.once_in(3));
        let line = json!({"order": "casting", "on": on, "by_sender": by_sender}).to_string();
        self.note(line.clone());
        let switches = [&GOOGLE_TERMS, &WAKE_FOR_CASTS, &POWER_MODE];
        let is_wanted = switches.iter().all(|switch| self.tv.value(switch) == 1);
        let was_asleep = self.tv.is_asleep();
        self.act(|tv, now| tv.answer(&line, now).1);
        let may_wake = on && by_sender && is_wanted && self.tv.has_cast();
        assert!(
            !was_asleep || self.tv.is_asleep() || may_wake,
            "it turns on"
        );
    }

    /// Another program answers a question about its pages, or it does not.
    fn guest(&mut self) {
        if self.asks.is_empty() {
            return;
        }
        let ask = self.asks.remove(self.dice.below(self.asks.len()));
        let lines = match (self.dice.below(6), &ask.order) {
            (0, _) => None,
            (1, order) => Some(order.answer(Err(REFUSAL))),
            (_, page::Order::Page(id)) => {
                let lines = self.page().lines(id);
                Some(ask.order.answer(Ok(lines)))
            }
            (2, order) => Some(order.answer(Ok(vec![page::go("other")]))),
            (_, order) => Some(order.answer(Ok(Vec::new()))),
        };
        self.note(format!("{:?} of {:?}: {lines:?}", ask.order, ask.part));
        let reply = Reply { ask, lines };
        self.act(|tv, now| {
            tv.hear_guest(&reply, now);
            None
        });
    }

    fn page(&mut self) -> Page {
        let mut row = |id: usize| {
            let title = *self.dice.pick(&TEXTS);
            let value = match self.dice.below(6) {
                0 => Field::Fact(title.into()),
                1 => Field::Page {
                    id: "other".into(),
                    summary: title.into(),
                },
                2 => Field::Switch(self.dice.once_in(2)),
                3 => Field::Text(Question {
                    title: title.into(),
                    text: self.dice.pick(&TEXTS).to_string(),
                    shortest: self.dice.below(9),
                    longest: self.dice.below(70),
                    secret: self.dice.once_in(2),
                }),
                4 => Field::Action,
                _ => Field::Leave,
            };
            Row::new(&id.to_string(), title, value).with_help(self.dice.pick(&TEXTS))
        };
        Page {
            rows: (0..5).map(&mut row).collect(),
            title: self.dice.pick(&TEXTS).to_string(),
            ..Page::default()
        }
    }

    /// What the TV shows or does at the moment.
    fn states(&self) -> [bool; 12] {
        let (tv, menu) = (&self.tv, self.tv.menu());
        [
            tv.is_asleep(),
            tv.trouble(),
            tv.shows_volume(),
            tv.shows_label(),
            tv.choice().is_some(),
            tv.notice().is_some(),
            tv.pin().is_some(),
            tv.keyboard().is_some(),
            tv.sound_bar_plays(),
            self.has_called,
            menu.is_some_and(Menu::is_opening),
            menu.is_some_and(|menu| !menu.is_list()),
        ]
    }

    fn step(&mut self) {
        match self.dice.below(27) {
            0..=7 => self.key(),
            8..=10 => self.browse(),
            11..=13 => self.wait(),
            14 => self.picture(),
            15 => self.devices(),
            16 => self.sound(),
            17 => self.sound_bar(),
            18 => self.wire(),
            19 => self.player(),
            20 => self.guest(),
            21 | 22 => self.cast(),
            _ => self.order(),
        }
    }

    fn is_readable(&self, answers: &[String]) {
        for line in answers {
            let answer: Value = serde_json::from_str(line).expect(line);
            assert!(answer.is_object());
        }
    }

    /// A program asks for everything. Each value has to be one that its setting can have.
    fn describe(&mut self) {
        for order in ["state", "screen", "settings"] {
            let line = json!({"order": order}).to_string();
            let (answers, _) = self.tv.answer(&line, self.now);
            self.is_readable(&answers);
            let answer: Value = serde_json::from_str(&answers[0]).unwrap();
            for setting in answer["settings"].as_array().into_iter().flatten() {
                let (value, choices) = (&setting["value"], setting["choices"].as_array());
                let plain = |value: &Value| {
                    let word = value.as_str().unwrap_or_default();
                    word.trim_end_matches('*').to_owned()
                };
                let is_right = match (choices, setting["lowest"].as_i64()) {
                    (Some(all), _) => all.iter().any(|one| plain(one) == plain(value)),
                    (_, Some(lowest)) => {
                        let highest = setting["highest"].as_i64().unwrap();
                        (lowest..=highest).contains(&value.as_i64().unwrap())
                    }
                    _ => value.is_string(),
                };
                assert!(is_right, "{setting}");
            }
        }
    }

    fn draw(&mut self) {
        let (tv, welcome) = (&self.tv, self.dice.once_in(50));
        // More often another one than the household would choose it.
        speak(*self.dice.pick(&Language::ALL), || {
            let scene = scene(tv, welcome);
            self.view
                .draw_with(&mut self.canvas, &scene, tv.keyboard(), self.now);
        });
        // What the others say here is no text of the TV.
        let missing = check::missing().into_iter();
        let is_theirs = |text: &str| {
            let mut texts = TEXTS.iter().chain([&REFUSAL]);
            // The TV has no sign for the end of a line, and cuts a text that is too long.
            texts.any(|known| known.replace('\n', "").starts_with(text))
        };
        let own = missing.filter(|text| !is_theirs(text));
        assert_eq!(own.collect::<Vec<_>>(), [""; 0], "no translation");
    }

    /// A person who is lost presses Exit until nothing is left, and then Power.
    fn leave(&mut self) {
        let is_free = |tv: &Tv| tv.menu().is_none() && tv.choice().is_none();
        // The first key can be the one that keeps the TV on, or the screen.
        for _ in 0..3 {
            self.press(Key::Exit);
            self.release();
        }
        assert!(is_free(&self.tv), "Exit does not free the picture");
        let (was_asleep, starts) = (self.tv.is_asleep(), self.starts);
        self.press(Key::Power);
        self.release();
        if was_asleep {
            assert!(!self.tv.is_asleep(), "Power does not switch the TV on");
        } else {
            let is_off = self.tv.is_asleep() || self.starts > starts;
            assert!(is_off, "Power does not switch the TV off");
        }
    }
}

#[test]
fn nobody_can_bring_the_tv_into_a_state_without_a_way_out() {
    let mut household = Household::new();
    let mut seen = [false; 12];
    let (enough, most) = (rounds(1_500), rounds(15_000));
    for round in 0..most {
        // Chance can take longer to show each state once.
        if round >= enough && !seen.contains(&false) {
            break;
        }
        household.step();
        for (seen, state) in seen.iter_mut().zip(household.states()) {
            *seen |= state;
        }
        if round % 8 == 0 {
            household.draw();
        }
        if round % 50 == 0 {
            household.describe();
        }
        if round % 300 == 0 {
            household.leave();
        }
    }
    // Without all of them, this would prove little.
    assert_eq!((seen, household.starts > 1), ([true; 12], true));
}
