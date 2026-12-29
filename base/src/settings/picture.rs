// SPDX-License-Identifier: GPL-2.0-or-later
//! The settings of the picture. What they do in the chips is in `look`, and which modes
//! there are in `modes`. Those for tuning single colors are in `calibration`.
//!
//! `obstacle` says which of them have no effect at the moment. None of them can break the
//! picture, so none is ever locked.
use super::{Kind, Scope, Setting, Settings, Usual, calibration};
use crate::fit::Aspect;
use crate::input::{Input, Path};
use crate::look::{ColorTemperature, Gamma, Level, Range};
use crate::signal::Signal;

/// A part of a `Look` or a `Tone` as a number, in the order of the words for its values.
pub(super) trait Number: Copy {
    fn number(self) -> i16;
    /// Only for numbers within the limits of the setting.
    fn of(number: i16) -> Self;
}

impl Number for u8 {
    fn number(self) -> i16 {
        self.into()
    }
    fn of(number: i16) -> Self {
        number as Self
    }
}

impl Number for i8 {
    fn number(self) -> i16 {
        self.into()
    }
    fn of(number: i16) -> Self {
        number as Self
    }
}

impl Number for bool {
    fn number(self) -> i16 {
        self.into()
    }
    fn of(number: i16) -> Self {
        number != 0
    }
}

macro_rules! in_order {
    ($kind:ident: $($value:ident)*) => {
        impl Number for $kind {
            fn number(self) -> i16 {
                let known = [$(Self::$value),*];
                known.iter().position(|value| *value == self).unwrap_or(0) as i16
            }
            fn of(number: i16) -> Self {
                [$(Self::$value),*][number as usize]
            }
        }
    };
}
pub(super) use in_order;

in_order!(Level: Off Low Medium High);
in_order!(ColorTemperature: Normal Cool Computer);
in_order!(Gamma: G18 G20 G21 G22 G24);
in_order!(Range: Auto Limited Full);
in_order!(Aspect: Normal Stretch Wide Zoom);

/// The way between a setting and the field of a `Look` with this name, or a place in it.
macro_rules! part {
    ($($field:ident).+ $([$place:literal])*) => {
        Usual::Look(
            |look| look.$($field).+$([$place])*.number(),
            |look, value| look.$($field).+$([$place])* = Number::of(value),
        )
    };
}
pub(super) use part;

const PERCENT: Kind = Kind::Level(0, 100);
const TEN: Kind = Kind::Level(0, 10);
/// Steps of a size or a place, see `Fit`.
const STEPS: Kind = Kind::Level(-50, 50);
const LEVELS: Kind = Kind::Choice(&["Off", "Low", "Medium", "High"]);

pub static PICTURE_MODE: Setting = Setting {
    path: "picture/picture_mode",
    title: "Picture Mode",
    help: "A set of values for one purpose. Changes to them count for this input only, \
           unless you save them as a mode of your own.",
    kind: Kind::Mode,
    scope: Scope::Input,
    usual: Usual::Value(0),
};

/// Whether Lumo chooses the mode of an input. It has no line of its own, see `modes`. Most people never
/// look for a picture mode, so this is on until somebody chooses one for that input.
pub static AUTOMATIC_MODE: Setting = Setting {
    path: "lumo/*/automatic_mode",
    title: "Automatic Mode",
    help: "Lumo chooses the picture mode. Films, games and computers get their own. Choosing one \
           yourself turns this off.",
    kind: Kind::Switch,
    scope: Scope::Input,
    usual: Usual::Value(1),
};

pub static AUTO_BRIGHTNESS: Setting = Setting {
    path: "picture/auto_brightness_control",
    title: "Auto Brightness Control",
    help: "Less backlight when the room gets darker. In the dark, Low takes a quarter of it \
           away, Medium half, and High three quarters.",
    kind: LEVELS,
    scope: Scope::Mode,
    usual: part!(auto_brightness),
};

pub static BACKLIGHT: Setting = Setting {
    path: "picture/backlight",
    title: "Backlight",
    help: "How bright the whole screen is. With Auto Brightness Control, this counts for a \
           room by day.",
    kind: PERCENT,
    scope: Scope::Mode,
    usual: part!(backlight),
};

pub static BRIGHTNESS: Setting = Setting {
    path: "picture/brightness",
    title: "Brightness",
    help: "How bright the dark parts are. Raise it if they are all black, and lower it if \
           black looks gray.",
    kind: PERCENT,
    scope: Scope::Mode,
    usual: part!(brightness),
};

pub static CONTRAST: Setting = Setting {
    path: "picture/contrast",
    title: "Contrast",
    help: "How bright the light parts are. Lower it if clouds and snow lose their detail.",
    kind: PERCENT,
    scope: Scope::Mode,
    usual: part!(contrast),
};

pub static COLOR: Setting = Setting {
    path: "picture/color",
    title: "Color",
    help: "How strong the colors are.",
    kind: PERCENT,
    scope: Scope::Mode,
    usual: part!(color),
};

pub static TINT: Setting = Setting {
    path: "picture/tint",
    title: "Tint",
    help: "Moves all colors between red and green. Faces show it best.",
    kind: Kind::Level(-32, 32),
    scope: Scope::Mode,
    usual: part!(tint),
};

pub static SHARPNESS: Setting = Setting {
    path: "picture/sharpness",
    title: "Sharpness",
    help: "How crisp edges look. Too much draws light lines beside them.",
    kind: PERCENT,
    scope: Scope::Mode,
    usual: part!(sharpness),
};

pub static COLOR_TEMPERATURE: Setting = Setting {
    path: "picture/more_picture/color_temperature",
    title: "Color Temperature",
    help: "The color of white. Normal is the one that films are made for. Computer is the \
           bluest.",
    kind: Kind::Choice(&["Normal", "Cool", "Computer"]),
    scope: Scope::Mode,
    usual: part!(color_temperature),
};

pub static BLACK_DETAIL: Setting = Setting {
    path: "picture/more_picture/black_detail",
    title: "Black Detail",
    help: "Makes more visible in dark scenes.",
    kind: LEVELS,
    scope: Scope::Mode,
    usual: part!(black_detail),
};

pub static LOCAL_DIMMING: Setting = Setting {
    path: "picture/more_picture/active_led_zones",
    title: "Local Dimming",
    help: "Dims the backlight behind the dark parts of the picture, so that black is black.",
    kind: Kind::Switch,
    scope: Scope::Mode,
    usual: part!(led_zones),
};

pub static REDUCE_JUDDER: Setting = Setting {
    path: "picture/more_picture/reduce_judder",
    title: "Reduce Judder",
    help: "Adds pictures in between, so that slow movements in films do not stutter.",
    kind: TEN,
    scope: Scope::Mode,
    usual: part!(reduce_judder),
};

pub static REDUCE_MOTION_BLUR: Setting = Setting {
    path: "picture/more_picture/reduce_motion_blur",
    title: "Reduce Motion Blur",
    help: "Adds pictures in between, so that fast things blur less.",
    kind: TEN,
    scope: Scope::Mode,
    usual: part!(reduce_motion_blur),
};

pub static CLEAR_ACTION: Setting = Setting {
    path: "picture/more_picture/clear_action",
    title: "Motion Clarity",
    help: "Turns the backlight off for moments between two pictures. Fast things get \
           sharper and the screen gets darker.",
    kind: Kind::Switch,
    scope: Scope::Mode,
    usual: part!(clear_action),
};

pub static SIGNAL_NOISE: Setting = Setting {
    path: "picture/more_picture/reduce_signal_noise",
    title: "Signal Noise",
    help: "Calms the grain of old and weak recordings.",
    kind: LEVELS,
    scope: Scope::Mode,
    usual: part!(signal_noise),
};

pub static BLOCK_NOISE: Setting = Setting {
    path: "picture/more_picture/reduce_block_noise",
    title: "Block Noise",
    help: "Smooths the little squares of strongly compressed video.",
    kind: LEVELS,
    scope: Scope::Mode,
    usual: part!(block_noise),
};

pub static GAME_LOW_LATENCY: Setting = Setting {
    path: "picture/more_picture/game_low_latency",
    title: "Game Low Latency",
    help: "Shows every picture as early as possible, for games and for work with a mouse.",
    kind: Kind::Switch,
    scope: Scope::Mode,
    usual: part!(low_latency),
};

pub static FILM_MODE: Setting = Setting {
    path: "picture/more_picture/film_mode",
    title: "Film Mode",
    help: "Finds the 24 pictures per second of a film in a faster signal and shows them \
           evenly.",
    kind: Kind::Switch,
    scope: Scope::Mode,
    usual: part!(film_mode),
};

/// The interface has only this name for it, although the TV finds out by itself in which
/// form the colors arrive. What the setting changes is the meaning of the values for black
/// and white: a device that sends RGB uses all of them, and one that sends YCbCr does not.
pub static COLOR_SPACE: Setting = Setting {
    path: "picture/more_picture/color_space",
    title: "Color Space",
    help: "Which black and white the device sends. Auto is right in most cases. Try YCbCr \
           if dark parts are all black, and RGB if black looks gray.",
    kind: Kind::Choice(&["Auto", "YCbCr", "RGB"]),
    // It is a quality of the device and not of a picture mode.
    scope: Scope::Input,
    usual: part!(range),
};

pub static ASPECT_RATIO: Setting = Setting {
    path: "system/aspect_ratio",
    title: "Aspect Ratio",
    help: "Normal leaves the picture as it is. Zoom removes bars above and below it, and \
           Stretch bars at its sides. Wide always fills the screen.",
    kind: Kind::Choice(&["Normal", "Stretch", "Wide", "Zoom"]),
    scope: Scope::Input,
    usual: part!(fit.aspect),
};

pub static HORIZONTAL_SIZE: Setting = Setting {
    path: "devices/*/picture_size/horizontal",
    title: "Horizontal Size",
    help: "Makes the picture wider or narrower. A device may send too much or too little \
           at the sides.",
    kind: STEPS,
    scope: Scope::Input,
    usual: part!(fit.wider),
};

pub static VERTICAL_SIZE: Setting = Setting {
    path: "devices/*/picture_size/vertical",
    title: "Vertical Size",
    help: "Makes the picture higher or lower. A device may send too much or too little \
           above and below.",
    kind: STEPS,
    scope: Scope::Input,
    usual: part!(fit.higher),
};

pub static HORIZONTAL_POSITION: Setting = Setting {
    path: "devices/*/picture_position/horizontal",
    title: "Horizontal Position",
    help: "Moves the picture to the right or to the left.",
    kind: STEPS,
    scope: Scope::Input,
    usual: part!(fit.right),
};

pub static VERTICAL_POSITION: Setting = Setting {
    path: "devices/*/picture_position/vertical",
    title: "Vertical Position",
    help: "Moves the picture up or down.",
    kind: STEPS,
    scope: Scope::Input,
    usual: part!(fit.up),
};

pub static GAMMA: Setting = Setting {
    path: "picture/more_picture/gamma",
    title: "Gamma",
    help: "How dark the middle tones are. Higher numbers suit a dark room.",
    kind: Kind::Choice(&["1.8", "2.0", "2.1", "2.2", "2.4"]),
    scope: Scope::Mode,
    usual: part!(gamma),
};

/// Every setting that changes how the picture looks.
pub fn all() -> impl Iterator<Item = &'static Setting> {
    COMMON.into_iter().chain(calibration::all())
}

/// All of them but those for tuning single colors.
static COMMON: [&Setting; 26] = [
    &PICTURE_MODE,
    &AUTOMATIC_MODE,
    &AUTO_BRIGHTNESS,
    &BACKLIGHT,
    &BRIGHTNESS,
    &CONTRAST,
    &COLOR,
    &TINT,
    &SHARPNESS,
    &COLOR_TEMPERATURE,
    &BLACK_DETAIL,
    &LOCAL_DIMMING,
    &REDUCE_JUDDER,
    &REDUCE_MOTION_BLUR,
    &CLEAR_ACTION,
    &SIGNAL_NOISE,
    &BLOCK_NOISE,
    &GAME_LOW_LATENCY,
    &FILM_MODE,
    &COLOR_SPACE,
    &GAMMA,
    &ASPECT_RATIO,
    &HORIZONTAL_SIZE,
    &VERTICAL_SIZE,
    &HORIZONTAL_POSITION,
    &VERTICAL_POSITION,
];

/// The settings of the size on the screen. Only the picture processor can change that, and
/// the picture of HDMI-5 does not pass through it.
pub const SIZE: [&Setting; 5] = [
    &ASPECT_RATIO,
    &HORIZONTAL_SIZE,
    &VERTICAL_SIZE,
    &HORIZONTAL_POSITION,
    &VERTICAL_POSITION,
];

/// Why a picture setting has no effect at the moment.
pub fn obstacle(
    setting: &Setting,
    settings: &Settings,
    input: Input,
    signal: Option<Signal>,
) -> Option<&'static str> {
    let is_on = |setting| settings.value(setting, input) != 0;
    let is_one_of = |list: &[&Setting]| list.contains(&setting);
    if is_one_of(&[&AUTO_BRIGHTNESS, &CLEAR_ACTION]) && settings.are_for_hdr() {
        Some("An HDR picture needs all the light.")
    } else if is_one_of(&[
        &REDUCE_JUDDER,
        &REDUCE_MOTION_BLUR,
        &SIGNAL_NOISE,
        &BLOCK_NOISE,
    ]) && is_on(&GAME_LOW_LATENCY)
    {
        Some("Game Low Latency leaves no time for this.")
    } else if is_one_of(&[&FILM_MODE]) && signal.is_some_and(|signal| signal.rate > 60) {
        Some("No film hides in more than 60 pictures per second.")
    } else if is_one_of(&SIZE) && input.path() == Path::Converter {
        Some("The picture of HDMI-5 always fills the screen.")
    } else if is_one_of(&SIZE) && input.path() == Path::Inside {
        Some("Chromecast always fills the screen.")
    } else {
        None
    }
}
