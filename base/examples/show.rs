// SPDX-License-Identifier: GPL-2.0-or-later
//! Shows scenes on the TV, over the picture of HDMI-1, and measures the way there.
//!
//! `show SCENE:MS...` shows each scene for some time, for example
//! `show nothing:500 volume-35:1500 volume-60:1500`. The names are in `scenes`. For each
//! one it prints how many pictures it drew, how many per second while something moved,
//! the longest time between two of them then, and the processor time for one picture:
//! for drawing it, and for writing it into the screen memory. `SCENE,SCENE,SCENE:MS`
//! measures several scenes as one, like the steps while somebody holds a key.
//!
//! The loop in `Screen::show` is also an example for any other program with a `View`.
mod scenes;

use lumo_base::bus::Bus;
use lumo_base::canvas::Canvas;
use lumo_base::controller::Controller;
use lumo_base::converter::Converter;
use lumo_base::edid::{self, Promise};
use lumo_base::factory::Factory;
use lumo_base::input::Input;
use lumo_base::keyboard::Keyboard;
use lumo_base::layer::{Changes, Layer};
use lumo_base::look::Mode;
use lumo_base::view::{Scene, View};
use lumo_base::worker::{self, Job, News};
use std::io::{Error, Result};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// A picture that comes this long after the one before does not belong to its movement.
const PAUSE: Duration = Duration::from_millis(60);

/// The processor time that this thread has used. It stands still while the thread waits
/// for the panel.
fn worked() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: The call only writes to `time`.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// What one scene took.
#[derive(Default)]
struct Measured {
    drawing: Vec<Duration>,
    writing: Vec<Duration>,
    shown: Vec<Instant>,
}

impl Measured {
    fn print(mut self, name: &str) {
        let steps = self.shown.windows(2).map(|pair| pair[1] - pair[0]);
        let steps: Vec<_> = steps.filter(|step| *step < PAUSE).collect();
        let moving: Duration = steps.iter().sum();
        let rate = steps.len() as f64 / moving.as_secs_f64().max(0.001);
        let longest = steps.iter().max().copied().unwrap_or_default();
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let middle_and_most = |times: &mut Vec<Duration>| {
            times.sort();
            let middle = times.get(times.len() / 2).copied().unwrap_or_default();
            let most = times.last().copied().unwrap_or_default();
            format!("{:.2} (most {:.2})", ms(middle), ms(most))
        };
        println!(
            "{name}: {} pictures, {rate:.1} per second, longest step {:.0} ms, drawing {} ms, \
             writing {} ms",
            self.shown.len(),
            ms(longest),
            middle_and_most(&mut self.drawing),
            middle_and_most(&mut self.writing),
        );
    }
}

struct Screen {
    layer: Layer,
    canvas: Canvas,
    view: View,
}

impl Screen {
    /// Show a scene for some time.
    fn show(
        &mut self,
        (scene, keyboard): &(Scene, Option<Keyboard>),
        end: Instant,
        measured: &mut Measured,
    ) -> Result<()> {
        loop {
            let (now, before) = (Instant::now(), worked());
            if now >= end {
                return Ok(());
            }
            let keyboard = keyboard.as_ref();
            let next = self.view.draw_with(&mut self.canvas, scene, keyboard, now);
            let drawn = worked();
            if self.layer.update(&mut self.canvas)? {
                measured.drawing.push(drawn - before);
                measured.writing.push(worked() - drawn);
                measured.shown.push(Instant::now());
            }
            // Another program would wait for keys and news here.
            let next = next.unwrap_or(end);
            std::thread::sleep(next.min(end).saturating_duration_since(Instant::now()));
        }
    }
}

fn main() -> Result<()> {
    // A device sends nothing before its socket has a card.
    let controller = Arc::new(Controller::open()?);
    controller.report_in()?;
    let promise = Promise::default();
    controller.give_cards(&edid::for_controller(promise.sound, false))?;
    let bus = Arc::new(Bus::open()?);
    let converter = Arc::new(Converter::new(bus.clone()));
    follow_layer(converter.clone())?;
    let (sender, news) = channel();
    let report = move |news| sender.send(news).is_ok();
    let factory = Factory::read();
    let jobs = worker::start(bus, converter, controller, factory, promise, None, report)?;
    let _ = jobs.send(Job::Show(Input::ALL[0], Mode::Standard.looks()));

    let mut screen = Screen {
        layer: Layer::open()?,
        canvas: Canvas::new(),
        view: View::new(),
    };
    screen.layer.update(&mut screen.canvas)?;
    screen.layer.show(true)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Ok(News::Picture(Some((_, signal)))) = news.recv_timeout(Duration::from_secs(1)) {
            println!("{signal} after {} ms", start.elapsed().as_millis());
            break;
        }
    }
    let start = Instant::now();
    let mut end = start;
    for step in std::env::args().skip(1) {
        let (names, ms) = step.split_once(':').unwrap_or((&step, "1000"));
        let ms = ms.parse().map_err(Error::other)?;
        println!("{} ms", start.elapsed().as_millis());
        let mut measured = Measured::default();
        for name in names.split(',') {
            let scene =
                scenes::scene(name).ok_or_else(|| Error::other(format!("no scene {name}")))?;
            end += Duration::from_millis(ms);
            screen.show(&scene, end, &mut measured)?;
        }
        measured.print(names);
    }
    Ok(())
}

/// Tell the converter when the layer comes and goes.
fn follow_layer(converter: Arc<Converter>) -> Result<()> {
    let changes = Changes::open()?;
    let follow = move || {
        loop {
            let told = changes.wait().and_then(|change| {
                converter.layer(change.visible, change.form)?;
                changes.confirm(change)
            });
            if let Err(error) = told {
                println!("layer: {error}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    std::thread::Builder::new().spawn(follow).map(drop)
}
