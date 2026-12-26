// SPDX-License-Identifier: GPL-2.0-or-later
//! The owner's choices for Google Chromecast, an extra that is Google's software and not Lumo's.
//!
//! `GOOGLE_TERMS` is the switch of its program in `parts`. So the program never runs before the
//! owner has accepted Google's terms, and it ends when they take that back. Both choices are in
//! the menu, and so on a phone, only if the program is there.
use super::{Kind, Scope, Setting, Usual};

/// SmartCast has `cast/tos_accepted` for the terms of its apps, too. Lumo Remote opens no app of
/// a TV that reports those as open, so this one has a name of its own.
pub static GOOGLE_TERMS: Setting = Setting {
    path: "cast/google_terms",
    title: "Google Chromecast",
    help: "This is Google's software. Turning it on means that you accept Google's Terms of \
           Service and Privacy Policy: policies.google.com/terms and /privacy. Until then \
           nothing goes to Google.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(0),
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

pub static ALL: [&Setting; 2] = [&GOOGLE_TERMS, &GOOGLE_REPORTS];
