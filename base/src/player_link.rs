// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV owns the lifetime of a Player visit. The main loop never waits
//! for a server call, a full socket queue or a reader thread to stop.
//! Player and Web have distinct socket paths and process identities.
//! Films and posters each have a door of their own, open for the visit.
mod volumes;
use super::{Event, web::Door};
use lumo_base::{parts::connect_guest, tv::Tv};
use lumo_line::{
    lines::Lines,
    player::{
        self, News, Order,
        art::{self, Art},
        day::Day,
    },
    server::{self, user_of},
    wait,
};
use std::io::{ErrorKind, Result, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{Sender, SyncSender, sync_channel};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

const RUN: &str = "/tmp/lumo-player";
// An extra can still be starting after someone has turned it on.
const AGAIN: Duration = Duration::from_millis(80);
const LONGEST: usize = 4096;
// Player has the whole picture before it knocks.
const PICTURE: Duration = Duration::from_secs(3);

pub enum Message {
    Said(u64, News, SyncSender<()>),
    Film(u64, UnixStream, SyncSender<()>),
    Art(u64, Art, SyncSender<()>),
    Closed(u64),
}

impl Message {
    pub fn apply(self, tv: &mut Tv, now: Instant) -> Option<UnixStream> {
        match self {
            Self::Said(ticket, news, ack) => {
                tv.player_news(ticket, news, now);
                let _ = ack.try_send(());
            }
            Self::Film(ticket, film, ack) => {
                let accept = tv.player_link(ticket);
                let _ = ack.try_send(());
                return accept.then_some(film);
            }
            Self::Art(ticket, art, ack) => {
                tv.player_art(ticket, art);
                let _ = ack.try_send(());
            }
            Self::Closed(ticket) => tv.player_failed(ticket, now),
        }
        None
    }
}

// Each worker may have one message queued, even for a faulty guest.
fn pass(events: &Sender<Event>, with: impl FnOnce(SyncSender<()>) -> Message) -> bool {
    let (ack, ready) = sync_channel(1);
    events.send(Event::Player(with(ack))).is_ok() && ready.recv().is_ok()
}

struct Visit {
    ticket: u64,
    control: UnixStream,
    _doors: [Door; 2],
    _volumes: Option<Door>,
    active: Arc<AtomicBool>,
}

impl Visit {
    fn open(
        events: &Sender<Event>,
        ticket: u64,
        today: Option<Day>,
        online: bool,
        folder: &Path,
        door: &Path,
        uid: u32,
    ) -> Result<Self> {
        let mut control = connect_guest(&server::socket(folder))?;
        if user_of(&control)? != uid {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let take = events.clone();
        let films = Door::open(door, uid, move |stream| {
            pass(&take, |ack| Message::Film(ticket, stream, ack))
        })?;
        let take = events.clone();
        let name = Path::new(art::DOOR).file_name().unwrap_or_default();
        let posters = Door::open(&door.with_file_name(name), uid, move |stream| {
            match stream
                .set_read_timeout(Some(PICTURE))
                .and_then(|()| Art::read(stream))
            {
                Ok(art) => pass(&take, |ack| Message::Art(ticket, art, ack)),
                // The question stays open until its time is over.
                Err(_) => true,
            }
        })?;
        let reader = Lines::new(control.try_clone()?, LONGEST)?;
        let active = Arc::new(AtomicBool::new(true));
        let here = active.clone();
        let name = Path::new(player::usb::DOOR).file_name().unwrap_or_default();
        // An absent drive reader never takes the servers down with it.
        let changed = events.clone();
        let volumes = Door::open(&door.with_file_name(name), uid, move |stream| {
            let _ = volumes::serve(stream, &here, || {
                pass(&changed, |ack| {
                    Message::Said(ticket, News::LibraryChanged, ack)
                });
            });
            here.load(Ordering::Acquire)
        })
        .ok();
        let order = if online {
            Order::Visit(ticket, today)
        } else {
            Order::Local(ticket)
        };
        writeln!(control, "{}", order.line())?;
        let tell = events.clone();
        thread::Builder::new()
            .name("player news".into())
            .spawn(move || {
                let _ = read(&tell, ticket, reader);
                let _ = tell.send(Event::Player(Message::Closed(ticket)));
            })?;
        Ok(Self {
            ticket,
            control,
            _doors: [films, posters],
            _volumes: volumes,
            active,
        })
    }
    fn send(&mut self, line: &str) -> Result<()> {
        writeln!(self.control, "{line}")
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        // A blocked read in another thread does not retain permission.
        self.active.store(false, Ordering::Release);
        let _ = self.control.shutdown(Shutdown::Both);
    }
}

fn read(events: &Sender<Event>, ticket: u64, mut reader: Lines) -> Result<()> {
    while !reader.is_over() {
        wait(&[reader.as_fd()], Duration::MAX)?;
        for line in reader.take() {
            if line.len() > LONGEST {
                return Err(ErrorKind::InvalidData.into());
            }
            let news = News::read(&line).ok_or(ErrorKind::InvalidData)?;
            if !pass(events, |ack| Message::Said(ticket, news, ack)) {
                return Ok(());
            }
        }
    }
    Ok(())
}

pub struct Player {
    events: Sender<Event>,
    current: Option<Visit>,
    retry: Option<Instant>,
}

impl Player {
    pub fn new(events: Sender<Event>) -> Self {
        Self {
            events,
            current: None,
            retry: None,
        }
    }
    pub fn next(&self) -> Option<Instant> {
        self.retry
    }
    pub fn follow(&mut self, tv: &mut Tv) {
        tv.check_player_server();
        self.connect(
            tv,
            Instant::now(),
            Path::new(RUN),
            Path::new(player::DOOR),
            player::USER,
        );
    }

    fn connect(&mut self, tv: &mut Tv, now: Instant, run: &Path, door: &Path, user: u32) {
        let Some(ticket) = tv.player_visit() else {
            self.current = None;
            self.retry = None;
            return;
        };
        if self
            .current
            .as_ref()
            .is_some_and(|visit| visit.ticket != ticket)
        {
            self.current = None;
        }
        if self.retry.is_some_and(|at| at > now) {
            return;
        }
        self.retry = None;
        if self.current.is_none() {
            match Visit::open(
                &self.events,
                ticket,
                tv.today(),
                tv.player_online(),
                run,
                door,
                user,
            ) {
                Ok(visit) => self.current = Some(visit),
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::NotFound | ErrorKind::ConnectionRefused
                    ) =>
                {
                    // The TV owns the absolute deadline for this ticket.
                    self.retry = Some(now + AGAIN);
                    return;
                }
                Err(_) => {
                    tv.player_failed(ticket, now);
                    return;
                }
            }
        }
        let Some(visit) = &mut self.current else {
            return;
        };
        let order = tv.player_order().map(|order| order.line());
        let look = tv.player_look(now).map(|name| art::look(&name));
        // Cursor lifetime is independent of playback acknowledgments.
        let mut lines = order
            .into_iter()
            .chain(look)
            .chain(tv.library_updates(ticket));
        if lines.any(|line| visit.send(&line).is_err()) {
            self.current = None;
            tv.player_failed(ticket, now);
        }
    }
}

#[cfg(test)]
mod tests;
