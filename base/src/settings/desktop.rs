// SPDX-License-Identifier: GPL-2.0-or-later
//! What the pages in the desktop's browser may reach. Both are off at first, and only
//! somebody at the TV can turn them on: `Tv::set` refuses them, and the menu shows them only
//! with a desktop installed. `tv/hub/desktop/internet.rs` has the question that comes when a
//! page needs the Internet.
//!
//! Turning the Internet off also turns the home network off, in `Tv::change`. So whoever
//! allows the Internet later never opens the home network without a word about it.
use super::{Kind, Scope, Setting, Usual};

pub static INTERNET: Setting = Setting {
    path: "lumo/desktop_internet",
    title: "Internet",
    help: "For the browser in Desktop. Websites are riskier on this TV than on a current \
           computer, because its Linux is from 2013.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static HOME_NETWORK: Setting = Setting {
    path: "lumo/desktop_home_network",
    title: "Home Network",
    help: "Lets websites in Desktop also reach the devices at home, such as your router. Turn \
           it on only for a page that needs one.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static ALL: [&Setting; 2] = [&INTERNET, &HOME_NETWORK];
