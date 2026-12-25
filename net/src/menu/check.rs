// SPDX-License-Identifier: GPL-2.0-or-later
//! The page that tests the connection.
//!
//! The first row says how it went and what to do now, because the help of that row is on the
//! screen without a press. The last row, which tests again, has the same help. The rows
//! between them show the parts of the way, so that a person can see how far the TV gets.
use super::Menu;
use super::pages::{View, Words, about_signal, fact, title};
use crate::order::{Order, State};
use crate::way::{Fault, Part, Reach, Way};
use lumo_line::page::{Page, Row, Value};

/// What the result means for a person who wants to repair something.
fn explain(reach: Reach) -> Words {
    match reach {
        Reach::Testing(_) => ["Testing", "This can take 20 seconds."],
        Reach::Everything => ["Everything Works", "The TV reaches the internet."],
        Reach::Broken(Part::Router, Fault::Missing) => [
            "No Router",
            "This network leads nowhere, because it names no router. Look into the settings \
             of the router, or restart it.",
        ],
        Reach::Broken(Part::Router, _) => [
            "Router Is Silent",
            "Restart the router. With a cable, check both of its ends. With Wi-Fi, put the \
             router closer to the TV.",
        ],
        Reach::Broken(Part::Names, Fault::Missing) => [
            "No Name Server",
            "The TV finds nothing on the internet, because the network names no name server \
             (DNS). The router has a setting for it.",
        ],
        Reach::Broken(Part::Names, Fault::Silent) => [
            "Name Server Is Silent",
            "Without it, the TV finds nothing on the internet. Restart the router, or the \
             device that has this address.",
        ],
        Reach::Broken(Part::Names, Fault::NotFound) => [
            "No Internet",
            "The router works, but it finds nothing on the internet. Restart it. If that does \
             not help, ask your internet provider.",
        ],
        Reach::Broken(Part::Internet, _) => [
            "No Internet",
            "No time server answers. If other devices reach the internet, the router blocks \
             such questions (UDP port 123).",
        ],
    }
}

/// How it goes with one part of the way.
fn word(reach: Reach, part: Part) -> &'static str {
    match (reach.part(part), reach) {
        (Some(Ok(())), _) => "Works",
        (Some(Err(Fault::Missing)), _) => "None",
        (Some(Err(Fault::Silent)), _) => "No Answer",
        (Some(Err(Fault::NotFound)), _) => "Finds Nothing",
        (None, Reach::Testing(now)) if now == part => "Testing",
        (None, Reach::Testing(_)) => "",
        (None, _) => "Not Tested",
    }
}

/// The parts of the way, each with what the TV asks there.
fn parts(way: &Way, reach: Reach) -> [Row; 3] {
    let router = match way.router {
        Some(router) => format!("{router} leads from your network to the internet."),
        None => "The network does not name one.".into(),
    };
    let names = way.names.iter().map(|server| server.to_string());
    let names = match names.collect::<Vec<_>>().join(", ") {
        names if names.is_empty() => "The network does not name one.".into(),
        names => format!("The TV asks {names} for the address of a name like example.org (DNS)."),
    };
    let internet = format!("The TV asks {} for the time.", way.far);
    [
        fact("router", "Router", word(reach, Part::Router), &router),
        fact("names", "Name Server", word(reach, Part::Names), &names),
        fact(
            "internet",
            "Internet",
            word(reach, Part::Internet),
            &internet,
        ),
    ]
}

impl Menu {
    pub(super) fn test(&self, view: &View) -> Page {
        let mut page = Page {
            title: "Connection Test".into(),
            ..Page::default()
        };
        let Some((way, last)) = view.test.filter(|_| view.address().is_some()) else {
            let (word, help) = match view.address() {
                // The test begins right after this answer.
                Some(_) => ("Testing".into(), "This can take 20 seconds."),
                None => self.connection(view),
            };
            page.rows.push(fact("result", "Result", &word, help));
            return page;
        };
        // The same is true for another one.
        let is_ordered = self.orders.iter().any(|(_, order)| *order == Order::Test);
        let reach = match is_ordered {
            true if !last.is_running() => Reach::Testing(Part::Router),
            _ => last,
        };
        let [word, help] = explain(reach);
        page.rows.push(fact("result", "Result", word, help));
        page.about = match (view.cable.address(), view.air) {
            (None, State::Joined { name, signal, .. }) => {
                page.rows.push(about_signal(*signal));
                title(name)
            }
            _ => "Cable".into(),
        };
        page.rows.extend(parts(way, reach));
        let mut again = Row::new("again", "Test Again", Value::Action).with_help(help);
        if reach.is_running() {
            again.obstacle = "The test is not over yet.".into();
        }
        page.rows.push(again);
        page
    }
}
