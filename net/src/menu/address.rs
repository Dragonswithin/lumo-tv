// SPDX-License-Identifier: GPL-2.0-or-later
//! The page with the address of the TV in one network, and the way back from a fixed one.
//!
//! A phone can give the TV a fixed address, see `order`. With a new router that address may
//! not work any more, and then no phone finds the TV. So a person in front of it can always
//! see what has become of the address, and let the router choose again. Nobody types an
//! address here, because the phone has a form for that.
use super::Menu;
use super::pages::{View, fact, opens, title};
use crate::fixed::Fixed;
use crate::link::show_hardware;
use crate::names;
use crate::port::About;
use crate::ports::Medium;
use crate::wish::Obstacle;
use lumo_line::page::{Page, Row, Value};

/// The page of an address. The word for the cable or the radio comes behind this one.
const PAGE: &str = "address ";
/// The row that leaves the address to the router.
pub(super) const AUTOMATIC: &str = "automatic";

/// The network that a page is about, if it is one of these.
pub(super) fn medium_of(page: &str) -> Option<Medium> {
    Medium::read(page.strip_prefix(PAGE)?)
}

/// The row that opens the page, if there is anything to see on it.
pub(super) fn row(medium: Medium, about: &About) -> Option<Row> {
    let help = match about.is_missing_fixed() {
        true => "Your fixed address is not used. Open this to see why.",
        false => "Apps ask for it if they do not find the TV by themselves.",
    };
    let page = format!("{PAGE}{}", medium.word());
    let row = opens("address", "Address", &page, &own(about)).with_help(help);
    (about.lease.is_some() || about.fixed.is_some()).then_some(row)
}

fn own(about: &About) -> String {
    let address = about.address();
    address.map_or("None".into(), |address| address.to_string())
}

/// Why the TV does not use a fixed address, and what to do about it.
fn explain(fixed: &Fixed, obstacle: Option<Obstacle>) -> String {
    let (own, router) = (fixed.address().address, fixed.router());
    match obstacle {
        None => format!("The TV uses {own} as soon as the router {router} answers."),
        Some(Obstacle::Taken) => format!(
            "Another device has {own} now. Choose a free one with Lumo Remote, or let the \
             router choose."
        ),
        Some(Obstacle::Elsewhere) => format!(
            "{own} does not belong to this network. Choose a new one with Lumo Remote, or let \
             the router choose."
        ),
    }
}

/// What there is to say about a fixed address, with the way back. Without one it is nothing.
fn about_fixed(about: &About) -> Vec<Row> {
    let Some(fixed) = about.fixed else {
        return Vec::new();
    };
    let back = Row::new(AUTOMATIC, "Let the Router Choose", Value::Action).with_help(
        "The TV gets its address from the router again. If phones or apps lose the TV, let \
         them search for it.",
    );
    if about.is_missing_fixed() {
        let why = explain(fixed, about.obstacle);
        return vec![fact("fixed", "Fixed Address", "Not Used", &why), back];
    }
    vec![back]
}

fn about_own(about: &About) -> Row {
    let help = match (about.lease, about.fixed) {
        (None, _) => "The TV has asked the router for one.",
        (Some(_), _) if about.is_lent => {
            "The router has chosen this address. With Lumo Remote on your phone, you can set a \
             fixed one."
        }
        (Some(_), Some(_)) => {
            "You have chosen this address. Reserve it in the router, so that no other device \
             gets it."
        }
        (Some(_), None) => "The TV keeps it until the router gives it another one.",
    };
    // The focus stays on a row with the same name. So a person who lets the router choose
    // comes here from the row for that, and reads what happens.
    let id = match about.fixed {
        Some(_) => "address",
        None => AUTOMATIC,
    };
    fact(id, "Address", &own(about), help)
}

/// What belongs to the address in this network.
fn about_network(about: &About) -> Vec<Row> {
    let Some(lease) = about.lease else {
        return Vec::new();
    };
    let mask = lease.address.mask().to_string();
    let help = "It says how much of the address is the same for all devices in your network.";
    let mut rows = vec![fact("mask", "Network Mask", &mask, help)];
    if let Some(router) = lease.router {
        let help = "It leads from your network to the internet.";
        rows.push(fact("router", "Router", &router.to_string(), help));
    }
    for (number, server) in lease.names.iter().take(names::MOST).enumerate() {
        let help = "The TV asks it for the address of a name like example.org (DNS).";
        let id = format!("names {number}");
        rows.push(fact(&id, "Name Server", &server.to_string(), help));
    }
    rows
}

impl Menu {
    pub(super) fn address(&self, medium: Medium, view: &View) -> Option<Page> {
        let about = view.about(medium);
        // Without an address there is no such page.
        row(medium, about)?;
        let mut rows = about_fixed(about);
        let place = if about.is_missing_fixed() {
            rows.len()
        } else {
            0
        };
        rows.insert(place, about_own(about));
        rows.extend(about_network(about));
        if let Some(hardware) = about.hardware {
            let help = "Cable and Wi-Fi each have a hardware address of their own. The router \
                        needs it to reserve an address for the TV.";
            rows.push(fact("hardware", "MAC", &show_hardware(hardware), help));
        }
        let name = view.joined().filter(|_| medium == Medium::Radio);
        Some(Page {
            title: "Address".into(),
            about: name.map_or("Cable".into(), title),
            rows,
            ..Page::default()
        })
    }
}
