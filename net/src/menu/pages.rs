// SPDX-License-Identifier: GPL-2.0-or-later
//! What the pages of the network say.
//!
//! They are for a person in front of the TV who may know nothing about networks. So they
//! tell in plain words how it is, and what to do next if something does not work. What
//! somebody has typed as a password is on none of them.
use super::{FIREWALL, FORGET, LONGEST_NAME, Menu, NETWORK, TEST, WIFI, address, name_of, page_of};
use crate::firewall::Guard;
use crate::network::Security;
use crate::order::{Failure, State};
use crate::port::About;
use crate::ports::Medium;
use crate::store::PASSPHRASE;
use crate::way::{Reach, Way};
use lumo_line::json::show_name;
use lumo_line::page::{Page, Question, Row, Value};
use std::net::Ipv4Addr;

/// From these signals on, a network is strong or good, in dBm. In the narrowest channel,
/// the radio standard asks a receiver for 65 Mbit/s at the first one, and for 26 Mbit/s
/// at the second one. A film in 4K needs about 20.
const STRONG: i32 = -64;
const GOOD: i32 = -74;

const FOREIGN: &str = "The TV cannot use the protection of this network. In the settings of \
                       the router, choose WPA2 with a password.";
const COMES_BACK: &str = "The TV joins it by itself when it is near.";
const NEEDLESS: &str = "The TV does not need Wi-Fi while the cable is plugged in.";

/// What the program knows at the moment.
pub struct View<'a> {
    /// Whether a cable is plugged in, and the address in the network behind it.
    pub has_cable: bool,
    pub cable: About<'a>,
    pub air: &'a State,
    /// The address in the radio network.
    pub radio: About<'a>,
    /// The names of the known networks.
    pub known: &'a [Vec<u8>],
    /// The last test of the connection: the way that it was about, and how far the TV got.
    pub test: Option<(&'a Way, Reach)>,
    /// `None` if the TV cannot have a firewall.
    pub firewall: Option<Guard>,
    pub dropped: Option<u64>,
}

impl View<'_> {
    /// The network that the radio has joined.
    pub(super) fn joined(&self) -> Option<&[u8]> {
        match self.air {
            State::Joined { name, .. } => Some(name),
            _ => None,
        }
    }

    pub(super) fn about(&self, medium: Medium) -> &About<'_> {
        match medium {
            Medium::Cable => &self.cable,
            Medium::Radio => &self.radio,
        }
    }

    /// The address of the TV in the network that it uses.
    pub(super) fn address(&self) -> Option<Ipv4Addr> {
        self.cable.address().or(self.radio.address())
    }

    fn knows(&self, name: &[u8]) -> bool {
        self.known.iter().any(|known| known == name)
    }
}

/// How it goes with a network: a word or two, and what the person has to know or do.
pub(super) type Words = [&'static str; 2];

const CONNECTED: Words = ["Connected", "The TV is in this network."];
const CONNECTING: Words = ["Connecting", "This can take half a minute."];
/// The radio has joined it, but the router has not lent an address yet.
const WAITING: Words = [
    "Connecting",
    "The TV waits for an address from the router. If this stays, restart the router.",
];

/// What a failure means for a person who wants to join a network, or whose TV knows it.
fn explain(why: &Failure, known: bool) -> Words {
    match why {
        Failure::WrongPassphrase if known => [
            "Wrong Password",
            "The password that the TV knows is not right any more. Open the network and \
             enter the new one.",
        ],
        Failure::WrongPassphrase => [
            "Wrong Password",
            "Open the network and type the password again. Capital and small letters are \
             different.",
        ],
        Failure::NotFound => [
            "Out of Reach",
            "The TV does not find it. Is the router on, and near enough? If you have typed \
             the name, check its capital and small letters.",
        ],
        Failure::NoAnswer => [
            "No Answer",
            "The router does not answer. Put it closer to the TV or restart it, then try \
             again.",
        ],
        Failure::Refused(_) => [
            "Refused",
            "The router does not let the TV in. Restart it. If that does not help, look in \
             its settings whether it only takes devices from a list.",
        ],
        Failure::Protection if known => [
            "Has Changed",
            "The network is not protected in the same way as before. If you know why, \
             forget it and connect again.",
        ],
        Failure::Protection => [
            "Did Not Work",
            "The network is protected in another way. Open it and connect again.",
        ],
        Failure::Contradiction => [
            "Not Safe",
            "The network says two different things about its protection, so the TV stays \
             out of it. Restart the router and try again.",
        ],
        Failure::NoRadio
        | Failure::NoNetwork
        | Failure::Taken
        | Failure::NoRouter
        | Failure::Replaced
        | Failure::Other(_) => [
            "Did Not Work",
            "Try again. If it stays like this, restart the router and the TV.",
        ],
    }
}

/// The same for the screen outside the menu. There is room for 80 letters, so the name comes
/// last, and the reason is always whole.
pub fn sentence(name: &[u8], why: &Failure) -> String {
    let [reason, _] = explain(why, false);
    format!("{reason}: the TV cannot join {}", title(name))
}

/// The name of a network for a person. If it has no visible letter, quotation marks keep
/// the row from being empty.
pub(super) fn title(name: &[u8]) -> String {
    let text = show_name(name);
    match text.trim().is_empty() {
        true => format!("\"{text}\""),
        false => text,
    }
}

fn quality(signal: i32) -> &'static str {
    match signal {
        STRONG.. => "Strong",
        GOOD.. => "Good",
        _ => "Weak",
    }
}

pub(super) fn fact(id: &str, title: &str, text: &str, help: &str) -> Row {
    Row::new(id, title, Value::Fact(text.into())).with_help(help)
}

pub(super) fn opens(row: &str, title: &str, page: &str, summary: &str) -> Row {
    let (id, summary) = (page.into(), summary.into());
    Row::new(row, title, Value::Page { id, summary })
}

fn firewall(guard: Guard) -> Row {
    let help = match guard {
        Guard::On => {
            "Only devices in your home network can reach the TV. For a login from elsewhere, turn \
             this off."
        }
        Guard::Off => "Every device that finds the TV can try to connect to it.",
        Guard::Broken => {
            "It does not work at the moment, so every device can try to connect. Restart the TV."
        }
    };
    let is_on = guard != Guard::Off;
    Row::new(FIREWALL, "Firewall", Value::Switch(is_on)).with_help(help)
}

impl Menu {
    pub(super) fn page(&self, id: &str, view: &View) -> Option<Page> {
        if let Some(name) = name_of(id, NETWORK) {
            return Some(self.network(&name, view));
        }
        if let Some(name) = name_of(id, FORGET) {
            return view.knows(&name).then(|| forget(&name));
        }
        match id {
            "" => Some(self.first(view, None)),
            WIFI => Some(self.wifi(view)),
            TEST => Some(self.test(view)),
            _ => self.address(address::medium_of(id)?, view),
        }
    }

    /// What connects the TV now, and what a person has to know or do about it.
    pub(super) fn connection(&self, view: &View) -> (String, &'static str) {
        let radio = view.joined().filter(|_| view.radio.address().is_some());
        let is_busy = view.has_cable || view.joined().or(self.wanted(view)).is_some();
        match (view.cable.address(), radio) {
            (Some(_), None) => ("Cable".into(), NEEDLESS),
            (Some(_), Some(_)) => ("Cable".into(), "Without the cable, the TV uses Wi-Fi."),
            (None, Some(name)) => (title(name), "The TV uses this Wi-Fi network."),
            (None, None) if is_busy => (
                "Connecting".into(),
                "The TV waits for the router. If this stays, restart the router.",
            ),
            (None, None) => (
                "Not Connected".into(),
                "Plug in a network cable, or choose a network under Wi-Fi.",
            ),
        }
    }

    pub(super) fn first(&self, view: &View, counts: Option<(u64, u64)>) -> Page {
        let (used, help) = self.connection(view);
        let mut rows = vec![fact("used", "Connection", &used, help)];
        // The network that the TV uses, or one where it waits with a fixed address.
        let medium = match (view.cable.address(), view.radio.address()) {
            (None, Some(_)) => Medium::Radio,
            (None, None) if view.cable.fixed.is_none() => Medium::Radio,
            _ => Medium::Cable,
        };
        rows.extend(address::row(medium, view.about(medium)));
        let wifi = opens(WIFI, "Wi-Fi", WIFI, &self.summary(view));
        rows.push(wifi.with_help("The networks around the TV that need no cable."));
        if view.address().is_some() {
            let test = opens(TEST, "Connection Test", TEST, "");
            rows.push(test.with_help(
                "Finds out whether the TV reaches the internet. It asks your router, its name \
                 server and a public time server.",
            ));
        }
        if let Some((total, extra)) = counts {
            // Even two large counts must fit beside the translated label.
            let short = |n: u64| {
                if n > 999_999 {
                    "999999+".into()
                } else {
                    n.to_string()
                }
            };
            let value = format!("{} (+{})", short(total), short(extra));
            rows.push(fact("drops", "Blocked", &value,
                "Packets the firewall dropped. The number in brackets counts new drops since you opened this page."));
        }
        rows.extend(view.firewall.map(firewall));
        Page {
            title: "Network".into(),
            summary: used,
            rows,
            ..Page::default()
        }
    }

    /// The radio in a word or two.
    fn summary(&self, view: &View) -> String {
        match view.air {
            State::Off => "Off".into(),
            State::Missing => "Not Ready".into(),
            State::Joined { name, .. } if view.radio.address().is_some() => title(name),
            State::Alone(_) if self.wanted(view).is_none() => "Not Connected".into(),
            _ => "Connecting".into(),
        }
    }

    /// The networks around the TV.
    fn wifi(&self, view: &View) -> Page {
        let is_on = !matches!(view.air, State::Off);
        let help = match (view.cable.address(), view.radio.address()) {
            (Some(_), _) => NEEDLESS,
            (None, Some(_)) => {
                "Without Wi-Fi and without a cable, phones cannot reach the TV. You can \
                 switch it on again here."
            }
            (None, None) => "Connects the TV to your network without a cable.",
        };
        let mut rows = vec![Row::new("on", "Wi-Fi", Value::Switch(is_on)).with_help(help)];
        match view.air {
            State::Off => {}
            State::Missing => rows.push(fact(
                "none",
                "Wi-Fi Is Not Ready",
                "",
                "It needs half a minute after the TV was plugged in. If this stays, unplug \
                 the TV for a minute. A network cable works without Wi-Fi.",
            )),
            _ => {
                let names = self.names(view).into_iter();
                rows.extend(names.map(|name| self.row(name, view)));
                if self.found.is_empty() {
                    let (title, help) = match self.searched {
                        None => ("Looking for Networks", "This takes a few seconds."),
                        Some(_) => (
                            "No Networks Found",
                            "The TV keeps looking. Check that the router is on and not too \
                             far away.",
                        ),
                    };
                    rows.push(fact("none", title, "", help));
                }
                let question = Question {
                    title: "Name of the Network".into(),
                    text: String::new(),
                    shortest: 1,
                    longest: LONGEST_NAME,
                    secret: false,
                };
                let hidden = Row::new("hidden", "Hidden Network", Value::Text(question));
                rows.push(hidden.with_help("For a network that does not show its name."));
            }
        }
        // What happens now is above the list, wherever the focus is.
        let mut failures = self.failures(view).map(|(name, _)| name.as_slice());
        let name = self.wanted(view).or(failures.next()).or(view.joined());
        let word = |name| self.words(name, view).map(|[word, _]| word);
        let about = name.map(|name| format!("{}: {}", title(name), word(name).unwrap_or("")));
        Page {
            title: "Wi-Fi".into(),
            about: about.unwrap_or_default(),
            summary: self.summary(view),
            rows,
        }
    }

    /// The network that the TV is joining.
    fn wanted<'a>(&'a self, view: &'a View) -> Option<&'a [u8]> {
        let chosen = self.joining.as_ref().map(|(_, name)| name.as_slice());
        chosen.or(match view.air {
            State::Joining(name) => Some(name),
            _ => None,
        })
    }

    /// The last attempts that have failed: that of the person, and that of the TV itself.
    /// If the TV got no answer from a network that is gone now, it is just out of reach
    /// like others, and the list says that already.
    fn failures<'a>(&'a self, view: &'a View) -> impl Iterator<Item = &'a (Vec<u8>, Failure)> {
        let is_there = |(name, why): &&(Vec<u8>, Failure)| {
            self.near(name).is_some() || !matches!(why, Failure::NoAnswer | Failure::NotFound)
        };
        let own = match view.air {
            State::Alone(failed) => failed.as_ref().filter(is_there),
            _ => None,
        };
        self.failed.iter().chain(own)
    }

    /// How it goes with a network, if there is anything to say.
    fn words(&self, name: &[u8], view: &View) -> Option<Words> {
        if self.wanted(view) == Some(name) {
            return Some(CONNECTING);
        }
        if view.joined() == Some(name) {
            let is_ready = view.radio.address().is_some();
            return Some(if is_ready { CONNECTED } else { WAITING });
        }
        let failure = self.failures(view).find(|(failed, _)| failed == name);
        failure.map(|(_, why)| explain(why, view.knows(name)))
    }

    /// The names for the list: the network in use, one that somebody has typed, those
    /// around the TV, and those that the TV knows and does not find.
    fn names<'a>(&'a self, view: &'a View) -> Vec<&'a [u8]> {
        let failed = self.failed.as_ref().map(|(name, _)| name.as_slice());
        let tried = self.wanted(view).into_iter().chain(failed);
        let typed = tried.filter(|name| self.near(name).is_none() && !view.knows(name));
        let found = self.found.iter().map(|network| network.name.as_slice());
        let known = view.known.iter().map(Vec::as_slice);
        let mut names = Vec::new();
        for name in view
            .joined()
            .into_iter()
            .chain(typed)
            .chain(found)
            .chain(known)
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// The row of a network in the list.
    fn row(&self, name: &[u8], view: &View) -> Row {
        let known = view.knows(name);
        let near = self.near(name);
        let (summary, help) = match (self.words(name, view), near) {
            (Some([word, help]), _) => (word, help.into()),
            (None, Some(network)) => {
                let signal = quality(network.signal);
                match network.security {
                    Security::Other => ("", FOREIGN.into()),
                    _ if known => (
                        "Saved",
                        format!("{signal} signal. The TV knows this network."),
                    ),
                    Security::Open => ("No Password", format!("{signal} signal.")),
                    Security::Passphrase { .. } | Security::Guarded(_) => {
                        ("", format!("{signal} signal. It needs a password."))
                    }
                }
            }
            (None, None) if self.searched.is_none() => ("Saved", COMES_BACK.into()),
            (None, None) => ("Out of Reach", COMES_BACK.into()),
        };
        let id = page_of(NETWORK, name);
        let mut row = opens(&id, &title(name), &id, summary).with_help(&help);
        if !known && near.is_some_and(|network| network.security == Security::Other) {
            row.obstacle = help;
        }
        row
    }

    /// One network. It has a page even if the TV does not find it any more, because
    /// somebody can be typing its password at that moment.
    fn network(&self, name: &[u8], view: &View) -> Page {
        let known = view.knows(name);
        let near = self.near(name).map(|network| network.security);
        let mut rows = match view.air {
            State::Joined {
                name: joined,
                signal,
                ..
            } if joined == name => {
                // There is no way to leave it and keep it, because the TV would come back
                // at once. A person who wants no Wi-Fi switches it off, and one who wants
                // another network chooses that.
                let address = address::row(Medium::Radio, &view.radio);
                std::iter::once(about_signal(*signal))
                    .chain(address)
                    .collect()
            }
            _ => ways(name, near, known),
        };
        if known {
            let forget = opens("forget", "Forget", &page_of(FORGET, name), "");
            rows.push(forget.with_help("The TV does not join it by itself any more."));
        }
        let about = match (self.words(name, view), near) {
            (Some([word, _]), _) => word,
            (None, _) if known => "Saved",
            (None, None) => "Hidden Network",
            (None, Some(Security::Open)) => "No Password",
            (None, Some(Security::Passphrase { .. } | Security::Guarded(_))) => "Needs a Password",
            (None, Some(Security::Other)) => "Cannot Be Joined",
        };
        Page {
            title: title(name),
            about: about.into(),
            rows,
            ..Page::default()
        }
    }
}

pub(super) fn about_signal(signal: i32) -> Row {
    let help = match quality(signal) {
        "Weak" => "Films can stop. Put the router closer to the TV, or use a cable.",
        _ => "How well the TV receives the router.",
    };
    fact("signal", "Signal", quality(signal), help)
}

/// How a person can join a network that is protected like this, or that nobody finds.
fn ways(name: &[u8], near: Option<Security>, known: bool) -> Vec<Row> {
    let connect = |title| Row::new("connect", title, Value::Action);
    let password = |row_title| {
        let question = Question {
            title: format!("Password for {}", title(name)),
            text: String::new(),
            shortest: *PASSPHRASE.start(),
            longest: *PASSPHRASE.end(),
            secret: true,
        };
        Row::new("password", row_title, Value::Text(question))
    };
    match near {
        Some(Security::Other) => vec![Row {
            obstacle: FOREIGN.into(),
            ..connect("Connect")
        }],
        Some(Security::Open) => vec![connect("Connect").with_help(
            "This network has no password. Others nearby can join it, too, and may read \
             what the TV sends.",
        )],
        Some(Security::Passphrase { .. } | Security::Guarded(_)) if known => vec![
            connect("Connect").with_help("The TV knows the password."),
            password("New Password").with_help("For a password that has changed."),
        ],
        Some(Security::Passphrase { .. } | Security::Guarded(_)) => {
            vec![password("Connect").with_help("The password is often printed on the router.")]
        }
        None if known => vec![connect("Connect").with_help(COMES_BACK)],
        None => vec![
            password("Connect With Password").with_help("Most networks have one."),
            connect("Connect Without Password").with_help(
                "Only for a network that has none. Others nearby may read what the TV \
                 sends.",
            ),
        ],
    }
}

/// The question before the TV forgets a network.
fn forget(name: &[u8]) -> Page {
    Page {
        title: "Forget This Network?".into(),
        about: title(name),
        rows: vec![
            Row::new("back", "Cancel", Value::Leave),
            Row::new("forget", "Forget", Value::Action).with_help(
                "The TV stays out of this network. To come back, choose it again and enter its \
                 password.",
            ),
        ],
        ..Page::default()
    }
}
