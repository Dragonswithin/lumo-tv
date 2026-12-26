// SPDX-License-Identifier: GPL-2.0-or-later
//! What is on the pages of the menu.
//!
//! A `Place` is a page and an `Entry` is a row. Both only name things. Titles, values and
//! words of help come from the present state of `Tv` for each picture, so a page cannot be
//! out of date. What the keys do there is the work of `Menu`.
//!
//! Each of Lumo's other programs has a page that begins with its switch. All that follows
//! comes from the program itself, see `visit`. The one of `ROOT_ACCESS` brings the switch, too. The time zones are in `time`, and `date` has
//! what sets the clock by hand.
use super::date::{self, Draft, Unit};
use super::time;
use super::visit::{guest_value, runs};
use crate::clock::zones::PARTS;
use crate::input::Input;
use crate::look::tuner;
use crate::settings::calibration::{COLOR_NAMES, COLORS, POINTS, WHITE};
use crate::settings::cast;
use crate::settings::general::{
    AUTO_POWER_OFF, FULL_COLOR, HIDE_INPUT, POWER_INDICATOR, POWER_MODE, ROOT_ACCESS, SLEEP_TIMER,
    VOLUME_CONTROL_DISPLAY,
};
use crate::settings::picture::{
    AUTO_BRIGHTNESS, BACKLIGHT, BLACK_DETAIL, BLOCK_NOISE, BRIGHTNESS, CLEAR_ACTION, COLOR,
    COLOR_SPACE, COLOR_TEMPERATURE, CONTRAST, FILM_MODE, GAME_LOW_LATENCY, GAMMA, LOCAL_DIMMING,
    PICTURE_MODE, REDUCE_JUDDER, REDUCE_MOTION_BLUR, SHARPNESS, SIGNAL_NOISE, SIZE, TINT,
};
use crate::settings::sound::{
    ANALOG_AUDIO_OUT, AUDIO_MODE, BALANCE, BANDS, CEC, DIGITAL_AUDIO_OUT, LIP_SYNC, SPEAKERS,
    SURROUND_SOUND, VOLUME_LEVELING,
};
use crate::settings::time::{AUTOMATIC_TIME, DAYLIGHT_SAVINGS, TIME_FORMAT, TIME_ZONE};
use crate::settings::{Kind, Scope, Setting};
use crate::tv::Tv;
use crate::view::{Row, Value};
use std::borrow::Cow;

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
    DeleteMode,
    Sound,
    Equalizer,
    Inputs,
    Input(Input),
    System,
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
    /// Google's terms, which come before the first use of Chromecast.
    Terms,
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
    /// The answers to `Place::Terms`.
    Refuse,
    Accept,
    /// Go back to the page before.
    Leave,
    /// A row of a page in `guests`, by the numbers of both.
    Guest(usize, usize),
    /// Its program does not answer.
    Silent,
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
            Self::DeleteMode => "Delete Picture Mode",
            Self::Sound => "Sound",
            Self::Equalizer => "Equalizer",
            Self::Inputs => "Inputs",
            Self::Input(input) => return input.to_string(),
            Self::System => "System",
            Self::Time => "Time",
            Self::Parts => TIME_ZONE.title,
            Self::Zones(part) => PARTS[part].name,
            Self::Date(_) => "Set the Clock",
            Self::DateValues(_, unit) => unit.title(),
            Self::Part(setting) => setting.title,
            Self::Guest(number) => match tv.guests().page(number) {
                Some(page) => return page.title.clone(),
                None => tv.guests().part(number).title,
            },
            Self::Terms => "Use Chromecast?",
            Self::Original => "Original System",
            Self::Reset => "Reset This TV?",
            Self::About => "System Information",
            Self::Values(setting, _) => setting.title,
        };
        title.into()
    }

    /// What the page is about, below its title: an input, or the TV with its name.
    pub(super) fn about(self, tv: &Tv) -> String {
        match self {
            Self::Main => tv.about_input(false),
            Self::Part(_) | Self::Guest(_) => {
                let page = self.guest(tv).and_then(|number| tv.guests().page(number));
                let about = page.map(|page| page.about.clone());
                let about = about.filter(|about| !about.is_empty());
                about.unwrap_or_else(|| tv.own_name())
            }
            Self::Time => tv.date(),
            Self::Date(draft) | Self::DateValues(draft, _) => draft.shown().date(),
            Self::Sound
            | Self::Equalizer
            | Self::System
            | Self::Parts
            | Self::Zones(_)
            | Self::Terms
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
            Self::Picture => vec![
                Setting(&PICTURE_MODE),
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
            ],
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
                inputs.into_iter().chain([Setting(&CEC)]).collect()
            }
            Self::Input(input) => {
                let settings = [&FULL_COLOR, &HIDE_INPUT].into_iter();
                let settings = settings.filter(|setting| setting.is_for(input));
                let rows = settings.map(|setting| Entry::Setting(setting, input));
                std::iter::once(Entry::InputName(input))
                    .chain(rows)
                    .collect()
            }
            Self::System => {
                let parts = tv.parts().iter().map(|part| Open(Self::Part(part)));
                let mut entries: Vec<_> = parts.collect();
                entries.extend([
                    Entry::TvName,
                    Open(Self::Time),
                    Setting(&POWER_MODE),
                    Setting(&AUTO_POWER_OFF),
                    Setting(&POWER_INDICATOR),
                    Entry::Restart,
                ]);
                entries.extend(tv.has_original().then_some(Open(Self::Original)));
                entries.extend([Open(Self::Reset), Open(Self::About)]);
                entries
            }
            Self::Time => vec![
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
            Self::Part(setting) => {
                let switch = (*setting != ROOT_ACCESS).then_some(Setting(setting));
                let is_cast = *setting == cast::GOOGLE_TERMS;
                let reports = is_cast.then_some(Setting(&cast::GOOGLE_REPORTS));
                let rows = self.guest_rows(tv).unwrap_or_default();
                switch.into_iter().chain(reports).chain(rows).collect()
            }
            Self::Guest(_) => self.guest_rows(tv).unwrap_or(vec![Entry::Silent]),
            Self::Terms => vec![Entry::Refuse, Entry::Accept],
            Self::Original => {
                vec![Entry::Leave, Entry::OriginalOnce, Entry::OriginalForGood]
            }
            Self::Reset => vec![Entry::Leave, Entry::ResetEverything],
            Self::About => vec![Entry::Version, Entry::Resolution, Entry::SoundFormat],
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
            // The first row switches the program off, and nobody should do so by accident.
            Self::Part(_) => Some(usize::from(self.entries(tv).len() > 1)),
            _ => None,
        };
        row.unwrap_or(0)
    }
}

impl Entry {
    pub(super) fn row(self, tv: &Tv) -> Row {
        let action = |title: &str| (title.into(), Value::Action);
        let (title, value) = match self {
            Self::Open(Place::Reset) => {
                let title = "Reset to Factory Settings".into();
                (title, Value::Page(String::new()))
            }
            Self::Open(place) => (place.title(tv), Value::Page(place.summary(tv))),
            Self::Setting(setting, input) => (setting.title.into(), shown(setting, input, tv)),
            Self::Value(setting, input, value) => {
                let chosen = tv.value_of(setting, input) == value;
                let word = tv.settings().word(setting, input, value);
                let note = time::note(setting, value, tv);
                (word, Value::Pick { chosen, note })
            }
            Self::Date(draft, unit) => (unit.title().into(), draft.row(unit, tv)),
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
                ("Name".into(), Value::Page(name))
            }
            Self::TvName => {
                let name = tv.settings().tv_name().into();
                ("Name of the TV".into(), Value::Page(name))
            }
            Self::Restart => action("Restart"),
            Self::OriginalOnce => action("Start Once"),
            Self::OriginalForGood => action("Start From Now On"),
            Self::ResetEverything => action("Reset"),
            Self::Refuse => action("Not Now"),
            Self::Accept => action("Accept"),
            Self::Leave => action("Cancel"),
            Self::Silent => ("No answer".into(), Value::Fact(String::new())),
            Self::Guest(..) => {
                let title = self.guest_row(tv).map(|row| row.title.clone());
                let value = self.guest_value(tv).map(guest_value);
                (title.unwrap_or_default(), value.unwrap_or(Value::Action))
            }
            Self::Version => {
                let version = concat!("Lumo TV ", env!("CARGO_PKG_VERSION"));
                ("Version".into(), Value::Fact(version.into()))
            }
            Self::Resolution => {
                let none = || "No picture".into();
                let signal = tv.signal().map_or_else(none, |signal| signal.to_string());
                ("Resolution".into(), Value::Fact(signal))
            }
            Self::SoundFormat => {
                let format = tv.sound().map_or("No sound", |sound| sound.format.title());
                ("Sound Format".into(), Value::Fact(format.into()))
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
            Self::Open(Place::Part(setting)) => tv.obstacle(setting),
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
            Self::ResetTuner if !tv.settings().is_tuned(tv.input()) => {
                Some("Nobody has tuned this picture mode.")
            }
            _ => None,
        };
        own.map(Into::into)
    }

    /// What a person has to know about it at the moment.
    pub(super) fn help(self, tv: &Tv) -> Cow<'static, str> {
        self.obstacle(tv).unwrap_or_else(|| self.purpose(tv))
    }

    /// What it is for.
    pub(super) fn purpose(self, tv: &Tv) -> Cow<'static, str> {
        let own = match self {
            Self::Guest(..) => {
                let help = self.guest_row(tv).map(|row| row.help.clone());
                return help.unwrap_or_default().into();
            }
            Self::Silent => "This part of Lumo does not answer at the moment.",
            Self::Value(setting, _, value) if *setting == TIME_ZONE => {
                return time::about_zone(value);
            }
            Self::Open(Place::Part(setting)) => setting.help,
            Self::Open(Place::Time) => "What time it is, and how the TV shows it.",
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
            Self::Leave => "Everything stays as it is.",
            Self::ResetEverything | Self::Open(Place::Reset) => {
                "Deletes all settings, names, Wi-Fi networks, and paired phones and assistants. \
                 The TV then starts again. This cannot be undone."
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
            // Without a zone there is no time, so that is what the page is for first.
            Self::Time if tv.value(&TIME_ZONE) != 0 => tv.clock(),
            Self::Time | Self::Parts => {
                let zone = tv.value(&TIME_ZONE);
                tv.settings().word(&TIME_ZONE, tv.input(), zone)
            }
            Self::Zones(part) => time::part_summary(part, tv).into(),
            Self::Part(setting) => {
                let page = self.guest(tv).and_then(|number| tv.guests().page(number));
                match page.map(|page| page.summary.as_str()) {
                    _ if !runs(setting, tv) => "Off",
                    // Only its program knows whether it is on.
                    None if *setting == ROOT_ACCESS => "",
                    None | Some("") => "On",
                    Some(summary) => summary,
                }
                .into()
            }
            _ => {
                let changed = |setting| tv.settings().is_changed(setting, tv.input());
                let changed = self.tuned().iter().any(changed);
                if changed { "Changed" } else { "" }.into()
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
            name: tv.settings().word(setting, input, value),
            place: value as usize,
            count: highest as usize + 1,
        },
    }
}
