// SPDX-License-Identifier: GPL-2.0-or-later
//! One owner for the TV's library operations. A missing server may delay
//! a page or report, but never the screen loop or a Stop.
use super::browse::Accounts;
use super::easel::Source;
use crate::feed::{Feed, song::Song};
use crate::library::{Account, Library, Moment, Result, Wish};
use crate::logins::AssistantFile;
use crate::pages::{Access, Reply, Visit};
use crate::playback::Program;
use crate::subtitles::Subtitles;
use crate::work;
use lumo_line::{
    mailbox::{Mailbox, Slot, mailbox},
    page::Order,
    player::day::Day,
};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

pub(super) enum Job {
    /// The number of the visit, and the day at the place of the TV.
    Enter(u64, Option<Day>, bool),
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
        selection: Option<Box<crate::pages::PhoneSelection>>,
        watching: bool,
        /// Which song of the music plays.
        song: Option<usize>,
        /// Where the film is that plays.
        position: Option<Duration>,
        clients: usize,
        revision: u64,
    },
    Open {
        number: u32,
        wish: Wish,
        convert: bool,
    },
    Song {
        number: u32,
        id: String,
        from: Duration,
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
    Sources {
        local: bool,
        changed: bool,
        reader: Option<Box<dyn Library>>,
    },
    Page {
        client: u64,
        order: Order,
        reply: Result<Reply>,
        offer: Option<Program>,
        revision: u64,
    },
    Inspected(u64, serde_json::Value),
    Loaded(u32, Box<Result<Feed>>),
    Song(u32, Box<Result<Song>>),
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
    local: bool,
    accounts: Accounts,
}

impl Session {
    fn sources(&mut self, library: &dyn Library, access: Access, out: &mut Slot<Delivery>) {
        let accounts = Accounts::read(library);
        if self.accounts != accounts {
            self.visit.cancel_phone();
            self.accounts = accounts;
            out.put(Delivery {
                owner: self.owner,
                access,
                answer: Answer::Sources {
                    local: self.local,
                    changed: true,
                    reader: library.phone_reader(),
                },
            });
        }
    }
}

fn run(
    mut library: Box<dyn Library>,
    jobs: work::Receiver<Task>,
    mut out: Slot<Delivery>,
    active: Arc<AtomicU64>,
    pictures: Source,
    access: AssistantFile,
) {
    let mut session: Option<Session> = None;
    while let Some(Task(owner, job)) = jobs.recv() {
        if let Job::Enter(ticket, today, local) = job {
            // The previous selection cannot survive a new visit.
            library.release_usb();
            library.leave_browse();
            library.set_day(today);
            session = Some(Session {
                owner,
                local,
                accounts: Accounts::read(library.as_ref()),
                visit: Visit::new(ticket)
                    .local_only(local)
                    .with_access(access.clone()),
            });
            out.put(Delivery {
                owner,
                access: Access::Off,
                answer: Answer::Sources {
                    local,
                    changed: false,
                    reader: library.phone_reader(),
                },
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
                    pictures.set(None);
                }
                continue;
            }
            Job::Report(moment, position) => {
                let failed = library.report(moment, position).is_err();
                room.sources(library.as_ref(), room.visit.access(), &mut out);
                if failed && matches!(library.identity(), Account::Nobody) {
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
                selection,
                watching,
                song,
                position,
                revision,
            } => {
                room.visit.clients = clients;
                room.visit.song = song;
                room.visit.position = position;
                room.visit.pending_phone = selection;
                let reply = room.visit.request(library.as_mut(), &order, watching);
                room.visit.pending_phone = None;
                // Before the base can ask for one of this page.
                pictures.set(library.pictures());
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
            Job::Song { number, id, from } => {
                let song = Song::open(library.as_mut(), &id, from, number);
                Answer::Song(number, Box::new(song))
            }
            Job::Captions { id, track } => {
                let text = library
                    .subtitles(&id, track)
                    .map(|text| Subtitles::read(&text));
                Answer::Captions(id, track, text)
            }
            Job::Enter(..) | Job::Leave | Job::Report(..) | Job::Stopped { .. } => continue,
        };
        let access = if matches!(library.identity(), Account::SignedIn { .. }) {
            room.visit.access()
        } else {
            Access::Off
        };
        if active.load(Ordering::Acquire) == owner {
            room.sources(library.as_ref(), access, &mut out);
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
    jobs: work::Sender<Task>,
    output: Mailbox<Delivery>,
}

impl AsFd for Worker {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.output.as_fd()
    }
}

impl Worker {
    pub fn start(
        library: Box<dyn Library>,
        pictures: Source,
        access: AssistantFile,
    ) -> io::Result<Self> {
        let active = Arc::new(AtomicU64::new(0));
        let current = active.clone();
        let (jobs, queue) = work::channel();
        let (out, output) = mailbox()?;
        std::thread::Builder::new()
            .name("library".into())
            .spawn(move || run(library, queue, out, current, pictures, access))?;
        Ok(Self {
            active,
            jobs,
            output,
        })
    }

    // Only one title and one server delivery can be active. Reserve
    // space after an Open for Begins, Ends, Stopped and Leave even if
    // the server blocks. A song that follows another one adds another
    // Begins and Ends. The one after that needs the server first.
    // A page and an inspection each need a reply.
    pub fn queue(&self, owner: u64, job: Job) -> io::Result<bool> {
        self.jobs.change(|jobs| {
            let mut reserve = 6;
            match &job {
                Job::Open { .. } | Job::Song { .. } => jobs.retain(|Task(who, old)| {
                    *who != owner || !matches!(old, Job::Open { .. } | Job::Song { .. })
                }),
                Job::Captions { .. } => jobs
                    .retain(|Task(who, old)| *who != owner || !matches!(old, Job::Captions { .. })),
                Job::Report(moment, _) => {
                    if *moment == Moment::Begins {
                        reserve = 2;
                    } else {
                        // Progress is superseded by the latest position.
                        // Never replace the start or end of a delivery.
                        jobs.retain(|Task(who, old)| {
                            *who != owner
                                || !matches!(old, Job::Report(Moment::Plays | Moment::Paused, _))
                        });
                        if *moment == Moment::Ends {
                            reserve = 2;
                        }
                    }
                }
                Job::Selected { id, medium, .. } => {
                    // A waiting page can depend on the earlier selection.
                    if let Some(index) = jobs.iter().rposition(|Task(who, old)| {
                        *who == owner
                            && match old {
                                Job::Selected {
                                    id: item,
                                    medium: kind,
                                    ..
                                } => item == id && kind == medium,
                                Job::Page { .. } | Job::Stopped { .. } => true,
                                _ => false,
                            }
                    }) && matches!(jobs[index].1, Job::Selected { .. })
                    {
                        jobs.remove(index);
                    }
                }
                Job::Stopped { .. } => {
                    jobs.retain(|Task(who, old)| {
                        *who != owner
                            || !matches!(
                                old,
                                Job::Open { .. } | Job::Song { .. } | Job::Captions { .. }
                            )
                    });
                    reserve = 1;
                }
                Job::Leave => {
                    // A visit that never reached the worker needs no
                    // cleanup. Preserve final reports for one that did.
                    self.active.store(0, Ordering::Release);
                    let waiting = jobs
                        .iter()
                        .any(|Task(who, old)| *who == owner && matches!(old, Job::Enter(..)));
                    jobs.retain(|Task(who, old)| {
                        *who != owner || (!waiting && matches!(old, Job::Report(..)))
                    });
                    if waiting {
                        return Ok(true);
                    }
                    reserve = 0;
                }
                Job::Enter(..) | Job::Page { .. } | Job::Inspect { .. } => {}
            }
            if jobs.len() >= 26 - reserve {
                return Ok(false);
            }
            if matches!(job, Job::Enter(..)) {
                self.active.store(owner, Ordering::Release);
            }
            jobs.push_back(Task(owner, job));
            Ok(true)
        })
    }

    pub fn take(&mut self) -> Option<Delivery> {
        self.output.take()
    }
}

#[cfg(test)]
mod tests {
    mod phone;
    use super::*;
    use crate::{
        pages::{Selection, Start},
        sample::Sample,
        service::Service,
        transport::Transport,
    };
    use lumo_line::{
        player::Order as Remote,
        server::{self, Server},
    };
    use std::{
        fs,
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
        time::Instant,
    };

    // Leave the next request unconsumed, as when the preceding open
    // has reached the server but has not returned.
    fn blocked() -> (Worker, work::Receiver<Task>) {
        let (jobs, queue) = work::channel();
        let (_, output) = mailbox().unwrap();
        (
            Worker {
                active: Arc::default(),
                jobs,
                output,
            },
            queue,
        )
    }

    fn title() -> Start {
        let mut s = Sample::default();
        let id = s.search("First Light").unwrap().remove(0).id;
        Start {
            video_only: false,
            title: s.title(&id).unwrap(),
            selected: Selection::default(),
            from: Duration::ZERO,
        }
    }

    type Client = BufReader<UnixStream>;
    fn visit(name: &str) -> (Service, Server, work::Receiver<Task>, Client, Client) {
        let root = std::env::temp_dir().join(format!("player-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut server = Server::private(&root).unwrap();
        let mut remote = BufReader::new(UnixStream::connect(server::socket(&root)).unwrap());
        let client = BufReader::new(UnixStream::connect(server::socket(&root)).unwrap());
        client
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        fs::remove_file(server::socket(&root)).unwrap();
        fs::remove_dir(&root).unwrap();
        remote
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let (worker, queue) = blocked();
        let mut service = Service {
            tv_user: server::user_of(remote.get_ref()).unwrap(),
            worker,
            browsers: super::super::browse::Lane::start().unwrap(),
            easel: super::super::easel::Easel::start(Source::default(), root.join("posters"))
                .unwrap(),
            door: root,
            transport: Transport::new().unwrap(),
            room: None,
        };
        writeln!(
            remote.get_mut(),
            "{}",
            Remote::Visit(42, Day::new(2026, 12, 29)).line()
        )
        .unwrap();
        service.run(&mut server).unwrap();
        assert!(matches!(
            queue.recv().unwrap().1,
            Job::Enter(42, Some(_), false)
        ));
        (service, server, queue, remote, client)
    }

    #[test]
    fn only_the_visit_can_ask_for_a_picture() {
        let (mut service, mut server, _queue, mut remote, mut client) = visit("look");
        let line = lumo_line::player::art::look("0a1b");
        writeln!(remote.get_mut(), "{line}").unwrap();
        service.run(&mut server).unwrap();
        let room = service.room.as_ref().unwrap();
        assert!(server.has(room.owner) && room.revision == 0);
        writeln!(client.get_mut(), "{line}").unwrap();
        service.run(&mut server).unwrap();
        let mut answer = String::new();
        assert_eq!(client.read_line(&mut answer).unwrap(), 0, "{answer}");
        assert!(service.room.is_some());
    }

    #[test]
    fn held_skips_keep_the_last_stream_and_the_visit_alive() {
        let (mut service, mut server, queue, mut remote, _client) = visit("skips");
        let owner = service.room.as_ref().unwrap().owner;
        let (movie, _peer) = UnixStream::pair().unwrap();
        service
            .transport
            .start(movie, title(), Instant::now())
            .unwrap();
        service.run(&mut server).unwrap();
        let Job::Open { number: first, .. } = queue.recv().unwrap().1 else {
            panic!()
        };
        for i in 1..=200 {
            let to = Duration::from_millis(100 * i);
            writeln!(remote.get_mut(), "{}", Remote::Seek(to).line()).unwrap();
            service
                .run(&mut server)
                .unwrap_or_else(|e| panic!("jump {i} ended Player: {e}"));
            assert!(server.has(owner));
            // Drain all status already sent, as Base would.
            loop {
                let mut line = String::new();
                assert_ne!(remote.read_line(&mut line).unwrap(), 0);
                if let Some(lumo_line::player::News::Film(film)) =
                    lumo_line::player::News::read(line.trim_end())
                    && film.position == to
                {
                    break;
                }
            }
        }
        let Job::Open { number, wish, .. } = queue.recv().unwrap().1 else {
            panic!()
        };
        assert_eq!(number, first + 200);
        assert_eq!(wish.from, Duration::from_secs(20));
        assert_eq!(service.transport.playing().unwrap().number(), number);
        service.transport.loaded(first, Err("too late"));
        writeln!(remote.get_mut(), "{}", Remote::Stop.line()).unwrap();
        service.run(&mut server).unwrap();
        assert!(service.transport.playing().is_none());
        assert!(server.has(owner));
        assert!(matches!(queue.recv().unwrap().1, Job::Stopped { .. }));
    }

    #[test]
    fn a_full_queue_answers_clients_and_keeps_the_visit_usable() {
        let (mut service, mut server, queue, mut remote, mut client) = visit("pressure");
        let room = service.room.as_mut().unwrap();
        room.access = Access::Read;
        let owner = room.owner;
        for i in 1..=20 {
            assert!(service.worker.queue(owner, inspect(i)).unwrap());
        }
        let page = Order::Page(lumo_line::player::address(42, "home"));
        writeln!(client.get_mut(), "{}", page.line()).unwrap();
        service.run(&mut server).unwrap();
        let read = |client: &mut Client| {
            let mut line = String::new();
            client.read_line(&mut line).unwrap();
            serde_json::from_str::<serde_json::Value>(&line).unwrap()
        };
        assert_eq!(read(&mut client)["why"], crate::service::FULL);
        assert!(service.room.as_ref().unwrap().pending.is_none());
        let mut ask = |operation| {
            let req = serde_json::json!({"order":"assistant","operation":operation,"args":{}});
            writeln!(client.get_mut(), "{req}").unwrap();
            service.run(&mut server).unwrap();
            let reply = read(&mut client);
            assert_eq!(read(&mut client)["done"], "assistant");
            reply
        };
        assert_eq!(ask("attach")["result"]["can_read"], true);
        assert_eq!(ask("player_home")["result"]["error"], "busy");
        assert_eq!(ask("player_status")["result"]["visit"], 42);
        let (movie, _peer) = UnixStream::pair().unwrap();
        service
            .transport
            .start(movie, title(), Instant::now())
            .unwrap();
        service.run(&mut server).unwrap();
        assert!(service.transport.playing().is_none());
        assert_eq!(read(&mut remote)["film"], "none");
        assert_eq!(read(&mut remote)["film"], "opening");
        assert_eq!(read(&mut remote)["why"], crate::service::FULL);
        assert!(server.has(owner));
        // The next request can succeed as soon as the server catches up.
        for _ in 0..20 {
            assert!(matches!(queue.recv(), Some(Task(_, Job::Inspect { .. }))));
        }
        assert!(matches!(queue.recv(), Some(Task(_, Job::Stopped { .. }))));
        assert!(service.worker.queue(owner, inspect(22)).unwrap());
        service.leave(&mut server).unwrap();
        drop(service);
        assert!(matches!(queue.recv(), Some(Task(_, Job::Leave))));
        assert!(queue.recv().is_none());
    }

    fn inspect(client: u64) -> Job {
        Job::Inspect {
            client,
            name: "player_home".into(),
            args: serde_json::Value::Null,
        }
    }

    fn stopped() -> Job {
        Job::Stopped {
            id: "film".into(),
            position: Duration::from_secs(40),
            finished: false,
        }
    }

    #[test]
    fn a_full_queue_protects_the_last_report_and_visit_cleanup() {
        let (worker, queue) = blocked();
        assert!(worker.queue(1, Job::Enter(4, None, false)).unwrap());
        assert!(matches!(
            queue.recv(),
            Some(Task(1, Job::Enter(4, None, false)))
        ));
        for i in 1..=20 {
            assert!(worker.queue(1, inspect(i)).unwrap());
        }
        assert!(!worker.queue(1, inspect(21)).unwrap());
        let at = Duration::from_secs(40);
        assert!(
            worker
                .queue(1, Job::Report(Moment::Begins, Duration::ZERO))
                .unwrap()
        );
        assert!(worker.queue(1, Job::Report(Moment::Ends, at)).unwrap());
        assert!(worker.queue(1, stopped()).unwrap());
        assert!(worker.queue(1, Job::Leave).unwrap());
        assert_eq!(worker.active.load(Ordering::Acquire), 0);
        // Repeated visits that cannot reach the blocked worker should
        // neither lose the preceding cleanup nor accumulate.
        for next in 2..=80 {
            assert!(worker.queue(next, Job::Enter(next, None, false)).unwrap());
            assert!(worker.queue(next, inspect(2)).unwrap());
            assert!(worker.queue(next, Job::Leave).unwrap());
        }
        assert!(worker.queue(81, Job::Enter(99, None, false)).unwrap());
        drop(worker);
        assert!(matches!(
            queue.recv(),
            Some(Task(1, Job::Report(Moment::Begins, _)))
        ));
        assert!(matches!(queue.recv(),Some(Task(1,Job::Report(Moment::Ends,p))) if p==at));
        assert!(matches!(queue.recv(), Some(Task(1, Job::Leave))));
        assert!(matches!(
            queue.recv(),
            Some(Task(81, Job::Enter(99, None, false)))
        ));
        assert!(queue.recv().is_none());
    }

    #[test]
    fn stop_cancels_a_waiting_conversion_and_preserves_independent_work() {
        use crate::library::Medium;
        let (worker, queue) = blocked();
        let start = title();
        let id = start.title.item.id.clone();
        let push = |job| assert!(worker.queue(2, job).unwrap());
        push(Job::Report(Moment::Begins, Duration::ZERO));
        for i in 1..=80 {
            let moment = if i % 2 == 0 {
                Moment::Paused
            } else {
                Moment::Plays
            };
            push(Job::Report(moment, Duration::from_secs(i)));
        }
        push(Job::Report(Moment::Ends, Duration::from_secs(80)));
        push(inspect(8));
        for i in 1..=100 {
            push(Job::Open {
                number: i,
                wish: start.wish(),
                convert: true,
            });
            push(Job::Captions {
                id: id.clone(),
                track: i,
            });
            push(Job::Selected {
                id: id.clone(),
                medium: Medium::Subtitles,
                row: format!("pick.{i}"),
            });
        }
        push(stopped());
        drop(worker);
        assert!(matches!(
            queue.recv(),
            Some(Task(2, Job::Report(Moment::Begins, _)))
        ));
        assert!(
            matches!(queue.recv(),Some(Task(2,Job::Report(Moment::Ends,p))) if p.as_secs()==80)
        );
        assert!(matches!(
            queue.recv(),
            Some(Task(2, Job::Inspect { client: 8, .. }))
        ));
        assert!(matches!(queue.recv(),Some(Task(2,Job::Selected{row,..})) if row=="pick.100"));
        assert!(matches!(queue.recv(), Some(Task(2, Job::Stopped { .. }))));
        assert!(queue.recv().is_none());
    }
}
