// SPDX-License-Identifier: GPL-2.0-or-later
//! One owner for all library operations. A missing server may delay
//! a page or report, but never the screen loop or a Stop.
use crate::feed::Feed;
use crate::library::{Account, Library, Moment, Result, Wish};
use crate::pages::{Access, Reply, Visit};
use crate::subtitles::Subtitles;
use lumo_line::{
    mailbox::{Mailbox, Slot, mailbox},
    page::Order,
};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{Receiver, SyncSender, sync_channel},
};
use std::time::Duration;

pub(super) enum Job {
    Enter(u64),
    Inspect {
        client: u64,
        name: String,
        args: serde_json::Value,
    },
    Selected {
        id: String,
        medium: crate::library::Medium,
        row: String,
    },
    Leave,
    Page {
        client: u64,
        order: Order,
        watching: bool,
        clients: usize,
        revision: u64,
    },
    Open {
        number: u32,
        wish: Wish,
        convert: bool,
    },
    Captions {
        id: String,
        track: u32,
    },
    Report(Moment, Duration),
    Stopped {
        id: String,
        position: Duration,
        finished: bool,
    },
}

pub(super) enum Answer {
    Page {
        client: u64,
        order: Order,
        reply: Result<Reply>,
        offer: Option<Box<crate::pages::Start>>,
        revision: u64,
    },
    Inspected(u64, serde_json::Value),
    Loaded(u32, Box<Result<Feed>>),
    Captions(String, u32, Result<Subtitles>),
    Revoked,
}

pub(super) struct Delivery {
    pub owner: u64,
    pub access: Access,
    pub answer: Answer,
}

struct Task(u64, Job);

struct Session {
    owner: u64,
    visit: Visit,
}

fn run(
    mut library: Box<dyn Library>,
    jobs: Receiver<Task>,
    mut out: Slot<Delivery>,
    active: Arc<AtomicU64>,
) {
    let mut session: Option<Session> = None;
    while let Ok(Task(owner, job)) = jobs.recv() {
        if let Job::Enter(ticket) = job {
            session = Some(Session {
                owner,
                visit: Visit::new(ticket),
            });
            continue;
        }
        let Some(room) = session.as_mut().filter(|s| s.owner == owner) else {
            continue;
        };
        // Finish an existing delivery even if its socket has just closed.
        match job {
            Job::Leave => {
                if let Some(old) = session.take() {
                    old.visit.leave(library.as_mut());
                }
                continue;
            }
            Job::Report(moment, position) => {
                if library.report(moment, position).is_err()
                    && matches!(library.identity(), Account::Nobody)
                {
                    out.put(Delivery {
                        owner,
                        access: Access::Off,
                        answer: Answer::Revoked,
                    });
                }
                continue;
            }
            Job::Stopped {
                id,
                position,
                finished,
            } => {
                room.visit.stopped(&id, position, finished);
                continue;
            }
            _ => {}
        }
        if active.load(Ordering::Acquire) != owner {
            continue;
        }
        let answer = match job {
            Job::Inspect { client, name, args } => {
                let result = if room.visit.access() == Access::Off {
                    crate::mcp::error("access_off")
                } else {
                    crate::mcp::inspect::inspect(library.as_mut(), &name, &args)
                };
                Answer::Inspected(client, result)
            }
            Job::Selected { id, medium, row } => {
                room.visit.selected(&id, medium, &row);
                continue;
            }
            Job::Page {
                client,
                clients,
                order,
                watching,
                revision,
            } => {
                room.visit.clients = clients;
                let reply = room.visit.request(library.as_mut(), &order, watching);
                Answer::Page {
                    client,
                    order,
                    reply,
                    offer: room.visit.offer(),
                    revision,
                }
            }
            Job::Open {
                number,
                wish,
                convert,
            } => {
                let feed = if convert {
                    Feed::convert(library.as_mut(), &wish, number)
                } else {
                    Feed::open(library.as_mut(), &wish, number)
                };
                Answer::Loaded(number, Box::new(feed))
            }
            Job::Captions { id, track } => {
                let text = library
                    .subtitles(&id, track)
                    .map(|text| Subtitles::read(&text));
                Answer::Captions(id, track, text)
            }
            Job::Enter(_) | Job::Leave | Job::Report(..) | Job::Stopped { .. } => continue,
        };
        let access = if matches!(library.identity(), Account::SignedIn { .. }) {
            room.visit.access()
        } else {
            Access::Off
        };
        if active.load(Ordering::Acquire) == owner {
            out.put(Delivery {
                owner,
                access,
                answer,
            });
        }
    }
}

pub(super) struct Worker {
    active: Arc<AtomicU64>,
    jobs: SyncSender<Task>,
    output: Mailbox<Delivery>,
}

impl AsFd for Worker {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.output.as_fd()
    }
}

impl Worker {
    pub fn start(library: Box<dyn Library>) -> io::Result<Self> {
        let active = Arc::new(AtomicU64::new(0));
        let current = active.clone();
        let (jobs, queue) = sync_channel(24);
        let (out, output) = mailbox()?;
        std::thread::Builder::new()
            .name("library".into())
            .spawn(move || run(library, queue, out, current))?;
        Ok(Self {
            active,
            jobs,
            output,
        })
    }

    pub fn queue(&self, owner: u64, job: Job) -> io::Result<()> {
        if matches!(job, Job::Enter(_)) {
            self.active.store(owner, Ordering::Release);
        }
        if matches!(job, Job::Leave) {
            self.active.store(0, Ordering::Release);
        }
        self.jobs
            .try_send(Task(owner, job))
            .map_err(|_| io::Error::other("Player library queue unavailable"))
    }

    pub fn take(&mut self) -> Option<Delivery> {
        self.output.take()
    }
}
