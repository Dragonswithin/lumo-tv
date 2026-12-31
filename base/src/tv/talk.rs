// SPDX-License-Identifier: GPL-2.0-or-later
//! What the other programs of Lumo can ask the TV for, and what they hear.
//!
//! `clients` brings each line and takes the answer back, in the form that `lumo_line`
//! describes. `clients::rights` says which program can give which order, so a new order needs a
//! place there, too. These are the orders:
//!
//! - `{"order":"state"}` asks for everything that the TV shows and what is set.
//!   `foreground` names the input or presented app, or is null under a cover,
//!   while opening or while dark. A Cast input never identifies a sender app.
//! - `{"order":"app","id":"app.scores"}` requests the Apps row. The returned
//!   ticket must be ready in state before confirming with the same order and
//!   `"ticket":"…"`. Only the later foreground report confirms a launch.
//! - `{"order":"set","path":"picture/backlight","value":71}` changes a setting.
//! - `{"order":"do","path":"timers/blank_screen"}` starts something: that one turns the
//!   screen off. `reset_picture_mode`, `delete_picture_mode` and `save_picture_mode` below
//!   `picture/picture_mode_edit/` are about the present picture mode. The last one has the
//!   new name as its `value`. `picture/color_calibration/reset_color_tuner` gives the white
//!   balance and the color tuner of that mode their usual values again.
//!   `system/reset_and_admin/factory_reset` makes the TV as new. The answer comes first, and
//!   then all programs of Lumo end and start again. If the TV has a PIN, it asks for that on
//!   the screen first. `service_reset` next to it restarts the
//!   whole TV and keeps everything.
//! - `{"order":"press","key":"menu"}` is a short press of a key, see `Key::named`. `hold`
//!   says that it is down or still down, and `release` that it came up.
//!   Phone Control marks a paired controller's tap with `controller_at`, the TV's
//!   monotonic clock in nanoseconds when the request arrived.
//! - `{"order":"type","text":"..."}` writes into the text that the TV asks for at the
//!   moment. A backspace, `\u0008`, takes the letter before it away.
//! - `{"order":"pin","pin":"1234"}` shows the number that a person has to type into a new
//!   phone. Without a `pin` it goes away. Phone Control can supply a
//!   six-digit `request` on both orders. Then removal only succeeds while
//!   the matching prompt is visible. The reply gives `pairing` (true at
//!   the start and false on completion), never either number.
//! - `{"order":"say","text":"..."}` shows a sentence for a few seconds.
//! - `{"order":"time","ms":1798125931000}` sets the clock, in milliseconds since the
//!   beginning of 1970 in UTC. It fails if a person has decided to set it by hand. Without
//!   `ms` it asks whether the TV wants the time now. It fails as long as the clock is right,
//!   too.
//! - `{"order":"input"}` asks only for the `id` of the input on the screen, or null while the TV
//!   shows none. `lumo-cast` asks this several times per second.
//! - `{"order":"receiver","number":"..."}` says by which number Google's Cast receiver announces
//!   itself in the network, in 32 hexadecimal digits. This comes from `lumo-cast`, too.
//! - `{"order":"casting","on":true}` says that somebody has started something on that receiver,
//!   and with `false` that nothing of that runs any more. The TV may change its input for it, see
//!   `casting`. Only with `"by_sender":true` as well may it turn on for it: then a phone or another
//!   program in the same network has done so for certain. This also comes from `lumo-cast`.
//! - `{"order":"settings"}` and `{"order":"screen"}` describe the TV for somebody who
//!   cannot see it, see `report`.
//! - `{"order":"apps"}` lists installed app IDs, names, availability and locks.
//! - `{"order":"volume-target"}` asks which output a volume key can control now.
//! - `{"order":"pointer"}` reads availability. A batch from a paired phone is one gesture update.
//! - `{"order":"keyboard"}` reads whether a phone can type into the optional desktop. With a
//!   batch of `lumo_line::typing` it types all of it or nothing.
//! - `{"order":"library-job"}` starts, polls or cancels a private Player
//!   request using a ticket, a phone visit and for starts and polls a sequence.
//! - `{"order":"transport"}` reads the current Player item for a paired phone.
//!   Include its `id` and an `action` to control it, with `position_ms` only for a seek.
//!   A successful action returns the same fields with the requested change.
//! - `{"order":"phone-setup","ticket":"..."}` is about a first pairing over Bluetooth, see
//!   `setup`, and no release knows it. Phone Control asks this way what has become of the
//!   question for that code. With `"ask":"4821"` it wants the question on the screen, with
//!   `"again":true` for a phone that the TV knows. `"end":"paired"` says that the key is saved,
//!   and any other word there why it is over. The answer is `asking`, `allowed`, `denied`,
//!   `kept` or `gone`.
//! - `{"order":"graphics"}` reads the base's cumulative local display counters.
//! - `{"order":"focus"}` reads a fixed location and row for local menu measurements.
//!
//! Some programs act for an assistant and not for a person with a phone. It may do the same.
//! These fields are for them:
//!
//! - `"from":70` in `set` is the value that the setting must still have.
//! - `"seen":"1f00c2ab"` in `press`, `hold` and `type` is the `mark` of the screen that the
//!   key is meant for.
//!
//! The answer to `state` is `{"state":{...}}` with these parts:
//!
//! - `name`: the name of the TV.
//! - `on`: whether the TV is on. While it only looks switched off, it still answers. What
//!   is set then counts from the next time on.
//! - `screen`: whether the screen is on. The sound goes on without it.
//! - `time`: the day and the time where the TV is, in the form of e-mails (RFC 2822). It is
//!   null if the TV does not know both the time and its time zone.
//! - `clock`: whether it knows the time, also without a time zone.
//! - `dolby_vision`: whether a movie from the net may come in Dolby Vision, see `dolby`. That is
//!   false for the first seconds, until the picture processor has been set up for it.
//! - `picture`: `width`, `height`, `interlaced` and `rate` of the picture that comes in, or
//!   null. `hdr` has the name of its kind if it is an HDR picture, and null if not.
//! - `sound`: the `format` of the sound that comes in, and the one that `leaves` the TV for a
//!   sound bar or the optical socket. It is null without sound, and stays the same through
//!   pauses.
//! - `inputs`: for each one its `id` and whether a device is `connected`, which is null as
//!   long as nobody knows. Hub is selected as soon as the TV switches inputs.
//!   Its `opening` flag stays true until the first page is visible.
//! - `devices`: everybody who has told the TV a name over HDMI-CEC. `address` is the number that
//!   it has there, `input` the `id` of the socket that leads to it, and `name` what it calls
//!   itself. A device without HDMI-CEC is not in this list.
//! - `receiver`: the `number` of Google's Cast receiver and the largest `video` that the TV can
//!   play for it, like `1920x1080@60`, see `receiver`. It is null while there is no receiver, and
//!   `video` alone is null while the TV's own decoder does not take the movies.
//! - `settings`: a `path` and a `value` for each. `obstacle` says why a setting has no
//!   effect at the moment. The picture mode also has its `choices`, because people can
//!   save more.
//!
//! A path is the place below `tv_settings/` in the TV's network interface, and a value is
//! the one that the interface has: a number for a level and a word for everything else.
//! Names are settings here, too.
pub(super) mod jobs;
use super::locks::Goal;
#[cfg(feature = "bluetooth-setup")]
use super::setup::Report;
use super::{Order, PIN_STAYS, PairingPrompt, Tv};
use crate::dolby;
use crate::input::Input;
use crate::keys::Key;
use crate::settings::cast;
use crate::settings::general::{CURRENT_INPUT, HUB, PLAYER, VOLUME};
use crate::settings::modes::Refused;
use crate::settings::{Kind, Setting, all, desktop};
use crate::signal::Hdr;
use lumo_line::hub;
use lumo_line::json::{Value, read};
use lumo_line::player::{CAPTIONS, CHOOSE_CAPTIONS, Order as Control};
use lumo_start::restart::{AWAKE, STANDBY, UPDATE};
use std::time::{Duration, Instant};

pub(super) const TV_NAME: &str = "system/cast_name";
const INPUT_NAME: &str = "devices/*/name_input";
const SCREEN_OFF: &str = "timers/blank_screen";
const SAVE_MODE: &str = "picture/picture_mode_edit/save_picture_mode";
const RESET_MODE: &str = "picture/picture_mode_edit/reset_picture_mode";
const DELETE_MODE: &str = "picture/picture_mode_edit/delete_picture_mode";
const RESET_TUNER: &str = "picture/color_calibration/reset_color_tuner";
const RESET_TV: &str = "system/reset_and_admin/factory_reset";
const RESTART_TV: &str = "system/reset_and_admin/service_reset";
/// The longest sentence and the longest PIN, in letters.
const LONGEST_TEXT: usize = 80;
const LONGEST_PIN: usize = 8;
/// A local question from the starter. Never changes power or keeps the TV awake.
const TRIAL: &str = "owner-trial-v1";

pub(super) type Outcome = Result<Option<Order>, &'static str>;

/// The order for a first pairing over Bluetooth.
#[cfg(feature = "bluetooth-setup")]
const SETUP: &str = "phone-setup";

/// The answer to it with this word.
#[cfg(feature = "bluetooth-setup")]
pub(super) fn setup_answer(word: &str) -> Vec<String> {
    let lines = [(SETUP, word.into()), ("done", SETUP.into())];
    lines
        .map(|line| Value::Object(vec![line]).to_string())
        .into()
}

const NO_ORDER: &str = "no such order";
const NO_SETTING: &str = "no such setting";
pub(super) const NO_VALUE: &str = "not one of its values";
const OTHER_VALUE: &str = "it has another value now";
const OTHER_SCREEN: &str = "the screen has changed";

/// The fields of an order.
struct Fields(Vec<(String, Value)>);

impl Fields {
    fn get(&self, name: &str) -> Option<&Value> {
        let field = self.0.iter().find(|(known, _)| known == name);
        field.map(|(_, value)| value)
    }

    fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    fn controller_at(&self, now: Instant) -> Option<Instant> {
        let text = self.text("controller_at")?;
        if self.0.len() != 3 || !text.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let elapsed = lumo_line::controller_time()?.checked_sub(text.parse().ok()?)?;
        now.checked_sub(Duration::from_nanos(elapsed))
    }
}

/// A path with an input in the place of its `*`.
pub(super) fn path_for(path: &str, input: Input) -> String {
    path.replace('*', &id(input))
}

/// The path of the name of an input.
pub(super) fn name_path(input: Input) -> String {
    path_for(INPUT_NAME, input)
}

/// The name of an input in a path.
pub(super) fn id(input: Input) -> String {
    input.id()
}

/// The setting with this path, and the input that the path names.
fn find(path: &str) -> Option<(&'static Setting, Option<Input>)> {
    all().find_map(|setting| {
        if !setting.path.contains('*') {
            return (setting.path == path).then_some((setting, None));
        }
        let mut inputs = Input::ALL.into_iter();
        let input = inputs.find(|input| path_for(setting.path, *input) == path)?;
        setting.is_for(input).then_some((setting, Some(input)))
    })
}

/// The word for the order in a line, as `Tv::answer` understands it.
pub fn order_of(line: &str) -> Option<String> {
    Fields(read(line)?).text("order").map(Into::into)
}

/// Whether the order in a line only asks. The TV is the same after its answer, so the screen
/// has nothing new to show. `lumo-cast` alone asks five times per second.
pub fn only_asks(line: &str) -> bool {
    let Some(fields) = read(line).map(Fields) else {
        return false;
    };
    let order = fields.text("order").unwrap_or_default();
    // A library poll can refresh a cursor on the Player owner socket.
    // It needs the dispatch cycle but never counts as a key press.
    if matches!(
        order,
        "transport" | "pointer" | "keyboard" | "library" | UPDATE | TRIAL
    ) {
        return fields.0.len() == 1;
    }
    [
        "state",
        "settings",
        "screen",
        "web",
        "graphics",
        "focus",
        "quick-connect",
        "bluetooth-remote",
        "volume-target",
        "input",
        "input-counts",
        "pointer-counts",
        "apps",
    ]
    .contains(&order)
}

impl Tv {
    /// Answer a line of another program, and do what it asks for.
    pub fn answer(&mut self, line: &str, now: Instant) -> (Vec<String>, Option<Order>) {
        self.answer_with(line, now, None)
    }

    pub(crate) fn answer_with(
        &mut self,
        line: &str,
        now: Instant,
        apps: Option<&super::apps::Inventory>,
    ) -> (Vec<String>, Option<Order>) {
        // The main loop does nothing else for a pure question, see `only_asks`.
        self.time.pass(now);
        let fields = Fields(read(line).unwrap_or_default());
        let order = fields.text("order").unwrap_or_default();
        #[cfg(feature = "bluetooth-setup")]
        if order == SETUP
            && let Some(word) = self.phone_setup(&fields, now)
        {
            return (setup_answer(word), None);
        }
        let mut answer = Vec::new();
        let words = match order {
            "state" => Some(("state", self.state())),
            "apps" => Some(("apps", self.app_list(apps.unwrap_or(&Default::default())))),
            "settings" => Some(("settings", self.describe_settings())),
            "screen" => Some(("screen", self.describe_screen())),
            "web" => Some(("web", self.web_display())),
            "graphics" => Some(("graphics", self.timing.report())),
            "focus" => Some(("focus", self.focus())),
            "quick-connect" => Some((
                "quick-connect",
                Value::Object(vec![("code", self.quick_connect_code().into())]),
            )),
            // Local test totals only. No coordinates or per-controller history.
            "pointer-counts" => {
                let (frames, gap, held, timeouts, release) = self.touchpad_profile();
                let (median, p95) = self.touchpad_percentiles();
                Some((
                    "pointer-counts",
                    Value::Object(vec![
                        ("moves", (self.touchpad_count() as i64).into()),
                        ("travel", (self.touchpad_travel() as i64).into()),
                        ("frames", (frames as i64).into()),
                        ("gap_us", (gap as i64).into()),
                        ("held", held.into()),
                        ("timeouts", (timeouts as i64).into()),
                        ("release_ms", (release as i64).into()),
                        ("median_us", (median as i64).into()),
                        ("p95_us", (p95 as i64).into()),
                    ]),
                ))
            }
            "input-counts" => Some(("input-counts", self.input_counts())),
            "input" => Some(("input", self.shown_input().into())),
            "bluetooth-remote" => Some(("bluetooth-remote", self.remote_info())),
            "volume-target" => Some(("volume-target", self.volume_target().into())),
            _ => None,
        };
        answer.extend(words.map(|words| Value::Object(vec![words]).to_string()));
        let outcome = match self.refuse(&fields) {
            Some(why) => Err(why),
            None if order == "library-job" && line.len() > jobs::REQUEST => Err(NO_VALUE),
            None if order == "library-job" => self.library_job(&fields, now).map(|line| {
                answer.push(line);
                None
            }),
            None => self.obey(order, &fields, now),
        };
        if outcome.is_ok() && order == UPDATE && fields.0.len() == 1 {
            let mode = if self.asleep { STANDBY } else { AWAKE };
            answer.push(Value::Object(vec![("power", mode.into())]).to_string());
        }
        if outcome.is_ok() && order == TRIAL {
            let ms = self.picture_elapsed(now).as_millis();
            answer.push(
                Value::Object(vec![
                    ("visible", self.screen_on().into()),
                    ("picture_ms", i64::try_from(ms).unwrap_or(i64::MAX).into()),
                    ("faults", i64::from(crate::parts::phone_faults()).into()),
                    ("base", i64::from(std::process::id()).into()),
                ])
                .to_string(),
            );
        }
        if outcome.is_ok() && order == "pointer" {
            answer.push(
                Value::Object(vec![("pointer", self.pointer_available().into())]).to_string(),
            );
        }
        if outcome.is_ok() && order == "keyboard" {
            let has_keys = self.desktop_has_keys();
            answer.push(Value::Object(vec![("keyboard", has_keys.into())]).to_string());
        }
        if outcome.is_ok() && order == "library" {
            let ticket = self.library_ticket().map(|t| t.to_string());
            answer.push(Value::Object(vec![("library", ticket.into())]).to_string());
        }
        if outcome.is_ok() && order == "transport" {
            answer.push(Value::Object(vec![("transport", self.player_transport(now))]).to_string());
            if fields.get("action").is_some() {
                self.timers.used(now);
            }
        }
        if outcome.is_ok() && order == "pin" && fields.get("request").is_some() {
            answer.push(Value::Object(vec![("pairing", self.pin.is_some().into())]).to_string());
        }
        // These come from a person or an assistant. The others are of the programs themselves.
        if outcome.is_ok()
            && order == "app"
            && let Some((ticket, _)) = self.shortcut()
        {
            answer.push(Value::Object(vec![("ticket", ticket.to_string().into())]).to_string());
        }
        if outcome.is_ok() && matches!(order, "set" | "do" | "type" | "pin" | "app") {
            self.timers.used(now);
        }
        // Everything else is about what can be seen or heard, which is nothing while the TV
        // is off.
        let always = |order: &Order| {
            use Order::{Clock, Off, Reset, Sleep};
            matches!(order, Off | Sleep | Clock(_) | Reset)
        };
        let counts = |sent: &Order| {
            !self.asleep || always(sent) || (order == UPDATE && matches!(sent, Order::Restart))
        };
        let end = match outcome {
            Ok(_) => vec![("done", order.into())],
            Err(why) => vec![("failed", order.into()), ("why", why.into())],
        };
        answer.push(Value::Object(end).to_string());
        (answer, outcome.ok().flatten().filter(counts))
    }

    /// Follow the routing of `press` and `turn`. An active bar takes
    /// keys even when it does not report a level. Without it the TV
    /// can remember a volume that none of its current outputs follows.
    fn volume_target(&self) -> &'static str {
        if self.asleep || (!self.listening && self.timers.warning().is_some()) {
            "NONE"
        } else if self.sound_bar_plays() {
            "SOUNDBAR"
        } else if self.obstacle(&VOLUME).is_some() {
            "NONE"
        } else {
            "TV"
        }
    }

    /// Why an order does not count, if the TV is not as its sender has seen it.
    fn refuse(&self, fields: &Fields) -> Option<&'static str> {
        let seen = fields.text("seen");
        if seen.is_some_and(|seen| seen != self.mark()) {
            return Some(OTHER_SCREEN);
        }
        if fields.text("path") == Some(CAPTIONS)
            && self.caption_setting().is_none_or(|(movie, word)| {
                Some(movie.as_str()) != fields.text("movie") || Some(word) != fields.text("from")
            })
        {
            return Some(OTHER_SCREEN);
        }
        let from = fields.get("from")?;
        let value = self.present(fields.text("path")?)?;
        (*from != value).then_some(OTHER_VALUE)
    }

    fn transport_action(&mut self, fields: &Fields, now: Instant) -> Outcome {
        if fields.0.len() == 1 {
            return Ok(None);
        }
        let id = fields.text("id").ok_or(NO_VALUE)?;
        let order = match (fields.text("action"), fields.0.len()) {
            (Some("play"), 3) => Control::Play,
            (Some("pause"), 3) => Control::Pause,
            (Some("stop"), 3) => Control::Stop,
            (Some("previous"), 3) => Control::Previous,
            (Some("next"), 3) => Control::Next,
            (Some("seek"), 4) => {
                let Some(Value::Number(ms)) = fields.get("position_ms") else {
                    return Err(NO_VALUE);
                };
                let ms = u64::try_from(*ms).map_err(|_| NO_VALUE)?;
                Control::Seek(Duration::from_millis(ms))
            }
            _ => return Err(NO_VALUE),
        };
        self.control_player(id, order, now)
            .then_some(None)
            .ok_or(OTHER_SCREEN)
    }

    fn obey(&mut self, order: &str, fields: &Fields, now: Instant) -> Outcome {
        let path = || fields.text("path").ok_or(NO_SETTING);
        let key = || Key::named(fields.text("key")?);
        let key = || key().ok_or("no such key");
        match order {
            "state" | "settings" | "screen" | "input" | "web" | "graphics" | "focus"
            | "quick-connect" | "apps" | "bluetooth-remote" | "volume-target" | "input-counts"
            | "pointer-counts" => Ok(None),
            // This is a separate order so rights::may never admits a
            // phone's regular "do" request through the updater's path.
            TRIAL if fields.0.len() == 1 => Ok(None),
            UPDATE if self.listening => Err("the screen is off"),
            UPDATE if self.desktop_stops_update(now) => Err("Desktop is open"),
            UPDATE if fields.0.len() == 1 => Ok(None),
            UPDATE
                if fields.0.len() == 2
                    && fields.text("restart")
                        == Some(if self.asleep { STANDBY } else { AWAKE }) =>
            {
                Ok(Some(Order::Restart))
            }
            UPDATE => Err("power changed during the update"),
            "transport" => self.transport_action(fields, now),
            "library" if fields.0.len() == 1 => Ok(None),
            "library" if fields.0.len() == 4 => {
                let ticket = fields.text("ticket").ok_or(NO_VALUE)?;
                let alias = fields.text("ask").ok_or(NO_VALUE)?;
                let name = fields.text("name").ok_or(NO_VALUE)?;
                if alias.len() != 32
                    || !alias
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    || name.chars().count() > 32
                    || name.chars().any(char::is_control)
                {
                    return Err(NO_VALUE);
                }
                if self
                    .library_ticket()
                    .is_some_and(|live| live.to_string() == ticket)
                {
                    self.ask_library(alias, name, now);
                }
                Ok(None)
            }
            "library" => Err(NO_VALUE),
            "pointer" if fields.0.len() == 1 => Ok(None),
            "pointer" if fields.0.len() == 2 => {
                let batch = fields
                    .text("batch")
                    .and_then(lumo_line::pointer::Batch::read)
                    .ok_or(NO_VALUE)?;
                self.touchpad(batch, now)
            }
            "pointer" => Err(NO_VALUE),
            "keyboard" if fields.0.len() == 1 => Ok(None),
            "keyboard" if fields.0.len() == 2 => {
                let batch = fields
                    .text("batch")
                    .and_then(lumo_line::typing::Batch::read)
                    .ok_or(NO_VALUE)?;
                self.type_in_desktop(&batch, now).map(|()| None)
            }
            "keyboard" => Err(NO_VALUE),
            "app" => {
                let id = fields.text("id").ok_or(NO_VALUE)?;
                let before = self.input;
                let accepted = match fields.get("ticket") {
                    None => self.prepare_shortcut(id, now),
                    Some(Value::Text(t)) => self.take_shortcut(id, t, now),
                    _ => false,
                };
                if !accepted {
                    return Err(NO_VALUE);
                }
                // Preparing Apps from another input selects Hub once.
                // Confirming the ticket must not retune the display.
                Ok((before != self.input).then_some(Order::Show(self.input)))
            }
            "set" => self.set(path()?, fields.get("value"), now),
            "do" => self.start(path()?, fields.text("value"), now),
            "time" => self.take_time(fields.get("ms"), now),
            "receiver" => {
                let number = fields.text("number").unwrap_or_default();
                self.meet_receiver(number).then_some(None).ok_or(NO_VALUE)
            }
            "casting" => match fields.get("on") {
                Some(Value::Flag(on)) => {
                    let by_sender = matches!(fields.get("by_sender"), Some(Value::Flag(true)));
                    Ok(self.casts(*on, by_sender, now))
                }
                _ => Err(NO_VALUE),
            },
            "press" => {
                let order = if fields.get("controller_at").is_some() {
                    let at = fields.controller_at(now).ok_or(NO_VALUE)?;
                    self.controller_press(key()?, at, now)
                } else {
                    self.press(key()?, now)
                };
                self.release();
                Ok(order)
            }
            "hold" if fields.get("controller_at").is_some() => Err(NO_VALUE),
            "hold" => {
                let key = key()?;
                if self.held.is_some_and(|held| held.key == key) {
                    self.hold(now);
                    return Ok(None);
                }
                Ok(self.press(key, now))
            }
            "release" => {
                self.release();
                Ok(None)
            }
            "pin" | "type" | "say" if self.asleep => Err("the TV is off"),
            // Nothing may cover the question or stand in for it.
            #[cfg(feature = "bluetooth-setup")]
            "pin" | "say" if self.setup_open() => Err("a phone is being set up"),
            "pin" => self.pairing_prompt(fields, now),
            "type" => {
                let text = fields.text("text").unwrap_or_default();
                let menu = self.menu.as_mut();
                let taken = menu.is_some_and(|menu| menu.take_text(text, now))
                    || self.web_take_text(text, now)
                    || self.player_take_text(text, now);
                taken.then_some(None).ok_or("nothing asks for text")
            }
            "say" => {
                let text = fields.text("text").unwrap_or_default();
                let clean = text.chars().filter(|letter| !letter.is_control());
                let text: String = clean.take(LONGEST_TEXT).collect();
                self.say(&text, now);
                Ok(None)
            }
            _ => Err(NO_ORDER),
        }
    }

    /// `None` if the order makes no sense.
    #[cfg(feature = "bluetooth-setup")]
    fn phone_setup(&mut self, fields: &Fields, now: Instant) -> Option<&'static str> {
        let ticket = fields.text("ticket")?;
        let report = match (fields.get("ask"), fields.get("end")) {
            (None, None) => Report::State,
            (Some(Value::Text(number)), None) => Report::Ask {
                number: number.as_bytes().try_into().ok()?,
                again: matches!(fields.get("again"), Some(Value::Flag(true))),
            },
            (None, Some(Value::Text(why))) if why == "paired" => Report::Paired,
            (None, Some(Value::Text(why))) => Report::End(why.clone()),
            _ => return None,
        };
        if let Report::Ask { number, .. } = &report
            && !number.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        Some(self.setup_report(ticket, report, now))
    }

    fn pairing_prompt(&mut self, fields: &Fields, now: Instant) -> Outcome {
        let request = match fields.get("request") {
            None => None,
            Some(Value::Number(n @ 100_000..=999_999)) => Some(*n),
            _ => return Err(NO_VALUE),
        };
        match fields.get("pin") {
            Some(Value::Text(code))
                if (1..=LONGEST_PIN).contains(&code.len())
                    && code.bytes().all(|b| b.is_ascii_digit()) =>
            {
                if !self.screen_on() {
                    return Err("the screen is off");
                }
                self.cancel_shortcut();
                self.pin = Some(PairingPrompt {
                    code: code.clone(),
                    request,
                    until: now + PIN_STAYS,
                });
            }
            Some(_) => return Err(NO_VALUE),
            None => {
                // Checking and taking the live prompt must happen in one
                // turn. Back, Screen Off or a new request invalidates it.
                if request.is_some()
                    && (!self.screen_on()
                        || self
                            .pin
                            .as_ref()
                            .is_none_or(|p| p.request != request || p.until <= now))
                {
                    return Err(OTHER_SCREEN);
                }
                self.pin = None;
            }
        }
        Ok(None)
    }

    fn set(&mut self, path: &str, value: Option<&Value>, now: Instant) -> Outcome {
        let value = value.ok_or(NO_VALUE)?;
        if path == CAPTIONS {
            return match value {
                Value::Text(word) if self.set_captions(word, now) => Ok(None),
                _ => Err(NO_VALUE),
            };
        }
        if path == CURRENT_INPUT.path && matches!(value,Value::Text(name) if name==hub::NAME) {
            if !self.has_hub() || self.asleep || self.listening {
                return Err(NO_VALUE);
            }
            return Ok(self.open_hub(now));
        }
        // Enabling the radio, adding devices and what the desktop's pages may reach belong to
        // the on-screen menu.
        if path == crate::settings::general::BLUETOOTH.path
            || path == crate::settings::general::CONTROL_WITHOUT_WIFI.path
            || desktop::ALL.iter().any(|own| own.path == path)
        {
            return Err(NO_SETTING);
        }
        if [&HUB, &PLAYER]
            .into_iter()
            .any(|part| path == part.path && !self.parts.contains(&part))
        {
            return Err(NO_SETTING);
        }
        if cast::ALL
            .iter()
            .any(|own| own.path == path && self.lacks_cast_for(own))
        {
            return Err(NO_SETTING);
        }
        let mut inputs = Input::ALL.into_iter();
        let named = inputs.find(|input| name_path(*input) == path);
        if path == TV_NAME || named.is_some() {
            let Value::Text(name) = value else {
                return Err(NO_VALUE);
            };
            match named {
                Some(input) => self.name_input(input, name),
                None => self.name_tv(name),
            }
            return Ok(None);
        }
        let (setting, input) = find(path).ok_or(NO_SETTING)?;
        let input = input.unwrap_or(self.input);
        let value = self.number(setting, input, value).ok_or(NO_VALUE)?;
        // Hub enters only through open_hub above, including its lock check.
        if *setting == CURRENT_INPUT && Input::at(value).is_none() {
            return Err(NO_VALUE);
        }
        let is_cast = *setting == CURRENT_INPUT && Input::at(value) == Some(Input::CAST);
        if is_cast && !self.has_cast() {
            return Err(NO_VALUE);
        }
        if is_cast && !self.cast_network() {
            self.say(super::casting::OFFLINE, now);
            return Err(super::casting::OFFLINE);
        }
        Ok(self.change_of(setting, input, value, now))
    }

    /// The value that another program means.
    fn number(&self, setting: &Setting, input: Input, value: &Value) -> Option<i16> {
        let (lowest, highest) = self.settings.limits(setting);
        match (setting.kind, value) {
            (Kind::Level(..), Value::Number(level)) => {
                let level = i16::try_from(*level).ok();
                level.filter(|level| (lowest..=highest).contains(level))
            }
            (Kind::Level(..), _) => None,
            (_, Value::Text(word)) => {
                // A picture mode is the same one with and without its star.
                let plain = |word: &str| word.trim_end_matches('*').to_owned();
                let choices = self.settings.choices(setting, input);
                let place = choices.iter().position(|known| plain(known) == plain(word));
                place.map(|place| place as i16)
            }
            _ => None,
        }
    }

    fn start(&mut self, path: &str, value: Option<&str>, now: Instant) -> Outcome {
        match path {
            CHOOSE_CAPTIONS => self
                .choose_captions(value, now)
                .then_some(None)
                .ok_or(NO_VALUE),
            SCREEN_OFF if self.listening || self.asleep => Ok(None),
            SCREEN_OFF => Ok(self.listen(now)),
            RESET_MODE => Ok(self.reset_mode()),
            RESET_TUNER => Ok(self.reset_tuner()),
            DELETE_MODE => Ok(self.delete_mode()),
            RESET_TV if self.has_pin() && self.asleep => Err("the TV is off"),
            RESET_TV if self.has_pin() => Ok(self.ask_for_pin(Goal::Reset, now)),
            RESET_TV => Ok(Some(Order::Reset)),
            // It would come back with a picture, although somebody has switched it off.
            RESTART_TV if self.asleep => Err("the TV is off"),
            RESTART_TV => Ok(self.restart(Order::Restart, now)),
            SAVE_MODE => {
                let name = value.unwrap_or_default();
                let saved = self.save_mode(name);
                saved.map(Some).map_err(|refused| match refused {
                    Refused::NoName => "no name",
                    Refused::Taken => "name is taken",
                    Refused::Full => "no more room",
                })
            }
            _ => Err(NO_SETTING),
        }
    }

    /// Standby closes the visit but keeps the input to show on wake.
    pub(super) fn hub_current(&self) -> bool {
        self.hub_selected() || (self.asleep && self.input == Input::APP && self.has_hub())
    }

    /// The input whose picture can be seen.
    fn shown_input(&self) -> Option<String> {
        if self.asleep || self.listening || self.hub_unavailable() {
            return None;
        }
        Some(match self.hub_selected() {
            true => hub::ID.into(),
            false => id(self.input),
        })
    }

    fn state(&self) -> Value {
        let input = |input: Input| {
            let connected = self.connected(input);
            Value::Object(vec![
                ("id", id(input).into()),
                ("connected", connected.into()),
            ])
        };
        let device = |(address, input, name): (u8, Input, &str)| {
            Value::Object(vec![
                ("address", i64::from(address).into()),
                ("input", id(input).into()),
                ("name", name.into()),
            ])
        };
        let devices: Vec<_> = self.players.names().map(device).collect();
        let mut inputs = Input::ALL.map(input).to_vec();
        if self.has_cast() {
            inputs.push(input(Input::CAST));
        }
        if self.has_hub() {
            inputs.push(Value::Object(vec![
                ("id", hub::ID.into()),
                ("connected", Value::Nothing),
                ("opening", self.hub_opening().into()),
            ]));
        }
        let picture = self.signal.map(|signal| {
            Value::Object(vec![
                ("width", i64::from(signal.width).into()),
                ("height", i64::from(signal.height).into()),
                ("interlaced", signal.interlaced.into()),
                ("rate", i64::from(signal.rate).into()),
                ("hdr", signal.hdr.map(Hdr::name).into()),
            ])
        });
        let sound = self.sound.map(|sound| {
            Value::Object(vec![
                ("format", sound.format.title().into()),
                ("leaves", sound.leaves.title().into()),
            ])
        });
        Value::Object(vec![
            ("name", self.settings.tv_name().into()),
            ("on", (!self.asleep).into()),
            ("screen", (!self.listening).into()),
            ("time", self.stamp().into()),
            ("clock", self.knows_time().into()),
            ("dolby_vision", dolby::is_ready().into()),
            ("picture", picture.into()),
            ("sound", sound.into()),
            ("inputs", inputs.into()),
            ("foreground", self.foreground().into()),
            (
                "shortcut",
                self.shortcut()
                    .map(|(ticket, ready)| {
                        Value::Object(vec![
                            ("ticket", ticket.to_string().into()),
                            ("ready", ready.into()),
                        ])
                    })
                    .into(),
            ),
            ("devices", devices.into()),
            ("receiver", self.describe_receiver()),
            ("settings", self.set_values().into()),
        ])
    }

    fn set_values(&self) -> Vec<Value> {
        let mut values = Vec::new();
        for setting in all() {
            if [&HUB, &PLAYER].contains(&setting) && !self.parts.contains(&setting) {
                continue;
            }
            if self.lacks_cast_for(setting) {
                continue;
            }
            if setting.path.contains('*') {
                for input in Input::ALL
                    .into_iter()
                    .filter(|input| setting.is_for(*input))
                {
                    let value = self.word(setting, input);
                    values.push(entry(path_for(setting.path, input), value));
                }
                continue;
            }
            let mut fields = vec![
                ("path", setting.path.into()),
                ("value", self.word(setting, self.input)),
            ];
            if let Some(obstacle) = self.obstacle(setting) {
                fields.push(("obstacle", obstacle.into()));
            }
            if let Kind::Mode = setting.kind {
                let choices = self.settings.choices(setting, self.input).into_iter();
                fields.push((
                    "choices",
                    choices.map(Value::from).collect::<Vec<_>>().into(),
                ));
            }
            values.push(Value::Object(fields));
        }
        for input in Input::ALL {
            let name = self.settings.input_name(input).unwrap_or_default();
            values.push(entry(name_path(input), name.into()));
        }
        if let Some((movie, word)) = self.caption_setting() {
            values.push(Value::Object(vec![
                ("path", CAPTIONS.into()),
                ("value", word.into()),
                ("movie", movie.into()),
            ]));
        }
        values.push(entry(TV_NAME.into(), self.settings.tv_name().into()));
        values
    }

    /// The value with this path as `state` has it.
    fn present(&self, path: &str) -> Option<Value> {
        if path == CAPTIONS {
            return Some(self.caption_setting()?.1.into());
        }
        if path == TV_NAME {
            return Some(self.settings.tv_name().into());
        }
        let mut inputs = Input::ALL.into_iter();
        if let Some(input) = inputs.find(|input| name_path(*input) == path) {
            let name = self.settings.input_name(input);
            return Some(name.unwrap_or_default().into());
        }
        let (setting, input) = find(path)?;
        Some(self.word(setting, input.unwrap_or(self.input)))
    }

    /// The value of a setting as the network interface has it.
    fn word(&self, setting: &Setting, input: Input) -> Value {
        if *setting == CURRENT_INPUT && self.input == Input::APP {
            // Keep the phone's text setting writable while the TV
            // waits for a replacement for a missing startup input.
            return if self.hub_current() { hub::NAME } else { "" }.into();
        }
        self.word_for(setting, input, self.value_of(setting, input))
    }

    /// Any other value in the same form.
    pub(super) fn word_for(&self, setting: &Setting, input: Input, value: i16) -> Value {
        match setting.kind {
            Kind::Level(..) => i64::from(value).into(),
            _ => self.settings.word(setting, input, value).into(),
        }
    }
}

fn entry(path: String, value: Value) -> Value {
    Value::Object(vec![("path", path.into()), ("value", value)])
}

#[cfg(test)]
mod tests;
