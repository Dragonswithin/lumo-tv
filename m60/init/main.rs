// SPDX-License-Identifier: GPL-2.0-or-later
mod amplifier;
mod apps;
mod avc;
mod avi;
mod bluetooth;
mod canvas;
mod captions;
mod controller;
mod display;
mod frcx;
mod handset;
mod hci;
mod https;
mod i2c;
mod jellyfin;
mod linux;
mod media;
mod pairing;
mod pcm;
mod pin;
mod player;
mod receiver;
mod remote;
mod screen;
mod settings;
mod tv;
mod uhd;
mod uio;
mod video;

use serde_json::{Value, json};
use std::{
    sync::mpsc::{self, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};
use tv::{Key, Link, Page, Tv};
type Result<T> = std::result::Result<T, &'static str>;

enum Event {
    Ready,
    Web(u32, Result<apps::Reply>),
    Request(https::Request, SyncSender<Value>),
    Wire(u8, u8),
    Video(video::Selection, video::Signal),
    Jellyfin(u32, Result<jellyfin::Reply>),
    JellyfinControl(u32, jellyfin::control::Command),
}

fn dispatch(tx: &SyncSender<Event>, request: https::Request) -> Value {
    let (out, rx) = mpsc::sync_channel(1);
    if tx.send(Event::Request(request, out)).is_ok()
        && let Ok(reply) = rx.recv_timeout(Duration::from_secs(3))
    {
        return reply;
    }
    json!({"STATUS":{"RESULT":"BUSY"}})
}

fn nearby(
    tx: SyncSender<Event>,
    active: mpsc::Receiver<bool>,
    config: std::sync::Arc<rustls::ServerConfig>,
) -> std::io::Result<()> {
    // Start the virtual controller only on the first explicit request.
    let mut listener = None;
    while let Ok(enable) = active.recv() {
        if !enable {
            continue;
        }
        if listener.is_none() {
            listener = Some(bluetooth::Listener::start()?);
        }
        let server = listener.as_mut().unwrap();
        server.advertise(true)?;
        println!("LUMO Bluetooth ready");
        loop {
            match active.try_recv() {
                Ok(false) | Err(mpsc::TryRecvError::Disconnected) => break,
                _ => {}
            }
            if let Some(socket) = server.accept(200)?
                && let Err(e) =
                    https::handle(socket, Link::Bluetooth, config.clone(), &mut |request| {
                        dispatch(&tx, request)
                    })
            {
                println!("LUMO Bluetooth connection closed {e}");
            }
        }
        server.advertise(false)?;
        println!("LUMO Bluetooth idle");
    }
    Ok(())
}

fn wants_bluetooth(tv: &Tv) -> bool {
    tv.paired == Some(Link::Bluetooth) || (tv.page == Page::Connect && tv.choice == Link::Bluetooth)
}

fn receiver(tx: SyncSender<Event>) -> Result<()> {
    let mut controller = controller::Controller::start()?;
    println!("LUMO controller ready");
    loop {
        if let Some((source, key)) = controller.event(-1)? {
            tx.send(Event::Wire(source, key))
                .map_err(|_| "UI stopped")?;
        }
    }
}

fn run() -> Result<()> {
    println!("LUMO init");
    linux::bootstrap()?;
    println!("LUMO online 0-3");
    let (tx, rx) = mpsc::sync_channel(8);
    let (bt, active) = mpsc::channel();
    let (tune, selection) = mpsc::channel();
    let inputs = tx.clone();
    thread::spawn(move || video::run(inputs, selection));
    let mut remote = remote::Remote::default();
    let tls = remote.open();
    let network = tx.clone();
    thread::spawn(move || {
        let Ok(config) = tls else {
            println!("LUMO remote error TLS identity");
            return;
        };
        let radio = network.clone();
        let tls = config.clone();
        thread::spawn(move || {
            if let Err(e) = nearby(radio, active, tls) {
                println!("LUMO Bluetooth error {e}");
            }
        });
        if let Err(e) = https::serve(
            config,
            || {
                let _ = network.send(Event::Ready);
            },
            |request| dispatch(&network, request),
        ) {
            println!("LUMO remote error {e}");
        }
    });
    let mut library = jellyfin::Worker::start(tx.clone());
    let web = tx.clone();
    thread::spawn(move || {
        if let Err(e) = receiver(tx) {
            println!("LUMO controller error {e}");
        }
    });
    let mut display = display::Display::start()?;
    let mut tv = Tv {
        library: library.as_ref().map(|_| tv::Library::default()),
        ..Tv::default()
    };
    let mut apps = apps::Shell::open(&mut tv, web);
    let settings = settings::Settings::open(&mut tv);
    remote.restore(&mut tv);
    if tv.paired.is_some() {
        if wants_bluetooth(&tv) {
            let _ = bt.send(true);
        }
        if let Some(input) = tv.playback() {
            tv.signal = video::Signal::Searching;
            let _ = tune.send(Some(input));
        }
        println!("LUMO phone restored");
        println!(
            "LUMO page {:?} focus {} selected {}",
            tv.page, tv.focus, tv.selected
        );
    }
    display.ui(&tv, None)?;
    println!("LUMO first frame");
    let mut movie: Option<player::Player> = None;
    loop {
        let deadline = remote
            .expires()
            .into_iter()
            .chain(apps.as_ref().and_then(apps::Shell::deadline))
            .chain(tv.apps.home_at)
            .chain(tv.audio_until)
            .chain(tv.video_until)
            .chain(movie.as_ref().and_then(player::Player::deadline))
            .min();
        let next = if let Some(t) = deadline {
            match rx.recv_timeout(t.saturating_duration_since(Instant::now())) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Err("no control device"),
            }
        } else {
            Some(rx.recv().map_err(|_| "no control device")?)
        };
        let last = tv.clone();
        let had_code = remote.pin().is_some();
        let now = Instant::now();
        let mut download = None;
        match next {
            Some(Event::Web(id, response)) => {
                if let Some(apps) = &mut apps {
                    apps.receive(&mut tv, id, response);
                }
            }
            Some(Event::JellyfinControl(ticket, command)) => {
                if library
                    .as_ref()
                    .is_some_and(|worker| worker.listening(ticket))
                {
                    command.apply(&mut tv, now);
                }
            }
            Some(Event::Jellyfin(id, response)) => {
                if let Some(worker) = &library {
                    download = worker.receive(&mut tv, id, response, movie.as_mut());
                }
            }
            Some(Event::Ready) => println!("LUMO remote ready"),
            Some(Event::Request(request, respond)) => {
                let reply = remote.respond(&mut tv, request, now);
                if let Some(login) = remote.take_login()
                    && let Some(worker) = &library
                {
                    worker.login(&mut tv, login);
                }
                let _ = respond.send(reply);
            }
            Some(Event::Video(selection, signal)) => {
                if tv.measure(selection, signal, now) {
                    println!("LUMO HDMI-{} {signal}", selection.input + 1);
                }
            }
            Some(Event::Wire(source, code)) => {
                if source == 2 && code == 0xf7 {
                    println!("LUMO panel Input held");
                    tv.hold_input(now);
                } else if let Some(key) = Key::wire(code) {
                    println!("LUMO key {source} {code:02x}");
                    if source == 2 {
                        tv.panel(key, now);
                    } else {
                        tv.key(key, now);
                    }
                }
            }
            None => {}
        }
        if let Some(apps) = &mut apps {
            apps.tick(&mut tv, now);
        }
        remote.expire(&tv, now);
        if wants_bluetooth(&tv) != wants_bluetooth(&last) {
            let _ = bt.send(wants_bluetooth(&tv));
        }
        let mut position = movie
            .as_ref()
            .map(player::Player::position)
            .unwrap_or_default();
        if !tv.in_player() && movie.take().is_some() {
            // Dropping the player joins the PCM worker before tuning HDMI.
            tv.video_until = None;
        }
        if tv.tuning() != last.tuning() {
            let selection = tv.tuning();
            tv.video_until = None;
            tv.signal = if selection.is_none() {
                video::Signal::Unavailable
            } else {
                video::Signal::Searching
            };
        }
        if tv.playback() != last.playback() && tune.send(tv.playback()).is_err() {
            tv.signal = video::Signal::Failed;
        }
        if tv.video_until.is_some_and(|t| t <= now) {
            tv.video_until = None;
        }
        if tv.audio_until.is_some_and(|t| t <= now) {
            tv.audio_until = None;
        }
        if tv.in_player() && movie.is_none() {
            let source = if tv.focus == tv::JELLYFIN {
                download
                    .ok_or("No film received.")
                    .and_then(|source| player::Player::start(*source))
            } else {
                player::Player::open()
            };
            match source {
                Ok(player) => movie = Some(player),
                Err(reason) => {
                    println!("LUMO player error {reason}");
                    playback_error(&mut tv);
                }
            }
        }
        let seek = std::mem::take(&mut tv.seek);
        if let Some(player) = &mut movie {
            match player.update(&mut display, &tv, tv != last, seek) {
                Ok(true) => {}
                Ok(false) => tv.key(Key::Back, now),
                Err(player::Failure::Media(reason)) => {
                    println!("LUMO player error {reason}");
                    playback_error(&mut tv);
                }
                // A latch timeout leaves page ownership ambiguous.
                Err(player::Failure::Display(reason)) => return Err(reason),
            }
            position = player.position();
            if !tv.in_player() {
                movie = None;
                tv.video_until = None;
            }
        }
        if let Some(worker) = &mut library {
            worker.playback(&tv, &last, position, seek.is_some());
            worker.transition(&mut tv, &last);
            if tv.focus == tv::JELLYFIN
                && let Some(player) = &mut movie
                && let Some(second) = player.request()
                && let Err(reason) = worker.fetch(second)
            {
                movie = None;
                jellyfin::fail(&mut tv, reason);
            }
        }
        if let Some(apps) = &mut apps {
            apps.update(&mut tv, &last);
        }
        if let Some(settings) = &settings {
            settings.update(&tv, &last);
        }
        if tv != last || had_code != remote.pin().is_some() {
            if !tv.in_player() {
                display.ui(&tv, remote.pin())?;
            }
            if let Some(apps) = &mut apps {
                apps.presented(&tv, &last);
            }
            #[cfg(lumo_fixture)]
            if tv.page == Page::SignIn || last.page == Page::SignIn {
                pin::link_screen(tv.library.as_ref().and_then(|lib| lib.code.as_deref()))?;
            }
            println!(
                "LUMO page {:?} focus {} selected {}",
                tv.page, tv.focus, tv.selected
            );
        }
    }
}

fn playback_error(tv: &mut Tv) {
    if tv.focus == tv::JELLYFIN {
        jellyfin::fail(tv, "This film could not be played.");
    } else {
        tv.page = Page::PlayerError;
    }
}

fn main() {
    if let Err(error) = run() {
        println!("LUMO fault {error}");
    }
    loop {
        thread::park();
    }
}

#[cfg(test)]
mod phone_contract;
#[cfg(test)]
mod remote_tests;
