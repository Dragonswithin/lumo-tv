// SPDX-License-Identifier: GPL-2.0-or-later
//! One local Bluetooth LE host. Only Base has the other end of the
//! inherited socket. No external listener, network stack or diagnostic log.
mod attempt;
mod bonds;
mod clean;
mod descriptor;
mod device;
pub mod diagnostics;
mod parameters;
mod passive;
mod remote;
mod survey;
pub use lumo_line::transport;
pub mod wire;

use attempt::Trial;
use bonds::Saved;
use device::{End, Mail, Update};
use embassy_time::{Duration, Instant, Timer};
use lumo_line::{
    hid::Input,
    radio::end::Reason,
    radio::{Command, Device, Issue, Link, MAX_LINE, News, SAVED, State},
};
use std::cell::Cell;
use std::future::poll_fn;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::pin::{Pin, pin};
use std::sync::mpsc;
use std::task::{Context, Poll};
use std::thread;
use survey::{Peer, Reconnect, Survey};
use trouble_host::prelude::*;

type Controller = ExternalController<wire::Wire, 1>;
type Host<'a> = Stack<'a, Controller, DefaultPacketPool>;
type Task<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

fn commands(socket: UnixStream) -> io::Result<mpsc::Receiver<Command>> {
    let (tx, rx) = mpsc::sync_channel(16);
    let owner = thread::current();
    thread::Builder::new()
        .stack_size(96 * 1024)
        .spawn(move || {
            let mut input = BufReader::new(socket);
            loop {
                let mut line = String::new();
                if (&mut input)
                    .take(MAX_LINE as u64 + 1)
                    .read_line(&mut line)
                    .is_err()
                    || !line.ends_with('\n')
                {
                    break;
                }
                let Some(cmd) = Command::read(line.trim_end()) else {
                    break;
                };
                if tx.send(cmd).is_err() {
                    break;
                }
                owner.unpark();
            }
            drop(tx);
            owner.unpark();
        })?;
    Ok(rx)
}

fn tell(mut socket: &UnixStream, news: News) -> io::Result<()> {
    let mut line = news.line();
    line.push('\n');
    socket
        .write_all(line.as_bytes())
        .inspect_err(|_| diagnostics::failed(Reason::BaseSocket))
}

struct Target {
    /// The one further try of a new pairing.
    retried: bool,
    slot: usize,
    peer: Peer,
    fresh: bool,
    legacy: bool,
}

struct Service<'a, 's> {
    stack: &'a Host<'s>,
    links: &'a clean::Shared,
    saved: [Option<Saved>; SAVED],
    socket: &'a UnixStream,
    mail: &'a Mail,
    search: Option<Instant>,
    reconnect: Reconnect,
    nearby: Vec<Peer>,
    issue: Option<Issue>,
    opening: Option<Target>,
    trial: Trial,
    /// A new pairing whose device is looked for once more, and until when.
    again: Option<(Target, Instant)>,
    warning: Option<Target>,
    tasks: [Option<Task<'a, Result<(), End>>>; SAVED],
    batteries: [Option<u8>; SAVED],
    stop: Option<Instant>,
    mouse_reports: u32,
    last_mouse: Option<Instant>,
    longest_gap: u32,
    inputs: bool,
}

impl Service<'_, '_> {
    fn state(&self) -> State {
        let mut state = State {
            searching: self.search.is_some(),
            issue: self.issue,
            ..State::default()
        };
        for (i, bond) in self.saved.iter().enumerate() {
            if let Some(saved) = bond {
                let link = if saved.rejected() {
                    Link::Rejected
                } else if self.opening.as_ref().is_some_and(|c| c.slot == i) {
                    Link::Connecting
                } else if self.tasks[i].is_some() {
                    Link::Connected
                } else {
                    Link::Asleep
                };
                state.devices.push(Device {
                    slot: i as u8,
                    kind: saved.kind,
                    name: saved.label().to_owned(),
                    link,
                    battery: self.batteries[i],
                });
            }
        }
        for peer in &self.nearby {
            let mut display = peer.device.clone();
            if self
                .opening
                .as_ref()
                .or(self.again.as_ref().map(|a| &a.0))
                .is_some_and(|t| t.fresh && t.peer.address == peer.address)
            {
                display.link = Link::Connecting;
            }
            state.devices.push(display);
        }
        state
    }

    fn discard_temporary(&self) {
        // A fresh pairing can fail during service discovery. It must not
        // leave an unexpected temporary entry in the host's live list.
        let pending = self.stack.with_bond_information(|list| {
            list.iter()
                .filter(|item| {
                    !self
                        .saved
                        .iter()
                        .flatten()
                        .any(|s| s.info.identity.match_identity(&item.identity))
                })
                .map(|item| item.identity)
                .collect::<Vec<_>>()
        });
        for identity in pending {
            let _ = self.stack.remove_bond_information(identity);
        }
    }

    fn abort(&mut self, i: usize) -> io::Result<()> {
        let fresh = self
            .opening
            .as_ref()
            .is_some_and(|t| t.slot == i && t.fresh);
        if self.opening.as_ref().is_some_and(|t| t.slot == i) {
            self.opening = None;
            self.stack.set_secure_connections_only(true);
            if self.stop.is_none() {
                tell(self.socket, News::ClearPasskey)?;
            }
        }
        self.batteries[i] = None;
        if self.tasks[i].take().is_some() && self.stop.is_none() {
            tell(self.socket, News::Input(i as u8, Input::Cancel))?;
        }
        if fresh {
            self.discard_temporary();
        }
        Ok(())
    }

    fn allow_inputs(&mut self, enabled: bool) -> io::Result<()> {
        if self.inputs && !enabled {
            self.search = None;
            self.warning = None;
            self.again = None;
            self.nearby.clear();
            self.issue = None;
            for slot in 0..SAVED {
                self.abort(slot)?;
            }
        }
        if enabled && !self.inputs {
            self.reconnect = Reconnect::recent();
        }
        self.inputs = enabled;
        Ok(())
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        self.issue = None;
        match command {
            Command::Stop => {
                self.stop = Some(Instant::now());
                for i in 0..SAVED {
                    self.abort(i)?;
                }
                self.search = None;
                self.again = None;
            }
            _ if !self.inputs => {}
            Command::Cancel => {
                self.warning = None;
                self.again = None;
                if let Some(t) = &self.opening
                    && t.fresh
                {
                    self.abort(t.slot)?;
                }
                self.search = None;
                self.nearby.clear();
            }
            Command::Confirm(answer) => {
                if let Some(mut t) = self.warning.take()
                    && answer
                {
                    t.legacy = true;
                    self.opening = Some(t);
                }
            }
            _ if self.warning.is_some()
                || self.again.is_some()
                || self.opening.as_ref().is_some_and(|t| t.fresh) =>
            {
                self.issue = Some(Issue::Busy)
            }
            Command::Rename { slot, name } => {
                if let Some(saved) = self.saved[slot as usize].as_mut() {
                    if saved.alias != name {
                        saved.alias = name;
                        bonds::save(slot as usize, Some(saved))?;
                    }
                } else {
                    self.issue = Some(Issue::Failed);
                }
            }
            Command::Remove(i) => {
                let slot = i as usize;
                if let Some(bond) = self.saved[slot].as_ref() {
                    let identity = bond.info.identity;
                    self.abort(slot)?;
                    bonds::save(slot, None)?;
                    self.stack
                        .remove_bond_information(identity)
                        .map_err(|_| io::ErrorKind::InvalidData)?;
                    self.saved[slot] = None;
                }
            }
            Command::Search => {
                self.nearby.clear();
                self.search = Some(Instant::now() + Duration::from_secs(30));
            }
            Command::Pair(id) => {
                let Some(slot) = self.saved.iter().position(Option::is_none) else {
                    self.issue = Some(Issue::Full);
                    return Ok(());
                };
                let Some(peer) = self
                    .nearby
                    .iter()
                    .find(|peer| peer.device.slot == id)
                    .cloned()
                else {
                    self.issue = Some(Issue::Failed);
                    return Ok(());
                };
                if let Some(busy) = &self.opening {
                    self.abort(busy.slot)?;
                }
                self.nearby.retain(|p| p.device.slot == id);
                self.search = None;
                self.opening = Some(Target {
                    slot,
                    peer,
                    fresh: true,
                    legacy: false,
                    retried: false,
                });
            }
            Command::Reconnect(i) => {
                // A sleeping device may have changed its address. Scan for
                // that identity, never retry a stale address or rejected bond.
                let slot = i as usize;
                if self.saved[slot].as_ref().is_none_or(|b| b.rejected())
                    || self.tasks[slot].is_some()
                {
                    self.issue = Some(Issue::Busy);
                } else {
                    self.reconnect = Reconnect::recent();
                }
            }
        }
        Ok(())
    }

    fn scan_needed(&self) -> bool {
        self.inputs
            && self.stop.is_none()
            && self.opening.is_none()
            && self.warning.is_none()
            && (self.looking().is_some()
                || self.saved.iter().enumerate().any(|(i, b)| {
                    self.tasks[i].is_none() && b.as_ref().is_some_and(|b| !b.rejected())
                }))
    }

    /// Until when somebody waits for a device that is not yet chosen or found.
    fn looking(&self) -> Option<Instant> {
        self.search.or(self.again.as_ref().map(|a| a.1))
    }

    /// The further try ends here if its device stayed quiet.
    fn expire(&mut self) {
        if self.again.as_ref().is_some_and(|a| a.1 <= Instant::now()) {
            self.again = None;
            self.issue = Some(Issue::Failed);
        }
    }

    fn heard(&mut self, peer: Peer) -> io::Result<()> {
        if !self.scan_needed() {
            return Ok(());
        }
        if let Some((target, _)) = &self.again {
            if target.peer.address == peer.address {
                self.opening = self.again.take().map(|a| a.0);
            }
            return Ok(());
        }
        if let Some(slot) = self.saved.iter().position(|b| {
            b.as_ref()
                .is_some_and(|b| b.info.identity.match_address(&peer.address))
        }) {
            let now = bonds::uptime()?;
            if self.tasks[slot].is_none()
                && let Some(saved) = self.saved[slot].as_mut()
                && saved.available(now)
            {
                saved.attempted(now);
                bonds::save(slot, Some(saved))?;
                self.opening = Some(Target {
                    slot,
                    peer,
                    fresh: false,
                    legacy: false,
                    retried: false,
                });
            }
        } else if self.search.is_some() && peer.offered {
            survey::add(&mut self.nearby, peer);
        }
        Ok(())
    }

    fn update(&mut self, slot: usize, update: Update) -> io::Result<()> {
        if self.opening.as_ref().is_some_and(|t| t.slot == slot) {
            self.trial.hear(&update);
        }
        match update {
            Update::Step(_) | Update::Hci(_) | Update::Refused(_) | Update::Why(_) => {}
            Update::Display(n) => tell(self.socket, News::Passkey(n))?,
            Update::Ready(bond, kind, battery) => {
                let Some(start) = self.opening.take().filter(|s| s.slot == slot) else {
                    return Err(io::ErrorKind::InvalidData.into());
                };
                tell(self.socket, News::ClearPasskey)?;
                if let Some(info) = bond {
                    let saved = Saved::new(info, kind, start.peer.device.name);
                    bonds::save(slot, Some(&saved))?;
                    self.saved[slot] = Some(saved);
                    self.nearby.retain(|p| p.address != start.peer.address);
                } else if let Some(saved) = &mut self.saved[slot]
                    && saved.lost_key(false)
                {
                    bonds::save(slot, Some(saved))?;
                }
                self.issue = None;
                self.batteries[slot] = battery;
            }
            Update::Battery(value) => self.batteries[slot] = Some(value),
            Update::MouseReport(now) => {
                if let Some(before) = self.last_mouse.replace(now) {
                    let us = now.saturating_duration_since(before).as_micros();
                    self.longest_gap = self.longest_gap.max(us.min(u32::MAX as u64) as u32);
                }
                self.mouse_reports = self.mouse_reports.saturating_add(1);
            }
            Update::Event(event) => tell(self.socket, News::Input(slot as u8, event))?,
        }
        Ok(())
    }

    fn ended(&mut self, slot: usize, reason: End) -> io::Result<()> {
        self.last_mouse = None;
        if self.opening.as_ref().is_none_or(|t| t.slot != slot) {
            self.reconnect = Reconnect::recent();
        }
        // An old pairing method is first a question to the person, not a failure.
        let warns = reason == End::Legacy;
        if let Some(t) = &self.opening
            && t.slot == slot
            && t.fresh
            && !(warns && !t.legacy)
        {
            let why = self.trial.failed(reason, t.retried);
            let again = why.again;
            tell(self.socket, News::Unpaired(why))?;
            if again {
                let target = Target {
                    slot,
                    peer: t.peer.clone(),
                    fresh: true,
                    legacy: t.legacy,
                    retried: true,
                };
                // Drops the temporary bond and the digits, as after any failure.
                self.abort(slot)?;
                self.again = Some((target, Instant::now() + Duration::from_secs(10)));
                return Ok(());
            }
        }
        if self
            .opening
            .as_ref()
            .is_some_and(|t| t.slot == slot && t.fresh)
            && reason == End::Legacy
            && self.opening.as_ref().is_some_and(|t| !t.legacy)
        {
            self.warning = self.opening.take();
            tell(self.socket, News::ClearPasskey)?;
            if let Some(warning) = &self.warning {
                tell(self.socket, News::Legacy(warning.peer.device.slot))?;
            }
        } else if let Some(saved) = &mut self.saved[slot] {
            if saved.lost_key(reason == End::LostKey) {
                bonds::save(slot, Some(saved))?;
            }
            if reason == End::Unsupported {
                self.issue = Some(Issue::Unsupported);
            }
        } else {
            self.issue = Some(if reason == End::Unsupported {
                Issue::Unsupported
            } else {
                Issue::Failed
            });
        }
        self.abort(slot)?;
        Ok(())
    }

    fn advance(&mut self, cx: &mut Context<'_>, scanning: bool) -> io::Result<()> {
        if !scanning
            && let Some(t) = &self.opening
            && self.tasks[t.slot].is_none()
        {
            self.trial = Trial::default();
            self.tasks[t.slot] = Some(Box::pin(device::visit(
                self.stack,
                self.links,
                t.slot,
                t.peer.address,
                t.fresh,
                t.legacy,
                self.mail,
            )));
        }
        for slot in 0..SAVED {
            let Some(task) = &mut self.tasks[slot] else {
                continue;
            };
            let done = task.as_mut().poll(cx);
            for (slot, update) in self.mail.take() {
                self.update(slot, update)?;
            }
            if let Poll::Ready(result) = done {
                self.ended(slot, result.err().unwrap_or(End::Gone))?;
                cx.waker().wake_by_ref();
            }
        }
        Ok(())
    }
}

async fn work(
    stack: &Host<'_>,
    socket: &UnixStream,
    commands: mpsc::Receiver<Command>,
    saved: [Option<Saved>; SAVED],
    links: &clean::Shared,
    remote: Option<remote::Pipe>,
    address: Address,
) -> io::Result<()> {
    let mail = Mail::default();
    let survey = Survey::default();
    let scanning = Cell::new(None);
    let mut scan = None::<Task<'_, bool>>;

    for bond in saved.iter().flatten() {
        stack
            .add_bond_information(bond.info.clone())
            .map_err(|_| io::ErrorKind::InvalidData)?;
    }
    let mut service = Service {
        stack,
        links,
        saved,
        socket,
        mail: &mail,
        search: None,
        reconnect: Reconnect::recent(),
        nearby: Vec::new(),
        issue: None,
        opening: None,
        trial: Trial::default(),
        again: None,
        warning: None,
        tasks: [const { None }; SAVED],
        batteries: [None; SAVED],
        stop: None,
        mouse_reports: 0,
        last_mouse: None,
        longest_gap: 0,
        inputs: remote.is_none(),
    };
    let mut runner = stack.runner();
    let mut drive = pin!(runner.run_with_handler(&survey));
    let mut detach = pin!(clean::during(stack, links));
    let mut turns = remote::Turns::default();
    let mut phone = remote
        .as_ref()
        .map(|pipe| Box::pin(pipe.run(stack, links, address)));
    let mut previous = None;
    let mut reported = 0;
    let mut listening = 0;
    let mut gap = 0;
    let mut count_timer = None;
    let mut deadline = None::<Timer>;
    poll_fn(|cx| {
        if drive.as_mut().poll(cx).is_ready() {
            diagnostics::failed(Reason::HostRunner);
            return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
        }
        if let Poll::Ready(result) = detach.as_mut().poll(cx) {
            return Poll::Ready(result.inspect_err(|_| diagnostics::failed(Reason::Links)));
        }
        if let Some(pipe) = &remote {
            if !pipe.update(cx, service.stop.is_some())? && service.stop.is_none() {
                service.command(Command::Stop)?;
            }
            service.allow_inputs(pipe.inputs())?;
        }
        for _ in 0..16 {
            if service.stop.is_some() {
                break;
            }
            let command = match commands.try_recv() {
                Ok(command) => command,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => Command::Stop,
            };
            service.command(command)?;
        }
        if let Some(pipe) = &remote
            && service.stop.is_some()
        {
            pipe.update(cx, true)?;
        }
        if service.search.is_some_and(|due| due <= Instant::now()) {
            service.search = None;
        }
        service.expire();
        for peer in survey.take(service.looking()) {
            service.heard(peer)?;
        }
        let need = service.scan_needed();
        let allowed = match &remote {
            Some(pipe) => turns.schedule(cx, links, pipe, need, scan.is_some()),
            None => need,
        };
        let due = service.looking();
        scanning.set(allowed.then(|| service.reconnect.pace(cx, due)));
        if let Some(job) = &mut phone
            && let Poll::Ready(result) = job.as_mut().poll(cx)
        {
            return Poll::Ready(result.inspect_err(|_| diagnostics::failed(Reason::Phone)));
        }

        if let Some(pace) = scanning.get()
            && scan.is_none()
        {
            scan = Some(Box::pin(survey.listen(stack, &scanning, pace)));
        }
        if let Some(job) = &mut scan
            && let Poll::Ready(ok) = job.as_mut().poll(cx)
        {
            scan = None;
            cx.waker().wake_by_ref();
            if !ok && !links.borrow_mut().refused(0x0c) {
                diagnostics::failed(Reason::ScanStart);
                return Poll::Ready(Err(io::ErrorKind::NotConnected.into()));
            }
        }
        service.advance(cx, scan.is_some())?;
        if need != service.scan_needed() {
            cx.waker().wake_by_ref();
        }
        if listening != survey.listening.get() {
            listening = survey.listening.get();
            tell(socket, News::Listening(listening))?;
        }
        // Totals across all mice. No key counts or per-device data.
        // The timer sends the final count even if motion has stopped.
        if service.mouse_reports != reported {
            let timer = count_timer.get_or_insert_with(|| Timer::after_millis(250));
            if Pin::new(timer).poll(cx).is_ready() {
                reported = service.mouse_reports;
                if service.longest_gap != gap {
                    gap = service.longest_gap;
                    tell(socket, News::MouseGap(gap))?;
                }
                tell(socket, News::Count(reported))?;
                count_timer = None;
            }
        }
        let state = service.state();
        if previous.as_ref() != Some(&state) && service.stop.is_none() {
            tell(socket, News::State(state.clone()))?;
            previous = Some(state);
        }
        if let Some(since) = service.stop {
            if scan.is_none()
                && links.borrow().quiet()
                && stack.connections().next().is_none()
                && since.elapsed() >= Duration::from_millis(80)
            {
                return Poll::Ready(Ok(()));
            }
            if since.elapsed() >= Duration::from_secs(5) {
                diagnostics::failed(Reason::TimeLimit);
                return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
            }
        }
        if service.looking().is_some() || service.stop.is_some() {
            let timer = deadline.get_or_insert_with(|| Timer::after_millis(90));
            if Pin::new(timer).poll(cx).is_ready() {
                deadline = None;
                cx.waker().wake_by_ref();
            }
        }
        Poll::Pending
    })
    .await
}

pub enum Mode {
    Input,
    Remote(UnixStream),
    Listen,
    Clean,
}

pub fn run(
    control: UnixStream,
    wire: wire::Wire,
    mode: Mode,
    volatile: &'static std::path::Path,
) -> io::Result<()> {
    let links = wire.links.clone();
    links.borrow_mut().open(volatile)?;
    links.borrow().mark()?;
    let controller = Controller::new(wire);
    wire::wait(clean::before(&controller, &links))
        .inspect_err(|_| diagnostics::failed(Reason::Cleanup))?;
    if matches!(mode, Mode::Clean) {
        return links.borrow().finish();
    }
    control.set_write_timeout(Some(std::time::Duration::from_millis(500)))?;
    let commands = commands(control.try_clone()?)?;
    if matches!(mode, Mode::Listen) {
        wire::wait(passive::count(controller, &control, commands, &links))?;
        return links.borrow().finish();
    }
    let saved = bonds::load()?;
    let remote = match mode {
        Mode::Remote(socket) => Some(remote::Pipe::new(socket)?),
        _ => None,
    };
    let address = bonds::address()?;
    let mut resources = HostResources::<DefaultPacketPool, { SAVED + 1 }, 6, 1, SAVED>::new();
    let stack = trouble_host::new(controller, &mut resources)
        .set_random_address(address)
        .set_io_capabilities(IoCapabilities::DisplayOnly)
        .set_secure_connections_only(true);
    let stack = if remote.is_some() {
        stack.register_l2cap_spsm(remote::PSM)
    } else {
        stack
    }
    .build();
    stack.resolve_peers_on_host();
    let result = wire::wait(work(
        &stack, &control, commands, saved, &links, remote, address,
    ));
    if let Err(e) = &result {
        let _ = tell(&control, News::ClearPasskey);
        let _ = tell(
            &control,
            News::State(State {
                issue: Some(
                    if matches!(
                        e.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidData
                    ) {
                        Issue::Storage
                    } else {
                        Issue::Failed
                    },
                ),
                ..State::default()
            }),
        );
    }
    result?;
    links.borrow().finish()
}
