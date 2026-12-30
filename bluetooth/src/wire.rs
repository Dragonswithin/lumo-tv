// SPDX-License-Identifier: GPL-2.0-or-later
//! One writer, a blocking reader for each USB endpoint, and the host
//! library's own packet validation and command completion handling.
use bt_hci::ReadHciError;
use bt_hci::transport::{PacketKind, PacketToController, PacketToHost, Transport};
use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::io;
use std::pin::pin;
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

type Error = ReadHciError<Infallible>;
pub type Packet = (PacketKind, Vec<u8>);
type SendPacket = dyn Fn(PacketKind, &[u8]) -> io::Result<()>;

pub struct Wire {
    pub(crate) links: crate::clean::Shared,
    next: mpsc::Receiver<Option<Packet>>,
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
            send: Box::new(send),
        },
        Inbox {
            packets,
            owner: thread::current(),
        },
    )
}

impl embedded_io::ErrorType for Wire {
    type Error = Error;
}
impl Transport for Wire {
    async fn read<'a, P: PacketToHost<'a>>(&self, rx: &'a mut [u8]) -> Result<P, Error> {
        let (kind, bytes) = poll_fn(|cx| match self.next.try_recv() {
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
            PacketKind::Cmd
                if bytes.len() >= 3
                    && matches!(u16::from_le_bytes([bytes[0],bytes[1]]),
                0x0406 | 0x0c01 | 0x0c33 | 0x0c63 |
                0x2001..=0x2003 | 0x2005 | 0x200b..=0x2014 | 0x2019..=0x201b) => {}
            PacketKind::AclData if bytes.len() >= 4 => {}
            _ => return Err(Error::InvalidValue),
        }
        if matches!(P::KIND, PacketKind::Cmd) {
            self.links
                .borrow_mut()
                .command(u16::from_le_bytes([bytes[0], bytes[1]]));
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
