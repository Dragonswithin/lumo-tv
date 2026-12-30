// SPDX-License-Identifier: GPL-2.0-or-later
//! Start the picture and sound only on a real wake after a standby
//! update. The TV, phone, clock, network and keys already run normally.
//! In particular the picture processor cannot send a logo to the panel
//! or open a sound output during a trial or its automatic return.
use super::*;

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
