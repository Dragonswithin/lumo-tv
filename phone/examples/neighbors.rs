// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab tool: the two programs that `lumo-phone` works with, on a computer without a TV.
//!
//! The base is the real one, but it has no chips: all sockets are in use and get a picture,
//! and what the chips would have to do is printed. `lumo-net` only has the words of a TV at
//! a cable, with a few radio networks around it. If a phone chooses one of them, the cable is
//! gone until the TV forgets that network, and the address stays the same. The router has the
//! first address there, and another device has the last one. So everything that controls TVs
//! can be tried against `lumo-phone` itself. The menu has the pages of `lumo-phone` if that is
//! started with `run=FOLDER/phone`.
//!
//! While a PIN is on the screen, the file `pin` has it. The program ends when the TV
//! switches itself off.
use lumo_base::clients::{Question, listen_for_phone_lab};
use lumo_base::clock::kernel;
use lumo_base::guest::{Guests, Reply};
use lumo_base::settings::Settings;
use lumo_base::settings::general::{HUB, NETWORK, PHONE_CONTROL};
use lumo_base::signal::Signal;
use lumo_base::tv::{Order, Tv};
use lumo_base::{canvas::Canvas, screen::scene, view::View};
use lumo_line::server::Server;
use lumo_line::{json as line, wait};
use lumo_net::link::Address;
use lumo_net::order::Order as NetOrder;
use serde_json::{Value, json};
use std::io::{ErrorKind, Result};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

#[path = "neighbors/panel.rs"]
mod panel;

/// How often the TV looks whether something is due.
const TICK: Duration = Duration::from_millis(50);

enum Event {
    Question(Question),
    Local(String),
    /// `lumo-phone` has answered for the menu.
    Reply(Reply),
}

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let (Some(folder), Some(address)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: neighbors FOLDER ADDRESS/SIZE [hub|setup]");
        std::process::exit(2);
    };
    let folder = PathBuf::from(folder);
    let net = folder.join("net");
    std::fs::create_dir_all(&net)?;
    let server = Server::open(&net)?;
    let address = read(&address).ok_or(ErrorKind::InvalidInput)?;
    std::thread::spawn(move || network(server, address));
    let (sender, events) = channel();
    let replies = sender.clone();
    let mode = arguments.next();
    let hub = mode.as_deref() == Some("hub");
    let setup = mode.as_deref() == Some("setup");
    if setup {
        panel::buttons(sender.clone());
    }
    let mut programs = vec![(&PHONE_CONTROL, folder.join("phone"))];
    if hub {
        programs.push((&HUB, folder.join("hub")));
    }
    let guests = Guests::start(programs, move |reply| {
        replies.send(Event::Reply(reply)).is_ok()
    })?;
    listen_for_phone_lab(&folder, move |question| {
        sender.send(Event::Question(question)).is_ok()
    })?;
    television(&events, &guests, &folder.join("pin"), hub, setup)
}

fn read(address: &str) -> Option<Address> {
    let (address, size) = address.split_once('/')?;
    Some(Address {
        address: address.parse().ok()?,
        prefix: size.parse().ok()?,
    })
}

/// Do what the main thread of the base does, up to the chips.
fn television(
    events: &Receiver<Event>,
    guests: &Guests,
    file: &Path,
    hub: bool,
    setup: bool,
) -> Result<()> {
    // Somebody has said where the TV is, so it has a clock.
    let settings = Settings::read("timezone = Eastern Time\n");
    let mut tv = Tv::new(settings, Instant::now());
    tv.plugged([true; 5], Instant::now());
    let mut panel = panel::Panel::default();
    let mut display = (hub || setup).then(|| (View::new(), Canvas::new()));
    tv.found(if hub {
        vec![&NETWORK, &PHONE_CONTROL, &HUB]
    } else if setup {
        vec![&NETWORK, &PHONE_CONTROL]
    } else {
        vec![&PHONE_CONTROL]
    });
    let signal = Signal {
        width: 3840,
        height: 2160,
        interlaced: false,
        rate: 60,
        hdr: None,
    };
    tv.picture(Some(signal), Instant::now());
    if setup {
        tv.offer_phone_setup(Instant::now());
    }
    let mut shown = None;
    loop {
        let event = events.recv_timeout(TICK);
        let now = Instant::now();
        tv.tell_time(kernel::now(), now);
        let local = matches!(&event, Ok(Event::Local(_)));
        let question = match event {
            Ok(Event::Local(command)) => {
                panel.local(&command, &mut tv, now);
                None
            }
            Ok(Event::Question(question)) if panel.blocked(&question.line) => {
                question.answer(vec![
                    r#"{"failed":"pin","why":"choose Bluetooth first"}"#.into(),
                ]);
                None
            }
            Ok(Event::Question(question)) => Some(question),
            Ok(Event::Reply(reply)) => {
                tv.hear_guest(&reply, now);
                None
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let answer = question.map(|question| (question.prepare(&mut tv, now), question));
        // Whoever has the answer can rely on the file.
        if shown.as_deref() != tv.pin() {
            shown = tv.pin().map(ToOwned::to_owned);
            match &shown {
                Some(pin) => std::fs::write(file, pin)?,
                None => std::fs::remove_file(file)?,
            }
        }
        let order = answer.and_then(|((lines, order), question)| {
            question.answer(lines);
            order
        });
        let orders = [order, tv.pass(now)];
        tv.asks().into_iter().for_each(|ask| guests.ask(ask));
        for order in orders.into_iter().flatten() {
            println!("{order:?}");
            match order {
                Order::Off => return Ok(()),
                Order::Show(input) | Order::Wake(input) => {
                    tv.picture(input.is_socket().then_some(signal), now)
                }
                _ => {}
            }
        }
        if tv.needs_web_offers() {
            tv.web_offers(None);
        }
        if let Some((view, canvas)) = &mut display {
            let frame = scene(&tv, false);
            view.draw_with(canvas, &frame, tv.keyboard(), now);
            canvas.take_changes();
            if view.hub_uncovered() {
                tv.presented(&frame);
            }
        }
        if local {
            panel.report(&tv);
        }
    }
}

/// What `lumo-net` says when the TV is in this radio network instead of at its cable.
fn without_cable(wired: &Value, point: &Value) -> Value {
    let (mut state, mut radio) = (wired.clone(), point.clone());
    radio["link"] = "joined".into();
    radio["hardware"] = state["radio"]["hardware"].take();
    radio["address"] = state["cable"]["address"].take();
    radio["router"] = state["cable"]["router"].take();
    state["cable"]["link"] = false.into();
    state["radio"] = radio;
    state["used"] = "radio".into();
    state
}

/// Say what `lumo-net` says of itself to everybody who asks. A test of the connection always
/// ends well. A fixed address is only remembered, and the TV stays where it is.
fn network(mut server: Server, address: Address) {
    let router = Ipv4Addr::from(u32::from(address.network()) + 1);
    let other = Ipv4Addr::from(u32::from(address.broadcast()) - 1);
    let mut state = json!({"state": {
        "used": "cable",
        "cable": {"link": true, "hardware": "02:00:00:00:00:01", "address": address.to_string(),
            "router": router},
        "radio": {"link": "alone", "hardware": "02:00:00:00:00:02"},
        "names": [], "clock": null, "test": null, "known": [],
    }});
    let wired = state["state"].clone();
    let point = |name: &str, signal: i32, frequency: u32, security: &str| {
        json!({"name": name, "signal": signal, "frequency": frequency, "security": security,
            "known": false})
    };
    let networks = json!({"networks": [
        point("Home", -48, 5180, "passphrase"),
        point("Café", -71, 2412, "open"),
    ]});
    loop {
        let files: Vec<_> = server.files().collect();
        if wait(&files, Duration::from_secs(60)).is_err() {
            return;
        }
        let news = server.news();
        for client in news.clients {
            server.say(client, &state.to_string());
            server.say(client, &networks.to_string());
        }
        for (client, line) in news.lines {
            let order = NetOrder::read(&line);
            let word = order.as_ref().map_or("order", NetOrder::word);
            let why = match order {
                Some(NetOrder::State) => {
                    server.say(client, &state.to_string());
                    None
                }
                Some(NetOrder::Test) => {
                    state["state"]["test"] = json!({
                        "running": false, "router": "works", "names": "works", "internet": "works",
                    });
                    None
                }
                Some(NetOrder::Fix(_, fixed)) if fixed.address().address == other => Some("in use"),
                Some(NetOrder::Fix(medium, fixed)) => {
                    let fields = line::Value::Object(fixed.fields()).to_string();
                    let fixed = serde_json::from_str(&fields).unwrap_or_default();
                    state["state"][medium.word()]["fixed"] = fixed;
                    None
                }
                Some(NetOrder::Automatic(medium)) => {
                    state["state"][medium.word()]["fixed"] = Value::Null;
                    None
                }
                Some(NetOrder::Join { name, .. }) => {
                    let name = String::from_utf8_lossy(&name);
                    let mut points = networks["networks"].as_array().into_iter().flatten();
                    let point = points.find(|point| point["name"] == *name);
                    point.map_or(Some("no such network"), |point| {
                        state["state"] = without_cable(&wired, point);
                        None
                    })
                }
                Some(NetOrder::Forget(_)) => {
                    state["state"] = wired.clone();
                    None
                }
                Some(NetOrder::Scan | NetOrder::Switch(_)) => None,
                _ => Some("no such network"),
            };
            let end = match why {
                None => json!({"done": word}),
                Some(why) => json!({"failed": word, "why": why}),
            };
            server.say(client, &end.to_string());
        }
    }
}
