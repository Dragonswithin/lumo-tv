// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo Home on this TV: its keys, what it knows about the inputs, and its picture.
//!
//! `Home` (home/src/lib.rs) only decides what to show. `Launcher` reads the inputs for
//! it, carries out the choice of an input, and hands each picture to the window. A
//! choice on the page for optional parts waits in `Launcher::choice`. service.rs carries
//! it out after the request, because the key may come from the very part that is removed.
//!
//! A phone gets its answer before the new picture is drawn, because a picture takes
//! longer than anything else here. So nothing except `draw` draws. Home takes OK only
//! for what is on the screen, which it knows from the window's answers.
//!
//! The TV draws its own menus below this window. Home therefore closes for each key that
//! opens one of them, and whenever an app starts, the input changes or the TV sleeps.
//!
//! The TV gets a Home key only while it is not on. Otherwise it would hide its input and
//! ask Lumo for VIZIO's home page, so the key does nothing while the window is not usable.
//!
//! With SmartCast as its input and no app open, the TV shows nothing at all, and nobody
//! could see what to press. VIZIO's manager always opens SmartCast Home then. Here,
//! `come_back` opens Home. Whatever closes Home says when to look for that (`leave`). If
//! that is too early for an app, Home closes again as soon as the app is there (`look`).
//! The TV tells each change only once. So if a question about it fails, `come_back` asks
//! again. Home also does something else that every app does, or the input before that would
//! stay black when someone goes back to it (`take_over`).
use crate::extras::Extras;
use crate::phones::Phones;
use crate::television::{POWER, Television, is_on};
use crate::window::Window;
use lumo_home::extra::page::Change;
use lumo_home::remote::{APP, INFO, INPUTS, KEYS, LAUNCH, navigation, observe_signal, success};
use lumo_home::tv::Tv;
use lumo_home::{Home, Key, Message, Page, Reply, Screen, number, render, smartcast};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The kind of `app` that is an input.
const INPUT: u64 = 8;
/// The kinds of pages in the TV's browser. Page 1 is VIZIO's home page in both of them.
const PAGES: [u64; 2] = [2, 4];
/// Where the TV takes a new input, and the one for apps.
const SOURCE: &str = "system/input/current_input";
const SMARTCAST: &str = "cast";
/// How long Home waits for the result of a choice.
const PATIENCE: Duration = Duration::from_secs(8);
/// The pause between two looks for a chosen input.
const LOOK: Duration = Duration::from_millis(500);
/// Sets of keys that open something of the TV's own: menus, picture sizes, inputs.
const MENUS: [u64; 3] = [4, 6, 7];
/// Back and Exit are in the same sets, but lead out of it.
const OUT: [(u64, u64); 2] = [(4, 0), (4, 3)];
/// How long the TV may show nothing before Home opens by itself. This is for a change
/// that the TV has told, and for `OUT`.
const EMPTY: Duration = Duration::from_secs(3);
/// While an app starts. VIZIO's manager allows as much for its waiting picture.
const START: Duration = Duration::from_secs(10);
/// While someone may use something of the TV's own. The TV does not say when that is
/// gone, unless it was the menu.
const ASIDE: Duration = Duration::from_secs(20);

pub struct Launcher<W> {
    pub window: W,
    home: Home,
    /// Numbers for the looks at the inputs and the lists of optional parts.
    looks: u64,
    reports: u64,
    /// Whether the TV's menu is open.
    menu: bool,
    /// Whether it or a PIN has to stay visible, when `come_back` was called last.
    covered: bool,
    /// When to look what is behind Home, or whether the TV shows nothing without it.
    empty: Option<Instant>,
    /// The input or the app that was behind Home at the last look, or `Null` for nothing.
    /// `None` if nobody knows.
    behind: Option<Value>,
    /// The picture that the window has been asked to show. `None` if it is hidden.
    shown: Option<u64>,
    /// When to take the TV's connection for Home, if nothing is behind it then.
    take: Option<Instant>,
    /// A chosen input that the TV does not show yet: its request and the next look.
    switch: Option<(u64, Instant)>,
    /// What the owner has chosen for a row of the last report of optional parts.
    choice: Option<(u8, Change)>,
}

/// The Home key, as a phone and the TV name it.
pub fn home_key() -> Value {
    json!([{"CODESET": 4, "CODE": 15, "ACTION": "KEYPRESS"}])
}

/// The input or the app that the TV shows, or `Null` for nothing.
fn behind<T: Tv>(tv: &mut Television<T>) -> Option<Value> {
    let reply = smartcast::answer(tv, true, "GET", APP, b"").ok()?;
    success(&reply.body).then(|| reply.body["ITEM"]["VALUE"].clone())
}

/// Ask for an app or an input, with the rules for a phone. Returns whether the TV has
/// accepted.
fn launch<T: Tv>(tv: &mut Television<T>, app: &Value) -> bool {
    let body = json!({"VALUE": app}).to_string();
    let reply = smartcast::answer(tv, true, "PUT", LAUNCH, body.as_bytes());
    reply.is_ok_and(|reply| success(&reply.body))
}

impl<W: Window> Launcher<W> {
    pub fn new(window: W) -> Self {
        Self {
            window,
            home: Home::new(PATIENCE),
            looks: 0,
            reports: 0,
            menu: false,
            covered: false,
            empty: None,
            behind: None,
            shown: None,
            take: None,
            switch: None,
            choice: None,
        }
    }

    /// What Home shows, or would show.
    pub fn screen(&self) -> Screen {
        self.home.screen()
    }

    pub fn page(&self) -> Page {
        self.screen().page
    }

    /// When `expire` has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        let look = self.switch.map(|(_, due)| due);
        let empty = self.empty.filter(|_| !self.covered);
        let (take, window) = (self.taking(), self.window.due());
        let times = [self.home.deadline(), look, empty, take, window];
        times.into_iter().flatten().min()
    }

    /// The same for `take_over`. The picture comes first, because people wait for it.
    fn taking(&self) -> Option<Instant> {
        let visible = self.shown.is_some() && self.window.due().is_none();
        self.take.filter(|_| visible)
    }

    fn tell(&mut self, message: Message, now: Instant) -> Reply {
        let reply = self.home.handle(message, now);
        self.settle(now);
        reply
    }

    /// Once Home has an answer about the chosen input, nobody has to look for it. If the TV
    /// has not shown it, something else may have come up meanwhile.
    fn settle(&mut self, now: Instant) {
        if self.home.screen().pending.is_none() && self.switch.take().is_some() {
            self.expect(now);
        }
    }

    /// Tell Home which input the TV shows, and what it knows about its signal. Home closes
    /// if something else has come up behind it.
    pub fn look<T: Tv>(&mut self, tv: &mut Television<T>, now: Instant) {
        let open = self.page() != Page::Closed;
        let mut get = |path| {
            let reply = smartcast::answer(tv, true, "GET", path, b"");
            reply.map(|reply| reply.body).unwrap_or_default()
        };
        // An input that changes between the questions spoils the answer once.
        let view = (0..2).find_map(|_| observe_signal(&get(INPUTS), &get(INFO), &get(INPUTS)));
        self.looks += 1;
        let message = match view {
            Some(view) => Message::Observe {
                seq: self.looks,
                id: self.switch.map(|(id, _)| id),
                view,
            },
            // A change is under way. The next look comes soon.
            None if self.switch.is_some() => return,
            None => Message::Lost,
        };
        self.tell(message, now);
        // Until a chosen input is there, `behind` says what was there before.
        if self.switch.is_none() {
            self.compare(tv, open, now);
        }
    }

    /// The second half of `look`. `open` says whether Home was open before the first one,
    /// which can also close it.
    fn compare<T: Tv>(&mut self, tv: &mut Television<T>, open: bool, now: Instant) {
        let Some(shown) = behind(tv) else {
            return self.expect(now + EMPTY);
        };
        let before = self.behind.replace(shown);
        if open && before.is_some() && before != self.behind {
            self.leave(now);
        }
    }

    /// The TV's menu opens or closes. The TV draws it below Home.
    pub fn menu(&mut self, open: bool, now: Instant) {
        self.menu = open;
        if open {
            self.leave(now);
        } else if self.page() == Page::Closed {
            self.empty = Some(now);
        }
    }

    /// The TV has been turned on, or off. It then opens an input or asks for an app.
    pub fn power(&mut self, on: bool, now: Instant) {
        self.menu = false;
        if on {
            self.expect(now + START);
        } else {
            self.close();
        }
    }

    /// Whatever the TV has told is lost, perhaps also that its menu has closed.
    pub fn missed<T: Tv>(&mut self, tv: &mut Television<T>, now: Instant) {
        self.menu = false;
        self.changed(tv, now);
    }

    /// Something else may be on the screen.
    pub fn changed<T: Tv>(&mut self, tv: &mut Television<T>, now: Instant) {
        if self.page() == Page::Closed {
            self.expect(now + EMPTY);
        } else {
            self.look(tv, now);
        }
    }

    /// Look at that time what the TV shows. If that is nothing, Home opens. Several reasons
    /// for this may come together, and the last one counts.
    fn expect(&mut self, time: Instant) {
        self.empty = self.empty.max(Some(time));
    }

    /// Open Home, unless its window rests after some failures.
    pub fn open<T: Tv>(&mut self, tv: &mut Television<T>, now: Instant) {
        if !self.window.usable(now) {
            return self.expect(now + START);
        }
        (self.empty, self.behind) = (None, None);
        self.look(tv, now);
        let home = Message::Remote {
            method: "PUT".to_owned(),
            path: KEYS.to_owned(),
            body: json!({"KEYLIST": home_key()}),
        };
        self.tell(home, now);
        self.take = Some(now);
    }

    /// Take the TV's connection for picture and sound, if nothing is behind Home.
    ///
    /// The TV has only one, and each app takes it when it opens. The TV itself never takes
    /// it from an input for SmartCast alone. It hides the picture and the sound whenever
    /// someone chooses an input, and shows them again once the connection has a signal from
    /// it. If that input still has the connection, nothing happens, and it stays black.
    fn take_over<T: Tv>(&mut self, tv: &mut Television<T>, now: Instant) {
        self.take = None;
        match behind(tv) {
            Some(Value::Null) => {
                if self.window.take_over(now).is_err() {
                    self.give_up(now);
                }
            }
            // An input or an app has it.
            Some(_) => {}
            None => self.take = Some(now + EMPTY),
        }
    }

    /// The TV wants an app. If Lumo cannot open it, Home opens in its place.
    ///
    /// The TV has hidden the picture and the sound of its input for the app, and shows them
    /// again after a real change (`take_over`). VIZIO's manager opens its home page then,
    /// which makes SmartCast the input. So Lumo chooses SmartCast as well, even if the owner
    /// has taken it off the list of inputs. Otherwise Home would be above an input that is
    /// black. For an app that opens, the TV changes its input itself.
    pub fn stand_in<T: Tv>(&mut self, tv: &mut Television<T>, app: &Value, now: Instant) {
        if launch(tv, app) {
            return self.make_way(now);
        }
        // For SmartCast itself the TV wants VIZIO's home page.
        let page = app["NAME_SPACE"].as_u64();
        let chosen = app["APP_ID"] == "1" && page.is_some_and(|kind| PAGES.contains(&kind));
        // If nobody knows what is there, SmartCast does no harm.
        if !chosen && behind(tv).is_none_or(|shown| shown["NAME_SPACE"] == INPUT) {
            // Home opens in any case.
            let _ = tv.write(SOURCE, "T_STRING_V1", &SMARTCAST.into());
        }
        if self.page() == Page::Closed {
            self.open(tv, now);
        }
    }

    /// An input that is changing goes on doing so.
    fn close(&mut self) {
        self.home.release_control();
        (self.empty, self.take) = (None, None);
    }

    /// Close Home for something else, which has to be there at this time.
    pub fn leave(&mut self, time: Instant) {
        self.close();
        self.empty = Some(time);
    }

    /// Close Home for an app or an input that the TV has accepted.
    pub fn make_way(&mut self, now: Instant) {
        self.leave(now + START);
    }

    /// Close Home so that someone can use what the TV itself shows, such as its list of
    /// inputs. That works without a phone, even if there is nothing behind Home.
    pub fn step_aside(&mut self, now: Instant) {
        self.leave(now + ASIDE);
    }

    /// Open Home if it is time and the TV shows nothing. The TV draws its menu and a PIN
    /// below Home, so this waits until they are gone.
    pub fn come_back<T: Tv>(&mut self, tv: &mut Television<T>, pin: bool, now: Instant) {
        self.covered = self.menu || pin;
        if self.covered || self.empty.is_none_or(|due| now < due) {
            return;
        }
        self.empty = None;
        if self.page() != Page::Closed {
            return self.compare(tv, true, now);
        }
        let shown = match tv.read(POWER) {
            Ok(power) if power.value != 1 => return,
            Ok(_) => behind(tv),
            Err(_) => None,
        };
        match shown {
            Some(Value::Null) => {
                self.open(tv, now);
                // If an app has come up by now, what the TV says about it closes Home.
                self.behind = shown;
            }
            Some(_) => {}
            None => self.expect(now + EMPTY),
        }
    }

    /// Keys of a paired phone. Returns `false` if they are for the TV.
    pub fn press<T: Tv>(&mut self, tv: &mut Television<T>, body: &Value, now: Instant) -> bool {
        self.expire(tv, now);
        let before = self.page();
        match navigation(before, "PUT", KEYS, body) {
            // Nobody would see it, and it would still be open when the TV wakes up.
            Some(Key::Home) if !is_on(tv) => return false,
            Some(Key::Home) => {
                self.open(tv, now);
                return true;
            }
            Some(_) => {}
            None => {
                let keys = body["KEYLIST"].as_array().into_iter().flatten();
                let mut codes =
                    keys.filter_map(|key| key["CODESET"].as_u64().zip(key["CODE"].as_u64()));
                match codes.find(|(set, _)| MENUS.contains(set)) {
                    Some(code) if OUT.contains(&code) => self.leave(now + EMPTY),
                    Some(_) => self.step_aside(now),
                    None => {}
                }
                return false;
            }
        }
        let key = Message::Remote {
            method: "PUT".to_owned(),
            path: KEYS.to_owned(),
            body: body.clone(),
        };
        match self.tell(key, now) {
            Reply::Pass => return false,
            Reply::Switch { id, port } => self.change_input(tv, id, number(port), now),
            Reply::Change { row, change, .. } => self.choice = Some((row, change)),
            Reply::Closed => self.leave(now),
            _ if before != Page::Signal && self.page() == Page::Signal => self.look(tv, now),
            _ => {}
        }
        true
    }

    fn change_input<T: Tv>(&mut self, tv: &mut Television<T>, id: u64, port: u8, now: Instant) {
        let input = json!({"NAME_SPACE": INPUT, "APP_ID": format!("hdmi{port}")});
        let accepted = launch(tv, &input);
        self.switch = Some((id, now + LOOK));
        self.tell(Message::Ack { id, accepted }, now);
    }

    /// Carry out what the owner has chosen on the page for optional parts, and show what
    /// is installed now. While Home is open, this has to follow each request and event.
    pub fn arrange(&mut self, extras: &mut Extras, phones: &mut Phones, now: Instant) {
        if let Some((row, change)) = self.choice.take() {
            // The new list tells the owner whether it has worked.
            let _ = extras.change(row, change, |client| phones.remove(client).map(drop));
        }
        if self.page() != Page::Closed {
            self.reports += 1;
            let (report, rows) = (self.reports, extras.report(now));
            self.tell(Message::Extras { report, rows }, now);
        }
    }

    /// Do what the time demands.
    pub fn expire<T: Tv>(&mut self, tv: &mut Television<T>, now: Instant) {
        if self.window.due().is_some_and(|due| now >= due) {
            self.receipt(now);
        }
        if self.switch.is_some_and(|(_, due)| now >= due) {
            self.look(tv, now);
            if let Some((_, due)) = &mut self.switch {
                *due = Instant::now() + LOOK;
            }
        }
        if self.taking().is_some_and(|due| now >= due) {
            self.take_over(tv, now);
        }
        self.home.expire(now);
        self.settle(now);
    }

    /// Go on with the window's order.
    pub fn receipt(&mut self, now: Instant) {
        match self.window.answer(now) {
            Ok(Some(revision)) => {
                let revision = revision.into();
                self.tell(Message::Presented { revision }, now);
            }
            Ok(None) => {}
            Err(_) => self.give_up(now),
        }
    }

    /// Bring the window up to date, unless it is still busy with an earlier picture.
    pub fn draw(&mut self, now: Instant) {
        let screen = self.home.screen();
        let wanted = (screen.page != Page::Closed).then_some(screen.revision);
        if wanted == self.shown || self.window.due().is_some() {
            return;
        }
        let ordered = match wanted {
            Some(revision) => {
                let picture = render::frame(screen, self.home.extras());
                // Four billion pictures take longer than any TV lasts.
                self.window.show(revision as u32, picture, now)
            }
            None => self.window.hide(now),
        };
        self.shown = wanted;
        if ordered.is_err() {
            self.give_up(now);
        }
    }

    /// Without a window nobody can see what a key does, so Home closes.
    fn give_up(&mut self, now: Instant) {
        self.window.stop(now);
        self.shown = None;
        self.leave(now + EMPTY);
    }
}
