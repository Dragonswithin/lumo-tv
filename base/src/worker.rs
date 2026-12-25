// SPDX-License-Identifier: GPL-2.0-or-later
//! The thread that talks to the picture and sound chips.
//!
//! These chips can take seconds for an answer, so nobody else calls them. The main
//! program sends a `Job` and goes on. Somebody who holds a key down gives orders faster
//! than the chips can follow, so of several waiting jobs of one kind only the newest
//! counts, see `Waiting`.
//!
//! The worker looks after the picture and the sound between two jobs and reports `News`
//! when something changes, and `Alive` after every round. It also reports when the return
//! channel is open or closed, because the sound bar waits for that, and sound that nobody
//! plays, because a person should know why it is silent. If a chip never answers,
//! `Alive` stays away, and the main program ends the signs of life that keep the TV on.
//! The frame converter can start again on its own or stop answering, see `pulse`. After
//! `Lost`, the worker ends, and the main program with it.
use crate::bus::Bus;
use crate::chip::Chip;
use crate::chips::Chips;
use crate::controller::Controller;
use crate::converter::Converter;
use crate::edid::Promise;
use crate::factory::Factory;
use crate::format::{Formats, Heard};
use crate::input::Input;
use crate::look::Looks;
use crate::note;
use crate::picture::{Picture, Sockets};
use crate::pulse::Pulse;
use crate::signal::Signal;
use crate::sound::Sound;
use crate::tone::Tone;
use std::io::Result;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

/// How often the worker looks at the picture, the sound and the light in the room, how often
/// while a new picture is on its way, and how often at the sockets.
const LOOK: Duration = Duration::from_millis(150);
const QUICK_LOOK: Duration = Duration::from_millis(40);
const SOCKETS: Duration = Duration::from_millis(900);
/// The time between two rounds while the TV looks switched off.
const SLEEP: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum Job {
    /// Show an input, and how its picture has to look.
    Show(Input, Looks),
    /// Other picture settings for the same input.
    Looks(Looks),
    /// Other sound settings.
    Tone(Tone),
    /// The volume of the speakers, 0 to 100, and whether they are silent.
    Volume(u8, bool),
    /// What the sockets promise their devices, see `Picture::promise`.
    Cards(Promise),
    /// Turn the whole screen on or off. Everything else goes on.
    Screen(bool),
    /// Send the sound back through the cable of HDMI-1, or stop that. `News::Channel` says
    /// when it is done, and whether the chips have done it.
    Channel(bool),
    /// Whether a sound bar plays the sound, so that the speakers can be silent, and what it can
    /// play, once it has said so.
    SoundBar(bool, Option<Formats>),
    /// End picture and sound. The next `Show` brings them back.
    Rest,
    /// End them, take the power from the panel, and then say so. Only a new start of the TV
    /// brings it back.
    Off(Sender<()>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// The picture on the screen and its socket, or that there is none. If somebody has just
    /// chosen another socket, this can still be about the one before.
    Picture(Option<(Input, Signal)>),
    /// Whether a picture can still come of what the device sends, see `Picture::is_coming`.
    Coming(bool),
    /// Which sockets have a device.
    Connected(Sockets),
    /// The return channel is open or closed now.
    Channel(bool),
    /// The sound of the chosen socket begins, or something else becomes of it. `None` when it is
    /// over.
    Sound(Option<Heard>),
    /// Another round is done.
    Alive,
    /// The converter has started again and forgotten everything.
    Lost,
}

/// What the chips have to do next.
#[derive(Debug, Default)]
struct Waiting {
    show: Option<Input>,
    looks: Option<Looks>,
    tone: Option<Tone>,
    volume: Option<(u8, bool)>,
    cards: Option<Promise>,
    screen: Option<bool>,
    channel: Option<bool>,
    sound_bar: Option<(bool, Option<Formats>)>,
    rest: bool,
    off: Option<Sender<()>>,
}

impl Waiting {
    /// Wait for a job, but not for longer than `pause`, and take all that are there.
    /// Without a sender, there will never be another one, and the answer is `None`.
    fn take(jobs: &Receiver<Job>, pause: Duration) -> Option<Self> {
        let mut waiting = Self::default();
        match jobs.recv_timeout(pause) {
            Ok(job) => waiting.add(job),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
        jobs.try_iter().for_each(|job| waiting.add(job));
        Some(waiting)
    }

    fn add(&mut self, job: Job) {
        match job {
            Job::Show(input, looks) => {
                (self.show, self.looks, self.rest) = (Some(input), Some(looks), false);
            }
            Job::Looks(looks) => self.looks = Some(looks),
            Job::Tone(tone) => self.tone = Some(tone),
            Job::Volume(volume, muted) => self.volume = Some((volume, muted)),
            Job::Cards(promise) => self.cards = Some(promise),
            Job::Screen(on) => self.screen = Some(on),
            Job::Channel(open) => self.channel = Some(open),
            Job::SoundBar(plays, known) => self.sound_bar = Some((plays, known)),
            Job::Rest => (self.show, self.rest) = (None, true),
            Job::Off(done) => (self.show, self.off) = (None, Some(done)),
        }
    }

    fn carry_out(
        self,
        picture: &mut Picture,
        mut sound: Option<&mut Sound>,
        news: &impl Fn(News) -> bool,
    ) {
        // The sound of a TV that goes off ends before the return channel does, so that a sound
        // bar does not hear a cut.
        if (self.rest || self.off.is_some())
            && let Some(sound) = &mut sound
        {
            sound.silence();
        }
        // A sound bar waits for this, and the rest can take most of a second.
        if let Some(open) = self.channel {
            news(News::Channel(picture.return_channel(open)));
        }
        if let Some(promise) = self.cards {
            picture.promise(promise);
        }
        if let (Some(tone), Some(sound)) = (self.tone, &mut sound) {
            sound.set_tone(tone);
        }
        if let Some(input) = self.show {
            note!("{input}");
            // The old sound has to end first, because it goes away with the picture.
            if let Some(sound) = &mut sound {
                sound.choose(input);
            }
            picture.choose(input);
        }
        if let Some(looks) = self.looks {
            picture.set_looks(looks);
        }
        if let (Some((volume, muted)), Some(sound)) = (self.volume, &mut sound) {
            sound.volume(volume);
            sound.mute(muted);
        }
        if let Some(on) = self.screen {
            picture.light(on);
        }
        // This opens the speakers, but not after `silence`. A sound bar that goes off with
        // the TV must not leave its sound to them.
        if let (Some((plays, known)), Some(sound)) = (self.sound_bar, &mut sound) {
            sound.sound_bar(plays, known);
        }
        if let Some(done) = self.off {
            picture.switch_off();
            let _ = done.send(());
        } else if self.rest {
            picture.darken();
        }
    }
}

/// Start the chips and the worker. `factory` is what belongs to this one TV, and `promise` and
/// `first` are as `Picture::start` has them. The first job has to show that input. The worker
/// ends when the returned `Sender` is gone, or when nobody wants its news any more.
///
/// The converter needs seconds until it listens, and the processor needs seconds until it
/// knows the first picture. So both begin at once.
pub fn start(
    bus: Arc<Bus>,
    converter: Arc<Converter>,
    controller: Arc<Controller>,
    factory: Factory,
    promise: Promise,
    first: Option<(Input, Looks)>,
    news: impl Fn(News) -> bool + Send + 'static,
) -> Result<Sender<Job>> {
    let (sender, jobs) = channel();
    let chip = Arc::new(Chip::open()?);
    let chips = Chips::new(chip.clone(), converter.clone());
    let (white, hands) = (factory.white, controller.clone());
    let (picture, pulse) = thread::scope(|both| {
        let pulse = both.spawn(|| Pulse::start(converter.clone(), controller.clone()));
        let picture = Picture::start(chips, bus.clone(), hands, white, promise, first);
        (picture, pulse.join().unwrap())
    });
    let (mut picture, pulse) = (picture?, pulse?);
    picture.converter_listens(factory.panel);
    let sound = Sound::start(chip, bus)
        .inspect_err(|error| note!("there is no sound: {error}"))
        .ok();
    if sound.is_some() {
        controller.analog_sound(true)?;
    }
    thread::Builder::new()
        .name("chips".into())
        .spawn(move || work(picture, sound, pulse, &jobs, news))?;
    Ok(sender)
}

fn work(
    mut picture: Picture,
    mut sound: Option<Sound>,
    mut pulse: Pulse,
    jobs: &Receiver<Job>,
    news: impl Fn(News) -> bool,
) {
    let (mut signal, mut connected, mut heard) = (None, None, None);
    let mut coming = false;
    // Whether the time that the picture takes is only known from the picture before.
    let mut guessed = false;
    let mut sockets = Instant::now();
    loop {
        let sound_comes = sound.as_ref().is_some_and(Sound::is_coming);
        let pause = match picture.expects_picture() || sound_comes {
            _ if !picture.is_in_use() => SLEEP,
            true => QUICK_LOOK,
            false => LOOK,
        };
        let Some(waiting) = Waiting::take(jobs, pause) else {
            return;
        };
        let new_look = waiting.looks.is_some();
        waiting.carry_out(&mut picture, sound.as_mut(), &news);
        let now = picture.follow();
        let new_picture = now != signal;
        if new_picture {
            signal = now;
            news(News::Picture(signal));
        }
        if picture.is_coming() != coming {
            coming = !coming;
            news(News::Coming(coming));
        }
        if let Some(sound) = &mut sound {
            if signal.is_some() && (new_picture || new_look || guessed && !picture.is_busy()) {
                guessed = picture.is_busy();
                match picture.delay() {
                    Ok(time) => sound.picture_takes(time),
                    Err(error) => note!("the time of the picture: {error}"),
                }
            }
            sound.follow(signal.is_some());
            let now = sound.heard();
            if now != heard {
                heard = now;
                news(News::Sound(now));
            }
        }
        if picture.is_in_use() && !picture.is_busy() {
            picture.follow_room();
            if Instant::now() >= sockets {
                sockets = Instant::now() + SOCKETS;
                match picture.connected() {
                    Ok(now) if Some(now) != connected => {
                        connected = Some(now);
                        news(News::Connected(now));
                    }
                    Ok(_) => {}
                    Err(error) => note!("sockets: {error}"),
                }
            }
        }
        if !picture.is_busy()
            && let Err(error) = pulse.check()
        {
            note!("{error}");
            news(News::Lost);
            return;
        }
        if !news(News::Alive) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::Mode;

    #[test]
    fn only_the_newest_job_of_each_kind_counts() {
        let (sender, jobs) = channel();
        let [first, second] = [Input::ALL[0], Input::ALL[1]];
        for job in [
            Job::Volume(20, true),
            Job::Show(first, Mode::Standard.looks()),
            Job::Looks(Mode::Vivid.looks()),
            Job::Tone(Tone {
                balance: 3,
                ..Tone::STANDARD
            }),
            Job::Tone(Tone::STANDARD),
            Job::Screen(false),
            Job::Volume(21, false),
            Job::Show(second, Mode::Game.looks()),
            Job::Looks(Mode::Computer.looks()),
        ] {
            sender.send(job).unwrap();
        }
        let waiting = Waiting::take(&jobs, LOOK).unwrap();
        assert_eq!(waiting.show, Some(second));
        assert_eq!(waiting.looks, Some(Mode::Computer.looks()));
        assert_eq!(waiting.tone, Some(Tone::STANDARD));
        assert_eq!(
            (waiting.volume, waiting.screen),
            (Some((21, false)), Some(false))
        );
        assert!(!waiting.rest && waiting.off.is_none());
        // Of being chosen and being left, only the last one counts.
        for rests in [true, false] {
            let show = Job::Show(first, Mode::Standard.looks());
            let jobs_now = if rests {
                [show, Job::Rest]
            } else {
                [Job::Rest, show]
            };
            jobs_now
                .into_iter()
                .for_each(|job| sender.send(job).unwrap());
            let waiting = Waiting::take(&jobs, LOOK).unwrap();
            assert_eq!((waiting.rest, waiting.show.is_some()), (rests, !rests));
        }
        // A TV that goes off does not turn to another input before.
        sender
            .send(Job::Show(first, Mode::Standard.looks()))
            .unwrap();
        sender.send(Job::Off(channel().0)).unwrap();
        let waiting = Waiting::take(&jobs, LOOK).unwrap();
        assert!(waiting.show.is_none() && waiting.off.is_some());
        // The look of an input that nobody wants any more must not reach the next one.
        sender.send(Job::Looks(Mode::Vivid.looks())).unwrap();
        sender
            .send(Job::Show(first, Mode::Standard.looks()))
            .unwrap();
        let waiting = Waiting::take(&jobs, LOOK).unwrap();
        assert_eq!(waiting.looks, Some(Mode::Standard.looks()));
        drop(sender);
        assert!(Waiting::take(&jobs, LOOK).is_none());
    }
}
