// SPDX-License-Identifier: GPL-2.0-or-later
//! Scenes by name, for the examples that show them. A plus sign joins two of them, as in
//! `label-2+volume-35`. The numbers are sockets, 1 to 5, or the volume:
//!
//! - `nothing`, `welcome`, `notice`, `long-notice`, `pin-1234`
//! - `volume-35`, `muted-35`
//! - `choice-1-5`: the chosen socket and the focus, 6 for the menu. `names-1-5` has names
//!   of devices.
//! - `label-2`, `named-1`: a socket with a picture, without and with a name.
//! - `empty-2`, `asleep-3`, `refused-4`: why a socket has no picture.
//! - `page-picture-3`: a page of the menu from `pages` with the focus on row 3, counted
//!   from 0. `page-picture-3-45` gives that row another value, and with `alone` instead
//!   of `page` only that row stays.
//! - `password-5`: the keyboard after five letters, and `name-5` one for a name. After
//!   `password-5-` can come what somebody did then: `large`, `capitals`, `signs`, `show`,
//!   or `text` and `title` for the ways there. `pin-4` asks for a PIN and `newpin-4` for a
//!   new one.
mod keyboards;
mod pages;

use lumo_base::input::Input;
use lumo_base::keyboard::Keyboard;
use lumo_base::signal::Signal;
use lumo_base::view::{Choice, Scene, Socket, State, Volume};

const FULL_HD: State = picture(1920, 1080);
const UHD: State = picture(3840, 2160);
const STATES: [State; 5] = [FULL_HD, State::Asleep, State::Empty, State::Connected, UHD];
const NAMES: [&str; 5] = [
    "PlayStation 5",
    "Nintendo Switch",
    "",
    "Büro-PC",
    "Blu-ray-Spieler",
];
const NOTICE: &str = "The TV turns off in one minute.";
const LONG_NOTICE: &str =
    "The TV turns off in one minute, because nothing has sent a picture for a while.";

const fn picture(width: u16, height: u16) -> State {
    State::Picture(Signal {
        width,
        height,
        interlaced: false,
        rate: 60,
        hdr: None,
    })
}

fn socket(input: Input, named: bool, state: State) -> Socket {
    let name = NAMES[usize::from(input.number()) - 1];
    Socket {
        input,
        name: (named && !name.is_empty()).then(|| name.into()),
        state,
        purpose: None,
    }
}

/// The scene with this name, and the keyboard over it.
pub fn scene(name: &str) -> Option<(Scene, Option<Keyboard>)> {
    let (mut scene, mut keyboard) = (Scene::default(), None);
    for part in name.split('+') {
        let words: Vec<_> = part.split('-').collect();
        if let [
            kind @ ("password" | "name" | "pin" | "newpin"),
            count,
            after @ ..,
        ] = &words[..]
        {
            let after = after.first().copied();
            keyboard = Some(keyboards::find(kind, count.parse().ok()?, after)?);
            continue;
        }
        if let [kind @ ("page" | "alone"), page, focus, value @ ..] = &words[..] {
            let value = value.first().map(|value| value.parse()).transpose().ok()?;
            let alone = *kind == "alone";
            let focus = match *focus {
                "title" => None,
                row => Some(row.parse().ok()?),
            };
            scene.page = Some(pages::find(page, focus, alone, value)?);
            continue;
        }
        let mut words = part.rsplitn(2, '-');
        let (last, first) = (words.next()?, words.next().unwrap_or_default());
        let input = last.parse().ok().and_then(Input::hdmi);
        let volume = |muted| {
            let level = last.parse().ok()?;
            Some(Some(Volume { level, muted }))
        };
        let trouble = |state| Some(Some(socket(input?, false, state)));
        match first {
            "" if last == "nothing" => {}
            "" if last == "welcome" => scene.welcome = true,
            "" if last == "notice" => scene.notice = Some(NOTICE.into()),
            "long" => scene.notice = Some(LONG_NOTICE.into()),
            "pin" => scene.pin = Some(last.into()),
            "volume" => scene.volume = volume(false)?,
            "muted" => scene.volume = volume(true)?,
            "label" => scene.label = Some(socket(input?, false, FULL_HD)),
            "named" => scene.label = Some(socket(input?, true, UHD)),
            "empty" => scene.trouble = trouble(State::Empty)?,
            "asleep" => scene.trouble = trouble(State::Asleep)?,
            "refused" => scene.trouble = trouble(UHD)?,
            _ => {
                let (kind, chosen) = first.split_once('-')?;
                if !["choice", "names"].contains(&kind) {
                    return None;
                }
                let sockets = Input::ALL.into_iter().map(|input| {
                    let state = STATES[usize::from(input.number()) - 1];
                    socket(input, kind == "names", state)
                });
                scene.choice = Some(Choice {
                    sockets: sockets.collect(),
                    chosen: Input::hdmi(chosen.parse().ok()?)?,
                    focus: input
                        .map_or(lumo_base::input::Card::Menu, lumo_base::input::Card::Socket),
                    hub: None,
                    has_cast: false,
                });
            }
        }
    }
    Some((scene, keyboard))
}
