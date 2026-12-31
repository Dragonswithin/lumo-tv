// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-base`: the first program of Lumo TV, and the only one that the TV needs.
//!
//! It keeps the TV on, gives it a picture and obeys the keys. `init`, which belongs to the
//! locked part of the system, starts it through `/system/bin/run_plfapp.sh`.
//!
//! The first process only watches over the second one, see `guard`. In that one, the
//! main thread owns the state (`tv`), shows it (`screen`) and tells the power controller
//! that all is well. More threads wait for others and report to the main thread: one for
//! the keys and the devices on the HDMI wire, one for the chips (`worker`), one for what
//! the other programs of Lumo want (`clients`), and one for each program that is asked for
//! its pages of the menu (`guest`). One more passes the changes of the screen layer on, and
//! one only waits for `PROOF`. What somebody sets is in `settings`, and `store` keeps it. The
//! other programs of Lumo start after the picture and end before standby, see `parts`. A
//! `reset` comes before all this, when the program starts again for it.
//!
//! Where Lumo is installed beside the original system, `lumo_start::plan` counts the starts
//! that did not work. So this program says when one has worked: after `PROOF`, or when
//! somebody switches the TV off before that. If an update did not work and the version before
//! it runs again (`lumo_start::versions`), the TV says so once.
use lumo_base::bus::Bus;
use lumo_base::cable;
use lumo_base::cec::{Place, SOUND_BAR};
use lumo_base::clients::{self, Question};
use lumo_base::clock::kernel;
use lumo_base::controller::{Controller, Message, Press, Reason};
use lumo_base::converter::Converter;
use lumo_base::crew;
use lumo_base::devices;
use lumo_base::dolby;
use lumo_base::edid;
use lumo_base::factory::Factory;
use lumo_base::guard;
use lumo_base::guest::{Guests, Reply};
use lumo_base::hid;
use lumo_base::input::Input;
use lumo_base::keys::Key;
use lumo_base::layer::Changes;
use lumo_base::lock;
use lumo_base::note;
use lumo_base::parts::{self, Parts};
use lumo_base::reset;
use lumo_base::restart::{self, Cause};
use lumo_base::screen::Screen;
use lumo_base::settings::Settings;
use lumo_base::settings::general::{ROOT_ACCESS, SOFTWARE_UPDATE};
use lumo_base::shield;
use lumo_base::signal::Signal;
use lumo_base::sound;
use lumo_base::sound_bar;
use lumo_base::store::{self, Store};
use lumo_base::tv::{Order, Tv, only_asks};
use lumo_base::worker::{self, Job, MovieSource, News};
use lumo_line::cast::media::Link;
use lumo_line::web::EXTRAS;
use lumo_start::plan;
use lumo_start::{FOLDER, SYSTEM, cover, login, releases, update, versions};
use std::io::{Error, Result};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

mod desktop;
mod player_link;
mod standby;
mod web;

/// The controller hears a sign of life every few seconds and waits `PATIENCE` seconds
/// for the next one. Without news from the chips for `SILENCE`, it hears no more.
const SIGN: Duration = Duration::from_secs(5);
const PATIENCE: u8 = 30;
const SILENCE: Duration = Duration::from_secs(20);
/// How long standby waits for the end of picture and sound and for the panel, which needs
/// `panel::SWITCHING_OFF` of it.
const REST: Duration = Duration::from_secs(4);
/// How long to wait for the controller to take the power away before it hears that once more.
/// For a restart it takes about one second, and an earlier order would begin that again.
const POWER_CUT: Duration = Duration::from_secs(5);

/// A start of the TV has worked if nothing has ended it for so long. Until then somebody
/// without a picture gets the original back by unplugging the TV, see `plan`.
const PROOF: Duration = Duration::from_secs(180);
/// What the TV says after an update that did not work.
const TRIAL: &str = "This is a new version. Keep it under System, Software Update.";
const GONE_BACK: &str = "The new version of Lumo TV did not start, so the former one is back.";

const HELP: &str = "usage: lumo-base [settings=FOLDER]
       lumo-base graphics   read the running TV's display counters
       lumo-base focus      read the menu location without its text
       lumo-base quick-connect   show the Jellyfin code displayed in Player
    settings=FOLDER  for what the TV remembers. Without this it is a folder on the data
                     partition, and lumo-base mounts that partition first.";

enum Event {
    /// One wake for pending local input. Typed text stays off this channel.
    Hid,
    Radio,
    Key(Key, Press),
    /// Power, while the controller names a device in this place as the reason for the last
    /// start. If the TV looks switched off, this is the call of the device, and otherwise
    /// somebody has pressed Power.
    Call(Place),
    /// A message from the wire between the HDMI devices, and the addresses that answer there.
    Wire(Vec<u8>),
    Devices(u16),
    News(News),
    Question(Question),
    /// A program of Lumo has answered a question about its pages.
    Guest(Reply),
    /// The optional source has finished starting or has gone away.
    Hub(bool),
    CastEnded,
    Web(web::Event),
    Desktop(desktop::Event),
    Player(player_link::Message),
    /// The optional renderer has a report. Only Screen owns its data.
    Graphics,
}

/// The other programs of Lumo: when they run, and their pages of the menu.
struct Programs {
    hid: Option<hid::Receiver>,
    radio: hid::radio::Radio,
    web: Option<web::Player>,
    desktop: Option<desktop::Owner>,
    player: Option<player_link::Player>,
    parts: Parts,
    guests: Guests,
}

impl Programs {
    /// Before the TV loses its power or starts again.
    fn end(&mut self) {
        self.radio.end();
        self.parts.end();
        if let Some(desktop) = &mut self.desktop {
            desktop.end();
        }
    }

    fn wait(&self) {
        self.parts.wait();
        if let Some(desktop) = &self.desktop {
            desktop.wait();
        }
    }
}

/// The folder from the command line, if there is one. `Err` stands for a line that makes no
/// sense.
fn settings(arguments: &[String]) -> std::result::Result<Option<&Path>, ()> {
    match arguments {
        [] => Ok(None),
        [one] => one
            .strip_prefix("settings=")
            .map(Path::new)
            .map(Some)
            .ok_or(()),
        _ => Err(()),
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    // Only these local reads. Never forward a caller's line to
    // the running TV, and never start another supervisor on failure.
    if let [one] = arguments.as_slice()
        && matches!(one.as_str(), "graphics" | "focus" | "quick-connect")
    {
        let request = format!(r#"{{"order":"{one}"}}"#);
        let reply = lumo_line::client::Client::open(Path::new(clients::FOLDER), SIGN)
            .and_then(|mut client| client.ask(&request));
        if let Ok(lines) = reply
            && let [report, done] = lines.as_slice()
            && report.starts_with(&format!(r#"{{"{one}":{{"#))
            && *done == format!(r#"{{"done":"{one}"}}"#)
        {
            println!("{report}");
            return ExitCode::SUCCESS;
        }
        eprintln!("Display information unavailable.");
        return ExitCode::FAILURE;
    }
    let Ok(settings) = settings(&arguments) else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    match guard::watch(|first| run(settings, first), sound::silence) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            note!("{error}");
            // The controller starts the TV again now, and Lumo would only end once more.
            if let Err(error) = plan::give_up(Path::new(FOLDER)) {
                note!("the next start is Lumo again: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

/// This start of the TV has worked.
fn has_worked() {
    if let Err(error) = plan::confirm(Path::new(FOLDER)) {
        note!("this start counts as a failed one: {error}");
    }
}

/// Start everything and stay in the main loop. It only ends after an error or for a `reset`.
/// The optional first page never wakes the TV or displaces a device
/// that asked for an input. An incomplete reset keeps all extras shut.
fn interactive_start(first: bool, asleep: bool, device: bool, reset: &Result<bool>) -> bool {
    !asleep && !device && reset.as_ref().is_ok_and(|done| first || *done)
}

/// `first` says whether the TV has just started, and not only this program.
fn run(settings: Option<&Path>, first: bool) -> Result<()> {
    let controller = Arc::new(Controller::open()?);
    controller.report_in()?;
    controller.sign_of_life(PATIENCE)?;
    let (
        held,
        Reason {
            asleep,
            device,
            restarts,
        },
    ) = standby::at_start(|| controller.holds_converter(), || controller.reason());
    let deferred = held && (restarts.is_some() || asleep);
    let asleep = deferred || asleep;
    if held && !deferred {
        controller.restart_converter()?;
    }
    keep_time(&controller);
    if !deferred {
        controller.sleep(asleep)?;
    }
    if settings.is_none()
        && let Err(error) = store::mount()
    {
        note!("nothing will be remembered: {error}");
    }
    let folder = settings.unwrap_or(Path::new(store::FOLDER));
    // Nobody may read a setting before this, and no other program may run.
    let reset = reset::finish(folder, &parts::settings(), Path::new(EXTRAS));
    let expected = reset.is_ok().then(|| restart::recall(folder)).flatten();
    if let Some(count) = restarts.filter(|_| first) {
        note!("{}", restart::explain(expected, count));
    }
    let store = if reset.is_ok() {
        Store::open(folder)?
    } else {
        Store::during_reset(folder)
    };
    // Check before Parts starts, since Phone Control will create its
    // certificate. A private settings path belongs to a separate lab.
    let setup = settings.is_none()
        && interactive_start(first, asleep, device.is_some(), &reset)
        && store.unconfigured(Path::new(parts::PHONE_FOLDER));
    let text = store.text();
    let start = if asleep { Tv::asleep } else { Tv::new };
    let mut saved = Settings::read(text);
    if reset.is_ok() {
        match lock::is_forgotten(folder) {
            Ok(false) => {}
            Ok(true) => {
                note!("the owner has forgotten the PIN, so it and all locks are gone");
                saved.keep_pin(None);
            }
            Err(error) => note!("the PIN stays: {error}"),
        }
    }
    let mut tv = start(saved, Instant::now());
    // The device stays the reason for as long as the TV is on. Later, a person may have
    // chosen another input.
    let device = device.filter(|_| first && !asleep);
    let called = device.and_then(|place| wake_for(place, &mut tv));
    // The devices read their cards once, so the right ones have to be there first.
    let promise = tv.promise();
    controller.full_color(promise.full_color)?;
    let cards = edid::for_controller(promise.sound, dolby::is_possible());
    let given = controller.give_cards(&cards);

    let (sender, events) = channel();
    listen(controller.clone(), sender.clone())?;
    if let Err(error) = given {
        note!("the sockets have no new cards yet: {error}");
        attempt("the cards", controller.renew_cards(cards));
    }

    let (questions, replies) = (sender.clone(), sender.clone());
    let ask = move |question| questions.send(Event::Question(question)).is_ok();
    if let Err(error) = clients::listen(Path::new(clients::FOLDER), ask) {
        note!("no other program can speak with this one: {error}");
    }

    let hub = sender.clone();
    let cast = sender.clone();
    let input = sender.clone();
    let radio = sender.clone();
    let player = reset
        .is_ok()
        .then(|| player_link::Player::new(sender.clone()));
    let web = reset.is_ok().then(|| web::Player::new(sender.clone()));
    let desktop = reset.is_ok().then(|| desktop::Owner::new(sender.clone()));
    let order = match called {
        _ if asleep => Order::Sleep,
        Some(order) => order,
        None => Order::Wake(tv.input()),
    };
    let (mut screen, jobs) = standby::Display::waiting(controller.clone(), sender);
    if !deferred {
        screen.start(&mut tv, &order)?;
        carry_out(order, &tv, &jobs);
    }
    if let Err(error) = devices::protect() {
        note!("other programs may reach the chips or the TV's keys: {error}");
    }
    if let Err(error) = shield::on() {
        note!("not every protection of the kernel is on: {error}");
    }
    if settings.is_none()
        && let Err(error) = store::protect()
    {
        note!("other programs may replace the folders of Lumo: {error}");
    }
    let reset_failed = reset.is_err();
    let parts = match reset {
        Ok(done) => {
            if done {
                note!("as new");
                tv.say("Lumo TV is as new.", Instant::now());
            }
            Parts::start(
                tv.settings(),
                &jobs,
                move |running| {
                    let _ = hub.send(Event::Hub(running));
                },
                move || {
                    let _ = cast.send(Event::CastEnded);
                },
            )
        }
        Err(error) => {
            note!("the reset is not complete: {error}");
            Parts::for_login()
        }
    };
    let (mut switches, mut folders) = (parts.switches(), parts.folders());
    // `init` runs this one, so it is not among the parts.
    if login::is_there(Path::new(SYSTEM)) {
        switches.push(&ROOT_ACCESS);
        folders.push((&ROOT_ACCESS, login::MENU.into()));
    }
    let can_update = update::is_there(Path::new(SYSTEM));
    if can_update {
        switches.push(&SOFTWARE_UPDATE);
        folders.push((&SOFTWARE_UPDATE, update::MENU.into()));
    }
    if !reset_failed && parts::bluetooth::present() {
        switches.push(&lumo_base::settings::general::BLUETOOTH);
    }
    let begun = tv.input();
    tv.hub_running(false, Instant::now());
    tv.found(switches);
    tv.monitor_receiver(Instant::now());
    if tv.input() != begun && !asleep {
        carry_out(Order::Show(tv.input()), &tv, &jobs);
    }
    if setup {
        tv.offer_phone_setup(Instant::now());
    }
    let is_beside = cover::is_laid(Path::new(SYSTEM)) && !releases::is_alone(Path::new(SYSTEM));
    if is_beside {
        tv.found_original();
        if versions::has_gone_back(Path::new(FOLDER)) {
            note!("the new version of Lumo has not worked, so this is the former one");
            tv.say_first(GONE_BACK, Instant::now());
        }
    } else if can_update && update::is_trial(Path::new(SYSTEM)) {
        tv.say_first(TRIAL, Instant::now());
    }
    // The screen can still be dark during the first few seconds.
    // A reminder about the trial must not obscure an incomplete reset.
    if reset_failed {
        tv.say_first(
            "Reset incomplete. Apps are off. Restart to try again.",
            Instant::now(),
        );
    }
    std::thread::Builder::new().name("proof".into()).spawn(|| {
        std::thread::sleep(PROOF);
        has_worked();
    })?;
    let hear = move |reply| replies.send(Event::Guest(reply)).is_ok();
    let guests = Guests::start(folders, hear)?;
    let chips = web::Chips::new(jobs.clone(), parts.receiver_runs());
    let web = web.map(|web| web.with(chips));
    let programs = Programs {
        radio: hid::radio::Radio::new(move || radio.send(Event::Radio).is_ok()),
        hid: hid::listen(move || input.send(Event::Hid).is_ok()).ok(),
        parts,
        guests,
        web,
        desktop,
        player,
    };
    // This thread draws. The others are there already and keep the usual place.
    if let Err(error) = crew::go_first() {
        note!("the menus wait for other programs: {error}");
    }
    stay(tv, store, screen, programs, &controller, &jobs, &events)
}

/// The main loop.
fn stay(
    mut tv: Tv,
    mut store: Store,
    mut screen: standby::Display,
    mut programs: Programs,
    controller: &Controller,
    jobs: &Sender<Job>,
    events: &Receiver<Event>,
) -> Result<()> {
    let mut alive = Instant::now();
    let mut sign = alive;
    let mut light = None;
    // A killed Base cannot reap its radio worker. A volatile marker is
    // the only reason to touch the radio before following the switch.
    attempt("Bluetooth cleanup", parts::bluetooth::recover());
    programs.radio.follow(&mut tv);
    screen.look_at(&tv);
    loop {
        let now = Instant::now();
        if now >= sign {
            worker::report_media_delay(now);
            let answers = screen.waiting_for_power() || now - alive < SILENCE;
            // They can come back before the controller loses its patience.
            store.expect_restart((!answers).then_some(Cause::Silence));
            if answers {
                // A lost one does no harm, because the next one comes long before `PATIENCE` is
                // over.
                attempt("sign of life", controller.sign_of_life(PATIENCE));
            } else {
                note!("no answer from the chips, the TV has to start again");
            }
            sign = now + SIGN;
        }
        if light != tv.light() {
            light = tv.light();
            attempt("light", light.map_or(Ok(()), |on| controller.light(on)));
        }
        // A successful draw may have just released a pending Player
        // choice. Include that one-shot event before going to sleep.
        let draw = screen.show(now, &mut tv);
        let other = tv
            .next()
            .into_iter()
            .chain(programs.player.as_ref().and_then(player_link::Player::next))
            .chain(programs.radio.next(&tv))
            .fold(sign, Instant::min);
        let next = draw.map_or(other, |next| next.min(other));
        // A paused movie may never send another frame. Close its
        // channel and display Apps before waiting for another key.
        if tv.close_unplayable_video(now) {
            if let Some(web) = &mut programs.web {
                web.follow(&mut tv);
            }
            screen.look_at(&tv);
            continue;
        }
        let wait = next.saturating_duration_since(Instant::now());
        let event = events.recv_timeout(wait);
        let is_same = match &event {
            Ok(Event::News(News::Alive)) => {
                alive = Instant::now();
                true
            }
            Ok(Event::Question(question)) => only_asks(&question.line),
            Ok(Event::Graphics) | Err(RecvTimeoutError::Timeout) => true,
            _ => false,
        };
        // The chips are alive, another program only asks, or the next picture of a movement is
        // due. The screen has this state already.
        if is_same && Instant::now() < other {
            if let Ok(Event::Question(question)) = event {
                question.respond(&mut tv, Instant::now());
            }
            continue;
        }
        tv.tell_time(kernel::now(), Instant::now());
        let order = match event {
            Ok(Event::Radio) => programs.radio.take(&mut tv, Instant::now()),
            Ok(Event::Hid) => programs
                .hid
                .as_mut()
                .and_then(|hid| hid.take(&mut tv, Instant::now())),
            Ok(Event::Key(key, Press::Down)) => tv.physical_press(key, Instant::now()),
            Ok(Event::Call(place)) if tv.is_asleep() => wake_for(place, &mut tv),
            Ok(Event::Call(_)) => tv.press(Key::Power, Instant::now()),
            Ok(Event::Key(_, Press::Held)) => {
                tv.hold(Instant::now());
                None
            }
            Ok(Event::Key(_, Press::Up)) => {
                tv.release();
                None
            }
            Ok(Event::Wire(message)) => tv.hear(&message, Instant::now()),
            Ok(Event::Devices(found)) => {
                tv.found_devices(found, Instant::now());
                None
            }
            Ok(Event::News(News::Lost)) => {
                return Err(Error::other("the chips have to be set up again"));
            }
            Ok(Event::News(News::Picture(picture))) => {
                let signal = on_input(tv.shown(), picture);
                match signal {
                    Some(signal) => note!("{}: {signal}", tv.shown()),
                    None => note!("{}: no picture", tv.shown()),
                }
                tv.picture(signal, Instant::now());
                None
            }
            Ok(Event::News(News::Coming(coming))) => {
                tv.coming(coming, Instant::now());
                None
            }
            Ok(Event::News(News::Cable(cable::News::Again))) => {
                tv.expect_picture(Instant::now());
                None
            }
            Ok(Event::News(News::Cable(cable::News::Fails(input)))) => {
                tv.give_up_full_color(input, Instant::now())
            }
            Ok(Event::News(News::Cable(cable::News::Doubt(input)))) => {
                tv.doubt_full_color(input, Instant::now());
                None
            }
            Ok(Event::News(News::Connected(sockets))) => {
                tv.plugged(sockets, Instant::now());
                None
            }
            Ok(Event::News(News::Channel(open))) => {
                tv.return_channel(open, Instant::now());
                None
            }
            Ok(Event::News(News::Sound(sound))) => {
                tv.hears(sound);
                None
            }
            Ok(Event::News(News::FilterRests(rests))) => {
                tv.noise_filter_rests(rests);
                None
            }
            Ok(Event::News(News::Film(is_there))) => {
                tv.film(is_there);
                None
            }
            Ok(Event::News(News::Movies(has_decoder))) => {
                tv.takes_movies(has_decoder);
                None
            }
            Ok(Event::Question(question)) => {
                let (answer, order) = question.prepare(&mut tv, Instant::now());
                // A phone hears that it is paired only when a power cut changes nothing.
                #[cfg(feature = "bluetooth-setup")]
                let answer = if tv.setup_saves() {
                    let done = store.keep_now(tv.settings().text());
                    tv.setup_saved(done, Instant::now()).unwrap_or(answer)
                } else {
                    answer
                };
                if tv.is_asleep() && matches!(order, Some(Order::Restart)) {
                    // No other order can restart a sleeping TV. Verify
                    // the panel before acknowledging the owner.
                    store.keep(tv.settings().text());
                    let off = screen.waiting_for_power() || rest(&store, jobs);
                    let ready = if off {
                        controller.hold_for_update()
                    } else {
                        Err(Error::other("panel power-down not confirmed"))
                    };
                    if let Err(error) = ready {
                        note!("standby update: {error}");
                        question.answer(vec![format!(
                            r#"{{"failed":"{}","why":"standby unavailable"}}"#,
                            lumo_start::restart::UPDATE
                        )]);
                        attempt("stay asleep", controller.sleep(true));
                        return Err(Error::other("cannot restart in standby"));
                    }
                    question.answer(answer);
                    programs.end();
                    programs.wait();
                    store.finish();
                    insist("standby update", || controller.restart());
                }
                question.answer(answer);
                order
            }
            Ok(Event::Guest(reply)) => {
                tv.hear_guest(&reply, Instant::now());
                // It can have been the secret of a code.
                #[cfg(feature = "bluetooth-setup")]
                for mut line in reply.lines.into_iter().flatten() {
                    lumo_line::erase::erase_text(&mut line);
                }
                None
            }
            Ok(Event::CastEnded) => {
                tv.receiver_ended(Instant::now());
                None
            }
            Ok(Event::News(News::CastMovie(movie))) => tv.cast_movie(movie, Instant::now()),
            Ok(Event::Hub(running)) => {
                tv.hub_running(running, Instant::now());
                None
            }
            Ok(Event::Web(event)) => {
                accept_movie(jobs, event.apply(&mut tv, Instant::now()), |link| {
                    Job::Media(MovieSource::Web, link, None)
                });
                None
            }
            Ok(Event::Desktop(event)) => {
                if let Some(desktop) = &mut programs.desktop {
                    desktop.hear(event, &mut tv, Instant::now());
                }
                None
            }
            Ok(Event::Player(event)) => {
                if let Some(film) = event.apply(&mut tv, Instant::now()) {
                    let display = tv.player_visit().and_then(|visit| screen.local(visit));
                    accept_movie(jobs, Some(film), |link| match display {
                        Some(display) => Job::Local(link, display),
                        None => Job::Media(MovieSource::Player, link, None),
                    });
                }
                None
            }
            Ok(Event::Graphics | Event::News(News::Alive)) | Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Error::other("nobody is left to report anything"));
            }
        };
        let orders = [order, tv.pass(Instant::now())];
        let ends = |order: &Order| matches!(order, Order::Off | Order::Sleep);
        if orders.iter().flatten().any(ends) {
            // First of all, or the speakers would take over from a sound bar for a moment.
            let _ = jobs.send(Job::Rest);
        }
        for order in tv.work_for_sound_bar() {
            serve_sound_bar(order, controller, jobs);
        }
        for (address, words) in tv.words_for_players() {
            if let Err(error) = controller.say(&words.bytes(address)) {
                note!("HDMI devices: {words:?}: {error}");
            }
        }
        for ask in tv.asks() {
            programs.guests.ask(ask);
        }
        store.keep(tv.settings().text());
        #[cfg(feature = "bluetooth-setup")]
        let setup = tv.setup_holds_radio();
        #[cfg(not(feature = "bluetooth-setup"))]
        let setup = false;
        let streams = programs.web.as_ref().is_some_and(|web| web.streams(&tv));
        programs.parts.follow(tv.settings(), setup, streams);
        programs.radio.follow(&mut tv);
        if let Some(desktop) = &mut programs.desktop {
            desktop.follow(&mut tv, Instant::now());
        }
        if let Some(web) = &mut programs.web {
            web.follow(&mut tv);
        }
        if let Some(player) = &mut programs.player {
            player.follow(&mut tv);
        }
        for order in orders.into_iter().flatten() {
            match order {
                Order::Off => {
                    programs.end();
                    has_worked();
                    let wake = controller.devices_may_wake(tv.talks_to_players());
                    attempt("devices", wake);
                    switch_off(controller, &store, &programs, jobs);
                }
                Order::Restart => {
                    // A phone that wants this gets its answer before its program ends.
                    programs.end();
                    programs.wait();
                    has_worked();
                    restart(controller, &mut store, jobs);
                }
                Order::Original { once } => {
                    let plan = plan::original(Path::new(FOLDER), once);
                    match plan::save(Path::new(FOLDER), plan) {
                        Ok(()) => {
                            programs.end();
                            programs.wait();
                            restart(controller, &mut store, jobs);
                        }
                        Err(error) => {
                            note!("no original system: {error}");
                            tv.say("The TV could not note that.", Instant::now());
                        }
                    }
                }
                Order::Reset => match reset::decide(store.folder()) {
                    Ok(()) => {
                        programs.end();
                        programs.wait();
                        return Err(Error::other("the TV starts again as new"));
                    }
                    Err(error) => {
                        note!("no reset: {error}");
                        tv.say("The TV could not be reset.", Instant::now());
                    }
                },
                Order::Sleep => {
                    note!("asleep");
                    let wake = controller.devices_may_wake(tv.talks_to_players());
                    attempt("devices", wake);
                    attempt("asleep", controller.sleep(true));
                }
                Order::Wake(_) => {
                    note!("awake");
                    attempt("awake", controller.sleep(false));
                    if screen.waiting_for_power() {
                        controller.restart_converter()?;
                        screen.start(&mut tv, &order)?;
                        alive = Instant::now();
                    }
                }
                Order::Clock(time) => {
                    set_clock(time, controller);
                    tv.tell_time(kernel::now(), Instant::now());
                }
                _ => {}
            }
            carry_out(order, &tv, jobs);
        }
        screen.look_at(&tv);
    }
}

/// Let the TV show the device that has switched it on.
fn wake_for(place: Place, tv: &mut Tv) -> Option<Order> {
    let order = tv.wake_for(place, Instant::now());
    if let Some(Order::Wake(input)) = order {
        note!("the device at {input} switches the TV on");
    }
    order
}

fn accept_movie(
    jobs: &Sender<Job>,
    film: Option<std::os::unix::net::UnixStream>,
    job: impl FnOnce(Link) -> Job,
) {
    if let Some(film) = film {
        match Link::new(film) {
            Ok(link) => drop(jobs.send(job(link))),
            Err(e) => note!("no connection for a film: {e}"),
        }
    }
}

/// Tell the chips what has changed. If their thread has ended, the main loop finds out.
fn carry_out(order: Order, tv: &Tv, jobs: &Sender<Job>) {
    let volume = || Job::Volume(tv.volume(), tv.muted());
    let (cards, tone) = (|| Job::Cards(tv.promise()), || Job::Tone(tv.tone()));
    let all = match order {
        Order::Show(input) => vec![Job::Show(input, tv.looks())],
        Order::Volume => vec![volume()],
        Order::Look => vec![Job::Looks(tv.looks())],
        // The sockets may promise other sound with it.
        Order::Tone => vec![tone(), cards()],
        Order::Cards => vec![cards()],
        Order::Screen(on) => vec![Job::Screen(on)],
        // `Job::Rest` was the first of all.
        Order::Sleep => vec![Job::Screen(false)],
        Order::Wake(input) => {
            let show = Job::Show(input, tv.looks());
            vec![cards(), volume(), tone(), show, Job::Screen(true)]
        }
        Order::Off | Order::Restart | Order::Original { .. } | Order::Reset | Order::Clock(_) => {
            Vec::new()
        }
    };
    for job in all {
        let _ = jobs.send(job);
    }
}

/// Go on with the time that the controller has kept during standby. After a power cut there
/// is none, and if only this program has started again, the system still has a better one.
fn keep_time(controller: &Controller) {
    if kernel::now().is_some() {
        return;
    }
    let kept = controller.clock();
    let done = kept.and_then(|time| time.map_or(Ok(()), kernel::set));
    if let Err(error) = done {
        note!("clock: {error}");
    }
}

/// Set the clock of the system, and the one that goes on during standby. The TV also works
/// with wrong ones.
fn set_clock(time: Duration, controller: &Controller) {
    if let Err(error) = kernel::set(time).and_then(|()| controller.set_clock(time)) {
        note!("clock: {error}");
    }
}

/// Do what the talk with a sound bar needs. Nothing of it is worth an end of the program.
fn serve_sound_bar(order: sound_bar::Order, controller: &Controller, jobs: &Sender<Job>) {
    use sound_bar::Order::{Channel, Level, Plays, Say, Talk};
    let done = match order {
        Talk(who) => controller.talk(who),
        Say(words) => controller.say(&words.bytes(SOUND_BAR)),
        Channel(open) => {
            let _ = jobs.send(Job::Channel(open));
            Ok(())
        }
        Plays(plays, known) => {
            match (plays, known) {
                (true, None) => note!("a sound bar plays the sound"),
                (true, Some(known)) => note!("the sound bar can play {known}"),
                (false, _) => note!("no sound bar plays any more"),
            }
            let _ = jobs.send(Job::SoundBar(plays, known));
            Ok(())
        }
        // The state already has it.
        Level(_) => Ok(()),
    };
    if let Err(error) = done {
        note!("sound bar: {order:?}: {error}");
    }
}

/// Report a small order to the controller that has failed, and go on. Without this the TV would
/// lose its picture for it, or stay on when it should go off.
fn attempt(what: &str, done: Result<()>) {
    if let Err(error) = done {
        note!("{what}: {error}");
    }
}

/// Go to standby. The next start is a complete one.
fn switch_off(
    controller: &Controller,
    store: &Store,
    programs: &Programs,
    jobs: &Sender<Job>,
) -> ! {
    note!("standby");
    rest(store, jobs);
    // The screen is dark by now. A program can still have something to write, such as what an app has just stored.
    programs.wait();
    insist("standby", || controller.switch_off())
}

/// The same, but the controller switches the TV on again.
fn restart(controller: &Controller, store: &mut Store, jobs: &Sender<Job>) -> ! {
    note!("the TV starts again");
    store.expect_restart(Some(Cause::Ordered));
    rest(store, jobs);
    insist("restart", || controller.restart())
}

/// Give this order until the power is gone. The panel has none any more, and only a start of the
/// whole TV brings it back, so a new start of this program would leave the TV on and dark. If the
/// controller hears no order at all, the signs of life stay away too, and it restarts the TV.
fn insist(what: &str, order: impl Fn() -> Result<()>) -> ! {
    loop {
        attempt(what, order());
        std::thread::sleep(POWER_CUT);
        note!("{what}: the power is still on");
    }
}

/// Get everything ready to lose its power.
fn rest(store: &Store, jobs: &Sender<Job>) -> bool {
    let (done, rest) = channel();
    let _ = jobs.send(Job::Off(done));
    store.finish();
    // Chips that do not answer must not keep the TV on.
    rest.recv_timeout(REST).unwrap_or(false)
}

/// Wait for keys and for the HDMI devices, on a thread of its own. All answers of the
/// controller arrive there, so nobody else can ask it anything after this.
fn listen(controller: Arc<Controller>, events: Sender<Event>) -> Result<()> {
    let wait = move || {
        loop {
            let event = match controller.wait() {
                Ok(Message::Key { code, press }) => {
                    let key = Key::from_code(code);
                    if key.is_none() && press == Press::Down {
                        note!("a key without a meaning: {code:02x}");
                    }
                    let call = (key, press) == (Some(Key::Power), Press::Down);
                    let device = call.then(|| device(&controller)).flatten();
                    let key = key.map(|key| Event::Key(key, press));
                    device.map(Event::Call).or(key)
                }
                Ok(Message::Wire(message)) => Some(Event::Wire(message)),
                Ok(Message::Devices(found)) => Some(Event::Devices(found)),
                Ok(_) => None,
                Err(error) => {
                    note!("controller: {error}");
                    std::thread::sleep(Duration::from_millis(100));
                    None
                }
            };
            if event.is_some_and(|event| events.send(event).is_err()) {
                return;
            }
        }
    };
    let thread = std::thread::Builder::new().name("keys".into());
    thread.spawn(wait).map(drop)
}

/// The place of the HDMI device that has switched the TV on last. The controller passes its
/// call on as if somebody had pressed Power.
fn device(controller: &Controller) -> Option<Place> {
    let reason = controller.reason();
    let reason = reason.inspect_err(|error| note!("who wakes the TV? {error}"));
    reason.ok()?.device
}

/// The picture of this input, if the news is about it. A picture that arrives just when
/// somebody chooses another input does not belong to that one.
fn on_input(input: Input, picture: Option<(Input, Signal)>) -> Option<Signal> {
    let (shown, signal) = picture?;
    (shown == input).then_some(signal)
}

/// Pass the changes of the screen layer on to the converter, which has to know when the
/// layer comes and goes.
fn follow_layer(converter: Arc<Converter>) -> Result<()> {
    let changes = Changes::open()?;
    let follow = move || {
        loop {
            let told = changes.wait().and_then(|change| {
                converter.layer(change.visible, change.form)?;
                changes.confirm(change)
            });
            if let Err(error) = told {
                note!("layer: {error}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    let thread = std::thread::Builder::new().name("layer".into());
    thread.spawn(follow).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_requires_an_interactive_boot_or_completed_reset() {
        assert!(interactive_start(true, false, false, &Ok(false)));
        assert!(interactive_start(false, false, false, &Ok(true)));
        assert!(!interactive_start(false, false, false, &Ok(false)));
        for done in [false, true] {
            assert!(!interactive_start(true, true, false, &Ok(done)));
            assert!(!interactive_start(true, false, true, &Ok(done)));
        }
        assert!(!interactive_start(
            true,
            false,
            false,
            &Err(Error::other("incomplete"))
        ));
    }

    #[test]
    fn a_late_picture_does_not_count_for_another_input() {
        let signal = Signal {
            width: 1920,
            height: 1080,
            interlaced: false,
            rate: 60,
            hdr: None,
        };
        let news = Some((Input::HDMI_1, signal));
        assert_eq!(on_input(Input::HDMI_1, news), Some(signal));
        assert_eq!(on_input(Input::ALL[4], news), None);
        assert_eq!(on_input(Input::HDMI_1, None), None);
    }

    #[test]
    fn the_command_line_is_empty_or_names_one_folder() {
        let read = |words: &[&str]| {
            let line: Vec<String> = words.iter().map(ToString::to_string).collect();
            settings(&line).map(|folder| folder.map(Path::to_path_buf))
        };
        assert_eq!(read(&[]), Ok(None));
        assert_eq!(read(&["settings=/tmp/x"]), Ok(Some("/tmp/x".into())));
        assert_eq!(read(&["/tmp/x"]), Err(()));
        assert_eq!(read(&["settings=/tmp/x", "help"]), Err(()));
    }
}
