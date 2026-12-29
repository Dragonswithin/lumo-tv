// SPDX-License-Identifier: GPL-2.0-or-later
//! The owner's choices for Google Chromecast, an extra that is Google's software and not Lumo's.
//!
//! `GOOGLE_TERMS` is the switch of its program in `parts`. So the program never runs before the
//! owner has accepted Google's terms, and it ends when they take that back. All choices are in
//! the menu, and so on a phone, only if the program is there.
use super::{Kind, Scope, Setting, Usual};

/// SmartCast has `cast/tos_accepted` for the terms of its apps, too. Lumo Remote opens no app of
/// a TV that reports those as open, so this one has a name of its own.
pub static GOOGLE_TERMS: Setting = Setting {
    path: "cast/google_terms",
    title: "Google Chromecast",
    help: "On means that you accept Google's Terms of Service and Privacy Policy: \
           policies.google.com/terms and /privacy.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

/// Whoever casts wants to see it, so this is on. A TV that is also the screen of a computer can need
/// the opposite: nobody with a phone may take its picture away. What it does is in `tv::casting`.
pub static SHOW_CASTS: Setting = Setting {
    path: "cast/show_casts",
    title: "Show Casts at Once",
    help: "The TV changes to Chromecast when somebody casts, and back when that ends. Turn this \
           off if the TV is the screen of a computer.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(1),
};

/// This is on for the same reason. It is a switch of its own, because a TV that is off shows nobody's
/// picture, but one that turns on by itself can disturb somebody. In Eco Mode the processor has no
/// power while the TV is off, so no cast can arrive, see `Tv::obstacle`.
pub static WAKE_FOR_CASTS: Setting = Setting {
    path: "cast/wake_for_casts",
    title: "Casts Turn On the TV",
    help: "A cast turns the TV on. A minute after its end the TV turns off again, unless somebody \
           has used it. This works only with Quick Start.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(1),
};

/// The receiver has one setting for its usage statistics and its crash reports, so this is one, too.
pub static GOOGLE_REPORTS: Setting = Setting {
    path: "cast/google_reports",
    title: "Reports to Google",
    help: "Chromecast may send Google usage statistics, and details after a crash.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

/// Nobody wants to choose the same things again each time the TV was off, so this is on. A TV that
/// guests use can need the opposite. `parts` deletes what is stored as soon as this is off, and also
/// without `GOOGLE_TERMS`. It promises no sign-in, because that is up to each app: YouTube forgets its.
pub static REMEMBER_APP_DATA: Setting = Setting {
    path: "cast/remember_app_data",
    title: "Remember App Data",
    help: "Apps that you cast can save settings or a sign-in on this TV. Turning this or Google \
           Chromecast off deletes all of it and ends a cast.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(1),
};

/// The last one is far from the first row, where the menu begins, so that nobody deletes anything by
/// accident.
pub static ALL: [&Setting; 5] = [
    &GOOGLE_TERMS,
    &SHOW_CASTS,
    &WAKE_FOR_CASTS,
    &GOOGLE_REPORTS,
    &REMEMBER_APP_DATA,
];
