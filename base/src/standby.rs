// SPDX-License-Identifier: GPL-2.0-or-later
//! Start the picture and sound only on a real wake after a standby
//! update. The TV, phone, clock, network and keys already run normally.
//! In particular the picture processor cannot send a logo to the panel
//! or open a sound output during a trial or its automatic return.
use super::*;

/// Only retry the two reads. A reply normally takes less than one
/// controller poll. Even six full half-second timeouts leave room for
/// the next sign of life. Never repeat a power or reset command here.
fn read<T>(what: &str, mut ask: impl FnMut() -> Result<T>) -> Option<T> {
    for _ in 0..2 {
        if let Ok(answer) = ask() {
            return Some(answer);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ask().inspect_err(|error| note!("{what}: {error}")).ok()
}

pub(super) fn at_start(
    held: impl FnMut() -> Result<bool>,
    reason: impl FnMut() -> Result<Reason>,
) -> (bool, Reason) {
    let held = read("converter state", held).unwrap_or(false);
    // An update in standby leaves the converter held. In that case an
    // unknown wake reason must leave the display waiting for Power.
    let reason = read("power on reason", reason).unwrap_or(Reason {
        asleep: held,
        ..Reason::default()
    });
    (held, reason)
}

pub(super) struct Pending {
    controller: Arc<Controller>,
    events: Sender<Event>,
    jobs: Option<Receiver<Job>>,
    queue: Sender<Job>,
    cast: Option<Job>,
}

pub(super) enum Display {
    Waiting(Box<Pending>),
    Running(Box<Screen>),
}

impl Display {
    pub(super) fn waiting(
        controller: Arc<Controller>,
        events: Sender<Event>,
    ) -> (Self, Sender<Job>) {
        let (queue, jobs) = channel();
        let pending = Pending {
            controller,
            events,
            jobs: Some(jobs),
            queue: queue.clone(),
            cast: None,
        };
        (Self::Waiting(Box::new(pending)), queue)
    }

    pub(super) fn waiting_for_power(&self) -> bool {
        matches!(self, Self::Waiting(_))
    }

    pub(super) fn start(&mut self, tv: &mut Tv, order: &Order) -> Result<()> {
        let Self::Waiting(pending) = self else {
            return Ok(());
        };
        let bus = Arc::new(Bus::open()?);
        let converter = Arc::new(Converter::new(bus.clone()));
        follow_layer(converter.clone())?;
        let factory = Factory::read();
        let first = match order {
            Order::Wake(input) => Some((*input, tv.looks())),
            _ => None,
        };
        let sender = pending.events.clone();
        let graphics = sender.clone();
        let jobs = pending
            .jobs
            .take()
            .ok_or_else(|| Error::other("chips have already started"))?;
        if let Some(cast) = pending.cast.take() {
            let _ = pending.queue.send(cast);
        }
        let news = move |news| sender.send(Event::News(news)).is_ok();
        worker::start_with(
            bus,
            converter,
            pending.controller.clone(),
            factory,
            tv.promise(),
            first,
            (jobs, news),
        )?;
        tv.expect_picture(Instant::now());
        *self = Self::Running(Box::new(Screen::open(move || {
            let _ = graphics.send(Event::Graphics);
        })?));
        Ok(())
    }

    pub(super) fn look_at(&mut self, tv: &Tv) {
        if let Self::Running(screen) = self {
            screen.look_at(tv);
        }
    }

    /// The way for the turned films of this visit to Player, see `Screen::local`.
    pub(super) fn local(&mut self, visit: u64) -> Option<worker::Display> {
        match self {
            Self::Running(screen) => Some(screen.local(visit)),
            Self::Waiting(_) => None,
        }
    }

    pub(super) fn show(&mut self, now: Instant, tv: &mut Tv) -> Option<Instant> {
        match self {
            Self::Running(screen) => screen.show(now, tv),
            Self::Waiting(pending) => {
                // Only Cast can connect before a visit. It can restart
                // during a long trial. Keep just its latest connection.
                for job in pending.jobs.iter().flat_map(Receiver::try_iter) {
                    if matches!(job, Job::Media(MovieSource::Cast, ..)) {
                        pending.cast = Some(job);
                    }
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers<T: Copy>(left: usize, value: T, calls: &mut usize) -> impl FnMut() -> Result<T> {
        move || {
            *calls += 1;
            if *calls <= left {
                Err(std::io::ErrorKind::TimedOut.into())
            } else {
                Ok(value)
            }
        }
    }

    #[test]
    fn each_start_read_retries_only_the_missing_answers() {
        let reason = Reason {
            restarts: Some(1),
            ..Reason::default()
        };
        for (lost_pin, lost_reason) in [(1, 0), (0, 1), (1, 1), (2, 2), (3, 0)] {
            let (mut pins, mut causes) = (0, 0);
            let state = at_start(
                answers(lost_pin, true, &mut pins),
                answers(lost_reason, reason, &mut causes),
            );
            assert_eq!(state, (lost_pin < 3, reason));
            assert_eq!((pins, causes), ((lost_pin + 1).min(3), lost_reason + 1));
        }
    }

    #[test]
    fn missing_reason_defers_only_when_the_controller_confirmed_reset() {
        for (lost_pin, held) in [(0, true), (0, false), (3, true)] {
            let (mut pins, mut causes) = (0, 0);
            let state = at_start(
                answers(lost_pin, held, &mut pins),
                answers(3, Reason::default(), &mut causes),
            );
            let defer = lost_pin == 0 && held;
            assert_eq!(
                state,
                (
                    defer,
                    Reason {
                        asleep: defer,
                        ..Reason::default()
                    }
                )
            );
            assert_eq!((pins, causes), ((lost_pin + 1).min(3), 3));
        }
    }
}
