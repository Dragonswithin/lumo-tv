// SPDX-License-Identifier: GPL-2.0-or-later
//! What is on the pages of the menu.
//!
//! A `Place` is a page and an `Entry` is a row. Both only name things. Titles, values and
//! words of help come from the present state of `Tv` for each picture, so a page cannot be
//! out of date. They are in the language of the screen, see `language`. What the keys do there is the work of `Menu`.
//!
//! Each of Lumo's other programs has a page that begins with its switch. All that follows
//! comes from the program itself, see `visit`. The pages in `WITHOUT_SWITCH` come from it as a
//! whole. The page of `PHONE_CONTROL` is about phones and has more than that, and its switch is
//! the last row. The time zones are in `time`, and `date` has what sets the clock by hand.
//!
//! System is short: what belongs together has one row there. Programs without a row of their own
//! are under Apps, so a new one is never missing.
#[cfg(feature = "bluetooth-setup")]
use super::code::CodeRow;
use super::date::{self, Draft, Unit};
use super::desktop;
use super::radio;
use super::setup::SetupRow;
use super::time;
use super::visit::{guest_value, runs};
use super::web_apps;
use crate::clock::zones::{self, PARTS};
use crate::format::Format;
use crate::input::Input;
use crate::language;
use crate::look::tuner;
use crate::settings::calibration::{COLOR_NAMES, COLORS, POINTS, WHITE};
use crate::settings::cast;
use crate::settings::general::{
    AUTO_POWER_OFF, BLUETOOTH, CONTROL_WITHOUT_WIFI, FULL_COLOR, HIDE_INPUT, LANGUAGE, NETWORK,
    PHONE_CONTROL, POWER_INDICATOR, POWER_MODE, ROOT_ACCESS, SLEEP_TIMER, SOFTWARE_UPDATE,
    VOLUME_CONTROL_DISPLAY,
};
use crate::settings::picture::{
    AUTO_BRIGHTNESS, AUTOMATIC_MODE, BACKLIGHT, BLACK_DETAIL, BLOCK_NOISE, BRIGHTNESS,
    CLEAR_ACTION, COLOR, COLOR_SPACE, COLOR_TEMPERATURE, CONTRAST, FILM_MODE, GAME_LOW_LATENCY,
    GAMMA, LOCAL_DIMMING, PICTURE_MODE, REDUCE_JUDDER, REDUCE_MOTION_BLUR, SHARPNESS, SIGNAL_NOISE,
    SIZE, TINT,
};
use crate::settings::sound::{
    ANALOG_AUDIO_OUT, AUDIO_MODE, BALANCE, BANDS, CEC, DIGITAL_AUDIO_OUT, LIP_SYNC, SPEAKERS,
    SURROUND_SOUND, VOLUME_LEVELING,
};
use crate::settings::time::{AUTOMATIC_TIME, DAYLIGHT_SAVINGS, TIME_FORMAT, TIME_ZONE};
use crate::settings::{Kind, Scope, Setting};
use crate::signal::Purpose;
use crate::tv::Tv;
use crate::tv::advice::Advice;
use crate::tv::locks::Goal;
use crate::tv::mode_word;
use crate::view::{Row, Value};
use std::borrow::Cow;

/// The programs behind these pages are always on or have a switch of their own.
const WITHOUT_SWITCH: [&Setting; 2] = [&ROOT_ACCESS, &SOFTWARE_UPDATE];

/// The programs with a row in System or About This TV. All others are under Apps.
const APART: [&Setting; 5] = [
    &NETWORK,
    &PHONE_CONTROL,
    &BLUETOOTH,
    &SOFTWARE_UPDATE,
    &ROOT_ACCESS,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    Main,
    Picture,
    Light,
    Colors,
    WhiteBalance,
    /// The white balance for each brightness, and the page for one of `POINTS`.
    Points,
    Point(usize),
    ColorTuner,
    /// One of `COLORS`.
    Color(usize),
    Motion,
    Noise,
    Size,
    /// What would look better with another setting of the device, see `tv::advice`.
    Advice,
    DeleteMode,
    Sound,
    Equalizer,
    Inputs,
    Input(Input),
    System,
    Apps,
    Power,
    /// How a new phone gets to this TV, see `setup`. On a new TV this is the `first` page, and
    /// no other one is behind it.
    AddPhone {
        first: bool,
    },
    /// The language, and all about the time.
    Time,
    /// The parts of the world, and the time zones in one of `PARTS`.
    Parts,
    Zones(usize),
    /// The date and the time that a person chooses, and all values of one part of it.
    Date(Draft),
    DateValues(Draft, Unit),
    /// The first page of the program with this switch, and the page of a program with this
    /// number in `guests`.
    Part(&'static Setting),
    Guest(usize),
    Radio(radio::Sheet),
    Desktop(desktop::Sheet),
    WebApps(web_apps::Sheet),
    /// Google's terms, which come before the first use of Chromecast.
    Terms,
    /// The PIN and the inputs that need it. The PIN comes before this page, too.
    Locks,
    /// Asks for the PIN.
    Pin(Goal),
    /// The question of `tv::audible`.
    Audible(Format),
    /// The system that the TV came with, where it still is.
    Original,
    Reset,
    About,
    /// All values of a choice.
    Values(&'static Setting, Input),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Entry {
    Open(Place),
    Setup(SetupRow),
    #[cfg(feature = "bluetooth-setup")]
    Code(CodeRow),
    Radio(radio::Action),
    Desktop(desktop::Action),
    WebApps(web_apps::Action),
    /// A setting, and the input that it is for.
    Setting(&'static Setting, Input),
    /// One value of a choice, on the page with all of them.
    Value(&'static Setting, Input, i16),
    /// A part of the date and the time, one of its values, and what sets the clock.
    Date(Draft, Unit),
    DateValue(Draft, Unit, i64),
    SetClock(Draft),
    ScreenOff,
    SaveMode,
    ResetMode,
    ResetTuner,
    DeleteMode,
    InputName(Input),
    TvName,
    Restart,
    OriginalOnce,
    OriginalForGood,
    ResetEverything,
    /// Asks for the PIN, for a new one, and takes it away. An input that can need it.
    EnterPin(Goal),
    NewPin,
    RemovePin,
    Lock(Input),
    LockHub,
    /// The answers to `Place::Terms`.
    Refuse,
    Accept,
    /// The answers to `Place::Audible`.
    NotHeard(Format),
    Heard(Format),
    /// Go back to the page before.
    Leave,
    /// A row of a page in `guests`, by the numbers of both.
    Guest(usize, usize),
    /// Its program does not answer.
    Silent,
    /// Only to read. There is none if the page was open when the device changed.
    Advice(Advice),
    NoAdvice,
    Version,
    Resolution,
    SoundFormat,
}

impl Place {
    pub(super) fn title(self, tv: &Tv) -> String {
        let title = match self {
            Self::Main => "Menu",
            Self::Picture => "Picture",
            Self::Light => "Light and Dark",
            Self::Colors => "Colors",
            Self::WhiteBalance => "White Balance",
            Self::Points => "White in 11 Steps",
            Self::Point(place) => return format!("{}%", tuner::POINTS[place]),
            Self::ColorTuner => "Color Tuner",
            Self::Color(place) => COLOR_NAMES[place],
            Self::Motion => "Motion",
            Self::Noise => "Noise",
            Self::Size => "Size and Position",
            Self::Advice => "Better Picture",
            Self::DeleteMode => "Delete Picture Mode",
            Self::Sound => "Sound",
            Self::Equalizer => "Equalizer",
            Self::Inputs => "Inputs",
            Self::Input(input) => return input.to_string(),
            Self::System => "System",
            Self::Apps => "Apps",
            Self::Power => "Power",
            Self::AddPhone { .. } => "Add a Phone",
            Self::Time => "Time & Language",
            Self::Parts => TIME_ZONE.title,
            Self::Zones(part) => return language::place(PARTS[part].name).into(),
            Self::Date(_) => "Set the Clock",
            Self::DateValues(_, unit) => unit.title(),
            // Their switches have other names, which phones and assistants know.
            Self::Part(setting) if *setting == PHONE_CONTROL => "Phones",
            Self::Part(setting) if *setting == BLUETOOTH => "Keyboards & Controllers",
            Self::Part(setting) => setting.title,
            Self::Radio(sheet) => sheet.title(),
            Self::Desktop(sheet) => sheet.title(),
            Self::WebApps(sheet) => return sheet.title(tv),
            Self::Guest(number) => match tv.guests().page(number) {
                Some(page) => return language::tell(&page.title),
                None => tv.guests().part(number).title,
            },
            Self::Terms => "Use Chromecast?",
            Self::Locks => "Locked Inputs",
            Self::Pin(Goal::Show(input)) => return language::tell(&format!("{input} Is Locked")),
            Self::Pin(Goal::Hub) => "Lumo Hub Is Locked",
            Self::Pin(_) => "Locked",
            Self::Audible(_) => "Do You Hear It?",
            Self::Original => "Original System",
            Self::Reset => "Reset This TV?",
            Self::About => "About This TV",
            Self::Values(setting, _) => setting.title,
        };
        language::tell(title)
    }

    /// What the page is about, below its title: an input, or the TV with its name.
    pub(super) fn about(self, tv: &Tv) -> String {
        match self {
            Self::Main | Self::Advice => tv.about_input(false),
            // Whoever comes here through the menu knows the keys, and needs the name of the TV.
            Self::AddPhone { first: true } => language::say("Volume moves. Input selects.").into(),
            Self::Radio(sheet) => sheet.about(tv),
            Self::Part(setting) if *setting == BLUETOOTH => radio::about(tv),
            Self::Part(_) | Self::Guest(_) => {
                let page = self.guest(tv).and_then(|number| tv.guests().page(number));
                let about = page.map(|page| page.about.as_str());
                let about = about.filter(|about| !about.is_empty());
                about.map_or_else(|| tv.own_name(), language::tell)
            }
            Self::Time => tv.date(),
            Self::Date(draft) | Self::DateValues(draft, _) => language::date(&draft.shown()),
            Self::Sound
            | Self::Equalizer
            | Self::System
            | Self::Apps
            | Self::Power
            | Self::AddPhone { first: false }
            | Self::Parts
            | Self::Zones(_)
            | Self::Terms
            | Self::Desktop(_)
            | Self::WebApps(_)
            | Self::Locks
            | Self::Pin(_)
            | Self::Audible(_)
            | Self::Original
            | Self::Reset
            | Self::About => tv.own_name(),
            Self::Values(setting, _) if matches!(setting.scope, Scope::Tv | Scope::AudioMode) => {
                tv.own_name()
            }
            Self::Input(input) | Self::Values(_, input) if input != tv.input() => {
                tv.shown_name(input).unwrap_or_default()
            }
            _ => tv.about_input(true),
        }
    }

    pub(super) fn entries(self, tv: &Tv) -> Vec<Entry> {
        use Entry::Open;
        #[expect(non_snake_case, reason = "it makes the entry of that name")]
        let Setting = |setting| Entry::Setting(setting, tv.input());
        match self {
            Self::Main => vec![
                Setting(&PICTURE_MODE),
                Setting(&BACKLIGHT),
                Open(Self::Picture),
                Open(Self::Sound),
                Setting(&SLEEP_TIMER),
                Entry::ScreenOff,
                Open(Self::Inputs),
                Open(Self::System),
            ],
            Self::Picture => {
                let automatic = AUTOMATIC_MODE.is_for(tv.input());
                let mut entries = vec![Setting(&PICTURE_MODE)];
                entries.extend(automatic.then_some(Setting(&AUTOMATIC_MODE)));
                entries.extend([
                    Setting(&BACKLIGHT),
                    Setting(&BRIGHTNESS),
                    Setting(&CONTRAST),
                    Setting(&COLOR),
                    Setting(&TINT),
                    Setting(&SHARPNESS),
                    Setting(&GAME_LOW_LATENCY),
                    Open(Self::Light),
                    Open(Self::Colors),
                    Open(Self::Motion),
                    Open(Self::Noise),
                    Open(Self::Size),
                    Entry::SaveMode,
                    if tv.settings().is_saved_mode(tv.input()) {
                        Open(Self::DeleteMode)
                    } else {
                        Entry::ResetMode
                    },
                ]);
                // It can come and go with the picture, so no other row may be below it.
                entries.extend((!tv.advice().is_empty()).then_some(Open(Self::Advice)));
                entries
            }
            Self::Light => vec![
                Setting(&AUTO_BRIGHTNESS),
                Setting(&LOCAL_DIMMING),
                Setting(&BLACK_DETAIL),
                Setting(&GAMMA),
            ],
            Self::Colors => vec![
                Setting(&COLOR_TEMPERATURE),
                Setting(&COLOR_SPACE),
                Open(Self::WhiteBalance),
                Open(Self::Points),
                Open(Self::ColorTuner),
                Entry::ResetTuner,
            ],
            Self::Points => (0..POINTS.len()).map(Self::Point).map(Open).collect(),
            Self::ColorTuner => (0..COLORS.len()).map(Self::Color).map(Open).collect(),
            Self::WhiteBalance | Self::Point(_) | Self::Color(_) => {
                self.tuned().iter().map(Setting).collect()
            }
            Self::Motion => vec![
                Setting(&REDUCE_JUDDER),
                Setting(&REDUCE_MOTION_BLUR),
                Setting(&CLEAR_ACTION),
                Setting(&FILM_MODE),
            ],
            Self::Noise => vec![Setting(&SIGNAL_NOISE), Setting(&BLOCK_NOISE)],
            Self::Size => SIZE.map(Setting).to_vec(),
            Self::Advice => {
                let advice = tv.advice().into_iter().map(Entry::Advice);
                let mut entries: Vec<_> = advice.collect();
                if entries.is_empty() {
                    entries.push(Entry::NoAdvice);
                }
                entries
            }
            Self::DeleteMode => vec![Entry::Leave, Entry::DeleteMode],
            Self::Sound => vec![
                Setting(&AUDIO_MODE),
                Open(Self::Equalizer),
                Setting(&VOLUME_LEVELING),
                Setting(&SURROUND_SOUND),
                Setting(&BALANCE),
                Setting(&LIP_SYNC),
                Setting(&SPEAKERS),
                Setting(&CEC),
                Setting(&ANALOG_AUDIO_OUT),
                Setting(&DIGITAL_AUDIO_OUT),
                Setting(&VOLUME_CONTROL_DISPLAY),
            ],
            Self::Equalizer => BANDS.map(Setting).to_vec(),
            Self::Inputs => {
                let inputs = Input::ALL.map(|input| Open(Self::Input(input)));
                let more = [Setting(&CEC), Open(Self::Locks)];
                inputs.into_iter().chain(more).collect()
            }
            Self::Input(input) => {
                let settings = [&FULL_COLOR, &HIDE_INPUT].into_iter();
                let settings = settings.filter(|setting| setting.is_for(input));
                let rows = settings.map(|setting| Entry::Setting(setting, input));
                std::iter::once(Entry::InputName(input))
                    .chain(rows)
                    .collect()
            }
            Self::AddPhone { first } => SetupRow::entries(first, tv),
            Self::System => {
                let parts = [&NETWORK, &PHONE_CONTROL, &BLUETOOTH].into_iter();
                let mut entries: Vec<_> = parts.filter_map(|part| program(part, tv)).collect();
                let has_apps = !Self::Apps.entries(tv).is_empty();
                entries.extend(has_apps.then_some(Open(Self::Apps)));
                entries.extend([Open(Self::Time), Open(Self::Power)]);
                entries.extend(program(&SOFTWARE_UPDATE, tv));
                entries.push(Open(Self::About));
                entries
            }
            Self::Apps => {
                let parts = tv.parts().iter().filter(|part| !APART.contains(part));
                let desktop = Open(Self::Desktop(desktop::Sheet::Main));
                let desktop = tv.desktop().has_program.then_some(desktop);
                let web = Open(Self::WebApps(web_apps::Sheet::Main));
                parts
                    .map(|part| Open(Self::Part(part)))
                    .chain(tv.has_web_engine().then_some(web))
                    .chain(desktop)
                    .collect()
            }
            Self::Power => vec![
                Setting(&POWER_MODE),
                Setting(&AUTO_POWER_OFF),
                Setting(&POWER_INDICATOR),
                Entry::Restart,
            ],
            // The language comes first, for somebody who cannot read the others.
            Self::Time => vec![
                Setting(&LANGUAGE),
                Setting(&AUTOMATIC_TIME),
                Open(Self::Parts),
                Setting(&DAYLIGHT_SAVINGS),
                Setting(&TIME_FORMAT),
                Open(Self::Date(Draft::new(tv))),
            ],
            Self::Parts => time::parts(tv),
            Self::Zones(part) => time::zones(part, tv),
            Self::Date(draft) => date::rows(draft),
            Self::DateValues(draft, unit) => date::values(draft, unit),
            Self::Radio(sheet) => sheet.entries(tv),
            Self::Part(setting) if *setting == BLUETOOTH => {
                let mut rows = vec![Setting(setting)];
                radio::devices(tv, &mut rows);
                rows
            }
            Self::Part(setting) if *setting == PHONE_CONTROL => {
                let mut rows = vec![Open(Self::AddPhone { first: false })];
                rows.extend(self.guest_rows(tv).unwrap_or_default());
                let has_radio = tv.parts().contains(&&BLUETOOTH);
                rows.extend(has_radio.then_some(Setting(&CONTROL_WITHOUT_WIFI)));
                rows.push(Setting(setting));
                rows
            }
            Self::Part(setting) => {
                let switch = (!WITHOUT_SWITCH.contains(&setting)).then_some(Setting(setting));
                let is_cast = *setting == cast::GOOGLE_TERMS;
                let own = cast::ALL
                    .into_iter()
                    .filter(|own| is_cast && *own != setting);
                let own = own.map(Setting);
                let rows = self.guest_rows(tv).unwrap_or_default();
                switch.into_iter().chain(own).chain(rows).collect()
            }
            Self::Guest(_) => self.guest_rows(tv).unwrap_or(vec![Entry::Silent]),
            Self::Desktop(sheet) => sheet.entries(tv),
            Self::WebApps(sheet) => sheet.entries(tv),
            Self::Terms => vec![Entry::Refuse, Entry::Accept],
            Self::Locks if !tv.has_pin() => vec![Entry::NewPin],
            Self::Locks => {
                let inputs = tv.lockable().into_iter().map(Entry::Lock);
                inputs
                    .chain(tv.has_hub().then_some(Entry::LockHub))
                    .chain([Entry::NewPin, Entry::RemovePin])
                    .collect()
            }
            Self::Pin(goal) => vec![Entry::EnterPin(goal), Entry::Leave],
            Self::Audible(format) => vec![Entry::NotHeard(format), Entry::Heard(format)],
            Self::Original => {
                vec![Entry::Leave, Entry::OriginalOnce, Entry::OriginalForGood]
            }
            Self::Reset => vec![Entry::Leave, Entry::ResetEverything],
            Self::About => {
                let mut entries = vec![
                    Entry::TvName,
                    Entry::Version,
                    Entry::Resolution,
                    Entry::SoundFormat,
                ];
                entries.extend(program(&ROOT_ACCESS, tv));
                entries.extend(tv.has_original().then_some(Open(Self::Original)));
                entries.push(Open(Self::Reset));
                entries
            }
            Self::Values(setting, input) => {
                let (lowest, highest) = tv.settings().limits(setting);
                let value = |value| Entry::Value(setting, input, value);
                (lowest..=highest).map(value).collect()
            }
        }
    }
}

impl Place {
    /// The row that has the focus when the page opens: the one with what is chosen, or else
    /// the first.
    pub(super) fn first_row(self, tv: &Tv) -> usize {
        let value = tv.value(&TIME_ZONE);
        let row = match self {
            Self::Parts => PARTS.iter().position(|part| part.values().contains(&value)),
            Self::Zones(part) => PARTS[part].values().position(|known| known == value),
            Self::DateValues(draft, unit) => {
                let chosen = draft.value(unit);
                draft.values(unit).position(|known| known == chosen)
            }
            // Without Phone Control nothing else works there, so its switch is what they need.
            Self::Part(setting) if *setting == PHONE_CONTROL => {
                let is_off = tv.value(setting) == 0;
                Some(if is_off {
                    self.entries(tv).len() - 1
                } else {
                    0
                })
            }
            // The first row switches the program off, and nobody should do so by accident.
            Self::Part(_) => Some(usize::from(self.entries(tv).len() > 1)),
            _ => None,
        };
        row.unwrap_or(0)
    }
}

impl Entry {
    pub(super) fn row(self, tv: &Tv) -> Row {
        let action = |title| (language::say(title).into(), Value::Action);
        let (title, value) = match self {
            Self::Setup(row) => row.row(tv),
            #[cfg(feature = "bluetooth-setup")]
            Self::Code(row) => row.row(),
            Self::Radio(action) => action.row(tv),
            Self::Desktop(action) => action.row(tv),
            Self::WebApps(action) => action.row(tv),
            Self::Open(Place::Reset) => {
                let title = language::say("Reset to Factory Settings").into();
                (title, Value::Page(String::new()))
            }
            Self::Open(place) => (place.title(tv), Value::Page(place.summary(tv))),
            Self::Setting(setting, input) => {
                (language::tell(setting.title), shown(setting, input, tv))
            }
            Self::Value(setting, input, value) => {
                let chosen = tv.value_of(setting, input) == value;
                let word = word(setting, input, value, tv);
                let note = time::note(setting, value, tv);
                (word, Value::Pick { chosen, note })
            }
            Self::Date(draft, unit) => (language::say(unit.title()).into(), draft.row(unit, tv)),
            Self::DateValue(draft, unit, value) => {
                let chosen = draft.value(unit) == value;
                let note = String::new();
                (date::name(unit, value, tv), Value::Pick { chosen, note })
            }
            Self::SetClock(_) => action("Set This Time"),
            Self::ScreenOff => action("Screen Off"),
            Self::SaveMode => action("Save Picture Mode"),
            Self::ResetMode => action("Reset Picture Mode"),
            Self::ResetTuner => action("Reset White and Colors"),
            Self::DeleteMode => action("Delete"),
            Self::InputName(input) => {
                let name = tv.settings().input_name(input).map(Into::into);
                let name = name.unwrap_or_else(|| input.to_string());
                (language::say("Name").into(), Value::Page(name))
            }
            Self::TvName => {
                let name = tv.settings().tv_name().into();
                (language::say("Name of the TV").into(), Value::Page(name))
            }
            Self::Restart => action("Restart"),
            Self::OriginalOnce => action("Start Once"),
            Self::OriginalForGood => action("Start From Now On"),
            Self::ResetEverything => action("Reset"),
            Self::EnterPin(_) => action("Enter PIN"),
            Self::NewPin if tv.has_pin() => action("Change PIN"),
            Self::NewPin => action("Choose a PIN"),
            Self::RemovePin => action("Remove PIN and Locks"),
            Self::LockHub => ("Lumo Hub".into(), Value::Switch(tv.hub_locked())),
            Self::Lock(input) => (input.to_string(), Value::Switch(tv.is_locked(input))),
            Self::Refuse => action("Not Now"),
            Self::Accept => action("Accept"),
            Self::NotHeard(_) => action("No"),
            Self::Heard(_) => action("Yes"),
            Self::Leave => action("Cancel"),
            Self::Silent => {
                let title = language::say("No answer").into();
                (title, Value::Fact(String::new()))
            }
            Self::Advice(advice) => {
                let title = language::say(advice.title()).into();
                (title, Value::Fact(String::new()))
            }
            Self::NoAdvice => {
                let title = language::say("Nothing to Improve").into();
                (title, Value::Fact(String::new()))
            }
            Self::Guest(..) => {
                let title = self.guest_row(tv).map(|row| language::tell(&row.title));
                let value = self.guest_value(tv).map(guest_value);
                (title.unwrap_or_default(), value.unwrap_or(Value::Action))
            }
            Self::Version => {
                let version = concat!("Lumo TV ", env!("CARGO_PKG_VERSION"));
                (language::say("Version").into(), Value::Fact(version.into()))
            }
            Self::Resolution => {
                let none = || language::say("No picture").into();
                let signal = tv.about_picture().unwrap_or_else(none);
                (language::say("Resolution").into(), Value::Fact(signal))
            }
            Self::SoundFormat => {
                let format = tv.sound().map_or("No sound", |sound| sound.format.title());
                let format = language::say(format).into();
                (language::say("Sound Format").into(), Value::Fact(format))
            }
        };
        Row {
            title,
            value,
            works: self.obstacle(tv).is_none(),
        }
    }

    /// Why it has no effect at the moment.
    pub(super) fn obstacle(self, tv: &Tv) -> Option<Cow<'static, str>> {
        let own = match self {
            Self::Guest(..) => {
                let obstacle = self.guest_row(tv).map(|row| row.obstacle.clone());
                return obstacle.filter(|why| !why.is_empty()).map(Into::into);
            }
            Self::Setup(row) => row.obstacle(tv),
            #[cfg(feature = "bluetooth-setup")]
            Self::Code(row) => row.obstacle(tv),
            Self::Radio(action) => action.obstacle(tv),
            Self::Desktop(action) => action.obstacle(tv),
            Self::WebApps(action) => action.obstacle(tv),
            // A phone can come without a network, and Add a Phone leads to one.
            Self::Open(Place::Part(setting)) if *setting == PHONE_CONTROL => None,
            Self::Open(Place::Part(setting)) => tv.obstacle(setting),
            Self::Open(Place::AddPhone { .. }) if tv.value(&PHONE_CONTROL) == 0 => {
                Some("Phone Control is off. Turn it on first.")
            }
            Self::Setting(setting, _) => tv.obstacle(setting),
            Self::Open(Place::Date(_)) | Self::SetClock(_) => date::obstacle(tv),
            Self::Open(Place::Size) => tv.obstacle(SIZE[0]),
            Self::Open(Place::Equalizer) => tv.obstacle(BANDS[0]),
            Self::SaveMode if !tv.settings().can_save_mode() => {
                Some("There is no room for one more. Delete another one first.")
            }
            Self::ResetMode if !tv.settings().is_changed_mode(tv.input()) => {
                Some("This picture mode has its usual values.")
            }
            Self::EnterPin(_) if tv.takes_no_pin() => {
                Some("The PIN was wrong too often. Wait a while, then try again.")
            }
            Self::Lock(input) if !tv.is_locked(input) && tv.is_last_open(input) => {
                Some("One of the sockets stays open, so that the TV has something to show.")
            }
            Self::ResetTuner if !tv.settings().is_tuned(tv.input()) => {
                Some("Nobody has tuned this picture mode.")
            }
            _ => None,
        };
        own.map(Into::into)
    }

    /// What a person has to know about it at the moment, in the language of the screen.
    pub(super) fn help(self, tv: &Tv) -> Cow<'static, str> {
        match (self.obstacle(tv), self) {
            (Some(why), _) => language::explain(why),
            (None, Self::Value(setting, _, value)) if *setting == TIME_ZONE => {
                time::about_zone(value)
            }
            (None, Self::Open(Place::Zones(part))) => language::place(PARTS[part].about).into(),
            // Two sentences of their own, and both are in the right language already.
            #[cfg(feature = "bluetooth-setup")]
            (None, Self::Code(row)) => row.help(tv).into(),
            (None, _) => language::explain(self.purpose(tv)),
        }
    }

    /// What it is for.
    pub(super) fn purpose(self, tv: &Tv) -> Cow<'static, str> {
        let own = match self {
            Self::Guest(..) => {
                let help = self.guest_row(tv).map(|row| row.help.clone());
                return help.unwrap_or_default().into();
            }
            Self::Silent => "This part of Lumo does not answer at the moment.",
            Self::Open(Place::Advice) => {
                "What to change at the device or its cable, so that this picture gets better."
            }
            Self::Advice(advice) => advice.reason(),
            Self::NoAdvice => "Lumo knows nothing that would make this picture better.",
            Self::Value(setting, _, value) if *setting == TIME_ZONE => {
                return time::about_zone(value);
            }
            Self::Setup(row) => row.help(tv),
            #[cfg(feature = "bluetooth-setup")]
            Self::Code(row) => return row.help(tv).into(),
            Self::Radio(action) => action.help(tv),
            Self::Desktop(action) => action.help(tv),
            Self::WebApps(action) => return action.help(tv),
            Self::Open(Place::AddPhone { .. }) => "Connects a phone with Lumo Remote to this TV.",
            Self::Open(Place::Part(setting)) if *setting == PHONE_CONTROL => {
                "Add a phone, remove a lost one, and choose who else may control the TV."
            }
            Self::Open(Place::Part(setting)) => setting.help,
            Self::Open(Place::Apps) => "What Lumo adds to the TV. Each one has its own switch.",
            Self::Open(Place::Power) => "How the TV goes on and off, its light, and a restart.",
            Self::Open(Place::About) => "The name of the TV, its version, and how to reset it.",
            Self::Open(Place::Desktop(_)) => {
                "Install or remove Desktop, and choose what its browser may reach."
            }
            Self::Open(Place::WebApps(web_apps::Sheet::Main)) => {
                "Install apps from the Internet or a USB drive, update, turn off or remove them."
            }
            Self::Open(Place::WebApps(_)) => {
                "Who made this app and what it may reach. Update it, turn it off or remove it."
            }
            Self::Open(Place::Time) => "The language of the TV, its time zone and its clock.",
            Self::Open(Place::Parts) => TIME_ZONE.help,
            Self::Open(Place::Zones(part)) => PARTS[part].about,
            Self::Open(Place::Date(_)) => "The date and the time, by hand.",
            Self::Date(..) | Self::DateValue(..) => {
                "Nothing changes before you choose Set This Time."
            }
            Self::SetClock(draft) => {
                let time = draft.shown().time(tv.value(&TIME_FORMAT) != 0);
                return format!("Choose this when another clock changes to {time}.").into();
            }
            Self::Setting(setting, _) if *setting == BACKLIGHT && tv.settings().are_for_hdr() => {
                "How bright this HDR picture is. At 50 it has the light that it was made with, \
                 as far as the screen can."
            }
            Self::Setting(setting, input) if *setting == AUTOMATIC_MODE => {
                match tv.settings().chosen_for(input) {
                    Some(Purpose::Film) => {
                        "This is a film, so it has natural colors and no added motion."
                    }
                    Some(Purpose::Game) => {
                        "This comes from a game or a console, so it gets to the screen without delay."
                    }
                    Some(Purpose::Computer) => {
                        "Such a picture comes from a computer, so every pixel stays sharp."
                    }
                    Some(Purpose::Any) | None => setting.help,
                }
            }
            Self::Setting(setting, _) | Self::Value(setting, ..) => setting.help,
            Self::ScreenOff => "Only the sound stays. Any key brings the picture back.",
            Self::SaveMode => {
                "Makes a mode of your own with the present values, for all inputs. The old \
                 one stays."
            }
            Self::ResetMode => "Gives this picture mode its usual values again.",
            Self::ResetTuner => {
                "Takes back all changes on the last three pages, for this picture mode."
            }
            Self::Open(Place::WhiteBalance) => {
                "How strong red, green and blue are, so that white is white and gray is gray."
            }
            Self::Open(Place::Points) => {
                "The same for every brightness by itself. You need an instrument for this."
            }
            Self::Open(Place::ColorTuner) => {
                "Hue, saturation and brightness of six colors, each by itself."
            }
            Self::Open(Place::Point(_)) => {
                "Red, green and blue where the picture has this brightness."
            }
            Self::Open(Place::Color(_)) => "Hue, saturation and brightness of this color.",
            Self::DeleteMode | Self::Open(Place::DeleteMode) => {
                "Inputs with this mode get the one that it was made from."
            }
            Self::InputName(_) => "The list of the inputs and phones show this name.",
            Self::TvName => "Phones and other devices find the TV by this name.",
            Self::Open(Place::Size) => "They count for this input, with every picture mode.",
            Self::Open(Place::Equalizer) => {
                "How loud five parts of the sound are, from the deepest to the highest."
            }
            Self::Restart => {
                "Switches the TV off and on again, which helps if something hangs. All settings \
                 stay."
            }
            Self::Open(Place::Original) => {
                "The system that came with this TV, with its apps and the built-in Chromecast. \
                 Nothing of it is lost."
            }
            Self::OriginalOnce => {
                "Restarts the TV with it. Lumo is back after standby in Eco Mode, or after \
                 unplugging the TV."
            }
            Self::OriginalForGood => {
                "Restarts the TV with it, and it stays. Only a login over the network can bring \
                 Lumo back."
            }
            Self::Refuse => {
                "Chromecast is Google's software and needs your yes to Google's terms. Until then \
                 nothing goes to Google."
            }
            Self::Accept => {
                "This accepts Google's Terms of Service and Privacy Policy: \
                 policies.google.com/terms and /privacy."
            }
            Self::Open(Place::Locks) => {
                "Which inputs open only with a PIN, for example for children."
            }
            Self::EnterPin(Goal::Show(_) | Goal::Hub) => {
                "This input opens with the PIN. It stays open until you choose another one or \
                 switch the TV off."
            }
            Self::EnterPin(_) => "This needs the PIN of the locked inputs.",
            Self::NewPin => {
                "4 to 8 digits. If you forget them, only a login over the network can remove \
                 them."
            }
            Self::RemovePin => "All inputs are open again.",
            Self::Lock(_) | Self::LockHub => {
                "A locked input opens with the PIN, and closes with the next input or when the TV \
                 goes off."
            }
            Self::NotHeard(format) => {
                return format!(
                    "The TV stops sending {format}. A device that cannot play it is silent or \
                     makes a noise."
                )
                .into();
            }
            Self::Heard(format) => {
                return format!("Keeps {format}. The TV does not ask again.").into();
            }
            Self::Leave => "Everything stays as it is.",
            Self::ResetEverything | Self::Open(Place::Reset) => {
                "Deletes all settings, Web apps, sign-ins, Wi-Fi networks and paired devices. \
                 The TV restarts. This cannot be undone."
            }
            _ => "",
        };
        own.into()
    }
}

impl Place {
    /// What is set on the page, for the row that opens it.
    fn summary(self, tv: &Tv) -> String {
        match self {
            Self::Input(input) => tv.shown_name(input).unwrap_or_default(),
            Self::Advice => tv.advice().len().to_string(),
            // The page is long, and this is at its end.
            Self::Picture if !tv.advice().is_empty() => language::say("Tips").into(),
            Self::Locks => {
                let inputs = tv.lockable().into_iter();
                match inputs.filter(|input| tv.is_locked(*input)).count()
                    + usize::from(tv.has_hub() && tv.hub_locked())
                {
                    0 => language::say("None").into(),
                    count => count.to_string(),
                }
            }
            Self::Power => word(&POWER_MODE, tv.input(), tv.value(&POWER_MODE), tv),
            // Without a zone there is no time, so that is what the page is for first. The time
            // itself is above every page.
            Self::Time if tv.value(&TIME_ZONE) != 0 => {
                word(&LANGUAGE, tv.input(), tv.value(&LANGUAGE), tv)
            }
            Self::Time | Self::Parts => {
                let zone = tv.value(&TIME_ZONE);
                word(&TIME_ZONE, tv.input(), zone, tv)
            }
            Self::Zones(part) => time::part_summary(part, tv).into(),
            Self::WebApps(sheet) => sheet.summary(tv),
            Self::Part(setting) => {
                let page = self.guest(tv).and_then(|number| tv.guests().page(number));
                let summary = match page.map(|page| page.summary.as_str()) {
                    _ if !runs(setting, tv) => "Off",
                    // Only its program knows whether it is on, or there is nothing to say.
                    None | Some("") if WITHOUT_SWITCH.contains(&setting) => "",
                    None | Some("") => "On",
                    Some(summary) => summary,
                };
                language::tell(summary)
            }
            _ => {
                let changed = |setting| tv.settings().is_changed(setting, tv.input());
                let changed = self.tuned().iter().any(changed);
                if changed {
                    language::say("Changed")
                } else {
                    ""
                }
                .into()
            }
        }
    }

    /// The settings of `calibration` on this page and on those that it opens.
    fn tuned(self) -> &'static [Setting] {
        match self {
            Self::WhiteBalance => WHITE.as_flattened(),
            Self::Points => POINTS.as_flattened(),
            Self::Point(place) => &POINTS[place],
            Self::ColorTuner => COLORS.as_flattened(),
            Self::Color(place) => &COLORS[place],
            _ => &[],
        }
    }
}

/// The row for the page of this program, if it is on this TV.
fn program(part: &'static Setting, tv: &Tv) -> Option<Entry> {
    let is_there = tv.parts().contains(&part);
    is_there.then_some(Entry::Open(Place::Part(part)))
}

/// The word for a value, in the language of the screen.
fn word(setting: &'static Setting, input: Input, value: i16, tv: &Tv) -> String {
    let word = || tv.settings().word(setting, input, value);
    match setting.kind {
        Kind::Mode => mode_word(&word()),
        // Each of these is in its own language.
        _ if *setting == LANGUAGE => word(),
        _ if *setting == TIME_ZONE => match usize::try_from(value).ok() {
            Some(place) if place > 0 => zones::NAMES
                .get(place)
                .map_or("", |zone| language::place(zone))
                .into(),
            _ => language::tell(&word()),
        },
        _ => language::tell(&word()),
    }
}

/// A value as the page shows it.
fn shown(setting: &'static Setting, input: Input, tv: &Tv) -> Value {
    let value = tv.value_of(setting, input);
    let (lowest, highest) = tv.settings().limits(setting);
    match setting.kind {
        Kind::Switch => Value::Switch(value != 0),
        Kind::Level(..) => Value::Level {
            value,
            lowest,
            highest,
        },
        Kind::Choice(_) | Kind::Mode => Value::Choice {
            name: word(setting, input, value, tv),
            place: value as usize,
            count: highest as usize + 1,
        },
    }
}
