// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV is doing, and what each key changes about it.
//!
//! `Tv` holds the whole state that a person can see or hear: the input, its picture,
//! the settings and what is open on the screen. It knows no driver, draws nothing and
//! asks for no time. The main program passes on keys and news with the time at which
//! they came, carries out the `Order` that comes back, and shows the state.
//!
//! How everybody reads and changes the settings is in `values`, what the keys do in the
//! menu is in `menu`, what the screen says without a picture is in `missing`, when the TV
//! turns itself off is in `timers`, what the other programs of Lumo can ask for is in `talk`,
//! what needs a PIN is in `locks`, what a sound bar changes is in `bar`, the question whether
//! another device can play the sound is in `audible`, which keys go to the devices at the sockets
//! is in `wire`, a film in an app is in `film`, what it does by itself when somebody casts is in
//! `casting`, a console or a computer at the input is in `source`, what would look better with another device is in
//! `advice`, and the clock on the screen is in `clock`. `setup` is the first pairing of a phone over
//! Bluetooth, which no release has.
use crate::edid::{self, Promise};
use crate::format::{Format, Formats, Heard};
use crate::guest::{Ask, Reply};
use crate::input::{Card, Input, Path};
use crate::keyboard::Keyboard;
use crate::keys::{Button, Key};
use crate::look::Looks;
use crate::menu::Menu;
use crate::menu::guests::Guests;
use crate::player::Players;
use crate::settings::cast;
use crate::settings::general::{
    CURRENT_INPUT, FULL_COLOR, HIDE_INPUT, MUTE, PHONE_CONTROL, POWER_INDICATOR, POWER_MODE,
    SLEEP_TIMER, VOLUME, VOLUME_CONTROL_DISPLAY,
};
use crate::settings::{Setting, Settings};
use crate::signal::Signal;
use crate::sound_bar::{self, Direction, SoundBar, Wish};
use crate::tone::Tone;
use locks::Goal;
use missing::{CHANGE_TAKES, EMPTY_TAKES, Missing};
use std::time::{Duration, Instant};
pub use talk::{only_asks, order_of};
use timers::Timers;
pub(crate) use values::mode_word;

pub(crate) mod advice;
pub(crate) mod apps;
mod audible;
mod bar;
mod casting;
mod clock;
mod film;
mod hid;
mod hub;
pub(crate) use hub::OffCause;
#[cfg(test)]
pub(crate) use hub::package_tests;
pub(crate) use hub::services;
pub use hub::{DesktopLeave, DesktopWish, PhotoWords, PlayerPhoto, PlayerPicture};
pub use hub::{Job, Package, PackageEnd, Reach};
pub(crate) mod locks;
mod missing;
mod radio;
mod receiver;
mod report;
#[cfg(feature = "bluetooth-setup")]
pub(crate) mod setup;
mod source;
mod talk;
mod timers;
mod values;
mod wire;

/// How long something stays on the screen after the last key for it.
const VOLUME_STAYS: Duration = Duration::from_millis(1800);
const LABEL_STAYS: Duration = Duration::from_secs(4);
const CHOICE_STAYS: Duration = Duration::from_secs(12);
/// After the last press of a key that moves on from input to input, the TV shows the one with
/// the focus. Somebody who reads the cards on the way took up to 1.4 seconds for the next press.
const CHOICE_WAITS: Duration = Duration::from_secs(2);
const NOTICE_STAYS: Duration = Duration::from_secs(4);
/// The same at the start of the TV, when the screen still needs some seconds for its light.
const FIRST_NOTICE_STAYS: Duration = Duration::from_secs(20);
/// The program for the phones takes a PIN away much earlier, unless it has ended.
const PIN_STAYS: Duration = Duration::from_secs(300);
/// A held key repeats after the first time, then faster.
const FIRST_REPEAT: Duration = Duration::from_millis(400);
const NEXT_REPEAT: Duration = Duration::from_millis(90);
/// The controller says again and again that a key is down. Without a word for this long,
/// the key came up and nobody heard it.
const SILENCE: Duration = Duration::from_millis(700);
/// The same if the controller says nothing about held keys at all.
const LONGEST_HOLD: Duration = Duration::from_secs(12);

/// What the main program has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Show(Input),
    /// `Tv::volume` or `Tv::muted` changed.
    Volume,
    /// `Tv::look` changed.
    Look,
    /// `Tv::tone` changed.
    Tone,
    /// `Tv::promise` changed.
    Cards,
    /// Turn the screen on or off. The sound stays.
    Screen(bool),
    /// Look switched off, with neither picture nor sound, but stay there for the phones.
    Sleep,
    /// End that, or a dark screen, and show an input.
    Wake(Input),
    /// Standby, which takes the main processor's power away.
    Off,
    /// The same, and a complete start right after it.
    Restart,
    /// A start with the TV's original system, see `lumo_start::plan`. Lumo comes back with the
    /// start after that one, or not at all.
    Original {
        once: bool,
    },
    /// Forget everything that people have set, and start again, see `reset`.
    Reset,
    /// It is this time, counted from the beginning of 1970. All clocks have to know it.
    Clock(Duration),
}

/// A key that is down.
#[derive(Clone, Copy, Debug)]
struct Held {
    key: Key,
    since: Instant,
    next: Instant,
    /// When the controller last said that the key is still down.
    heard: Option<Instant>,
}

/// The choice of the input on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub focus: Card,
    until: Instant,
    /// Whether it is chosen at that time. Otherwise the cards only go away.
    by_waiting: bool,
}

/// The proof a person reads from the screen. A request number identifies
/// the prompt on the local socket. Neither value goes into screen reports.
#[derive(Clone)]
struct PairingPrompt {
    code: String,
    request: Option<i64>,
    until: Instant,
}

impl std::fmt::Debug for PairingPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairingPrompt")
    }
}

/// The state of the TV.
#[derive(Clone, Debug)]
pub struct Tv {
    pub(crate) timing: crate::screen::Timing,
    /// Whether it looks switched off, see `Order::Sleep`. The same before standby.
    asleep: bool,
    settings: Settings,
    input: Input,
    /// The input before the current one. `Key::Last` goes back to it.
    previous: Option<Input>,
    signal: Option<Signal>,
    /// Whether the noise filter has to rest for the movie on the screen.
    filter_rests: bool,
    missing: Missing,
    /// What arrives with the picture, through pauses too.
    sound: Option<Heard>,
    /// Unknown at first.
    connected: Option<[bool; Input::ALL.len()]>,
    muted: bool,
    /// Whether the screen is off while the sound goes on.
    listening: bool,
    /// Visible time completed by this Base child, and the last screen
    /// transition. Keep fractions of a millisecond across Quick Start.
    picture_time: Duration,
    screen_since: Instant,
    choice: Option<Choice>,
    hub: Option<Box<hub::Visit>>,
    /// Goes on over other inputs and quick standby, paused.
    desktop: hub::Desktop,
    packages: hub::Packages,
    /// The apps of the optional extra, as of the last look.
    streaming: Vec<lumo_line::streaming::App>,
    /// The ids of those that keep something on the TV, such as who is signed in.
    streaming_kept: Vec<String>,
    /// Distinguish replies even across an exit, switch or quick standby.
    hub_ticket: u64,
    /// Outlives the visit, so that the next one can go on.
    unfinished: Option<hub::Unfinished>,
    /// The supervisor can withdraw this source independently of its switch.
    hub_down: bool,
    /// Startup may precede the optional Hub service. Never silently unlock it.
    restore_hub: bool,
    film: film::Film,
    menu: Option<Menu>,
    /// The pages of other programs that the menu has open.
    guests: Guests,
    /// A reply to an old private page must drain before a new request.
    library_wait: Option<lumo_line::page::Order>,
    /// Phone browsing is separate from the menu and the consent panel.
    library_jobs: talk::jobs::Jobs,
    /// One sentence, and until when it is on the screen.
    notice: Option<(String, Instant)>,
    /// The sound that nobody plays, until the TV has said so.
    unplayed: Option<Format>,
    /// The sound of which nobody knows whether it can be heard.
    doubt: Option<audible::Doubt>,
    /// What a person has to type into a phone that wants to control the TV.
    pin: Option<PairingPrompt>,
    volume_until: Option<Instant>,
    label_until: Option<Instant>,
    pointer: hid::Pointer,
    touchpad: hid::Touchpad,
    held: Option<Held>,
    timers: Timers,
    time: clock::Known,
    /// The talk with a sound bar, and what others have to do for it.
    bar: SoundBar,
    work: Vec<sound_bar::Order>,
    /// The devices at the sockets that take keys.
    players: Players,
    /// The switches of Lumo's other programs, as far as these are there.
    parts: Vec<&'static Setting>,
    radio: radio::Panel,
    #[cfg(feature = "bluetooth-setup")]
    setup: setup::Session,
    receiver: receiver::Receiver,
    casting: casting::Casting,
    /// Whether the TV's original system is still there, see `lumo_start::cover`.
    has_original: bool,
    /// It takes no PIN for a locked input before this.
    pin_pause: Option<Instant>,
}

impl Tv {
    pub fn new(mut settings: Settings, now: Instant) -> Self {
        settings.for_picture(None);
        let input = locks::first_input(&mut settings);
        let pin_pause = locks::first_pause(&settings, now);
        let mut tv = Self {
            timing: Default::default(),
            asleep: false,
            input,
            settings,
            previous: None,
            signal: None,
            filter_rests: false,
            missing: Missing::new(now),
            sound: None,
            connected: None,
            muted: false,
            listening: false,
            picture_time: Duration::ZERO,
            screen_since: now,
            choice: None,
            hub: None,
            desktop: hub::Desktop::default(),
            packages: hub::Packages::default(),
            streaming: Vec::new(),
            streaming_kept: Vec::new(),
            hub_ticket: 0,
            unfinished: None,
            hub_down: false,
            restore_hub: input == Input::APP,
            film: film::Film::default(),
            menu: None,
            guests: Guests::default(),
            library_wait: None,
            library_jobs: Default::default(),
            notice: None,
            unplayed: None,
            doubt: None,
            pin: None,
            volume_until: None,
            label_until: None,
            pointer: hid::Pointer::default(),
            touchpad: hid::Touchpad::default(),
            held: None,
            timers: Timers::new(now),
            time: clock::Known::default(),
            bar: SoundBar::default(),
            work: Vec::new(),
            players: Players::default(),
            parts: Vec::new(),
            radio: Default::default(),
            #[cfg(feature = "bluetooth-setup")]
            setup: Default::default(),
            receiver: Default::default(),
            casting: Default::default(),
            has_original: false,
            pin_pause,
        };
        tv.name_source();
        tv
    }

    /// Which of the switches in `parts` have a program. The TV may have begun with Chromecast,
    /// and that may be gone, so the input can be another one after this.
    pub fn found(&mut self, parts: Vec<&'static Setting>) {
        self.parts = parts;
        if self.input == Input::CAST && !self.may_cast() {
            self.input = locks::open_input(&self.settings);
            self.remember_input();
        }
        self.check_hub(Instant::now());
    }

    /// Offer setup on a new TV with both optional programs present.
    /// The input underneath stays selected and a person can just leave.
    pub fn offer_phone_setup(&mut self, now: Instant) {
        if self.screen_on()
            && !self.is_open()
            && self.pin.is_none()
            && [&crate::settings::general::NETWORK, &PHONE_CONTROL]
                .iter()
                .all(|part| self.parts.contains(part))
        {
            self.menu = Some(Menu::first_phone(now));
        }
    }

    pub fn parts(&self) -> &[&'static Setting] {
        &self.parts
    }

    /// Whether this belongs to Google's program, and that is not on this TV.
    pub(crate) fn lacks_cast_for(&self, setting: &'static Setting) -> bool {
        cast::ALL.contains(&setting) && !self.has_cast()
    }

    /// Whether Google's program is on this TV. Then Chromecast is among the inputs, also before
    /// the owner has accepted Google's terms, because choosing it asks for that.
    pub fn has_cast(&self) -> bool {
        self.parts.contains(&&cast::GOOGLE_TERMS)
    }

    /// Whether that program may run, too.
    fn may_cast(&self) -> bool {
        self.has_cast() && self.value(&cast::GOOGLE_TERMS) != 0 && self.cast_network()
    }

    /// The TV can start its original system, too.
    pub fn found_original(&mut self) {
        self.has_original = true;
    }

    pub fn has_original(&self) -> bool {
        self.has_original
    }

    pub(crate) fn guests(&self) -> &Guests {
        &self.guests
    }

    pub(crate) fn guests_mut(&mut self) -> &mut Guests {
        &mut self.guests
    }

    /// What the programs in `parts` have to hear.
    pub fn asks(&mut self) -> Vec<Ask> {
        let mut asks = self.guests.take_asks();
        // Ordinary guest navigation must never reach the private orders.
        asks.extend(self.ask_hub());
        asks.retain(|ask| !Self::library_order(ask) && !ask.library_job());
        #[cfg(feature = "bluetooth-setup")]
        {
            asks.retain(|ask| !Self::is_setup(ask));
            asks.extend(self.ask_setup());
        }
        asks.extend(self.send_library());
        asks.extend(self.send_library_job());
        asks
    }

    /// One of them has answered.
    pub fn hear_guest(&mut self, reply: &Reply, now: Instant) {
        #[cfg(feature = "bluetooth-setup")]
        if self.hear_setup(reply, now) {
            return;
        }
        self.expire_library_jobs(now);
        if self.hear_library_job(reply)
            || self.hear_library(reply, now)
            || self.hear_hub(reply, now)
        {
            self.advance_library_launch(now);
            return;
        }
        let mut menu = self.menu.take();
        let rows = menu.as_ref().map(|menu| menu.focused(self));
        let answer = self.guests.hear(reply, now);
        if let (Some(menu), Some(rows)) = (&mut menu, rows) {
            menu.refocus(&rows, self);
            if let Some(id) = answer.as_ref().and_then(|answer| answer.go.as_deref()) {
                menu.go(reply.ask.part, id, self, now);
            }
        }
        self.menu = menu;
        match answer.and_then(|answer| answer.why).as_deref() {
            None => {}
            Some("") => self.say("That did not work.", now),
            Some(why) => self.say(why, now),
        }
    }

    /// A TV that looks switched off from the start.
    pub fn asleep(settings: Settings, now: Instant) -> Self {
        Self {
            asleep: true,
            ..Self::new(settings, now)
        }
    }

    /// Whether the TV looks switched off.
    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    /// Whether an input can have a visible picture.
    pub(crate) fn screen_on(&self) -> bool {
        !self.asleep && !self.listening
    }

    fn picture_elapsed(&self, now: Instant) -> Duration {
        if self.screen_on() {
            self.picture_time
                .saturating_add(now.saturating_duration_since(self.screen_since))
        } else {
            self.picture_time
        }
    }

    /// Every way out of a blank screen starts a fresh visible interval.
    fn set_listening(&mut self, listening: bool, now: Instant) -> bool {
        if self.listening != listening {
            self.picture_time = self.picture_elapsed(now);
            self.screen_since = self.screen_since.max(now);
        }
        std::mem::replace(&mut self.listening, listening)
    }

    /// Whether the light on the front is on. While the TV looks switched off, that is up to
    /// the power controller.
    pub fn light(&self) -> Option<bool> {
        (!self.asleep).then(|| self.value(&POWER_INDICATOR) == 1)
    }

    /// What the HDMI sockets tell their devices.
    pub fn promise(&self) -> Promise {
        let full = |input| self.value_of(&FULL_COLOR, input) != 0;
        let by_hand = |input| self.settings.has_full_color_by_hand(input);
        Promise {
            by_hand: Input::ALL.map(by_hand),
            full_color: Input::ALL.map(full),
            sound: match edid::SURROUND {
                true => self.settings.promised_sound(),
                false => Formats::NONE,
            },
        }
    }

    /// The same state as after a start, so that both ways to be off forget the same.
    fn start_again(&mut self, asleep: bool, now: Instant) {
        self.timing.follow(now, None, None);
        *self = Self {
            timing: self.timing,
            asleep,
            picture_time: self.picture_elapsed(now),
            screen_since: self.screen_since.max(now),
            connected: self.connected,
            filter_rests: self.filter_rests,
            time: self.time,
            bar: std::mem::take(&mut self.bar),
            work: std::mem::take(&mut self.work),
            players: std::mem::take(&mut self.players),
            parts: std::mem::take(&mut self.parts),
            radio: self.radio.after_sleep(),
            #[cfg(feature = "bluetooth-setup")]
            setup: self.setup.after_sleep(),
            touchpad: self.touchpad.after_sleep(),
            library_wait: self.library_wait.take(),
            library_jobs: self.library_jobs.after_sleep(),
            receiver: std::mem::take(&mut self.receiver),
            casting: std::mem::take(&mut self.casting),
            desktop: std::mem::take(&mut self.desktop),
            packages: std::mem::take(&mut self.packages),
            hub_ticket: self.hub_ticket,
            hub_down: self.hub_down,
            has_original: self.has_original,
            // Switching it off and on neither ends nor renews a pause.
            pin_pause: self.pin_pause,
            ..Self::new(std::mem::take(&mut self.settings), now)
        };
    }

    /// Off in the way that a person has chosen. The state is the same for both ways. Without
    /// power an open desktop would lose its work, so `turn_off` comes first.
    fn switch_off(&mut self, now: Instant) -> Order {
        let order = self.look_off(now);
        match self.value(&POWER_MODE) {
            0 => Order::Off,
            _ => order,
        }
    }

    /// Off for everybody, but with power, whatever a person has chosen.
    fn look_off(&mut self, now: Instant) -> Order {
        self.pointer.hide();
        self.leave_sound_bar();
        self.players.leave();
        self.note_time();
        self.forget_visit(now);
        self.start_again(true, now);
        Order::Sleep
    }

    fn wake(&mut self, input: Option<Input>, now: Instant) -> Order {
        let (locked, open) = match input {
            Some(input) if self.is_locked(input) => (Some(input), None),
            input => (None, input),
        };
        if let Some(input) = open {
            self.input = input;
            self.remember_input();
            self.name_source();
        }
        // Both have no line in the settings. Switching off ends them, so whatever is there now
        // came from a phone meanwhile, and it counts from now on.
        let (muted, sleep) = (self.muted, self.timers.sleep());
        self.start_again(false, now);
        self.check_hub(now);
        self.muted = muted;
        self.timers.set_sleep(sleep, now);
        if self.input == Input::CAST {
            self.expect_receiver(now);
        }
        if let Some(input) = locked {
            self.ask_for_pin(Goal::Show(input), now);
        }
        Order::Wake(self.input)
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn input(&self) -> Input {
        self.input
    }

    /// How the picture has to look, for both kinds of one.
    pub fn looks(&self) -> Looks {
        let looks = self.settings.looks(self.input);
        match self.shown().path() {
            Path::Inside => looks.for_movies(),
            _ => looks,
        }
    }

    /// How the sound has to be.
    pub fn tone(&self) -> Tone {
        self.settings.tone()
    }

    /// The picture on the screen, if there is one.
    pub fn signal(&self) -> Option<Signal> {
        self.signal
    }

    /// The sound of the chosen input, if there is some.
    pub fn sound(&self) -> Option<Heard> {
        self.sound
    }

    /// Whether the picture is missing for longer than a change of the input takes.
    pub fn trouble(&self) -> bool {
        self.missing.needs_words()
    }

    /// Whether a socket has a device, as far as that is known. Cast also needs the network.
    pub fn connected(&self, input: Input) -> Option<bool> {
        if input == Input::CAST {
            return Some(self.has_cast() && self.cast_network());
        }
        let connected = self.connected?;
        connected.get(usize::from(input.number()) - 1).copied()
    }

    /// The volume of the TV's own speakers, see `level`.
    pub fn volume(&self) -> u8 {
        self.settings.value(&VOLUME, self.input) as u8
    }

    /// Whether the TV itself is silent, see `level`.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// The inputs to choose from. A hidden one is only among them while it is in use.
    pub fn inputs(&self) -> Vec<Input> {
        let hidden = |input| self.settings.value(&HIDE_INPUT, input) != 0;
        let shown = |input: &Input| *input == self.input || !hidden(*input);
        let cast = self.has_cast().then_some(Input::CAST);
        let all = Input::ALL.into_iter().chain(cast);
        all.filter(shown).collect()
    }

    /// The same without those that are programs.
    pub fn visible_sockets(&self) -> impl Iterator<Item = Input> {
        let inputs = self.inputs().into_iter();
        inputs.filter(|input| *input != Input::CAST)
    }

    /// The choice of the input, while it is open.
    pub fn choice(&self) -> Option<Choice> {
        self.choice
    }

    pub fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    /// Whether the volume is on the screen.
    pub fn shows_volume(&self) -> bool {
        let known = self.level().volume.is_some();
        known && self.volume_until.is_some() && self.value(&VOLUME_CONTROL_DISPLAY) != 0
    }

    /// Whether the name of the input is on the screen.
    pub fn shows_label(&self) -> bool {
        self.has_label() && self.choice.is_none() && self.menu.is_none()
    }

    fn has_label(&self) -> bool {
        self.label_until.is_some() || self.missing.needs_name()
    }

    /// What Lumo has to say at the moment.
    pub fn notice(&self) -> Option<&str> {
        let notice = self.notice.as_ref().map(|(text, _)| text.as_str());
        self.timers.warning().or(notice)
    }

    /// The number for a new phone, while there is one.
    pub fn pin(&self) -> Option<&str> {
        self.pin.as_ref().map(|prompt| prompt.code.as_str())
    }

    /// Whether the label has to name this picture. The size and the rate of what comes from the net
    /// change with every movie and with the speed of the network, so only a new kind of light counts.
    fn is_news(&self, signal: Signal) -> bool {
        match self.signal {
            Some(before) if self.input.path() == Path::Inside => signal.hdr != before.hdr,
            before => before != Some(signal),
        }
    }

    /// The picture arrived, changed or went away.
    pub fn picture(&mut self, signal: Option<Signal>, now: Instant) {
        if signal.is_some_and(|signal| self.is_news(signal)) {
            self.label_until = Some(now + LABEL_STAYS);
        }
        if signal.is_some() {
            self.missing.arrive();
        } else if self.signal.is_some() {
            self.missing
                .lose(self.picture_takes(), self.has_label(), now);
        }
        // While it is away, a person still changes the values that they have seen it with.
        if let Some(signal) = signal {
            match self.shown().path() {
                Path::Inside => self.settings.for_movie(signal),
                _ => self.settings.for_picture(Some(signal)),
            }
        }
        self.signal = signal;
        if self.input != Input::APP {
            self.timers.picture(signal.is_some(), now);
        }
    }

    /// Whether a picture can still come of what the device sends. This is
    /// `worker::News::Coming`.
    pub fn coming(&mut self, coming: bool, now: Instant) {
        self.missing.coming(coming, now);
    }

    /// The sound of the input begins, something else becomes of it, or it is over. This is
    /// `worker::News::Sound`.
    pub fn hears(&mut self, sound: Option<Heard>) {
        self.sound = sound;
        let lost = sound.filter(|sound| sound.is_lost());
        self.unplayed = lost.map(|sound| sound.format);
    }

    /// Say once why it is silent, as soon as a person can see the words and nothing is muted. With
    /// the speakers off, somebody can still listen at the optical socket.
    fn explain_silence(&mut self, now: Instant) {
        let Some(format) = self.unplayed else { return };
        if !self.level().muted && !self.listening {
            self.unplayed = None;
            let help = "Choose PCM or Dolby Digital on the device.";
            self.say(&format!("The TV cannot play {format}. {help}"), now);
        }
    }

    /// Somebody plugged a device in or out.
    pub fn plugged(&mut self, connected: [bool; Input::ALL.len()], now: Instant) {
        let before = Input::ALL.map(|input| self.connected(input));
        self.connected = Some(connected);
        for (input, before) in Input::ALL.into_iter().zip(before) {
            let after = self.connected(input);
            if (before, after) == (Some(false), Some(true)) {
                self.players.plugged(input);
            }
            if input == self.input && before != after && self.signal.is_none() {
                self.expect_picture(now);
            }
        }
    }

    /// The chips look for the picture of the input from now on.
    pub fn expect_picture(&mut self, now: Instant) {
        self.missing.expect(self.picture_takes(), now);
    }

    /// How long a device usually needs for its picture.
    fn picture_takes(&self) -> Duration {
        match self.connected(self.input) {
            Some(false) => EMPTY_TAKES,
            _ => CHANGE_TAKES,
        }
    }

    /// Only real, accepted input counts as use. Remote keys, local
    /// keyboards and pointers can all dismiss the last-minute warning.
    fn app_activity(&mut self, now: Instant) -> bool {
        self.casting.used(now);
        if self.listening {
            // With the screen off the person cannot see a warning.
            self.timers.used(now);
            false
        } else {
            self.timers.key(now)
        }
    }

    /// A key went down.
    pub fn press(&mut self, key: Key, now: Instant) -> Option<Order> {
        if self.library_open() && self.library_owns(key) {
            return None;
        }
        #[cfg(feature = "bluetooth-setup")]
        if self.setup_waits(key, now, now) {
            return None;
        }
        // A separate remote has taken over. A queued tap must never
        // operate the page that this key is about to open.
        self.touchpad.clear();
        self.press_key(key, now)
    }

    fn interrupt_launch_for_key(&mut self, key: Key, now: Instant) -> bool {
        // Sound controls leave the requested launch alone. The rear
        // volume buttons still count as navigation when used as arrows.
        !matches!(self.meaning(key), Key::Louder | Key::Quieter | Key::Mute)
            && self.interrupt_launch(now)
    }

    fn press_key(&mut self, key: Key, now: Instant) -> Option<Order> {
        if self.interrupt_launch_for_key(key, now) && self.meaning(key) == Key::Ok {
            return None;
        }
        self.leave_library_for(key, now);
        self.pointer.hide();
        // The viewer takes over the page they can see. A delayed phone
        // confirmation can no longer act after even a single key press.
        if let Some(visit) = &mut self.hub {
            visit.forget_shortcut();
        }
        self.release();
        if self.asleep {
            return match key {
                Key::Power | Key::On => Some(self.wake(None, now)),
                Key::Socket(Input::CAST) if !self.may_cast() => {
                    let order = self.wake(None, now);
                    self.show(Input::CAST, now);
                    Some(order)
                }
                Key::Socket(input) => Some(self.wake(Some(input), now)),
                _ => None,
            };
        }
        if self.leaving_takes(key, now) {
            return None;
        }
        if self.app_activity(now) && !matches!(key, Key::Power | Key::Off) {
            self.say("The TV stays on.", now);
            return None;
        }
        let quiet = [
            Key::Louder,
            Key::Quieter,
            Key::Mute,
            Key::Power,
            Key::Off,
            Key::Listen,
        ];
        let button = matches!(key, Key::Button(Button::Louder | Button::Quieter));
        if self.listening && !quiet.contains(&key) && !button {
            return self.listen(now);
        }
        // A held Back empties the text on the keyboard.
        let empties = self.meaning(key) == Key::Back && self.is_typing();
        self.held = (key.repeats() || empties).then_some(Held {
            key,
            since: now,
            next: now + FIRST_REPEAT,
            heard: None,
        });
        self.act(key, None, now)
    }

    /// The key that went down last is still down.
    pub fn hold(&mut self, now: Instant) {
        if let Some(held) = &mut self.held {
            held.heard = Some(now);
        }
    }

    /// Any key came up.
    pub fn release(&mut self) {
        self.held = None;
        self.players.release();
    }

    /// Let the time pass: repeat a held key once and close what is over.
    pub fn pass(&mut self, now: Instant) -> Option<Order> {
        self.pointer.expire(now);
        self.time.pass(now);
        self.pin_pause.take_if(|until| *until <= now);
        self.check_library(now);
        self.check_hub_time(now);
        self.check_movie(now);
        self.check_photo(now);
        self.cover_hub();
        // Everything after this has to know the input.
        let order = self.end_choice(now).or_else(|| self.leave_visit(now));
        self.explain_slow_cast(now);
        self.expire_library_jobs(now);
        self.follow_sound_bar(now);
        self.follow_players(now);
        if self.asleep {
            // A failed visit can have just switched us off. The worker
            // still needs its Sleep or Off order to darken the panel.
            return order;
        }
        let over = |until: Option<Instant>| until.filter(|until| *until > now);
        self.volume_until = over(self.volume_until);
        self.label_until = over(self.label_until);
        if let Some(mut menu) = self.menu.take() {
            if menu.pass(self, now) {
                self.menu = Some(menu);
            } else if menu.asks_about_work()
                && let Some(off) = self.nobody_answers(now)
            {
                return Some(off);
            }
        }
        if let Some(order) = self.pass_leaving(now) {
            return Some(order);
        }
        match &self.menu {
            Some(menu) => {
                let numbers = menu.guests(self);
                self.guests.network(menu.on_network(), now);
                self.guests.want(&numbers, now);
            }
            None => self.guests.close(),
        }
        #[cfg(feature = "bluetooth-setup")]
        self.pass_setup(now);
        self.explain_silence(now);
        self.ask_whether_heard(now);
        self.notice = self.notice.take().filter(|(_, until)| *until > now);
        self.pin = self.pin.take().filter(|prompt| prompt.until > now);
        self.missing.pass(now);
        if self.input == Input::APP {
            // Audio-only playback can have no TV signal for hours. A menu
            // or an idle Hub is still subject to the no-signal timer.
            self.film.is_shown = self.film_active();
            // A clock can keep the TV awake without pretending to be
            // a movie. The separate sleep timer still takes priority.
            self.timers
                .picture(self.film.is_shown || self.app_keeps_awake(), now);
            self.ensure_input_choice(now);
        }
        self.timers.unneeded(self.casting.unneeded());
        if self.timers.pass(&self.settings, now)
            && let Some(off) = self.turn_off(OffCause::Timer, now)
        {
            return Some(off);
        }
        let order = order
            .or_else(|| self.touchpad_frame(now))
            .or_else(|| self.repeat(now))
            .or_else(|| self.follow_source());
        self.after_library_draw(now);
        order
    }

    fn end_choice(&mut self, now: Instant) -> Option<Order> {
        let choice = self.choice.filter(|choice| choice.until <= now)?;
        self.choice = None;
        choice.by_waiting.then(|| self.choose(choice.focus, now))?
    }

    fn repeat(&mut self, now: Instant) -> Option<Order> {
        let held = self.held.filter(|held| held.next <= now)?;
        let lost = match held.heard {
            Some(heard) => now - heard >= SILENCE,
            None => now - held.since >= LONGEST_HOLD,
        };
        if lost {
            self.release();
            return None;
        }
        self.held = Some(Held {
            next: now + NEXT_REPEAT,
            ..held
        });
        self.interrupt_launch_for_key(held.key, now);
        self.act(held.key, Some(now - held.since), now)
    }

    /// When `pass` has something to do again.
    pub fn next(&self) -> Option<Instant> {
        if self.asleep {
            return self.bar.next();
        }
        [
            self.bar.next(),
            self.pointer.until,
            self.touchpad.next(),
            self.desktop_typing_at(),
            self.players.next(),
            self.volume_until,
            self.label_until,
            self.asks_at(),
            self.missing.next(),
            self.choice.map(|choice| choice.until),
            self.hub_deadline(),
            self.leaving_until(),
            self.library_deadline(),
            self.library_jobs.next(),
            self.movie_deadline(),
            self.photo_deadline(),
            self.menu.as_ref().map(Menu::next),
            self.menu
                .as_ref()
                .and_then(|menu| self.guests.next(&menu.guests(self))),
            self.notice.as_ref().map(|(_, until)| *until),
            self.pin.as_ref().map(|prompt| prompt.until),
            self.pin_pause,
            self.held.map(|held| held.next),
            self.timers.next(&self.settings),
            (self.film_active() != self.film.is_shown).then(Instant::now),
            self.visit_ends(),
            self.slow_cast_at(),
            self.next_minute(),
            #[cfg(feature = "bluetooth-setup")]
            self.setup_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Whether something is open that the keys move in.
    fn is_open(&self) -> bool {
        self.choice.is_some() || self.menu.is_some() || self.hub.is_some()
    }

    fn is_typing(&self) -> bool {
        self.keyboard().is_some()
    }

    /// The keyboard, while somebody types on the TV.
    pub fn keyboard(&self) -> Option<&Keyboard> {
        self.menu
            .as_ref()
            .and_then(|m| m.keyboard())
            .or_else(|| self.web_keyboard())
            .or_else(|| self.player_keyboard())
    }

    /// What a key means at the moment. The remote control that comes with the TV has neither
    /// arrows nor OK, and the TV itself has only three buttons. Each of the two has to be
    /// enough for everything, so their keys move and choose while something is open.
    ///
    /// The controller reports Input on the TV only when it comes up, so holding it cannot
    /// mean anything else.
    fn meaning(&self, key: Key) -> Key {
        let open = self.is_open();
        let is_up = match key {
            // A first-time owner has no Back key yet. The same Input
            // release must never choose something under the code.
            Key::Button(Button::Input) if self.pin.is_some() => return Key::Back,
            Key::Button(Button::Input) if open => return Key::Ok,
            Key::Button(Button::Input) => return Key::Input,
            // Over a film it does what is written on it. OK can also jump over an intro there.
            Key::PlayPause if open && !self.film_has_keys() => return Key::Ok,
            Key::Last if open || self.pin.is_some() => return Key::Back,
            Key::Button(Button::Louder) | Key::ChannelUp => true,
            Key::Button(Button::Quieter) | Key::ChannelDown => false,
            key => return key,
        };
        let is_channel = matches!(key, Key::ChannelUp | Key::ChannelDown);
        let [up, down] = if self.is_typing() {
            // The keyboard has a way of its own for these two.
            [Button::Louder, Button::Quieter].map(Key::Button)
        } else if self.menu.as_ref().is_some_and(|menu| !menu.is_list()) {
            // Only one value is on the screen.
            [Key::Right, Key::Left]
        } else if self.choice.is_some() && (is_channel || !self.cards_above().is_empty()) {
            // The inputs are in a row, and channels count upward.
            if is_channel {
                [Key::Right, Key::Left]
            } else {
                [Key::Left, Key::Right]
            }
        } else if open {
            [Key::Up, Key::Down]
        } else if is_channel {
            return key;
        } else {
            [Key::Louder, Key::Quieter]
        };
        if is_up { up } else { down }
    }

    /// Do what a key means. It is `held` for this long if this is a repetition.
    fn act(&mut self, key: Key, held: Option<Duration>, now: Instant) -> Option<Order> {
        let on_tv = matches!(key, Key::Button(_));
        let is_channel = matches!(key, Key::ChannelUp | Key::ChannelDown);
        let key = self.meaning(key);
        match key {
            Key::Power | Key::Off => return self.turn_off(OffCause::Power, now),
            Key::On => return None,
            Key::Back | Key::Exit if self.pin.is_some() => {
                self.held = None;
                self.pin = None;
                return None;
            }
            Key::Listen => return self.listen(now),
            Key::Socket(input) => return self.choose_input(input, now),
            Key::Louder => return self.turn(Direction::Louder, held.is_some(), now),
            Key::Quieter => return self.turn(Direction::Quieter, held.is_some(), now),
            Key::Mute => {
                self.volume_until = Some(now + VOLUME_STAYS);
                return self.change(&MUTE, (!self.level().muted).into(), now);
            }
            Key::Sleep => {
                let (_, longest) = self.settings.limits(&SLEEP_TIMER);
                let next = (self.value(&SLEEP_TIMER) + 1) % (longest + 1);
                let order = self.change(&SLEEP_TIMER, next, now);
                let text = self.timers.sleep_text(now);
                self.say(&text, now);
                return order;
            }
            Key::Link if !self.is_typing() => {
                if self.parts.contains(&&PHONE_CONTROL) {
                    (self.choice, self.volume_until) = (None, None);
                    self.menu = Some(Menu::pairing(self, now));
                } else {
                    self.say("Phone Control is not on this TV.", now);
                }
                return None;
            }
            // A menu has no use for these.
            Key::Play | Key::Pause | Key::Stop | Key::Rewind | Key::Forward => {
                if self.hub.is_none() {
                    self.pass_on(key, now);
                } else if !self.movie_key(key, now) {
                    self.photo_key(key, now);
                }
                return None;
            }
            _ => {}
        }
        if key == Key::Home {
            if self.has_hub() {
                self.choice = None;
                self.menu = None;
                return self.home_hub(now);
            }
            // Every way begins at the cards of the inputs, also the one into the menu. The
            // second press goes back to the picture. A remote control with this key has OK
            // too, so nothing is chosen by waiting.
            if self.hub_unavailable() {
                self.menu = None;
                self.ensure_input_choice(now);
                return None;
            }
            let were_open = self.choice.take().is_some();
            self.menu = None;
            return (!were_open).then(|| self.open(Card::Socket(self.input), false, now))?;
        }
        if let Some(choice) = self.choice {
            return self.act_in_choice(choice, key, is_channel, now);
        }
        if key == Key::Input {
            self.menu = None;
            let card = if self.hub.is_some() {
                Card::Hub
            } else {
                Card::Socket(self.input)
            };
            return self.open(card, false, now);
        }
        let menu = self.menu.take();
        if let Some(mut menu) = menu.filter(|menu| !menu.makes_room(key)) {
            let done = menu.press(key, held, on_tv, self, now);
            // What the key did can have opened another one.
            if done.open {
                self.menu = Some(menu);
            }
            if key == Key::Exit && self.hub.is_some() {
                return self.home_hub(now);
            }
            return done.order;
        }
        if self.web_typing_key(key, held, now) || self.player_typing_key(key, held, now) {
            return None;
        }
        if self.hub.is_some() && !matches!(key, Key::Menu | Key::PictureMode | Key::Size) {
            return self.act_in_hub(key, on_tv || is_channel, now);
        }
        match key {
            Key::Menu => {
                self.menu = Some(Menu::open(now));
                self.volume_until = None;
            }
            Key::PictureMode | Key::Size => match self.obstacle(Menu::setting_of(key)) {
                Some(why) => self.say(why, now),
                None => self.menu = Some(Menu::single(key, self, now)),
            },
            Key::Info => self.label_until = Some(now + LABEL_STAYS),
            Key::Back | Key::Exit => {
                (self.label_until, self.volume_until, self.notice) = (None, None, None);
                if key == Key::Back {
                    if self.can_leave_failed_movie() {
                        return self.restore_before_cast(false, now);
                    }
                    self.players.press(key, now);
                }
            }
            Key::ChannelUp | Key::ChannelDown | Key::Last if self.players.has_channels() => {
                self.pass_on(key, now);
            }
            // Every input takes some seconds, so a held key would only skip some.
            Key::ChannelUp | Key::ChannelDown if held.is_some() => {}
            Key::ChannelUp => return self.next_input(1, now),
            Key::ChannelDown => return self.next_input(-1, now),
            Key::Last => match self.input_before() {
                Some(input) => return self.show(input, now),
                None => return self.open(Card::Socket(self.input), false, now),
            },
            _ => self.pass_on(key, now),
        }
        None
    }

    /// The input before the present one, as long as a person can choose it.
    fn input_before(&self) -> Option<Input> {
        let inputs = self.inputs();
        self.previous
            .filter(|input| inputs.contains(input) || (*input == Input::APP && self.has_hub()))
    }

    /// Show the next input in this direction that has a device, as far as that is known.
    fn next_input(&mut self, step: isize, now: Instant) -> Option<Order> {
        let mut inputs = self.inputs();
        inputs.retain(|input| *input == self.input || self.connected(*input) != Some(false));
        // Nobody wants to come by a question about terms or a PIN.
        inputs.retain(|input| *input != Input::CAST || self.may_cast());
        inputs.retain(|input| *input == self.input || !self.is_locked(*input));
        let place = inputs.iter().position(|input| *input == self.input);
        let next = place.unwrap_or(0) as isize + step;
        let next = inputs[next.rem_euclid(inputs.len() as isize) as usize];
        if next == self.input {
            self.say("No other input has a device.", now);
        }
        self.show(next, now)
    }

    /// The cards of the inputs are on the screen. The remote control that comes with the TV
    /// has no OK, so after its keys waiting is enough to choose. Who moves with the arrows
    /// has an OK beside them and can take their time.
    fn act_in_choice(
        &mut self,
        choice: Choice,
        key: Key,
        is_channel: bool,
        now: Instant,
    ) -> Option<Order> {
        let above = self.cards_above();
        let focus = match key {
            Key::Ok => return self.choose(choice.focus, now),
            Key::Menu => return self.choose(Card::Menu, now),
            Key::Input => self.next_card(choice.focus),
            Key::Up if !above.is_empty() && !above.contains(&choice.focus) => above[0],
            Key::Down if above.contains(&choice.focus) => {
                let present = self.visible_sockets().find(|input| *input == self.input);
                let socket = present.or_else(|| self.visible_sockets().next());
                socket.map_or(Card::Menu, Card::Socket)
            }
            Key::Up | Key::Left => self.card(choice.focus, -1),
            Key::Down | Key::Right => self.card(choice.focus, 1),
            Key::Back | Key::Exit => {
                if self.hub_unavailable() {
                    // A pending selection by waiting must still cancel.
                    return self.open(choice.focus, false, now);
                }
                self.choice = None;
                if key == Key::Exit && self.hub.is_some() {
                    return self.home_hub(now);
                }
                return None;
            }
            _ => return None,
        };
        self.open(focus, is_channel || key == Key::Input, now)
    }

    fn open(&mut self, focus: Card, by_waiting: bool, now: Instant) -> Option<Order> {
        let [waits, stays] = [CHOICE_WAITS, CHOICE_STAYS].map(|time| now + time);
        self.choice = Some(Choice {
            focus,
            until: if by_waiting { waits } else { stays },
            by_waiting,
        });
        None
    }

    /// All cards. The menu is behind the last input.
    fn cards(&self) -> Vec<Card> {
        let sockets = self.visible_sockets().map(Card::Socket);
        let programs = self.cards_above();
        sockets.chain(programs).chain([Card::Menu]).collect()
    }

    /// The inputs that are programs. Their cards are in a row above the sockets.
    fn cards_above(&self) -> Vec<Card> {
        let hub = self.has_hub().then_some(Card::Hub);
        let cast = self.has_cast().then_some(Card::Socket(Input::CAST));
        hub.into_iter().chain(cast).collect()
    }

    /// The card this far from another one.
    fn card(&self, focus: Card, step: isize) -> Card {
        let cards = self.cards();
        let place = cards.iter().position(|card| *card == focus);
        let next = place.unwrap_or(0) as isize + step;
        cards[next.rem_euclid(cards.len() as isize) as usize]
    }

    /// The card that Input goes to from this one. It passes the inputs without a device. The
    /// other keys still reach them, and so does Input if no other input has a device.
    fn next_card(&self, focus: Card) -> Card {
        let used = |input: &Input| self.connected(*input) != Some(false);
        let mut others = self
            .inputs()
            .into_iter()
            .filter(|input| *input != self.input);
        let passes = others.any(|input| used(&input));
        let mut next = self.card(focus, 1);
        while passes && matches!(next,Card::Socket(input) if !used(&input)) {
            next = self.card(next, 1);
        }
        next
    }

    fn choose(&mut self, focus: Card, now: Instant) -> Option<Order> {
        self.choice = None;
        match focus {
            Card::Socket(input) => return self.choose_input(input, now),
            Card::Hub => return self.open_hub(now),
            Card::Menu => self.menu = Some(Menu::open(now)),
        }
        None
    }

    /// A person chooses an input, with a key, on its card or on a phone. Whoever chooses the
    /// present socket again although it has no picture wants another try, see `silent`.
    fn choose_input(&mut self, input: Input, now: Instant) -> Option<Order> {
        let is_try = input == self.input
            && input.is_socket()
            && self.signal.is_none()
            && !(self.asleep || self.listening);
        let order = self.show(input, now);
        if order.is_none() && is_try {
            self.expect_picture(now);
            return Some(Order::Show(input));
        }
        order
    }

    fn show(&mut self, input: Input, now: Instant) -> Option<Order> {
        if input == Input::APP {
            return self.open_hub(now);
        }
        if input == Input::CAST && !self.cast_network() {
            self.say(casting::OFFLINE, now);
            return None;
        }
        if input == Input::CAST && !self.may_cast() {
            return self.ask_for_terms(now);
        }
        if input != self.input && self.is_locked(input) {
            return self.ask_for_pin(Goal::Show(input), now);
        }
        self.show_open(input, now)
    }

    /// The same for an input that needs no PIN, or whose PIN was right.
    pub(crate) fn show_open(&mut self, input: Input, now: Instant) -> Option<Order> {
        if input == Input::CAST && !self.may_cast() {
            if !self.cast_network() {
                self.say(casting::OFFLINE, now);
            }
            return None;
        }
        self.choose_during_cast(now);
        self.restore_hub = false;
        self.hub = None;
        (self.choice, self.menu) = (None, None);
        self.label_until = Some(now + LABEL_STAYS);
        if input == Input::CAST {
            self.expect_receiver(now);
        }
        if input == self.input {
            // A manual choice can also make an automatic Cast visit permanent.
            self.remember_input();
            return None;
        }
        self.previous = Some(self.input);
        self.input = input;
        self.remember_input();
        self.film = film::Film::default();
        self.leave_picture(now);
        self.timers.another_input(now);
        // Whoever chooses another input wants to see it, also from a phone or a player.
        if self.set_listening(false, now) {
            return Some(Order::Wake(input));
        }
        Some(Order::Show(input))
    }

    /// The chips leave the picture that they show, and look for another one.
    fn leave_picture(&mut self, now: Instant) {
        (self.signal, self.sound) = (None, None);
        self.settings.for_picture(None);
        self.name_source();
        self.expect_picture(now);
    }

    /// Somebody wants Chromecast, but the owner has not accepted Google's terms. The page with
    /// them comes over the present picture, which stays if nobody accepts.
    fn ask_for_terms(&mut self, now: Instant) -> Option<Order> {
        if !self.has_cast() || self.asleep {
            return None;
        }
        (self.choice, self.menu) = (None, Some(Menu::terms(now)));
        // Somebody has to see the page.
        self.set_listening(false, now)
            .then_some(Order::Screen(true))
    }

    /// The owner accepts them, so Chromecast can come.
    pub(crate) fn accept_terms(&mut self, now: Instant) -> Option<Order> {
        self.change(&cast::GOOGLE_TERMS, 1, now);
        self.show(Input::CAST, now)
    }

    /// The input after Chromecast has gone.
    fn leave_cast(&mut self, now: Instant) -> Option<Order> {
        if self.previous == Some(Input::APP) {
            return self.return_to_hub(now);
        }
        let before = self.previous;
        let before = before.filter(|input| *input != Input::CAST && !self.is_locked(*input));
        match before {
            Some(input) => self.show(input, now),
            // The TV has started with Chromecast, so nobody knows what was there before.
            None if self.previous.is_none() && self.has_hub() && !self.hub_locked() => {
                self.return_to_hub(now)
            }
            None => self.show(locks::open_input(&self.settings), now),
        }
    }

    /// Make it louder or quieter. Louder ends the silence of Mute. Quieter keeps it,
    /// because somebody who wants less sound should not get a sudden one. A sound bar has
    /// rules of its own for both.
    fn turn(&mut self, way: Direction, held: bool, now: Instant) -> Option<Order> {
        self.volume_until = Some(now + VOLUME_STAYS);
        if self.sound_bar_plays() {
            let wish = if held { Wish::Hold } else { Wish::Step };
            self.wish(wish(way), now);
            return None;
        }
        let step = match way {
            Direction::Louder => 1,
            Direction::Quieter => -1,
        };
        self.muted &= way == Direction::Quieter;
        self.change(&VOLUME, self.value(&VOLUME) + step, now)
    }

    fn remember_input(&mut self) {
        self.remember_choice(self.input);
    }

    fn remember_choice(&mut self, input: Input) {
        let place = i16::from(input.number()) - 1;
        self.settings.set(&CURRENT_INPUT, input, place);
    }

    /// Show a sentence for a few seconds.
    pub fn say(&mut self, text: &str, now: Instant) {
        self.say_for(NOTICE_STAYS, text, now);
    }

    /// The same for somebody who has just switched the TV on.
    pub fn say_first(&mut self, text: &str, now: Instant) {
        self.say_for(FIRST_NOTICE_STAYS, text, now);
    }

    fn say_for(&mut self, time: Duration, text: &str, now: Instant) {
        self.notice = Some((text.into(), now + time));
    }
}

#[cfg(test)]
mod tests;
