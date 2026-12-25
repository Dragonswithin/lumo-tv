// SPDX-License-Identifier: GPL-2.0-or-later
//! The settings for somebody who measures the picture or compares it with a better one:
//! the white balance and the color tuner. What they do in the converter is in
//! `look::tuner`.
//!
//! They belong to the picture mode, so a mode for the evening can have another white than
//! one for the day. The network interface has them as two tables with a column for each
//! color. Here they are in the groups in which the menu shows them.
use super::picture::{Number, part};
use super::{Kind, Scope, Setting, Settings, Usual};
use crate::input::Input;

/// The part of the lines in the file that all of these have and no others do, see
/// `Setting::name`.
const GROUP: &str = "color_tuner/";
/// Steps of a color, and steps of `factory::Strengths`.
const FIFTY: Kind = Kind::Level(-50, 50);
const HUNDRED: Kind = Kind::Level(-100, 100);

macro_rules! tuned {
    ($path:expr, $title:expr, $help:expr, $kind:expr, $($field:tt)+) => {
        Setting {
            path: concat!("picture/color_calibration/color_tuner/", $path),
            title: $title,
            help: $help,
            kind: $kind,
            scope: Scope::Mode,
            usual: part!(tuner.$($field)+),
        }
    };
}

/// One setting each for red, green and blue. The words of `help` go around the color.
macro_rules! three {
    ($row:expr, $title:expr, [$help:expr, $more:expr], $kind:expr, $($field:tt)+) => {
        [
            tuned!(
                concat!($row, "/red"),
                concat!("Red ", $title),
                concat!($help, "red", $more),
                $kind,
                $($field)+[0]
            ),
            tuned!(
                concat!($row, "/green"),
                concat!("Green ", $title),
                concat!($help, "green", $more),
                $kind,
                $($field)+[1]
            ),
            tuned!(
                concat!($row, "/blue"),
                concat!("Blue ", $title),
                concat!($help, "blue", $more),
                $kind,
                $($field)+[2]
            ),
        ]
    };
}

/// Gain, offset, and which colors are in the picture.
pub static WHITE: [[Setting; 3]; 3] = [
    three!(
        "color_tuner_table/gain",
        "Gain",
        [
            "How strong ",
            " is in bright parts. White is right when it has no color at all."
        ],
        HUNDRED,
        gain
    ),
    three!(
        "color_tuner_table/offset",
        "Offset",
        [
            "How strong ",
            " is in dark parts. Dark gray is right when it has no color at all."
        ],
        HUNDRED,
        offset
    ),
    three!(
        "color_tuner_table/header",
        "in the Picture",
        [
            "Without ",
            ", the other two are easier to judge. It counts until you turn it on again."
        ],
        Kind::Switch,
        shown
    ),
];

macro_rules! point {
    ($place:literal, $percent:literal) => {
        three!(
            concat!("11_point_balance/", $percent, "_ire"),
            concat!("at ", $percent, "%"),
            [
                "Adds ",
                concat!(
                    " where the picture has ",
                    $percent,
                    "% of the full brightness, or takes some away."
                )
            ],
            FIFTY,
            points[$place]
        )
    };
}

/// The white balance at each of `look::tuner::POINTS`.
pub static POINTS: [[Setting; 3]; 11] = [
    point!(0, 5),
    point!(1, 10),
    point!(2, 20),
    point!(3, 30),
    point!(4, 40),
    point!(5, 50),
    point!(6, 60),
    point!(7, 70),
    point!(8, 80),
    point!(9, 90),
    point!(10, 100),
];

/// Hue, saturation and brightness of a color between two others: first the one that lower
/// values of the hue lead to, then the one of the higher values.
macro_rules! color {
    ($place:literal, $word:literal, $title:literal, $one:literal, $other:literal) => {
        [
            tuned!(
                concat!("color_tuner_table/hue/", $word),
                concat!($title, " Hue"),
                concat!("Moves ", $word, " towards ", $one, " or ", $other, "."),
                FIFTY,
                hue[$place]
            ),
            tuned!(
                concat!("color_tuner_table/saturation/", $word),
                concat!($title, " Saturation"),
                concat!(
                    "How strong ",
                    $word,
                    " is. The other colors stay as they are."
                ),
                FIFTY,
                saturation[$place]
            ),
            tuned!(
                concat!("color_tuner_table/brightness/", $word),
                concat!($title, " Brightness"),
                concat!(
                    "How bright ",
                    $word,
                    " is. The other colors stay as they are."
                ),
                FIFTY,
                brightness[$place]
            ),
        ]
    };
}

/// The color tuner, in the order of `COLOR_NAMES`.
pub static COLORS: [[Setting; 3]; 6] = [
    color!(0, "red", "Red", "magenta", "yellow"),
    color!(1, "green", "Green", "yellow", "cyan"),
    color!(2, "blue", "Blue", "cyan", "magenta"),
    color!(3, "cyan", "Cyan", "green", "blue"),
    color!(4, "magenta", "Magenta", "blue", "red"),
    color!(5, "yellow", "Yellow", "red", "green"),
];

pub const COLOR_NAMES: [&str; COLORS.len()] = ["Red", "Green", "Blue", "Cyan", "Magenta", "Yellow"];

/// All settings of this kind.
pub fn all() -> impl Iterator<Item = &'static Setting> {
    let groups = [
        WHITE.as_flattened(),
        COLORS.as_flattened(),
        POINTS.as_flattened(),
    ];
    groups.into_iter().flatten()
}

impl Settings {
    /// Whether the present picture mode has other values than usual for any of these.
    pub fn is_tuned(&self, input: Input) -> bool {
        self.has_lines(&self.tuner_lines(input))
    }

    /// Give all of these their usual values again, for the present picture mode.
    pub fn reset_tuner(&mut self, input: Input) {
        self.forget(&self.tuner_lines(input));
    }

    fn tuner_lines(&self, input: Input) -> String {
        format!("{}.{GROUP}", self.mode_folder(input))
    }
}
