// SPDX-License-Identifier: GPL-2.0-or-later
//! The LE child has separate input and phone streams. The UI never
//! waits for the child, even during removal or a radio failure. All keys
//! are let go when the child is gone, before the clean-up after it. Each
//! device keeps its own modifiers. Mouse reports use the same bounded
//! queue and display cadence as USB. Only a wakeup crosses the TV bus.
use super::{Queue, keys::Keys};
use crate::parts::bluetooth;
use crate::tv::{Order, Tv};
use lumo_line::hid::Input;
use lumo_line::radio::{Command, MAX_LINE, News, SAVED};
use lumo_line::transport::{AWAKE, INPUTS, PHONE};
use lumo_line::wait;
mod bridge;
use bridge::Bridge;
use std::io::{ErrorKind, Read, Result, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type Wake = Arc<dyn Fn() -> bool + Send + Sync>;
type Shared = Arc<Mutex<Exchange>>;

/// One visit, all devices together. Only the local owner can read
/// these scalars. No keys, coordinates or per-device histories. Read
/// from the worker directly, so a new count never wakes the UI.
#[derive(Default)]
pub(crate) struct Totals {
    reports: AtomicU32,
    travel: AtomicU32,
    wheel: AtomicU32,
    controller: AtomicU32,
    listen: AtomicU32,
    gap_us: AtomicU32,
    /// A paired phone controls the TV over this radio. Not a count, and in no answer.
    phone: AtomicBool,
}

impl Totals {
    fn accept(&self, report: Input) {
        let (counter, amount) = match report {
            Input::Motion { dx, dy } => (
                &self.travel,
                dx.unsigned_abs().saturating_add(dy.unsigned_abs()),
            ),
            Input::Wheel { x, y } => (
                &self.wheel,
                x.unsigned_abs().saturating_add(y.unsigned_abs()),
            ),
            Input::Controller { .. } => (&self.controller, 1),
            Input::Key { .. } | Input::Cancel => return,
        };
        counter.store(counter.load(Relaxed).saturating_add(amount), Relaxed);
    }

    #[cfg(feature = "bluetooth-setup")]
    pub(crate) fn has_phone(&self) -> bool {
        self.phone.load(Relaxed)
    }

    pub(crate) fn set_phone(&self, there: bool) {
        self.phone.store(there, Relaxed);
    }

    pub(crate) fn read(&self) -> lumo_line::json::Value {
        lumo_line::json::Value::Object(vec![
            ("reports", (self.reports.load(Relaxed) as i64).into()),
            ("travel", (self.travel.load(Relaxed) as i64).into()),
            ("wheel120", (self.wheel.load(Relaxed) as i64).into()),
            ("controller", (self.controller.load(Relaxed) as i64).into()),
            ("listen", (self.listen.load(Relaxed) as i64).into()),
            ("gap_us", (self.gap_us.load(Relaxed) as i64).into()),
        ])
    }
}

#[derive(Default)]
struct Exchange {
    commands: Vec<Command>,
    modes: Vec<u8>,
    address: Option<[u8; 6]>,
    news: Vec<News>,
    input: Queue,
    totals: Arc<Totals>,
    /// No report comes any more, but the clean-up of the radio still runs.
    cut: bool,
    ended: bool,
}

impl Exchange {
    fn wait(&self, now: Instant) -> Option<i32> {
        if self.news.is_empty() && self.address.is_none() {
            self.input.wait(now)
        } else {
            None
        }
    }

    fn hear(&mut self, keys: &mut [Keys; SAVED], item: News) -> Result<()> {
        match item {
            News::Input(slot, report) => {
                let device = keys.get_mut(slot as usize).ok_or(ErrorKind::InvalidData)?;
                self.totals.accept(report);
                if let Some(local) = device.accept(report) {
                    self.input.push(local);
                }
                if std::mem::take(&mut self.input.overrun) {
                    *keys = Default::default();
                }
            }
            News::Count(n) => self.totals.reports.store(n, Relaxed),
            News::Listening(n) => self.totals.listen.store(u32::from(n), Relaxed),
            News::MouseGap(us) => self.totals.gap_us.store(us, Relaxed),
            News::Unpaired(why) => crate::note!("Bluetooth {why}"),
            news if self.news.len() < 32 => self.news.push(news),
            _ => return Err(ErrorKind::InvalidData.into()),
        }
        Ok(())
    }
}

/// A single bounded line may span reads, including a split UTF-8 character.
#[derive(Default)]
struct Reader {
    partial: Vec<u8>,
    keys: [Keys; SAVED],
}

impl Reader {
    fn feed(&mut self, bytes: &[u8], pending: &mut Exchange) -> Result<()> {
        for &b in bytes {
            if b == b'\n' {
                let msg = std::str::from_utf8(&self.partial)
                    .ok()
                    .and_then(News::read)
                    .ok_or(ErrorKind::InvalidData)?;
                self.partial.clear();
                pending.hear(&mut self.keys, msg)?;
            } else if self.partial.len() < MAX_LINE {
                self.partial.push(b);
            } else {
                return Err(ErrorKind::InvalidData.into());
            }
        }
        Ok(())
    }
}

fn serve(
    mut control: UnixStream,
    mut socket: &UnixStream,
    mut bridge: Bridge,
    shared: &Shared,
    wake: &Wake,
) -> Result<()> {
    let mut reader = Reader::default();
    let mut waiting = false;
    let totals = shared.lock().unwrap().totals.clone();
    socket.set_write_timeout(Some(Duration::from_millis(300)))?;
    loop {
        let due = if waiting {
            Some(-1)
        } else {
            shared.lock().unwrap().wait(Instant::now())
        };
        let delay = match due {
            None => {
                if !wake() {
                    return Ok(());
                }
                waiting = true;
                Duration::MAX
            }
            Some(-1) => Duration::MAX,
            Some(ms) => Duration::from_millis(ms as u64),
        };
        totals.set_phone(bridge.has_phone());
        let mut files = vec![control.as_fd(), socket.as_fd(), bridge.wire.as_fd()];
        if let Some(pipe) = &bridge.phone {
            files.push(pipe.as_fd());
        }
        let ready = wait(&files, delay)?;
        drop(files);
        if ready[0] {
            let mut signals = [0; 32];
            let n = control.read(&mut signals)?;
            if n == 0 {
                return Ok(());
            }
            if signals[..n].contains(&1) {
                waiting = false;
            }
            let (modes, commands) = {
                let mut pending = shared.lock().unwrap();
                (
                    std::mem::take(&mut pending.modes),
                    std::mem::take(&mut pending.commands),
                )
            };
            for mode in modes {
                if (mode ^ bridge.flags) & INPUTS != 0 {
                    reader.keys = Default::default();
                }
                bridge.mode(mode)?;
            }
            for command in commands {
                match command {
                    Command::Search => crate::note!("Bluetooth search requested"),
                    Command::Cancel => crate::note!("Bluetooth cancel requested"),
                    _ => (),
                }
                writeln!(socket, "{}", command.line())?;
            }
        }
        // Complete work on the old descriptor before a radio event
        // may install another connection in its place.
        if ready.get(3) == Some(&true) {
            bridge.read_phone()?;
        }
        if ready[2] {
            let before = bridge.address;
            bridge.read_radio()?;
            if before != bridge.address {
                shared.lock().unwrap().address = bridge.address;
            }
        }
        if ready[1] {
            let mut bytes = [0; MAX_LINE];
            let n = socket.read(&mut bytes)?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            reader.feed(&bytes[..n], &mut shared.lock().unwrap())?;
        }
    }
}

struct Visit {
    control: UnixStream,
    worker: JoinHandle<()>,
    shared: Shared,
    stopping: bool,
    mode: u8,
}

impl Visit {
    fn open(wake: Wake) -> Result<Self> {
        let (control, other) = UnixStream::pair()?;
        control.set_nonblocking(true)?;
        let shared = Shared::default();
        let exchange = shared.clone();
        let worker = thread::Builder::new().name("radio".into()).spawn(move || {
            let result = bluetooth::with_remote().and_then(|(mut child, stream)| {
                let result = serve(other, &child.socket, Bridge::new(stream)?, &exchange, &wake);
                // The clean-up can take seconds, and a held key must not type that long.
                exchange.lock().unwrap().cut = true;
                wake();
                result.and(child.stop())
            });
            if let Err(error) = result {
                crate::note!("Bluetooth unavailable: {:?}", error.kind());
            }
            exchange.lock().unwrap().ended = true;
            wake();
        })?;
        Ok(Self {
            control,
            worker,
            shared,
            stopping: false,
            mode: 0,
        })
    }

    fn stop(&mut self) {
        if !self.stopping {
            self.stopping = true;
            let _ = self.control.shutdown(Shutdown::Write);
        }
    }

    fn notify(&mut self, signal: u8) {
        if self.control.write_all(&[signal]).is_err() {
            self.stop();
        }
    }

    fn switch(&mut self, mode: u8, tv: &mut Tv) {
        if self.mode == mode {
            return;
        }
        let mut pending = self.shared.lock().unwrap();
        if pending.modes.len() >= 8 {
            drop(pending);
            self.stop();
            return;
        }
        if (mode ^ self.mode) & INPUTS != 0 {
            pending.input = Queue::default();
            pending.commands.clear();
            if mode & INPUTS == 0 {
                let _ = tv.hid_report(Input::Cancel.into(), Instant::now());
            }
        }
        if mode & PHONE == 0 {
            pending.address = None;
            tv.remote_address(None);
        }
        // Remember every switch, even an Off immediately followed by On.
        pending.modes.push(mode);
        self.mode = mode;
        drop(pending);
        self.notify(2);
    }

    fn send(&mut self, commands: Vec<Command>) {
        if commands.is_empty() {
            return;
        }
        let mut pending = self.shared.lock().unwrap();
        if commands.len() + pending.commands.len() > 16 {
            drop(pending);
            self.stop();
            return;
        }
        let notify = pending.commands.is_empty();
        pending.commands.extend(commands);
        drop(pending);
        if notify {
            self.notify(2);
        }
    }
}

/// Only a fresh choice of Off clears a lockout. Sleep cannot turn
/// repeated faults into an unlimited cycle of controller starts.
#[derive(Default)]
struct Retries {
    attempts: Vec<Instant>,
    due: Option<Instant>,
    locked: bool,
}

impl Retries {
    fn fault(&mut self, now: Instant) {
        let due = now + Duration::from_secs(5);
        self.attempts
            .retain(|&t| due.duration_since(t) < Duration::from_secs(600));
        self.locked = self.attempts.len() >= 3;
        self.due = (!self.locked).then_some(due);
    }

    fn ready(&mut self, now: Instant) -> bool {
        if self.locked || self.due.is_some_and(|t| t > now) {
            return false;
        }
        if self.due.take().is_some() {
            self.attempts.push(now);
        }
        true
    }
}

pub struct Radio {
    wake: Wake,
    visit: Option<Visit>,
    retries: Retries,
}
impl Radio {
    pub fn new(wake: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            wake: Arc::new(wake),
            visit: None,
            retries: Retries::default(),
        }
    }

    pub fn next(&self, tv: &Tv) -> Option<Instant> {
        self.retries
            .due
            .filter(|_| !tv.is_asleep() || tv.remote_wanted())
    }

    fn mode(tv: &Tv) -> u8 {
        let mut mode = if tv.remote_wanted() { PHONE } else { 0 };
        if !tv.is_asleep() {
            if tv.radio_enabled() {
                mode |= INPUTS;
            }
            if mode != 0 {
                mode |= AWAKE;
            }
        }
        mode
    }

    /// A retry begins only after the former worker and its cleanup
    /// have released the interface. Never delay the menu thread.
    pub fn follow(&mut self, tv: &mut Tv) {
        let mode = Self::mode(tv);
        if self
            .visit
            .as_ref()
            .is_some_and(|v| v.shared.lock().unwrap().ended)
        {
            let old = self.visit.take().unwrap();
            let _ = old.worker.join();
            if !old.stopping {
                self.retries.fault(Instant::now());
            }
            tv.radio_ended(self.retries.locked);
            let _ = tv.hid_report(Input::Cancel.into(), Instant::now());
        }
        if mode == 0 {
            if let Some(v) = &mut self.visit {
                v.stop();
            }
            if !tv.radio_enabled() && !tv.remote_wanted() {
                self.retries = Retries::default();
            }
            tv.radio_ended(self.retries.locked);
            return;
        }
        if self.visit.is_none() && self.retries.ready(Instant::now()) {
            match Visit::open(self.wake.clone()) {
                Ok(v) => {
                    tv.input_totals(v.shared.lock().unwrap().totals.clone());
                    self.visit = Some(v);
                }
                Err(e) => {
                    self.retries.fault(Instant::now());
                    tv.radio_ended(self.retries.locked);
                    crate::note!("Bluetooth unavailable: {:?}", e.kind());
                }
            }
        }
        let commands = tv.radio_commands();
        if let Some(v) = &mut self.visit
            && !v.stopping
        {
            // The mode without phones ends their link, and the next one advertises again.
            #[cfg(feature = "bluetooth-setup")]
            if tv.setup_cuts() && v.mode & PHONE != 0 {
                v.switch(mode & !PHONE, tv);
            }
            v.switch(mode, tv);
            if mode & INPUTS != 0 {
                v.send(commands);
            }
        }
    }

    pub fn take(&mut self, tv: &mut Tv, now: Instant) -> Option<Order> {
        let visit = self.visit.as_mut()?;
        let mut pending = visit.shared.lock().unwrap();
        if pending.cut && !pending.ended {
            // Nobody reads `control` now. A signal would fail and look like a wanted stop,
            // and then `follow` would not count the fault.
            drop(pending);
            return tv.hid_report(Input::Cancel.into(), now);
        }
        if visit.stopping || pending.ended {
            return None;
        }
        let news = std::mem::take(&mut pending.news);
        if let Some(address) = pending.address.take() {
            tv.remote_address(Some(address));
        }
        let input = pending
            .input
            .wait(now)
            .is_none()
            .then(|| pending.input.pop(now))
            .flatten();
        drop(pending);
        visit.notify(1);
        let inputs = visit.mode & Self::mode(tv) & INPUTS != 0;
        for msg in news {
            if inputs || matches!(msg, News::State(_)) {
                tv.radio_news(msg);
            }
        }
        if !inputs {
            return None;
        }
        tv.hid_report(input?, now)
    }

    /// A radio whose program is gone and whose clean-up still runs.
    #[cfg(test)]
    pub(crate) fn cut_off() -> Self {
        let mut radio = Self::new(|| true);
        let shared = Shared::default();
        shared.lock().unwrap().cut = true;
        radio.visit = Some(Visit {
            control: UnixStream::pair().unwrap().0,
            worker: thread::spawn(|| ()),
            shared,
            stopping: false,
            mode: INPUTS | AWAKE,
        });
        radio
    }

    #[cfg(test)]
    pub(crate) fn counts_a_fault(&self) -> bool {
        self.visit.as_ref().is_some_and(|visit| !visit.stopping)
    }

    /// Only at final shutdown. Standby and the switch close asynchronously.
    pub fn end(&mut self) {
        if let Some(mut v) = self.visit.take() {
            v.stop();
            let _ = v.worker.join();
        }
    }
}
impl Drop for Radio {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::Event;
    use lumo_line::hid::Input;
    #[test]
    fn counts_do_not_cancel_even_when_5500_reports_fit_in_one_frame() {
        let mut exchange = Exchange::default();
        let mut keys = Default::default();
        for n in 0..5500 {
            let dx = if n % 100 < 50 { 1 } else { -1 };
            exchange
                .hear(&mut keys, News::Input(0, Input::Motion { dx, dy: 0 }))
                .unwrap();
        }
        exchange.hear(&mut keys, News::Count(5500)).unwrap();
        exchange.hear(&mut keys, News::Listening(250)).unwrap();
        exchange.hear(&mut keys, News::MouseGap(9000)).unwrap();
        exchange
            .hear(&mut keys, News::Input(0, Input::Wheel { x: 0, y: -120 }))
            .unwrap();
        exchange
            .hear(&mut keys, News::Input(1, Input::Key { code: 42, value: 1 }))
            .unwrap();
        assert!(exchange.input.pop(Instant::now()) == Some(Input::Motion { dx: 0, dy: 0 }.into()));
        assert_eq!(
            exchange.totals.read().to_string(),
            r#"{"reports":5500,"travel":5500,"wheel120":120,"controller":0,"listen":250,"gap_us":9000}"#
        );
        assert!(exchange.news.is_empty());
        let mut tv = Tv::new(Default::default(), Instant::now());
        tv.input_totals(exchange.totals.clone());
        let question = r#"{"order":"input-counts"}"#;
        assert!(crate::tv::only_asks(question));
        assert!(tv.answer(question, Instant::now()).0[0].contains("5500"));
        tv.radio_ended(false);
        assert!(!tv.answer(question, Instant::now()).0[0].contains("5500"));
    }

    #[test]
    fn recovery_is_delayed_and_cannot_loop() {
        let mut r = Retries::default();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        assert!(r.ready(start));
        for s in [1, 7, 13] {
            r.fault(at(s));
            assert!(!r.ready(at(s + 4)));
            assert!(r.ready(at(s + 5)));
        }
        r.fault(at(19));
        assert!(r.locked && r.due.is_none() && !r.ready(at(700)));
        let mut spaced = Retries::default();
        for s in [1, 10, 20, 601] {
            spaced.fault(at(s));
            assert!(spaced.ready(at(s + 5)));
        }
        assert_eq!(spaced.attempts.len(), 3);
    }
    #[test]
    fn input_stays_with_its_source_and_an_interrupted_report_cancels() {
        let mut r = Reader::default();
        let mut p = Exchange::default();
        for (slot, report) in [
            (0, Input::Key { code: 42, value: 1 }),
            (1, Input::Key { code: 30, value: 1 }),
            (0, Input::Key { code: 30, value: 1 }),
            (1, Input::Cancel),
        ] {
            let line = format!("{}\n", News::Input(slot, report).line());
            for byte in line.as_bytes() {
                r.feed(&[*byte], &mut p).unwrap();
            }
        }
        let now = Instant::now();
        let queued = std::iter::from_fn(|| p.input.pop(now));
        let events: Vec<Event> = queued.filter_map(|local| local.event).collect();
        assert!(events == [Event::Text('a'), Event::Text('A'), Event::Cancel]);
        assert!(p.news.is_empty());
        assert!(r.feed(&vec![b'x'; MAX_LINE + 1], &mut p).is_err());
    }
    #[test]
    fn the_worker_delivers_updates_and_commands_and_releases_an_idle_stream() {
        use std::sync::mpsc;
        let (mut control, other) = UnixStream::pair().unwrap();
        let (mut service, socket) = UnixStream::pair().unwrap();
        let timeout = Duration::from_secs(2);
        service.set_read_timeout(Some(timeout)).unwrap();
        let pending = Shared::default();
        let shared = pending.clone();
        let (tx, rx) = mpsc::channel();
        let wake: Wake = Arc::new(move || tx.send(()).is_ok());
        let (wire, _peer) = UnixStream::pair().unwrap();
        let worker = thread::spawn(move || {
            serve(other, &socket, Bridge::new(wire).unwrap(), &shared, &wake)
        });
        writeln!(service, "{}", News::State(Default::default()).line()).unwrap();
        rx.recv_timeout(timeout).unwrap();
        {
            let mut p = pending.lock().unwrap();
            assert!(matches!(p.news.pop(), Some(News::State(_))));
            p.commands.push(Command::Search);
        }
        control.write_all(&[1]).unwrap();
        let mut line = [0; 7];
        service.read_exact(&mut line).unwrap();
        assert_eq!(&line, b"search\n");
        control.shutdown(Shutdown::Write).unwrap();
        assert_eq!(service.read(&mut line).unwrap(), 0);
        worker.join().unwrap().unwrap();
    }

    #[test]
    fn the_absent_or_disabled_service_never_opens() {
        let mut tv = Tv::new(Default::default(), Instant::now());
        let mut radio = Radio::new(|| panic!());
        radio.follow(&mut tv);
        assert!(radio.visit.is_none());
        tv.found(vec![&crate::settings::general::BLUETOOTH]);
        radio.follow(&mut tv);
        assert!(radio.visit.is_none());
    }
}
