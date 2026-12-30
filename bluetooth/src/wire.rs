// SPDX-License-Identifier: GPL-2.0-or-later
//! One writer, a blocking reader for each USB endpoint, and the host
//! library's own packet validation and command completion handling.
use bt_hci::ReadHciError;
use bt_hci::transport::{PacketKind, PacketToController, PacketToHost, Transport};
use embassy_time::Timer;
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

pub struct Wire {
    pub(crate) links: crate::clean::Shared,
    next: mpsc::Receiver<Option<Packet>>,
    accepted: Cell<bool>,
    batch: Cell<u8>,
    first: RefCell<Option<(u16, Packet, Timer)>>,
    send: Box<SendPacket>,
}

#[derive(Clone)]
pub struct Inbox {
    packets: mpsc::SyncSender<Option<Packet>>,
    owner: Thread,
}

impl Inbox {
    pub fn put(&self, p: Option<Packet>) -> bool {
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
        },
        Inbox {
            packets,
            owner: thread::current(),
        },
    )
}

impl Wire {
    // Independent USB readers can deliver the first control request before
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
        let (kind, mut bytes) = poll_fn(|cx| match self.next_packet(cx) {
            Ok(Some((kind, bytes))) => {
                if self
                    .links
                    .borrow_mut()
                    .accept(kind, &bytes)
                    .map_err(|_| Error::InvalidValue)?
                {
                    Poll::Ready(Ok((kind, bytes)))
                } else {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
            }
            Err(mpsc::TryRecvError::Empty) => Poll::Pending,
            _ => Poll::Ready(Err(Error::InvalidValue)),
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
            links.command(u16::from_le_bytes([bytes[0], bytes[1]]));
        }
        (self.send)(P::KIND, bytes).map_err(|_| Error::InvalidValue)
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
