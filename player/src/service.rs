// SPDX-License-Identifier: GPL-2.0-or-later
//! The retained socket is the visit. A page reply alone never grants
//! permission to show a library, open a film or keep a session alive.
mod assistant;
mod worker;
use crate::controller::Event;
use crate::library::Library;
use crate::pages::{Access, Effect, Reply};
use crate::transport::Transport;
use lumo_line::{
    page::{self, Page, Row, Value},
    player::{self, News, Order},
    server::Server,
};
use std::io::Result;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use worker::{Answer, Job, Worker};

const CLOSED: &str = "Open Lumo Player in Hub.";
const BUSY: &str = "This page is still opening.";
const FULL: &str = "The library is busy. Try again shortly.";
const LOST: &str = "Could not reach the TV player.";
const ACCOUNT: &str = "Sign in again to see this library.";

struct Room {
    owner: u64,
    ticket: u64,
    revision: u64,
    pending: Option<u64>,
    access: Access,
    assistants: assistant::Assistants,
}

pub struct Service {
    tv_user: u32,
    worker: Worker,
    door: PathBuf,
    transport: Transport,
    room: Option<Room>,
}

fn address(order: &page::Order) -> &str {
    match order {
        page::Order::Page(name) | page::Order::Choose { page: name, .. } => name,
    }
}

fn settings() -> Page {
    Page {
        title: player::NAME.into(),
        rows: vec![
            Row::new("back", "Back", Value::Leave)
                .with_help("Open Lumo Player in Hub to change servers and sign-in settings."),
        ],
        ..Page::default()
    }
}

impl Service {
    pub fn new(library: Box<dyn Library>, door: PathBuf, tv_user: u32) -> Result<Self> {
        Ok(Self {
            tv_user,
            worker: Worker::start(library)?,
            door,
            transport: Transport::new()?,
            room: None,
        })
    }

    pub fn files(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        std::iter::once(self.worker.as_fd()).chain(self.transport.files())
    }

    pub fn timeout(&self) -> Duration {
        if self.room.is_some() {
            self.transport.timeout()
        } else {
            Duration::from_secs(30)
        }
    }

    pub fn leave(&mut self, socket: &mut Server) -> Result<()> {
        self.transport.leave(Instant::now());
        self.effects(socket)?;
        if let Some(mut room) = self.room.take() {
            room.assistants.clear(socket);
            if let Some(client) = room.pending {
                socket.disconnect(client);
            }
            socket.disconnect(room.owner);
            // Leave has its own reserved place in the queue.
            self.worker.queue(room.owner, Job::Leave)?;
        }
        Ok(())
    }

    fn effects(&mut self, socket: &mut Server) -> Result<()> {
        while let Some(event) = self.transport.next_event() {
            let Some(room) = &mut self.room else {
                continue;
            };
            let work = match event {
                Event::Open {
                    number,
                    wish,
                    convert,
                } => Job::Open {
                    number,
                    wish,
                    convert,
                },
                Event::Save(moment, position) => Job::Report(moment, position),
                Event::Over {
                    id,
                    position,
                    finished,
                } => {
                    room.revision += 1;
                    room.assistants.offer = None;
                    Job::Stopped {
                        id,
                        position,
                        finished,
                    }
                }
                Event::Captions { id, track } => {
                    if !self.worker.queue(
                        room.owner,
                        Job::Captions {
                            id: id.clone(),
                            track,
                        },
                    )? {
                        self.transport.captions(&id, track, None);
                    }
                    continue;
                }
                Event::Tell(news) => {
                    socket.say(room.owner, &news.line());
                    continue;
                }
                Event::Wire(_) | Event::Seek { .. } => continue,
            };
            let opening = matches!(work, Job::Open { .. });
            if !self.worker.queue(room.owner, work)? && opening {
                // Reject this delivery only. The Stop and final position
                // can still be processed, and the visit remains usable.
                self.transport.fail(FULL);
            }
        }
        Ok(())
    }

    fn remote(&mut self, socket: &mut Server, client: u64, order: Order) -> Result<()> {
        if let Order::Visit(ticket) = order {
            if ticket == 0
                || self.room.is_some()
                || !self.worker.queue(client, Job::Enter(ticket))?
            {
                socket.disconnect(client);
                return Ok(());
            }
            self.room = Some(Room {
                ticket,
                owner: client,
                revision: 0,
                pending: None,
                access: Access::Off,
                assistants: Default::default(),
            });
            socket.say(client, &News::Nothing(None).line());
        } else if let Some(room) = &mut self.room
            && room.owner == client
        {
            room.revision += 1;
            self.transport.order(order, Instant::now());
            if matches!(order, Order::Captions(_))
                && let Some(playing) = self.transport.playing()
            {
                let row = playing
                    .selection()
                    .subtitles
                    .map_or_else(|| "off".into(), |n| format!("pick.{n}"));
                if !self.worker.queue(
                    client,
                    Job::Selected {
                        id: playing.id().into(),
                        medium: crate::library::Medium::Subtitles,
                        row,
                    },
                )? {
                    socket.say(client, &News::Notice(FULL.into()).line());
                }
            }
            self.effects(socket)?;
        } else {
            socket.disconnect(client);
        }
        Ok(())
    }

    fn page(&mut self, socket: &mut Server, client: u64, order: page::Order) -> Result<()> {
        let name = address(&order);
        let reply = if name.is_empty() && matches!(order, page::Order::Page(_)) {
            Ok(settings().lines(name))
        } else if let Some((ticket, _)) = player::read_address(name)
            && let Some(room) = self
                .room
                .as_mut()
                .filter(|r| r.ticket == ticket && r.owner != client)
        {
            if room.pending.is_none() {
                let job = Job::Page {
                    clients: room.assistants.count(),
                    client,
                    order: order.clone(),
                    watching: self.transport.playing().is_some(),
                    revision: room.revision + 1,
                };
                if !self.worker.queue(room.owner, job)? {
                    socket.say(client, &order.answer(Err(FULL)).join("\n"));
                    return Ok(());
                }
                room.revision += 1;
                room.assistants.offer = None;
                room.pending = Some(client);
                return Ok(());
            }
            Err(BUSY)
        } else {
            Err(CLOSED)
        };
        socket.say(client, &order.answer(reply).join("\n"));
        Ok(())
    }

    fn deliver(&mut self, socket: &mut Server) -> Result<()> {
        while let Some(item) = self.worker.take() {
            let Some(room) = self.room.as_mut().filter(|r| r.owner == item.owner) else {
                continue;
            };
            if room.access != item.access {
                room.assistants.clear(socket);
                room.access = item.access;
            }
            match item.answer {
                Answer::Inspected(client, data) => room.assistants.inspected(socket, client, data),
                Answer::Page {
                    offer,
                    client,
                    order,
                    reply,
                    revision,
                } => {
                    if room.pending != Some(client) {
                        continue;
                    }
                    room.pending = None;
                    if !socket.has(client) {
                        continue;
                    }
                    let response = reply.and_then(|Reply { lines, effect }| {
                        if room.revision != revision && effect != Effect::None {
                            return Err("Open this page again.");
                        }
                        if room.revision == revision {
                            room.assistants.offer = offer;
                        }
                        match effect {
                            Effect::None => {}
                            Effect::Play(title) => {
                                let socket = UnixStream::connect(&self.door).map_err(|_| LOST)?;
                                self.transport
                                    .start(socket, *title, Instant::now())
                                    .map_err(|_| LOST)?;
                                room.revision += 1;
                            }
                            Effect::Select(pick) => {
                                self.transport.select(pick, Instant::now());
                                room.revision += 1;
                            }
                        }
                        Ok(lines)
                    });
                    socket.say(client, &order.answer(response).join("\n"));
                }
                Answer::Loaded(number, feed) => self.transport.loaded(number, *feed),
                Answer::Captions(id, n, text) => self.transport.captions(&id, n, text.ok()),
                Answer::Revoked => self.transport.fail(ACCOUNT),
            }
            self.effects(socket)?;
        }
        Ok(())
    }

    pub fn run(&mut self, socket: &mut Server) -> Result<()> {
        let arrived = socket.news();
        if self
            .room
            .as_ref()
            .is_some_and(|room| !socket.has(room.owner))
        {
            self.leave(socket)?;
        }
        if let Some(room) = &mut self.room {
            room.assistants.retain(socket);
        }
        for (client, line) in &arrived.lines {
            let client = *client;
            if !socket.has(client) {
                continue;
            }
            if arrived.user(client) != Some(self.tv_user) {
                socket.disconnect(client);
            } else if let Some(request) = assistant::Request::read(line) {
                self.assistant(socket, client, request)?;
            } else if self.room.as_ref().is_some_and(|r| r.assistants.has(client)) {
                socket.disconnect(client);
            } else if let Some(order) = Order::read(line) {
                self.remote(socket, client, order)?;
            } else if let Some(order) = page::Order::read(line) {
                self.page(socket, client, order)?;
            } else {
                // Includes the supervisor's health probe.
                socket.say(client, "{\"failed\":\"unknown\"}");
            }
        }
        self.deliver(socket)?;
        self.transport.run(Instant::now());
        self.effects(socket)?;
        self.verify(socket, Instant::now());
        Ok(())
    }
}
