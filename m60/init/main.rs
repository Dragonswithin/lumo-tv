// SPDX-License-Identifier: GPL-2.0-or-later
mod bluetooth;
mod canvas;
mod controller;
mod display;
mod hci;
mod https;
mod linux;
mod pin;
mod remote;
mod screen;
mod tv;
mod uio;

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
    Request(https::Request, SyncSender<Value>),
    Wire(u8, u8),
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
    let network = tx.clone();
    thread::spawn(move || {
        let Ok(config) = https::identity() else {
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
    thread::spawn(move || {
        if let Err(e) = receiver(tx) {
            println!("LUMO controller error {e}");
        }
    });
    let mut display = display::Display::start()?;
    let mut tv = Tv::default();
    display.draw(|p| screen::draw(p, &tv, None))?;
    println!("LUMO first frame");
    let mut remote = remote::Remote::default();
    loop {
        let deadline = remote.expires().into_iter().chain(tv.audio_until).min();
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
        match next {
            Some(Event::Ready) => println!("LUMO remote ready"),
            Some(Event::Request(request, respond)) => {
                let _ = respond.send(remote.respond(&mut tv, request, now));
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
        remote.expire(&tv, now);
        if wants_bluetooth(&tv) != wants_bluetooth(&last) {
            let _ = bt.send(wants_bluetooth(&tv));
        }
        if tv.audio_until.is_some_and(|t| t <= now) {
            tv.audio_until = None;
        }
        if tv != last || had_code != remote.pin().is_some() {
            display.draw(|p| screen::draw(p, &tv, remote.pin()))?;
            println!(
                "LUMO page {:?} focus {} selected {}",
                tv.page, tv.focus, tv.selected
            );
        }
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
mod remote_tests;
