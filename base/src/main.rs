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
use lumo_base::cec::{Place, SOUND_BAR};
use lumo_base::clients::{self, Question};
use lumo_base::clock::kernel;
use lumo_base::controller::{Controller, Message, Press, Reason};
use lumo_base::converter::Converter;
use lumo_base::devices;
use lumo_base::edid;
use lumo_base::factory::Factory;
use lumo_base::guard;
use lumo_base::guest::{Guests, Reply};
use lumo_base::input::Input;
use lumo_base::keys::Key;
use lumo_base::layer::Changes;
use lumo_base::note;
use lumo_base::parts::{self, Parts};
use lumo_base::reset;
use lumo_base::screen::Screen;
use lumo_base::settings::Settings;
use lumo_base::settings::general::ROOT_ACCESS;
use lumo_base::signal::Signal;
use lumo_base::sound;
use lumo_base::sound_bar;
use lumo_base::store::{self, Store};
use lumo_base::tv::{Order, Tv};
use lumo_base::worker::{self, Job, News};
use lumo_start::plan::{self, Plan, System};
use lumo_start::{FOLDER, SYSTEM, cover, login, releases, versions};
use std::io::{Error, Result};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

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
const GONE_BACK: &str = "The new version of Lumo TV did not start, so the former one is back.";

const HELP: &str = "usage: lumo-base [settings=FOLDER]
    settings=FOLDER  for what the TV remembers. Without this it is a folder on the data
                     partition, and lumo-base mounts that partition first.";

enum Event {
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
}

/// The other programs of Lumo: when they run, and their pages of the menu.
struct Programs {
    parts: Parts,
    guests: Guests,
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
/// `first` says whether the TV has just started, and not only this program.
fn run(settings: Option<&Path>, first: bool) -> Result<()> {
    let controller = Arc::new(Controller::open()?);
    controller.report_in()?;
    controller.sign_of_life(PATIENCE)?;
    let held = controller.holds_converter().unwrap_or_else(|error| {
        note!("{error}");
        false
    });
    if held {
        // It needs seconds for its start, so that begins now.
        controller.restart_converter()?;
    }
    // Nobody should notice when this program starts again while the TV looks switched off.
    let Reason { asleep, device } = controller.reason().unwrap_or_else(|error| {
        note!("{error}");
        Reason::default()
    });
    keep_time(&controller);
    controller.sleep(asleep)?;
    if settings.is_none()
        && let Err(error) = store::mount()
    {
        note!("nothing will be remembered: {error}");
    }
    let folder = settings.unwrap_or(Path::new(store::FOLDER));
    // Nobody may read a setting before this, and no other program may run.
    let reset = reset::finish(folder, &parts::settings());
    let store = Store::open(folder)?;
    let text = if reset.is_ok() { store.text() } else { "" };
    let start = if asleep { Tv::asleep } else { Tv::new };
    let mut tv = start(Settings::read(text), Instant::now());
    // The device stays the reason for as long as the TV is on. Later, a person may have
    // chosen another input.
    let device = device.filter(|_| first && !asleep);
    let called = device.and_then(|place| wake_for(place, &mut tv));
    // The devices read their cards once, so the right ones have to be there first.
    let promise = tv.promise();
    let [hdmi_1, ..] = promise.full_color;
    controller.full_color(hdmi_1)?;
    let cards = edid::for_controller(promise.sound);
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

    let bus = Arc::new(Bus::open()?);
    let converter = Arc::new(Converter::new(bus.clone()));
    follow_layer(converter.clone())?;
    let factory = Factory::read();
    let news = move |news| sender.send(Event::News(news)).is_ok();
    let order = match called {
        _ if asleep => Order::Sleep,
        Some(order) => order,
        None => Order::Wake(tv.input()),
    };
    let first = match order {
        Order::Wake(input) => Some((input, tv.looks())),
        _ => None,
    };
    let hands = controller.clone();
    let jobs = worker::start(bus, converter, hands, factory, promise, first, news)?;
    // The chips can need more time for their start than a device for its picture.
    tv.expect_picture(Instant::now());
    let screen = Screen::open()?;
    carry_out(order, &tv, &jobs);
    if let Err(error) = devices::protect() {
        note!("other programs may reach the chips or the TV's keys: {error}");
    }
    if settings.is_none()
        && let Err(error) = store::protect()
    {
        note!("other programs may replace the folders of Lumo: {error}");
    }
    let parts = match reset {
        Ok(done) => {
            if done {
                note!("as new");
                tv.say("Lumo TV is as new.", Instant::now());
            }
            Parts::start(tv.settings())
        }
        Err(error) => {
            note!("the reset is not complete: {error}");
            tv.say("Not everything could be deleted.", Instant::now());
            Parts::default()
        }
    };
    let (mut switches, mut folders) = (parts.switches(), parts.folders());
    // `init` runs this one, so it is not among the parts.
    if login::is_there(Path::new(SYSTEM)) {
        switches.push(&ROOT_ACCESS);
        folders.push((&ROOT_ACCESS, login::MENU.into()));
    }
    let begun = tv.input();
    tv.found(switches);
    if tv.input() != begun && !asleep {
        carry_out(Order::Show(tv.input()), &tv, &jobs);
    }
    let is_beside = cover::is_laid(Path::new(SYSTEM)) && !releases::is_alone(Path::new(SYSTEM));
    if is_beside {
        tv.found_original();
        if versions::has_gone_back(Path::new(FOLDER)) {
            note!("the new version of Lumo has not worked, so this is the former one");
            tv.say_first(GONE_BACK, Instant::now());
        }
    }
    std::thread::Builder::new().name("proof".into()).spawn(|| {
        std::thread::sleep(PROOF);
        has_worked();
    })?;
    let hear = move |reply| replies.send(Event::Guest(reply)).is_ok();
    let guests = Guests::start(folders, hear)?;
    let programs = Programs { parts, guests };
    stay(tv, store, screen, programs, &controller, &jobs, &events)
}

/// The main loop.
fn stay(
    mut tv: Tv,
    mut store: Store,
    mut screen: Screen,
    mut programs: Programs,
    controller: &Controller,
    jobs: &Sender<Job>,
    events: &Receiver<Event>,
) -> Result<()> {
    let mut alive = Instant::now();
    let mut sign = alive;
    let mut light = None;
    screen.look_at(&tv);
    loop {
        let now = Instant::now();
        if now >= sign {
            if now - alive < SILENCE {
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
        let other = tv.next().map_or(sign, |next| next.min(sign));
        let next = screen.show(now).map_or(other, |next| next.min(other));
        let wait = next.saturating_duration_since(Instant::now());
        let event = events.recv_timeout(wait);
        let is_same = match event {
            Ok(Event::News(News::Alive)) => {
                alive = Instant::now();
                true
            }
            Err(RecvTimeoutError::Timeout) => true,
            _ => false,
        };
        // The chips are alive, or the next picture of a movement is due. The screen has this
        // state already.
        if is_same && Instant::now() < other {
            continue;
        }
        tv.tell_time(kernel::now(), Instant::now());
        let order = match event {
            Ok(Event::Key(key, Press::Down)) => tv.press(key, Instant::now()),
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
                let signal = on_input(tv.input(), picture);
                match signal {
                    Some(signal) => note!("{}: {signal}", tv.input()),
                    None => note!("{}: no picture", tv.input()),
                }
                tv.picture(signal, Instant::now());
                None
            }
            Ok(Event::News(News::Coming(coming))) => {
                tv.coming(coming, Instant::now());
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
            Ok(Event::Question(question)) => {
                let (answer, order) = tv.answer(&question.line, Instant::now());
                question.answer(answer);
                order
            }
            Ok(Event::Guest(reply)) => {
                tv.hear_guest(&reply, Instant::now());
                None
            }
            Ok(Event::News(News::Alive)) | Err(RecvTimeoutError::Timeout) => None,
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
        programs.parts.follow(tv.settings());
        for order in orders.into_iter().flatten() {
            match order {
                Order::Off => {
                    programs.parts.end();
                    has_worked();
                    let wake = controller.devices_may_wake(tv.talks_to_players());
                    attempt("devices", wake);
                    switch_off(controller, &store, jobs);
                }
                Order::Restart => {
                    // A phone that wants this gets its answer before its program ends.
                    programs.parts.end();
                    programs.parts.wait();
                    has_worked();
                    restart(controller, &store, jobs);
                }
                Order::Original { once } => {
                    let later = if once { System::Lumo } else { System::Original };
                    let plan = Plan::new(System::Original, later);
                    match plan::save(Path::new(FOLDER), plan) {
                        Ok(()) => {
                            programs.parts.end();
                            programs.parts.wait();
                            restart(controller, &store, jobs);
                        }
                        Err(error) => {
                            note!("no original system: {error}");
                            tv.say("The TV could not note that.", Instant::now());
                        }
                    }
                }
                Order::Reset => match reset::decide(store.folder()) {
                    Ok(()) => {
                        programs.parts.end();
                        programs.parts.wait();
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
fn switch_off(controller: &Controller, store: &Store, jobs: &Sender<Job>) -> ! {
    note!("standby");
    rest(store, jobs);
    insist("standby", || controller.switch_off())
}

/// The same, but the controller switches the TV on again.
fn restart(controller: &Controller, store: &Store, jobs: &Sender<Job>) -> ! {
    note!("the TV starts again");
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
fn rest(store: &Store, jobs: &Sender<Job>) {
    let (done, rest) = channel();
    let _ = jobs.send(Job::Off(done));
    store.finish();
    // Chips that do not answer must not keep the TV on.
    let _ = rest.recv_timeout(REST);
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
