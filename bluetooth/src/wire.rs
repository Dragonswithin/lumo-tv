// SPDX-License-Identifier: GPL-2.0-or-later
//! One writer, a queued reader for both USB endpoints, and the host
//! library's own packet validation and command completion handling.
use crate::diagnostics;
use bt_hci::ReadHciError;
use bt_hci::transport::{PacketKind, PacketToController, PacketToHost, Transport};
use bt_hci::{FromHciBytes, event::Event};
use embassy_time::Timer;
use lumo_line::radio::end::Reason;
use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::io;
use std::pin::{Pin, pin};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

type Error = ReadHciError<Infallible>;
pub type Packet = (PacketKind, Vec<u8>);
type SendPacket = dyn Fn(PacketKind, &[u8]) -> io::Result<()>;

// Both the inbound GATT client and notification queues have eight slots.
// The host runner and the listener share one executor. Return to the
// listener after half a queue, including when USB has a continuous burst.
const BURST: u8 = 4;

// ExternalController has a single pending command. Dropping its future
// on timeout would leave the host waiting for a command credit. Keep
// that slot and its response buffer alive across ONE repeat of a
// stateless scan setting or a stop. Never repeat a connection request.
struct Pending {
    opcode: u16,
    stopping: bool,
    repeat: Option<Vec<u8>>,
    timer: Timer,
}

impl Pending {
    fn new(opcode: u16, bytes: &[u8]) -> Option<Self> {
        let stopping = match bytes {
            [0x0c, 0x20, 2, 0, _] | [0x0a, 0x20, 1, 0] | [0x0e, 0x20, 0] => true,
            [0x0c, 0x20, 2, 1, _] | [0x0a, 0x20, 1, 1] | [0x0b, 0x20, 7, ..] => false,
            _ => return None,
        };
        Some(Self {
            opcode,
            stopping,
            repeat: Some(bytes.to_vec()),
            timer: Timer::after_secs(2),
        })
    }

    fn due(&mut self, cx: &mut Context<'_>) -> Result<Option<Vec<u8>>, Error> {
        if Pin::new(&mut self.timer).poll(cx).is_pending() {
            return Ok(None);
        }
        let Some(bytes) = self.repeat.take() else {
            diagnostics::failed(Reason::TimeLimit);
            return Err(Error::InvalidValue);
        };
        self.timer = Timer::after_secs(2);
        cx.waker().wake_by_ref();
        Ok(Some(bytes))
    }
}

pub struct Wire {
    pub(crate) links: crate::clean::Shared,
    next: mpsc::Receiver<Option<Packet>>,
    accepted: Cell<bool>,
    batch: Cell<u8>,
    first: RefCell<Option<(u16, Packet, Timer)>>,
    send: Box<SendPacket>,
    pending: RefCell<Option<Pending>>,
}

#[derive(Clone)]
pub struct Inbox {
    packets: mpsc::SyncSender<Option<Packet>>,
    owner: Thread,
}

impl Inbox {
    pub fn put(&self, p: Option<Packet>) -> bool {
        if let Some((PacketKind::Event, bytes)) = &p {
            diagnostics::TRACKER.received(bytes);
        }
        let open = self.packets.send(p).is_ok();
        self.owner.unpark();
        open
    }
}

pub fn channel(send: impl Fn(PacketKind, &[u8]) -> io::Result<()> + 'static) -> (Wire, Inbox) {
    let (packets, next) = mpsc::sync_channel(32);
    (
        Wire {
            links: Default::default(),
            next,
            accepted: Cell::new(false),
            batch: Cell::new(0),
            first: RefCell::new(None),
            send: Box::new(send),
            pending: RefCell::default(),
        },
        Inbox {
            packets,
            owner: thread::current(),
        },
    )
}

impl Wire {
    fn transmit(&self, kind: PacketKind, bytes: &[u8]) -> Result<(), Error> {
        let send = || (self.send)(kind, bytes);
        let result = match (kind, bytes) {
            (PacketKind::Cmd, [13 | 14, 32, ..]) => {
                diagnostics::TRACKER.send(u16::from_le_bytes([bytes[0], bytes[1]]), send)
            }
            _ => send(),
        };
        result.map_err(|_| {
            diagnostics::failed(Reason::UsbWrite);
            Error::InvalidValue
        })
    }

    fn poll_command(&self, cx: &mut Context<'_>) -> Result<(), Error> {
        if let Some(pending) = self.pending.borrow_mut().as_mut()
            && let Some(bytes) = pending.due(cx)?
        {
            // A connection ends connectable advertising. Never start a
            // second advertisement behind an already connected phone.
            if pending.opcode == 0x200a
                && !pending.stopping
                && !self.links.borrow().can_repeat_beacon()
            {
                return Ok(());
            }
            diagnostics::retry();
            self.transmit(PacketKind::Cmd, &bytes)?;
        }
        Ok(())
    }

    fn event(&self, bytes: &mut [u8]) -> bool {
        // Check the event type and length before it changes link state
        // or reaches a host handler that assumes a well-formed event.
        match Event::from_hci_bytes_complete(bytes) {
            Err(_) | Ok(Event::Unknown { .. }) => return false,
            Ok(event) => diagnostics::observe(&event),
        }
        let (op, status) = match bytes {
            [0x0e, _, _, lo, hi, status, ..] => (u16::from_le_bytes([*lo, *hi]), status),
            [0x0f, 4, status, _, lo, hi] => (u16::from_le_bytes([*lo, *hi]), status),
            _ => return true,
        };
        if matches!(op, 0x200a..=0x200c | 0x200e) {
            // Ignore a second reply outside its own command. In
            // particular it cannot complete the following Set Parameters.
            let mut slot = self.pending.borrow_mut();
            if !slot.as_ref().is_some_and(|p| p.opcode == op) {
                return false;
            }
            let stopping = slot.take().unwrap().stopping;
            diagnostics::answered(op, *status);
            if *status == 0x0c && stopping {
                // The operation is no longer active. Never apply this
                // to an enable or to Set Parameters.
                *status = 0;
            } else if *status != 0 && stopping {
                diagnostics::failed(if op == 0x200c {
                    Reason::ScanStop
                } else {
                    Reason::Links
                });
            }
        } else {
            diagnostics::answered(op, *status);
        }
        true
    }

    // The two USB pipes can deliver the first control request before
    // the second interrupt transfer of the 21-byte Connection Complete.
    // Give one such packet one short wait, only during our advertisement.
    // Timeout uses the normal unknown-handle rejection. Never hand this
    // packet to an input if a central connection claims that handle.
    fn next_packet(&self, cx: &mut Context<'_>) -> Result<Option<Packet>, mpsc::TryRecvError> {
        if self.batch.get() == BURST {
            self.batch.set(0);
            cx.waker().wake_by_ref();
            return Err(mpsc::TryRecvError::Empty);
        }
        let mut first = self.first.borrow_mut();
        let links = self.links.borrow();
        if let Some((id, _, due)) = first.as_mut() {
            if links.belongs_to_input(*id) {
                diagnostics::skipped(false);
                *first = None;
            } else if !links.awaiting_phone(*id) || Pin::new(due).poll(cx).is_ready() {
                return Ok(first.take().map(|(_, packet, _)| packet));
            }
        }
        let packet = self.next.try_recv().inspect_err(|_| self.batch.set(0))?;
        if matches!(packet, Some((PacketKind::AclData, _))) {
            self.batch.set(self.batch.get() + 1);
        }
        if first.is_none()
            && let Some((PacketKind::AclData, bytes)) = &packet
            && let [lo, hi, _, _, _, _, 4..=6, 0, ..] = bytes.as_slice()
            && hi & 0x30 != 0x10
        {
            let id = u16::from_le_bytes([*lo, *hi]) & 0xfff;
            if links.awaiting_phone(id) {
                *first = packet.map(|p| (id, p, Timer::after_millis(60)));
                cx.waker().wake_by_ref();
                return Err(mpsc::TryRecvError::Empty);
            }
        }
        Ok(packet)
    }
}

impl embedded_io::ErrorType for Wire {
    type Error = Error;
}
impl Transport for Wire {
    async fn read<'a, P: PacketToHost<'a>>(&self, rx: &'a mut [u8]) -> Result<P, Error> {
        // Some controllers already have the first L2CAP request queued
        // when the connection completes. Give the peripheral task a turn
        // to register its listener before the runner consumes that packet.
        if self.accepted.replace(false) {
            embassy_futures::yield_now().await;
        }
        let (kind, mut bytes) = poll_fn(|cx| {
            self.poll_command(cx)?;
            match self.next_packet(cx) {
                Ok(Some((kind, mut bytes))) => {
                    if matches!(kind, PacketKind::Event) && !self.event(&mut bytes) {
                        diagnostics::skipped(true);
                        cx.waker().wake_by_ref();
                        return Poll::Pending;
                    }
                    if self.links.borrow_mut().accept(kind, &bytes).map_err(|_| {
                        diagnostics::failed(Reason::Links);
                        Error::InvalidValue
                    })? {
                        Poll::Ready(Ok((kind, bytes)))
                    } else {
                        diagnostics::skipped(matches!(kind, PacketKind::Event));
                        cx.waker().wake_by_ref();
                        Poll::Pending
                    }
                }
                Err(mpsc::TryRecvError::Empty) => Poll::Pending,
                _ => Poll::Ready(Err(Error::InvalidValue)),
            }
        })
        .await?;
        self.accepted.set(matches!(
            (kind, bytes.as_slice()),
            (PacketKind::Event, [0x3e, _, 1 | 10, 0, _, _, 1, ..])
        ));
        // bt-hci 0.10.1 models LL parameter replies as status-only
        // commands. Command Complete also echoes the handle. Preserve
        // status and command credits, omit that unused return value.
        if matches!(
            (kind, bytes.as_slice()),
            (PacketKind::Event, [0x0e, 6, _, 0x20 | 0x21, 0x20, _, _, _])
        ) {
            bytes.truncate(6);
            bytes[1] = 4;
        }
        P::read_hci(kind, &mut bytes.as_slice(), rx)
            .inspect_err(|_| diagnostics::failed(Reason::EventParsing))
    }

    async fn write<P: PacketToController>(&self, tx: &P) -> Result<(), Error> {
        let mut data = [0u8; 259];
        let bytes = data.get_mut(..tx.size()).ok_or(Error::BufferTooSmall)?;
        tx.write_hci(&mut *bytes)
            .map_err(|_| Error::BufferTooSmall)?;
        // Only LE data and standard setup commands. In particular even
        // a changed library cannot send Reset or a vendor command.
        match P::KIND {
            PacketKind::Cmd if matches!(bytes, [6 | 8..=10, 0x20, ..]) => {
                self.links
                    .borrow_mut()
                    .advertise(bytes)
                    .map_err(|_| Error::InvalidValue)?;
            }
            PacketKind::Cmd
                if bytes.len() >= 3
                    && matches!(u16::from_le_bytes([bytes[0],bytes[1]]),
                0x0406 | 0x0c01 | 0x0c33 | 0x0c63 |
                0x2001..=0x2003 | 0x2005 | 0x200b..=0x2014 | 0x2019..=0x201b | 0x2020..=0x2021) => {
            }
            PacketKind::AclData if bytes.len() >= 4 => {}
            _ => return Err(Error::InvalidValue),
        }
        if matches!(P::KIND, PacketKind::Cmd) {
            let mut links = self.links.borrow_mut();
            if let [0x0c, 0x20, 2, on, _] = bytes {
                links.requested_scan(*on != 0);
            }
            let op = u16::from_le_bytes([bytes[0], bytes[1]]);
            links.command(op);
            let pending = Pending::new(op, bytes);
            diagnostics::command(
                op,
                pending
                    .as_ref()
                    .map_or(0, |p| if p.stopping { 2 } else { 1 }),
            );
            if pending.is_some() {
                *self.pending.borrow_mut() = pending;
                // The reader may already be waiting without a timer.
                thread::current().unpark();
            }
        }
        self.transmit(P::KIND, bytes)
    }
}

struct Alarm(Thread);
impl Wake for Alarm {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}
pub fn wait<T>(job: impl Future<Output = T>) -> T {
    let mut job = pin!(job);
    let wake = Waker::from(Arc::new(Alarm(thread::current())));
    let mut cx = Context::from_waker(&wake);
    loop {
        if let Poll::Ready(result) = job.as_mut().poll(&mut cx) {
            return result;
        }
        thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disallowed_is_already_idle_only_for_stops() {
        for cmd in [
            &[12, 32, 2, 0, 0][..],
            &[12, 32, 2, 1, 0],
            &[10, 32, 1, 0],
            &[10, 32, 1, 1],
            &[14, 32, 0],
            &[11, 32, 7, 1, 192, 0, 144, 0, 1, 0],
        ] {
            let (wire, _) = channel(|_, _| unreachable!());
            let op = u16::from_le_bytes([cmd[0], cmd[1]]);
            *wire.pending.borrow_mut() = Pending::new(op, cmd);
            let mut reply = [14, 4, 1, cmd[0], 32, 12];
            assert!(wire.event(&mut reply));
            assert_eq!(reply[5], if cmd[0] == 14 || cmd[3] == 0 { 0 } else { 12 });
            assert!(!wire.event(&mut reply));
        }
    }

    #[test]
    fn unrelated_events_cannot_acknowledge_a_scan_stop() {
        let (wire, _) = channel(|_, _| unreachable!());
        *wire.pending.borrow_mut() = Pending::new(0x200c, &[12, 32, 2, 0, 0]);
        for mut ignored in [vec![254, 0], vec![14, 1, 1], vec![14, 4, 1, 11, 32, 0]] {
            assert!(!wire.event(&mut ignored));
        }
        assert!(wire.event(&mut [14, 4, 1, 12, 32, 0]));
        assert!(wire.pending.borrow().is_none());
    }

    #[test]
    fn a_burst_of_acl_packets_yields_without_losing_order() {
        let (wire, inbox) = channel(|_, _| Ok(()));
        let mut cx = Context::from_waker(Waker::noop());
        // A queued burst can exceed either GATT queue before the receiver
        // gets its next turn. The USB inbox already bounds it to 32.
        for i in 0..32 {
            assert!(inbox.put(Some((PacketKind::AclData, vec![i]))));
        }
        for i in 0..32 {
            if i > 0 && i % BURST == 0 {
                assert!(matches!(
                    wire.next_packet(&mut cx),
                    Err(mpsc::TryRecvError::Empty)
                ));
            }
            let Some((PacketKind::AclData, bytes)) = wire.next_packet(&mut cx).unwrap() else {
                panic!("Missing queued packet");
            };
            assert_eq!(bytes, [i]);
        }
        assert!(matches!(
            wire.next_packet(&mut cx),
            Err(mpsc::TryRecvError::Empty)
        ));
        // With no burst the actual empty read ends a batch.
        for _ in 0..20 {
            assert!(inbox.put(Some((PacketKind::AclData, Vec::new()))));
            assert!(wire.next_packet(&mut cx).is_ok());
            assert!(matches!(
                wire.next_packet(&mut cx),
                Err(mpsc::TryRecvError::Empty)
            ));
        }
    }
}
