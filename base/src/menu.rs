// SPDX-License-Identifier: GPL-2.0-or-later
//! The menu: which page is open, and what the keys do there.
//!
//! `Menu` knows the open pages and which row has the focus. What is on the pages is in
//! `pages`. `time` has the time zones and `date` what sets the clock by hand. Some pages
//! come from Lumo's other programs: `guests` keeps them and `visit` says what the menu does
//! with them. `desktop` has the pages of the optional desktop, and `web_apps` those of the web apps. `lock` asks for the PIN of the locked inputs. `setup` is the page for a new phone, and `code` has its rows for a first pairing over
//! Bluetooth, which no release has. `index` lists what all pages together have to offer. `Tv` passes on the keys
//! and closes the menu when it is over.
//!
//! Left and Right change a value where it is. OK opens what has more to it: a page, all
//! values of a choice, or the keyboard for a name. While a picture setting changes, only
//! its own row stays on the screen, so that the picture is free. Back brings the old value
//! back then.
//!
//! The TV itself has only three buttons for moving and choosing. For them the title of a
//! page is one more place to go to, and OK goes back from there.
use crate::format::Format;
use crate::input::Input;
use crate::keyboard::{Keyboard, Typed};
use crate::keys::Key;
use crate::language;
use crate::settings::cast::GOOGLE_TERMS;
use crate::settings::general::PHONE_CONTROL;
use crate::settings::modes::Refused;
use crate::settings::picture::{self, AUTOMATIC_MODE, PICTURE_MODE, SIZE};
use crate::settings::{Kind, LONGEST_NAME, Setting};
use crate::tv::locks::Goal;
use crate::tv::{Order, Tv};
use crate::view::Page;
use date::Draft;
use lumo_line::page::{Choice, Value as GuestValue};
use pages::{Entry, Place};
use setup::SetupRow;
use std::time::{Duration, Instant};
use visit::has_pages;

#[cfg(feature = "bluetooth-setup")]
mod code;
mod date;
mod desktop;
pub mod guests;
pub mod index;
mod lock;
mod pages;
mod radio;
mod setup;
mod time;
mod visit;
mod web_apps;

/// The menu closes when no key comes for this long. Somebody who types may have to look
/// for the text first.
const STAYS: Duration = Duration::from_secs(30);
const TYPING_STAYS: Duration = Duration::from_secs(300);
/// Somebody reads Google's terms on a phone meanwhile, and they are long.
const READING_STAYS: Duration = Duration::from_secs(1200);
/// The page comes back this long after the last change of a picture setting.
const ALONE: Duration = Duration::from_millis(2500);
/// How long a setting stays that its own key brought up. A person has to read it before the
/// next press, which is the first one that changes it.
const SINGLE: Duration = Duration::from_secs(4);
/// How long a page of another program can take before it opens without its rows. The answer
/// comes much sooner, so the page opens as it will stay.
const ANSWERS: Duration = Duration::from_millis(300);

/// Only one picture setting is on the screen.
#[derive(Clone, Debug)]
struct Alone {
    /// The value that Back brings back.
    before: (&'static Setting, i16),
    /// When the page comes back. Somebody who asked for this with OK has to end it, too.
    until: Option<Instant>,
}

impl Alone {
    fn new(setting: &'static Setting, until: Option<Instant>, tv: &Tv) -> Self {
        let before = present(setting, tv);
        Self { before, until }
    }
}

/// A text that somebody is typing.
#[derive(Clone, Debug)]
struct Typing {
    entry: Entry,
    /// The name of a row of another program. The row can have moved before the text is
    /// complete.
    row: Option<String>,
    keyboard: Keyboard,
}

impl Typing {
    fn stays(&self) -> Duration {
        match self.entry {
            // A device can bring the question by itself, and then it covers the picture.
            Entry::EnterPin(_) => STAYS,
            _ => TYPING_STAYS,
        }
    }
}

/// The open menu.
#[derive(Clone, Debug)]
pub struct Menu {
    /// The open pages and the row with the focus on each, or `None` for the title. The last
    /// page is on the screen.
    pages: Vec<(Place, Option<usize>)>,
    /// A page that waits for its program, and when it opens without an answer.
    opening: Option<(Place, Instant)>,
    /// Whether that page is the first one that a person sees.
    hidden: bool,
    alone: Option<Alone>,
    /// The page waits behind the keyboard.
    typing: Option<Typing>,
    /// The key of the only setting that it was opened for. Then there is no page to come back
    /// to.
    single: Option<Key>,
    until: Instant,
}

/// What a key did.
pub struct Outcome {
    pub open: bool,
    pub order: Option<Order>,
}

impl Menu {
    pub fn open(now: Instant) -> Self {
        Self {
            pages: vec![(Place::Main, Some(0))],
            opening: None,
            hidden: false,
            alone: None,
            typing: None,
            single: None,
            until: now + STAYS,
        }
    }

    /// The setting that has a key of its own: `Key::Size` or `Key::PictureMode`.
    pub fn setting_of(key: Key) -> &'static Setting {
        match key {
            Key::Size => SIZE[0],
            _ => &PICTURE_MODE,
        }
    }

    /// Show only the setting that has this key.
    pub fn single(key: Key, tv: &Tv, now: Instant) -> Self {
        let place = match key {
            Key::Size => Place::Size,
            _ => Place::Main,
        };
        let setting = Self::setting_of(key);
        Self {
            pages: vec![(place, Some(0))],
            alone: Some(Alone::new(setting, Some(now + SINGLE), tv)),
            single: Some(key),
            ..Self::open(now)
        }
    }

    /// Show the page of the program for the phones, which says how to pair one. Back goes
    /// through the pages that lead there.
    pub fn pairing(tv: &mut Tv, now: Instant) -> Self {
        let mut menu = Self::open(now);
        let phones = Place::Part(&PHONE_CONTROL);
        menu.pages = [(Place::Main, Place::System), (Place::System, phones)]
            .map(|(place, next)| {
                let mut rows = place.entries(tv).into_iter();
                (place, rows.position(|row| row == Entry::Open(next)))
            })
            .to_vec();
        menu.show(phones, tv, now);
        menu.hidden = menu.opening.is_some();
        menu
    }

    /// Ask only for Google's terms, because somebody has chosen Chromecast.
    pub fn terms(now: Instant) -> Self {
        Self {
            pages: vec![(Place::Terms, Some(0))],
            until: now + READING_STAYS,
            ..Self::open(now)
        }
    }

    /// Ask only whether somebody hears this format.
    pub fn audible(format: Format, now: Instant) -> Self {
        Self {
            pages: vec![(Place::Audible(format), Some(0))],
            ..Self::open(now)
        }
    }

    /// Ask only what happens to the unsaved work in the desktop.
    pub fn unsaved(now: Instant) -> Self {
        Self {
            pages: vec![(Place::Desktop(desktop::Sheet::Unsaved), Some(0))],
            ..Self::open(now)
        }
    }

    pub fn asks_about_work(&self) -> bool {
        let place = self.pages.last().map(|(place, _)| *place);
        place == Some(Place::Desktop(desktop::Sheet::Unsaved))
    }

    /// Whether a person can accept Google's terms on this page, and has not done it yet.
    pub fn asks_for_terms(&self, tv: &Tv) -> bool {
        let place = self.pages.last().map(|(place, _)| *place);
        let asks = [Place::Terms, Place::Part(&GOOGLE_TERMS)].map(Some);
        asks.contains(&place) && tv.value(&GOOGLE_TERMS) == 0
    }

    /// Fixed navigation landmarks for the owner's display measurements.
    /// Never include editable labels, values or rows in a private prompt.
    pub(crate) fn position(&self, tv: &Tv) -> (&'static str, Option<usize>, Option<String>) {
        if self.is_hidden() || self.is_opening() || !self.is_list() || self.single.is_some() {
            return ("other", None, None);
        }
        let name = match self.place() {
            Place::Main => "settings",
            Place::Picture => "picture",
            Place::Inputs => "inputs",
            Place::Input(_) => "input",
            _ => return ("other", None, None),
        };
        let (_, rows, row) = self.top(tv);
        let opens = row.and_then(|i| match rows[i] {
            Entry::Open(Place::Picture) => Some("picture".into()),
            Entry::Open(Place::Inputs) => Some("inputs".into()),
            Entry::Open(Place::Input(input)) => Some(input.id()),
            Entry::InputName(_) => Some("name".into()),
            _ => None,
        });
        (name, row, opens)
    }

    /// Whether nobody has seen it yet, because its first page has not come.
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Whether it only shows a setting, and this key is for something else.
    pub fn makes_room(&self, key: Key) -> bool {
        let others = [Key::PictureMode, Key::Size, Key::Menu];
        self.single.is_some_and(|single| single != key) && others.contains(&key)
    }

    /// Whether Up and Down move the focus. If not, Left and Right change a value.
    pub fn is_list(&self) -> bool {
        self.alone.is_none()
    }

    /// The keyboard, while somebody types a name.
    pub fn keyboard(&self) -> Option<&Keyboard> {
        self.typing.as_ref().map(|typing| &typing.keyboard)
    }

    pub(crate) fn local_entry(&mut self, event: crate::hid::Event, now: Instant) -> bool {
        let Some(typing) = self.typing.as_mut() else {
            return false;
        };
        self.until = now + typing.stays();
        typing.keyboard.edit(event, now)
    }

    pub(crate) fn point_to(&mut self, depth: usize, row: Option<usize>, now: Instant) -> bool {
        if self.pages.len() != depth + 1
            || !self.is_list()
            || self.is_hidden()
            || self.is_opening()
            || self.typing.is_some()
        {
            return false;
        }
        self.pages[depth].1 = row;
        self.until = now + self.stays();
        true
    }

    /// Take text that somebody types elsewhere, such as on a phone. The answer is whether
    /// the TV waits for any.
    pub fn take_text(&mut self, text: &str, now: Instant) -> bool {
        if let Some(typing) = &mut self.typing {
            typing.keyboard.take(text, now);
            self.until = now + typing.stays();
        }
        self.typing.is_some()
    }

    /// The page on the screen, or behind the keyboard.
    pub fn page(&self, tv: &Tv) -> Page {
        let (place, entries, focus) = self.top(tv);
        let depth = self.pages.len() - 1;
        let help = match focus {
            Some(row) => entries[row].help(tv),
            None if depth > 0 => language::say("Back to the page before.").into(),
            None => language::say("Closes the menu.").into(),
        };
        Page {
            depth,
            title: place.title(tv),
            about: place.about(tv),
            clock: tv.clock(),
            rows: entries.iter().map(|entry| entry.row(tv)).collect(),
            focus,
            help: help.into(),
            alone: self.alone.is_some(),
        }
    }

    /// The titles of the open pages, the first one at the front.
    pub fn titles(&self, tv: &Tv) -> Vec<String> {
        let title = |(place, _): &(Place, _)| place.title(tv);
        self.pages.iter().map(title).collect()
    }

    /// Let the time pass. Returns whether the menu stays open.
    pub fn pass(&mut self, tv: &Tv, now: Instant) -> bool {
        self.follow_radio(tv);
        if let Some((place, until)) = self.opening
            && (place.is_ready(tv) || until <= now)
        {
            (self.opening, self.hidden) = (None, false);
            self.pages.push((place, Some(place.first_row(tv))));
        }
        let until = self.alone.as_ref().and_then(|alone| alone.until);
        if until.is_some_and(|until| until <= now) {
            self.alone = None;
            return self.single.is_none();
        }
        now < self.until
    }

    /// When `pass` has something to do again.
    pub fn next(&self) -> Instant {
        let alone = self.alone.as_ref().and_then(|alone| alone.until);
        let opening = self.opening.map(|(_, until)| until);
        let until = alone.into_iter().chain(opening).min();
        until.map_or(self.until, |until| until.min(self.until))
    }

    /// Whether the next page still waits for its program.
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// Open a page, as soon as its program has answered if it has one.
    fn show(&mut self, place: Place, tv: &mut Tv, now: Instant) {
        if matches!(place, Place::AddPhone { .. }) {
            self.until = now + TYPING_STAYS;
            // This is what they came for.
            #[cfg(feature = "bluetooth-setup")]
            tv.show_setup_code(now);
        } else if radio::is_page(place) {
            self.until = now + radio::STAYS;
        } else if matches!(
            place,
            Place::WebApps(web_apps::Sheet::Offer | web_apps::Sheet::Online)
        ) {
            self.until = now + READING_STAYS;
        }
        let parts = match place {
            Place::Part(part) => vec![part],
            _ => place.programs(tv),
        };
        for part in parts.into_iter().filter(|part| has_pages(part)) {
            tv.guests_mut().number(part, "", now);
        }
        if place.is_ready(tv) {
            self.pages.push((place, Some(place.first_row(tv))));
        } else {
            self.opening = Some((place, now + ANSWERS));
        }
    }

    /// A key went down, or it is `held` for this long already. `on_tv` says that it is one
    /// of the buttons on the TV.
    pub fn press(
        &mut self,
        key: Key,
        held: Option<Duration>,
        on_tv: bool,
        tv: &mut Tv,
        now: Instant,
    ) -> Outcome {
        self.until = now + self.stays();
        let is_setup = |(place, _): &(Place, _)| matches!(place, Place::AddPhone { .. });
        if self.pages.iter().any(is_setup) {
            // Allow time to find the phone and open the remote app.
            self.until = now + TYPING_STAYS;
        }
        // Another key is more important than a page that has not come yet.
        (self.opening, self.hidden) = (None, false);
        if let Some(mut typing) = self.typing.take() {
            let order = match typing.keyboard.press(key, held, now) {
                None => {
                    self.keep(typing, now);
                    None
                }
                Some(Typed::Left) => {
                    self.leave_pin();
                    None
                }
                Some(Typed::Done(text)) => self.use_text(typing, &text, tv, now),
            };
            // Without a page, the menu was only there for the PIN.
            let open = !self.pages.is_empty();
            return Outcome { open, order };
        }
        let (_, entries, focus) = self.top(tv);
        let key = match key {
            Key::Ok if focus.is_none() => Key::Back,
            key => key,
        };
        let entry = entries[focus.unwrap_or(0)];
        let mut open = true;
        let order = match key {
            Key::Menu | Key::Exit => {
                open = false;
                None
            }
            Key::Back => match self.alone.take() {
                Some(alone) => {
                    open = self.single.is_none();
                    let (setting, value) = alone.before;
                    tv.change(setting, value, now)
                }
                None => {
                    self.leave_radio(tv);
                    self.pages.pop();
                    open = !self.pages.is_empty();
                    None
                }
            },
            Key::Up | Key::Down => {
                let by = if key == Key::Up { -1 } else { 1 };
                self.step(by, held.is_none(), on_tv, tv, now);
                None
            }
            Key::Left | Key::Right if focus.is_none() => None,
            Key::Left => self.turn(entry, -1, held, tv, now),
            Key::Right => self.turn(entry, 1, held, tv, now),
            key if self.single == Some(key) => self.turn(entry, 1, None, tv, now),
            Key::Ok if self.alone.take().is_some() => {
                open = self.single.is_none();
                None
            }
            Key::Ok if entry.obstacle(tv).is_some() => None,
            Key::Ok => {
                open = !matches!(
                    entry,
                    Entry::Setup(SetupRow::Later)
                        | Entry::ScreenOff
                        | Entry::Refuse
                        | Entry::Accept
                        | Entry::NotHeard(_)
                        | Entry::Heard(_)
                        | Entry::Desktop(desktop::Action::Return | desktop::Action::GiveUp)
                );
                self.choose(entry, tv, now)
            }
            _ => None,
        };
        // The first page of a new TV has none behind it.
        open &= !self.pages.is_empty();
        if open && self.asks_for_terms(tv) {
            self.until = now + READING_STAYS;
        }
        Outcome { open, order }
    }

    fn keep(&mut self, typing: Typing, now: Instant) {
        self.until = now + typing.stays();
        self.typing = Some(typing);
    }

    /// Open the keyboard for a name.
    fn ask(&mut self, entry: Entry, title: &str, text: &str, now: Instant) {
        // Every name except for that of a picture mode can go away.
        let shortest = usize::from(entry == Entry::SaveMode);
        let keyboard = Keyboard::new(title, false, shortest..=LONGEST_NAME).with(text);
        let typing = Typing {
            entry,
            row: None,
            keyboard,
        };
        self.keep(typing, now);
    }

    fn use_text(&mut self, typing: Typing, text: &str, tv: &mut Tv, now: Instant) -> Option<Order> {
        match typing.entry {
            Entry::Guest(number, _) => {
                let row = typing.row.unwrap_or_default();
                let choice = Choice::Text(text.into());
                tv.guests_mut().choose(number, row, choice);
            }
            Entry::Radio(radio::Action::Rename(slot)) => {
                if !tv.radio_rename(slot, text.trim()) {
                    tv.say("Could not save the device name.", now);
                }
            }
            Entry::InputName(input) => tv.name_input(input, text),
            Entry::TvName => tv.name_tv(text),
            Entry::EnterPin(goal) => return self.use_pin(goal, text, tv, now),
            Entry::NewPin => self.use_new_pin(text, tv, now),
            _ => match tv.save_mode(text) {
                Ok(order) => {
                    let name = tv.settings().mode_title(tv.input());
                    tv.say(&format!("{name} is a picture mode now."), now);
                    return Some(order);
                }
                Err(refused) => {
                    let why = match refused {
                        Refused::NoName => "It needs a name.",
                        Refused::Taken => "Another picture mode has this name.",
                        Refused::Full => "There is no room for one more.",
                    };
                    tv.say(why, now);
                    self.keep(typing, now);
                }
            },
        }
        None
    }

    fn place(&self) -> Place {
        self.pages.last().expect("an open menu has a page").0
    }

    /// The page on the screen: its place, its rows, of which there is at least one, and the
    /// row with the focus. A list can have become shorter since the last key, for example
    /// because a phone has deleted a picture mode.
    fn top(&self, tv: &Tv) -> (Place, Vec<Entry>, Option<usize>) {
        let (place, focus) = self.pages.last().expect("an open menu has a page");
        let entries = place.entries(tv);
        let last = entries.len() - 1;
        (*place, entries, focus.map(|row| row.min(last)))
    }

    /// Move the focus. At the end of a page, only a `new` press goes on at the other end,
    /// for the buttons `on_tv` by way of the title.
    fn step(&mut self, by: isize, new: bool, on_tv: bool, tv: &Tv, now: Instant) {
        let (_, entries, focus) = self.top(tv);
        let count = entries.len() as isize;
        // The title is the place before the first row.
        let mut next = focus.map_or(-1, |row| row as isize);
        loop {
            next += by;
            if !(0..count).contains(&next) {
                if self.alone.is_some() || !new {
                    return;
                }
                if on_tv || focus.is_none() {
                    next = (next + 1).rem_euclid(count + 1) - 1;
                } else {
                    next = next.rem_euclid(count);
                }
            }
            let Ok(row) = usize::try_from(next) else {
                break;
            };
            match (&mut self.alone, entries[row]) {
                (None, _) => break,
                // From one picture setting to the next, still without the page.
                (Some(alone), Entry::Setting(setting, _)) if frees_picture(setting) => {
                    alone.before = present(setting, tv);
                    alone.until = alone.until.map(|_| now + ALONE);
                    break;
                }
                _ => {}
            }
        }
        if let Some((_, focus)) = self.pages.last_mut() {
            *focus = usize::try_from(next).ok();
        }
    }

    /// Change the value of a row where it is.
    fn turn(
        &mut self,
        entry: Entry,
        by: i16,
        held: Option<Duration>,
        tv: &mut Tv,
        now: Instant,
    ) -> Option<Order> {
        if entry.obstacle(tv).is_some() {
            return None;
        }
        let (setting, input) = match entry {
            Entry::Setting(setting, input) => (setting, input),
            Entry::Guest(..) if held.is_none() => {
                match entry.guest_value(tv) {
                    Some(GuestValue::Switch(on)) if *on != (by > 0) => {
                        entry.tell(Choice::Switch(by > 0), tv);
                    }
                    Some(GuestValue::Page { .. }) if by > 0 => {
                        return self.choose(entry, tv, now);
                    }
                    _ => {}
                }
                return None;
            }
            Entry::Open(_) if by > 0 && held.is_none() => return self.choose(entry, tv, now),
            Entry::LockHub if held.is_none() => {
                tv.lock_hub(by > 0);
                return None;
            }
            Entry::Lock(input) if held.is_none() => {
                tv.lock(input, by > 0);
                return None;
            }
            Entry::Date(draft, unit) => {
                self.go_on(draft.turned(unit, by, held));
                return None;
            }
            _ => return None,
        };
        if frees_picture(setting) {
            let alone = self
                .alone
                .get_or_insert_with(|| Alone::new(setting, Some(now), tv));
            alone.until = alone.until.map(|_| now + ALONE);
        }
        let before = tv.value_of(setting, input);
        let (lowest, highest) = tv.settings().limits(setting);
        let value = match setting.kind {
            Kind::Switch => i16::from(by > 0),
            Kind::Level(..) => before + by * pace(held, highest - lowest),
            _ if held.is_some() => before + by,
            _ => (before + by).rem_euclid(highest + 1),
        };
        self.change(setting, input, value, tv, now)
    }

    /// Change a setting. With a switch, rows can come and go above its own, and the focus stays
    /// on it.
    fn change(
        &mut self,
        setting: &'static Setting,
        input: Input,
        value: i16,
        tv: &mut Tv,
        now: Instant,
    ) -> Option<Order> {
        let rows = self.focused(tv);
        let order = tv.change_of(setting, input, value, now);
        self.refocus(&rows, tv);
        order
    }

    /// The page that sets the clock has another date or time now.
    fn go_on(&mut self, draft: Draft) {
        if let Some((place, _)) = self.pages.last_mut() {
            *place = Place::Date(draft);
        }
    }

    /// OK on a row.
    fn choose(&mut self, entry: Entry, tv: &mut Tv, now: Instant) -> Option<Order> {
        match entry {
            Entry::Radio(action) => {
                action.choose(self, tv, now);
                None
            }
            Entry::Desktop(action) => action.choose(self, tv, now),
            Entry::WebApps(action) => {
                action.choose(self, tv, now);
                None
            }
            Entry::Setup(row) => {
                row.choose(self, tv, now);
                None
            }
            #[cfg(feature = "bluetooth-setup")]
            Entry::Code(row) => {
                row.choose(self, tv, now);
                None
            }
            Entry::Open(Place::Locks) if tv.has_pin() => {
                self.ask_for_pin(Goal::Locks, tv, now);
                None
            }
            Entry::Open(place) => {
                self.show(place, tv, now);
                None
            }
            Entry::Guest(number, row) => {
                self.choose_guest(number, row, tv, now);
                None
            }
            Entry::Setting(setting, input) => {
                let value = tv.value_of(setting, input);
                match setting.kind {
                    Kind::Switch => return self.change(setting, input, 1 - value, tv, now),
                    Kind::Choice(_) | Kind::Mode => {
                        let place = Place::Values(setting, input);
                        self.pages.push((place, Some(value as usize)));
                    }
                    Kind::Level(..) => {
                        self.alone = Some(Alone::new(setting, None, tv));
                    }
                }
                None
            }
            Entry::Value(setting, input, value) => tv.change_of(setting, input, value, now),
            Entry::Date(draft, unit) => {
                self.show(Place::DateValues(draft, unit), tv, now);
                None
            }
            Entry::DateValue(draft, unit, value) => {
                self.pages.pop();
                self.go_on(draft.with(unit, value));
                None
            }
            Entry::SetClock(draft) => {
                self.pages.pop();
                tv.set_clock(&draft.shown())
            }
            Entry::ScreenOff => tv.listen(now),
            Entry::SaveMode => {
                self.ask(entry, "Name of the Picture Mode", "", now);
                None
            }
            Entry::InputName(input) => {
                let name = tv.settings().input_name(input).unwrap_or_default();
                self.ask(entry, &format!("Name of {input}"), name, now);
                None
            }
            Entry::TvName => {
                self.ask(entry, "Name of the TV", tv.settings().tv_name(), now);
                None
            }
            Entry::ResetMode => {
                let mode = tv.reset_mode();
                let name = tv.settings().mode_title(tv.input());
                tv.say(&format!("{name} has its usual values again."), now);
                mode
            }
            Entry::ResetTuner => {
                let mode = tv.settings().mode_title(tv.input());
                let mode = mode.trim_end_matches('*');
                tv.say(&format!("{mode} has the usual colors again."), now);
                tv.reset_tuner()
            }
            Entry::DeleteMode => {
                self.pages.pop();
                let old = tv.settings().mode_title(tv.input());
                tv.say(&format!("{old} is deleted."), now);
                tv.delete_mode()
            }
            Entry::Leave => {
                self.pages.pop();
                None
            }
            Entry::Refuse => None,
            Entry::Accept => tv.accept_terms(now),
            Entry::NotHeard(format) => tv.is_not_heard(format, now),
            Entry::Heard(format) => {
                tv.is_heard(format);
                None
            }
            Entry::Restart => tv.restart(Order::Restart, now),
            Entry::OriginalOnce => tv.restart(Order::Original { once: true }, now),
            Entry::OriginalForGood => tv.restart(Order::Original { once: false }, now),
            Entry::ResetEverything if tv.has_pin() => {
                self.ask_for_pin(Goal::Reset, tv, now);
                None
            }
            Entry::ResetEverything => Some(Order::Reset),
            Entry::EnterPin(goal) => {
                self.type_pin(goal, now);
                None
            }
            Entry::NewPin => {
                self.type_new_pin(now);
                None
            }
            Entry::RemovePin => {
                self.remove_pin(tv, now);
                None
            }
            Entry::LockHub => {
                tv.lock_hub(!tv.hub_locked());
                None
            }
            Entry::Lock(input) => {
                tv.lock(input, !tv.is_locked(input));
                None
            }
            Entry::Silent
            | Entry::Advice(_)
            | Entry::NoAdvice
            | Entry::Version
            | Entry::Resolution
            | Entry::SoundFormat => None,
        }
    }
}

/// What brings the present state of a setting back. The picture mode and the switch beside it are one
/// choice: either Lumo chooses the mode, or a person has chosen this one.
fn present(setting: &'static Setting, tv: &Tv) -> (&'static Setting, i16) {
    let setting = if ![&PICTURE_MODE, &AUTOMATIC_MODE].contains(&setting) {
        setting
    } else if tv.value(&AUTOMATIC_MODE) != 0 {
        &AUTOMATIC_MODE
    } else {
        &PICTURE_MODE
    };
    (setting, tv.value(setting))
}

/// Whether a person has to see the picture to judge a setting.
fn frees_picture(setting: &'static Setting) -> bool {
    picture::all().any(|known| known == setting)
}

/// How far a level goes with one step. A wide one gets faster the longer a key is down.
fn pace(held: Option<Duration>, span: i16) -> i16 {
    match held.unwrap_or_default().as_millis() {
        _ if span <= 20 => 1,
        0..1200 => 1,
        1200..2400 => 2,
        _ => 4,
    }
}

#[cfg(test)]
mod tests;
