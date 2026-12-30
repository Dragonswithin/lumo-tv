// SPDX-License-Identifier: GPL-2.0-or-later
//! The settings as the menu and the phones have them.
//!
//! `Tv::value` and `Tv::change` are the one way to every setting. They know the special
//! cases: the input and the volume also change what the TV is doing, and the sleep timer
//! and Mute count for one evening only, so they have no line in `Settings`. While a sound
//! bar plays, the volume and Mute belong to it.
use super::{Order, Tv};
use crate::input::{Input, Path};
use crate::language::{self, Language};
use crate::settings::cast::{GOOGLE_TERMS, WAKE_FOR_CASTS};
use crate::settings::general::{
    CURRENT_INPUT, FULL_COLOR, HUB, LANGUAGE, MUTE, NETWORK, PHONE_CONTROL, PLAYER, POWER_MODE,
    SLEEP_TIMER, VOLUME,
};
use crate::settings::modes::{Refused, USUAL};
use crate::settings::picture::SIGNAL_NOISE;
use crate::settings::time::{DAYLIGHT_SAVINGS, TIME_ZONE};
use crate::settings::{Setting, TV_NAME, desktop, picture, sound};
use crate::sound_bar::Wish;
use crate::text::NAME;
use std::time::{Duration, Instant};

/// How long the TV says why it has changed a setting by itself. The picture has just come after
/// many seconds, and nobody reads anything else first.
const REASON_STAYS: Duration = Duration::from_secs(10);

impl Tv {
    /// The value of a setting for the present input.
    pub fn value(&self, setting: &Setting) -> i16 {
        match setting {
            // During automatic Cast the saved input still belongs to the
            // viewer. Report the source currently shown, even then.
            _ if *setting == CURRENT_INPUT => i16::from(self.input.number()) - 1,
            _ if *setting == SLEEP_TIMER => self.timers.sleep(),
            _ if *setting == MUTE => self.level().muted.into(),
            _ if *setting == VOLUME => {
                let volume = self.level().volume;
                volume.unwrap_or_else(|| self.volume()).into()
            }
            _ => self.settings.value(setting, self.input),
        }
    }

    /// The value of a setting for any input.
    pub fn value_of(&self, setting: &Setting, input: Input) -> i16 {
        if input == self.input {
            return self.value(setting);
        }
        self.settings.value(setting, input)
    }

    /// Change a setting for any input.
    pub fn change_of(
        &mut self,
        setting: &Setting,
        input: Input,
        value: i16,
        now: Instant,
    ) -> Option<Order> {
        if *setting == FULL_COLOR {
            // Even the same value can be news: from now on it is somebody's choice.
            let before = self.promise();
            self.settings.set(setting, input, value);
            return (self.promise() != before).then_some(Order::Cards);
        }
        if input == self.input {
            return self.change(setting, value, now);
        }
        // Nothing of this is on the screen.
        self.settings.set_elsewhere(setting, input, value);
        if *setting == crate::settings::general::HIDE_INPUT {
            self.refresh_hub(now);
        }
        None
    }

    /// The chips have a picture of this input, but only without full color, see `cable`. The
    /// setting says so from now on. Somebody with a better cable can turn it on again.
    pub fn give_up_full_color(&mut self, input: Input, now: Instant) -> Option<Order> {
        // Somebody can have turned it on in the same moment. The chips hear about that next.
        if self.settings.has_full_color_by_hand(input) {
            return None;
        }
        let order = self.change_of(&FULL_COLOR, input, 0, now)?;
        let title = FULL_COLOR.title;
        let text =
            format!("The cable or the device at {input} cannot do {title}, so it is off now.");
        self.say_for(REASON_STAYS, &text, now);
        Some(order)
    }

    /// The device at this input sends, and no picture comes. Full color can be the reason, but
    /// somebody has turned it on, so it stays on and the TV only says what can help.
    pub fn doubt_full_color(&mut self, input: Input, now: Instant) {
        let title = FULL_COLOR.title;
        let text = format!(
            "No picture from {input}. If the cable cannot do {title}, turn it off in the menu."
        );
        self.say_for(REASON_STAYS, &text, now);
    }

    /// Change a setting for the present input. A value outside of its limits becomes the
    /// nearest one inside.
    pub fn change(&mut self, setting: &Setting, value: i16, now: Instant) -> Option<Order> {
        let (lowest, highest) = self.settings.limits(setting);
        let value = value.clamp(lowest, highest);
        if *setting == CURRENT_INPUT {
            return Input::at(value).and_then(|input| self.choose_input(input, now));
        }
        if *setting == SLEEP_TIMER {
            self.timers.set_sleep(value, now);
            return None;
        }
        if self.sound_bar_plays() && [&VOLUME, &MUTE].contains(&setting) {
            let wish = match *setting == MUTE {
                true => Wish::Mute(value != 0),
                false => Wish::Volume(value as u8),
            };
            self.wish(wish, now);
            return None;
        }
        if *setting == MUTE {
            self.muted = value != 0;
            return Some(Order::Volume);
        }
        if *setting == sound::DIGITAL_AUDIO_OUT && value != self.value(setting) {
            // Somebody may have connected another device.
            self.settings.forget_heard();
        }
        if *setting == NETWORK && value != self.value(setting) {
            // A visit's permission to use the network is fixed on entry.
            self.close_player();
        }
        self.settings.set(setting, self.input, value);
        if *setting == desktop::INTERNET && value == 0 {
            self.settings.set(&desktop::HOME_NETWORK, self.input, 0);
        }
        if *setting == HUB || *setting == crate::settings::general::HIDE_INPUT {
            self.check_hub(now);
        }
        if *setting == PLAYER || *setting == NETWORK {
            self.check_player();
        }
        if (*setting == GOOGLE_TERMS || *setting == NETWORK) && value == 0 {
            self.forget_receiver();
            if self.input == Input::CAST {
                return self.cast_switched_off(*setting == NETWORK, now);
            }
        }
        if *setting == VOLUME {
            Some(Order::Volume)
        } else if picture::all().any(|known| known == setting) {
            Some(Order::Look)
        } else {
            sound::ALL.contains(&setting).then_some(Order::Tone)
        }
    }

    /// This is `worker::News::FilterRests`.
    pub fn noise_filter_rests(&mut self, rests: bool) {
        self.filter_rests = rests;
    }

    /// Why a setting has no effect at the moment.
    pub fn obstacle(&self, setting: &Setting) -> Option<&'static str> {
        if *setting == PHONE_CONTROL && self.value(&NETWORK) == 0 && !self.remote_requested() {
            return Some("Phones reach the TV over the network, which is off.");
        }
        if *setting == GOOGLE_TERMS && self.value(&NETWORK) == 0 {
            return Some("Chromecast needs the network, which is off.");
        }
        if *setting == WAKE_FOR_CASTS && self.value(&POWER_MODE) == 0 {
            return Some(
                "Only with Quick Start, see Power Mode. In Eco Mode no cast reaches a TV that is off.",
            );
        }
        if *setting == desktop::HOME_NETWORK && self.value(&desktop::INTERNET) == 0 {
            return Some("Only together with Internet, which is off.");
        }
        if *setting == DAYLIGHT_SAVINGS && self.value(&TIME_ZONE) == 0 {
            return Some("The time zone has to be set first.");
        }
        if *setting == VOLUME && self.level().volume.is_none() {
            return Some("The sound bar does not say how loud it is. The keys still work.");
        }
        if *setting == SIGNAL_NOISE && self.filter_rests {
            return Some("This movie is so large that it needs the memory for itself.");
        }
        picture::obstacle(setting, &self.settings, self.input, self.signal)
            .or_else(|| sound::obstacle(setting, &self.settings, self.sound_bar_plays()))
    }

    /// What is at an input: the name that somebody gave it, or else the one that the device there
    /// has for itself. It always stands next to the name of the socket.
    pub(crate) fn name_of(&self, input: Input) -> Option<&str> {
        let given = self.settings.input_name(input);
        let given = given.map(|name| without_socket(name, input));
        let given = given.filter(|name| !name.is_empty());
        given.or_else(|| self.players.name_at(input))
    }

    /// The same for the screen. `None` if the TV does not have the letters for it.
    pub(crate) fn shown_name(&self, input: Input) -> Option<String> {
        NAME.name(self.name_of(input)?)
    }

    /// What the screen speaks.
    pub fn language(&self) -> Language {
        let chosen = usize::try_from(self.value(&LANGUAGE)).ok();
        let known = chosen.and_then(|place| Language::ALL.get(place));
        known.copied().unwrap_or_default()
    }

    /// The name of the TV, or its first one if the TV does not have the letters.
    pub(crate) fn own_name(&self) -> String {
        let name = NAME.name(self.settings.tv_name());
        name.unwrap_or_else(|| TV_NAME.into())
    }

    /// The size, the rate and the kind of light of the picture, in the words that people know.
    pub(crate) fn about_picture(&self) -> Option<String> {
        self.signal.map(|signal| match self.input.path() {
            Path::Inside => signal.movie_name(),
            _ => signal.to_string(),
        })
    }

    /// The input and either its picture mode or the picture that it sends. An HDR picture has
    /// other values of the same mode, so that is told, too.
    pub(crate) fn about_input(&self, mode: bool) -> String {
        let input = self.shown_name(self.input);
        let input = input.unwrap_or_else(|| self.input.to_string());
        let more = if mode {
            let mode = mode_word(&self.settings.mode_title(self.input));
            let hdr = self.settings.are_for_hdr();
            Some(if hdr {
                language::tell(&format!("{mode} for HDR"))
            } else {
                mode
            })
        } else {
            self.about_picture()
        };
        more.map_or(input.clone(), |more| format!("{input} \u{b7} {more}"))
    }

    /// Turn the screen off or on again.
    pub(crate) fn listen(&mut self, now: Instant) -> Option<Order> {
        // A phone cannot finish pairing against a prompt the owner put away.
        self.pin = None;
        self.set_listening(!self.listening, now);
        Some(Order::Screen(!self.listening))
    }

    /// Name an input for the list of all inputs and for the phones.
    pub(crate) fn name_input(&mut self, input: Input, name: &str) {
        self.settings.name_input(input, name);
    }

    /// Name the TV for the home network.
    pub(crate) fn name_tv(&mut self, name: &str) {
        self.settings.name_tv(name);
    }

    /// Make a picture mode with this name from the present one, and choose it.
    pub(crate) fn save_mode(&mut self, name: &str) -> Result<Order, Refused> {
        self.settings.save_mode(self.input, name)?;
        Ok(Order::Look)
    }

    /// Give the present picture mode its usual values again.
    pub(crate) fn reset_mode(&mut self) -> Option<Order> {
        self.settings.reset_mode(self.input);
        Some(Order::Look)
    }

    /// Give the white balance and the color tuner of the present picture mode their usual
    /// values again.
    pub(crate) fn reset_tuner(&mut self) -> Option<Order> {
        self.settings.reset_tuner(self.input);
        Some(Order::Look)
    }

    /// Delete the present picture mode, which a person has saved.
    pub(crate) fn delete_mode(&mut self) -> Option<Order> {
        self.settings.delete_mode(self.input);
        Some(Order::Look)
    }
}

/// A picture mode in the language of the screen. One that a person has saved keeps its name,
/// which is never that of a usual one.
pub(crate) fn mode_word(title: &str) -> String {
    let name = title.trim_end_matches('*');
    match USUAL.iter().find(|usual| **usual == name) {
        Some(usual) => format!("{}{}", language::say(usual), &title[name.len()..]),
        None => title.into(),
    }
}

/// What a name says besides its socket. Many people begin with that, as in "HDMI-1 Player",
/// because other systems show the name alone. In the row of the inputs the socket is above it.
fn without_socket(name: &str, input: Input) -> &str {
    let number = input.number().to_string();
    let rest = name
        .split_at_checked("HDMI".len())
        .filter(|(start, _)| start.eq_ignore_ascii_case("HDMI"))
        .and_then(|(_, rest)| rest.trim_start_matches([' ', '-']).strip_prefix(&number))
        // "HDMI 4K Box" is about something else.
        .filter(|rest| !rest.starts_with(char::is_alphanumeric));
    rest.map_or(name, |rest| rest.trim_start_matches([' ', '-', ':', ',']))
}
