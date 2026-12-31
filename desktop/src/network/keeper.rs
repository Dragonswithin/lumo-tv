// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts and ends the relays of the tabs, on one thread of `lumo-desktop` that runs as root.
//! It is the only owner of the permissions (`Consent`) and of every relay's process.
//!
//! `lines` has the rules. This file does what they say: it hears of each change of the network
//! (`around`), asks `lumo-net` whether its rules are in force (`permit`), starts a relay
//! (`process`) with its search for names (`dns`), and ends all of them when the network is
//! another one. While a tab has no relay, whoever calls in it is refused at once, so that a
//! page says that it is offline and does not wait.
//!
//! The first call without permission is the exception. It waits for the person's answer, and
//! after a yes the relay takes it, so the page opens by itself.
//!
//! `permit` can take five seconds. It has a thread of its own for each question, because this
//! one has to hear of a change at any time. Linux ends a relay together with the thread that
//! started it, so this thread lives until the last `Keeper` is dropped.
//!
//! The relays are outside the desktop's freezer group. A paused process can't end, and a
//! change of the network has to end them also while the desktop stands still.
use super::around::{Around, FOLDER, Watch};
use super::lines::Lines;
use super::{Client, Consent, Dialog, Grant, NET_USERS, dns, permit, process};
use lumo_net::netlink::Netlink;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long to wait after the network could not be watched or read.
const AGAIN: Duration = Duration::from_secs(2);
/// How long the first call waits for the person's answer.
const ANSWER: Duration = Duration::from_secs(300);
/// The threads here have little to do.
const STACK: usize = 128 * 1024;

enum Order {
    Open(u64, TcpListener),
    Close(u64),
    Allow(Access, Sender<io::Result<()>>),
    NotNow,
    Stop,
}

/// The way to the thread. An order counts once it has been woken.
struct Post {
    orders: Sender<Order>,
    wake: UnixStream,
    /// The number of the next line.
    next: AtomicU64,
    /// See `Keeper::was_asked`.
    asked: AtomicBool,
}

impl Post {
    fn send(&self, order: Order) -> io::Result<()> {
        self.orders.send(order).map_err(|_| ErrorKind::BrokenPipe)?;
        match (&self.wake).write(&[0]) {
            // It has not looked at the last ones yet.
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
            sent => sent.map(drop),
        }
    }
}

/// What the person allows the tabs of this desktop. Nothing at first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Nothing,
    Internet,
    /// Also the devices at home. The TV itself is never part of it.
    InternetAndHome,
}

pub struct Keeper {
    post: Arc<Post>,
    thread: Option<JoinHandle<()>>,
}

/// Hands the tabs' listeners to the `Keeper`, from any thread.
#[derive(Clone)]
pub struct Opener(Arc<Post>);

/// A tab's wish for a relay. Dropping it ends the relay.
pub struct Line {
    post: Arc<Post>,
    number: u64,
}

impl Keeper {
    /// Nothing is allowed at first. Until `allow` changes that, this only sleeps.
    pub fn start() -> io::Result<Self> {
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        let (orders, received) = mpsc::channel();
        let post = Arc::new(Post {
            orders,
            wake,
            next: AtomicU64::new(1),
            asked: AtomicBool::new(false),
        });
        let service = Service::new(post.clone());
        let thread = thread::Builder::new()
            .name("relays".into())
            .stack_size(STACK)
            .spawn(move || service.run(&received, &woken))?;
        Ok(Self {
            post,
            thread: Some(thread),
        })
    }

    pub fn opener(&self) -> Opener {
        Opener(self.post.clone())
    }

    /// Relays of a permission that is taken away have ended before this returns.
    pub fn allow(&self, access: Access) -> io::Result<()> {
        let (answer, answered) = mpsc::channel();
        self.post.send(Order::Allow(access, answer))?;
        answered.recv().map_err(|_| ErrorKind::BrokenPipe)?
    }

    /// Whether a page has tried to get out since the last call although nothing is allowed.
    /// That is the moment to ask the person. The first page waits for `allow` or `not_now`.
    pub fn was_asked(&self) -> bool {
        self.post.asked.swap(false, Ordering::Relaxed)
    }

    /// The person has answered and allows nothing.
    pub fn not_now(&self) {
        // Without the thread nobody waits.
        let _ = self.post.send(Order::NotNow);
    }
}

impl Opener {
    /// `listener` is on the loopback of the tab's own network.
    pub fn open(&self, listener: TcpListener) -> io::Result<Line> {
        if !listener.local_addr()?.ip().is_loopback() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        listener.set_nonblocking(true)?;
        let line = Line {
            post: self.0.clone(),
            number: self.0.next.fetch_add(1, Ordering::Relaxed),
        };
        self.0.send(Order::Open(line.number, listener))?;
        Ok(line)
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        let _ = self.post.send(Order::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        // Without the thread there is no relay either.
        let _ = self.post.send(Order::Close(self.number));
    }
}

struct Running {
    child: Child,
    signal: UnixStream,
    is_ready: bool,
    grant: Grant,
    /// Ends the search for names of this relay.
    _names: dns::Guard,
}

/// Also after a fault, no relay is left without somebody who waits for its end.
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Tab {
    number: u64,
    listener: TcpListener,
    relay: Option<Running>,
}

struct Question {
    answer: Receiver<io::Result<()>>,
    /// Ends when the answer is there.
    done: UnixStream,
}

struct Service {
    post: Arc<Post>,
    lines: Lines,
    consent: Consent,
    tabs: Vec<Tab>,
    /// Only while somebody could use a relay.
    watch: Option<(Watch, Netlink)>,
    /// None if it could not be read. Then nothing starts.
    around: Option<Around>,
    /// When to try `watch` again after a fault.
    again: Instant,
    question: Option<Question>,
    /// Until then calls without permission wait for the person's answer. None before the first.
    answer_by: Option<Instant>,
    /// The last reason for being offline, so that it is said only once.
    said: String,
}

/// One that `poll` leaves out has the number -1.
fn waits_for(fd: RawFd) -> libc::pollfd {
    libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    }
}

impl Service {
    fn new(post: Arc<Post>) -> Self {
        let now = Instant::now();
        Self {
            post,
            lines: Lines::new(now),
            consent: Consent::default(),
            tabs: Vec::new(),
            watch: None,
            around: None,
            again: now,
            question: None,
            answer_by: None,
            said: String::new(),
        }
    }

    fn run(mut self, orders: &Receiver<Order>, wake: &UnixStream) {
        loop {
            // In this order, a call that has waited for a yes finds its relay on the way.
            self.go_on();
            self.refuse();
            self.wait(wake);
            // The network comes first. Nothing may start with an old picture of it.
            self.look();
            while (&*wake).read(&mut [0; 64]).is_ok_and(|n| n > 0) {}
            loop {
                match orders.try_recv() {
                    Ok(Order::Open(number, listener)) => {
                        self.lines.open(number);
                        self.tabs.push(Tab {
                            number,
                            listener,
                            relay: None,
                        });
                    }
                    Ok(Order::Close(number)) => {
                        self.lines.close(number);
                        self.tabs.retain(|tab| tab.number != number);
                    }
                    Ok(Order::Allow(access, answer)) => {
                        self.no_more_waiting();
                        let _ = answer.send(self.allow(access));
                    }
                    Ok(Order::NotNow) => self.no_more_waiting(),
                    Ok(Order::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                        self.consent.invalidate();
                        self.tabs.clear();
                        return;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            self.ended();
            self.answered();
        }
    }

    fn no_more_waiting(&mut self) {
        self.answer_by = self.answer_by.map(|by| by.min(Instant::now()));
    }

    /// Whether calls wait for the person's answer.
    fn holds(&self, now: Instant) -> bool {
        !self.consent.allows() && self.answer_by.is_some_and(|by| now < by)
    }

    /// Sleep until something happens, or until the rules want to go on.
    fn wait(&self, wake: &UnixStream) {
        let now = Instant::now();
        let watched = self
            .watch
            .as_ref()
            .map_or([-1; 2], |(watch, _)| watch.waits());
        let question = self.question.as_ref().map_or(-1, |q| q.done.as_raw_fd());
        let mut list = vec![wake.as_raw_fd(), watched[0], watched[1], question];
        list.extend(self.tabs.iter().map(|tab| match &tab.relay {
            Some(relay) => relay.signal.as_raw_fd(),
            None if self.lines.refuses(tab.number, now) && !self.holds(now) => {
                tab.listener.as_raw_fd()
            }
            None => -1,
        }));
        let mut list: Vec<_> = list.into_iter().map(waits_for).collect();
        let again = (self.lines.wanted() && self.watch.is_none()).then_some(self.again);
        let answer = self.answer_by.filter(|_| self.holds(now));
        let due = [self.lines.due(), again, answer]
            .into_iter()
            .flatten()
            .min();
        let time = due.map_or(-1, |due| {
            let left = due.saturating_duration_since(now);
            left.as_nanos().div_ceil(1_000_000).min(60_000) as i32
        });
        // SAFETY: every descriptor stays open during the call. After an interruption or a
        // fault the round goes on, and each part looks for itself what there is.
        unsafe { libc::poll(list.as_mut_ptr(), list.len() as _, time) };
    }

    /// Do what needs no event: begin or end the watch, and ask `lumo-net`.
    fn go_on(&mut self) {
        if !self.lines.wanted() {
            if self.watch.take().is_some() {
                self.cut(None);
            }
            return;
        }
        let now = Instant::now();
        if self.watch.is_none() && now >= self.again {
            let watch = Watch::begin(Path::new(FOLDER))
                .and_then(|watch| Ok((watch, Netlink::open(libc::NETLINK_ROUTE)?)));
            match watch {
                Ok(watch) => {
                    self.watch = Some(watch);
                    self.read();
                }
                Err(error) => self.broken(&error),
            }
        }
        if self.lines.ask(Instant::now()) {
            match ask() {
                Ok(question) => self.question = Some(question),
                Err(error) => {
                    self.lines.answered(false, Instant::now());
                    self.say(&error);
                }
            }
        }
    }

    /// End every relay at once if the network is another one than before.
    fn look(&mut self) {
        match self.watch.as_ref().map(|(watch, _)| watch.changed()) {
            Some(Ok(true)) => self.read(),
            Some(Err(error)) => self.broken(&error),
            Some(Ok(false)) | None => {}
        }
    }

    fn read(&mut self) {
        let Some((_, kernel)) = &mut self.watch else {
            return;
        };
        match Around::read(kernel, Path::new(FOLDER), &NET_USERS) {
            Ok(around) if self.around.as_ref() == Some(&around) => {}
            Ok(around) => self.cut(Some(around)),
            Err(error) => self.broken(&error),
        }
    }

    /// Nobody knows any more what the network is like.
    fn broken(&mut self, error: &io::Error) {
        self.watch = None;
        self.again = Instant::now() + AGAIN;
        self.cut(None);
        self.say(error);
    }

    /// The network is this one now. No relay goes on with another one.
    fn cut(&mut self, around: Option<Around>) {
        self.consent.invalidate();
        // First tell all of them to end, and only then wait for each.
        for relay in self.tabs.iter_mut().filter_map(|tab| tab.relay.as_mut()) {
            let _ = relay.child.kill();
        }
        self.tabs.iter_mut().for_each(|tab| tab.relay = None);
        let usable = around.as_ref().map(Around::pinned);
        if let Some(Err(error)) = &usable {
            self.say(error);
        }
        self.lines
            .network(matches!(usable, Some(Ok(_))), Instant::now());
        self.around = around;
    }

    fn allow(&mut self, access: Access) -> io::Result<()> {
        let flags = match access {
            Access::Nothing => 0,
            Access::Internet => 1,
            Access::InternetAndHome => 3,
        };
        self.consent.dialog(Dialog::Settings, &[b'S', flags])?;
        let now = Instant::now();
        self.lines.allow(self.consent.allows(), now);
        for tab in &mut self.tabs {
            if tab.relay.take_if(|relay| !relay.grant.valid()).is_some() {
                self.lines.ended(tab.number, false, now);
            }
        }
        Ok(())
    }

    /// Notice relays that have ended without being told to.
    fn ended(&mut self) {
        for tab in &mut self.tabs {
            let Some(relay) = &mut tab.relay else {
                continue;
            };
            let mut byte = [0];
            match relay.signal.read(&mut byte) {
                Ok(1) if byte == [process::READY] && !relay.is_ready => relay.is_ready = true,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                _ => {
                    tab.relay = None;
                    self.lines.ended(tab.number, true, Instant::now());
                    eprintln!("desktop: a relay has ended by itself");
                }
            }
        }
    }

    fn answered(&mut self) {
        let Some(question) = &self.question else {
            return;
        };
        let answer = match question.answer.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(ErrorKind::BrokenPipe.into()),
        };
        self.question = None;
        // The network can have changed while `lumo-net` was working. Then this makes the
        // answer worthless.
        self.look();
        let now = Instant::now();
        let starts = self.lines.answered(answer.is_ok(), now);
        match answer {
            Ok(()) if !starts.is_empty() => self.said.clear(),
            Ok(()) => {}
            Err(error) => self.say(&error),
        }
        for number in starts {
            if let Err(error) = self.start(number) {
                self.lines.ended(number, true, now);
                self.say(&error);
            }
        }
    }

    fn start(&mut self, number: u64) -> io::Result<()> {
        let around = self.around.as_ref().ok_or(ErrorKind::NetworkUnreachable)?;
        let tab = self.tabs.iter_mut().find(|tab| tab.number == number);
        let tab = tab.ok_or(ErrorKind::NotFound)?;
        let grant = self.consent.grant(Client::Browser)?;
        let control = self.consent.channel(Client::Browser)?;
        let (names, channels) = dns::Guard::start(around.pinned()?, &grant)?;
        let user = grant.uid();
        let (child, signal) = process::spawn(user, control, &tab.listener, channels, around)?;
        let relay = Running {
            child,
            signal,
            is_ready: false,
            grant,
            _names: names,
        };
        relay.signal.set_nonblocking(true)?;
        tab.relay = Some(relay);
        Ok(())
    }

    /// Whoever calls in a tab without a relay hears at once that there is none, except while
    /// the person is asked.
    fn refuse(&mut self) {
        let now = Instant::now();
        if self.answer_by.is_none() && !self.consent.allows() {
            if !self.tabs.iter().any(|tab| is_called(&tab.listener)) {
                // Whoever calls from now on is the first, so nobody may be turned away here.
                return;
            }
            self.answer_by = Some(now + ANSWER);
            self.post.asked.store(true, Ordering::Relaxed);
        }
        if self.holds(now) {
            return;
        }
        for tab in &self.tabs {
            if tab.relay.is_none() && self.lines.refuses(tab.number, now) {
                // At most as many as the kernel lets wait.
                for _ in 0..128 {
                    let Ok(caller) = tab.listener.accept() else {
                        break;
                    };
                    // Before the caller hears its no.
                    if !self.consent.allows() {
                        self.post.asked.store(true, Ordering::Relaxed);
                    }
                    drop(caller);
                }
            }
        }
    }

    fn say(&mut self, error: &io::Error) {
        let text = error.to_string();
        if self.said != text {
            eprintln!("desktop: no way to the Internet: {text}");
            self.said = text;
        }
    }
}

/// Leaves the caller where it is, for the relay.
fn is_called(listener: &TcpListener) -> bool {
    let mut list = [waits_for(listener.as_raw_fd())];
    // SAFETY: the listener stays open during the call, which doesn't wait.
    unsafe { libc::poll(list.as_mut_ptr(), 1, 0) > 0 }
}

fn ask() -> io::Result<Question> {
    let (tell, answer) = mpsc::channel();
    let (done, open) = UnixStream::pair()?;
    thread::Builder::new()
        .name("permit".into())
        .stack_size(STACK)
        .spawn(move || {
            let _ = tell.send(permit::in_force());
            drop(open);
        })?;
    Ok(Question { answer, done })
}
