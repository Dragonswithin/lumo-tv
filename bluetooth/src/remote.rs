// SPDX-License-Identifier: GPL-2.0-or-later
//! A single LE peripheral, carrying the phone service's TLS stream as
//! opaque bytes. Only ATT discovery answers and a refusal to pair are public.
use super::{Host, clean::Shared};
use bt_hci::cmd::le::LeSetScanResponseData;
use embassy_futures::select::{Either, Either3, select, select3};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use lumo_line::transport::{self, AWAKE, Frame, INPUTS, PHONE};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    future::poll_fn,
    io::{self, ErrorKind},
    os::unix::net::UnixStream,
    pin::Pin,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    task::{Context, Poll},
    thread,
};
use trouble_host::__export::embassy_sync::blocking_mutex::raw::NoopRawMutex;
use trouble_host::prelude::*;

pub const PSM: u16 = 129;
// Required LE flags then the complete list of 128-bit services, in LE wire order. No name or other data.
const BEACON: [u8; 21] = [
    2, 1, 6, 17, 7, 0x3a, 0x8a, 0x89, 0x89, 0x7d, 0x3b, 0xe9, 0x90, 0xe0, 0x42, 0xa2, 0x93, 0xd5,
    0xf7, 0xb0, 0x64,
];
// The existing 251-byte packet pool leaves six bytes for L2CAP and SDU length.
// Split the byte stream at that limit or the peer's smaller allowance.
const SDU: usize = 245;
const DEPTH: usize = 16;
const FAST: Duration = Duration::from_secs(30);
const CHANNEL_WAIT: Duration = Duration::from_secs(8);

fn beacon_interval(fast: bool, flags: u8) -> Duration {
    Duration::from_millis(if fast {
        100
    } else if flags & AWAKE != 0 {
        250
    } else {
        1000
    })
}

fn cooldown(failures: &mut u8, known: bool) -> bool {
    if known {
        *failures = 0;
        return false;
    }
    *failures += 1;
    if *failures < 3 {
        return false;
    }
    *failures = 0;
    true
}

// All tasks below share the radio thread's waker. Changes from either of
// the two bounded queues unpark that same thread; no polling when idle.
async fn until(ready: impl Fn() -> bool) {
    poll_fn(|_| {
        if ready() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await
}

// Some controllers reject scan+advertise despite reporting support. Keep
// ordinary concurrent operation until a specific refusal is observed.
// Interleave discovery only, never connected links or phone transfers.
#[derive(Default)]
pub struct Turns {
    scan: bool,
    deadline: Option<Timer>,
}
impl Turns {
    pub fn schedule(
        &mut self,
        cx: &mut Context<'_>,
        links: &Shared,
        pipe: &Pipe,
        wanted: bool,
        scanning: bool,
    ) -> bool {
        let radio = links.borrow();
        if !radio.serialized() || pipe.flags.get() & PHONE == 0 {
            pipe.allowed.set(true);
            self.deadline = None;
            return wanted;
        }
        if radio.phone_link() || !wanted {
            self.deadline = None;
            self.scan = wanted;
        } else {
            if let Some(timer) = &mut self.deadline {
                if Pin::new(timer).poll(cx).is_ready() {
                    self.deadline = None;
                    self.scan = !self.scan;
                }
            } else {
                self.scan = !radio.active_scan();
            }
            if self.deadline.is_none() {
                // At least three scan intervals or two fast beacons.
                // For slow advertising allow one full interval plus setup.
                let millis = if self.scan
                    || Instant::now() < pipe.fast.get()
                    || pipe.flags.get() & AWAKE != 0
                {
                    400
                } else {
                    1200
                };
                self.deadline = Some(Timer::after_millis(millis));
                cx.waker().wake_by_ref();
            }
        }
        pipe.allowed
            .set(!self.scan && !scanning && !radio.active_scan());
        self.scan && !radio.active_beacon() && !pipe.starting.get()
    }
}

pub struct Pipe {
    incoming: Receiver<Frame>,
    outgoing: SyncSender<Frame>,
    flags: Cell<u8>,
    allowed: Cell<bool>,
    starting: Cell<bool>,
    fast: Cell<Instant>,
    generation: Cell<u64>,
    serial: Cell<u32>,
    open: Cell<Option<u32>>,
    recognized: Cell<bool>,
    data: RefCell<VecDeque<Option<Vec<u8>>>>,
}

impl Pipe {
    pub fn new(mut socket: UnixStream) -> io::Result<Self> {
        let mut read = socket.try_clone()?;
        socket.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
        let (sender, incoming) = mpsc::sync_channel(DEPTH);
        let (outgoing, receiver) = mpsc::sync_channel(DEPTH);
        let owner = thread::current();
        thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(move || {
                while let Ok(frame) = transport::read(&mut read) {
                    if sender.send(frame).is_err() {
                        break;
                    }
                    owner.unpark();
                }
                drop(sender);
                owner.unpark();
            })?;
        let owner = thread::current();
        thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(move || {
                while let Ok(frame) = receiver.recv() {
                    owner.unpark();
                    if transport::write(&mut socket, &frame).is_err() {
                        break;
                    }
                }
                drop(receiver);
                owner.unpark();
            })?;
        Ok(Self {
            incoming,
            outgoing,
            flags: Cell::new(0),
            allowed: Cell::new(false),
            starting: Cell::new(false),
            fast: Cell::new(Instant::now()),
            generation: Cell::new(0),
            serial: Cell::new(0),
            open: Cell::new(None),
            recognized: Cell::new(false),
            data: RefCell::new(VecDeque::new()),
        })
    }

    fn mode(&self, value: u8) {
        let changed = self.flags.replace(value) ^ value;
        if changed & PHONE != 0 {
            self.generation.set(self.generation.get().wrapping_add(1));
        }
        if changed & (PHONE | AWAKE) != 0 {
            self.fast.set(Instant::now() + FAST);
        }
    }

    pub fn inputs(&self) -> bool {
        self.flags.get() & (INPUTS | AWAKE) == INPUTS | AWAKE
    }

    pub fn update(&self, cx: &mut Context<'_>, stop: bool) -> io::Result<bool> {
        if stop {
            self.mode(0);
            return Ok(false);
        }
        for _ in 0..DEPTH {
            if self.data.borrow().len() >= DEPTH {
                return Ok(true);
            }
            match self.incoming.try_recv() {
                Ok(Frame::Mode(flags)) => self.mode(flags),
                Ok(Frame::Data(id, bytes)) if self.open.get() == Some(id) => {
                    self.data.borrow_mut().push_back(Some(bytes));
                }
                Ok(Frame::Close(id)) if self.open.get() == Some(id) => {
                    self.data.borrow_mut().push_back(None);
                }
                Ok(Frame::Recognized(id)) if self.open.get() == Some(id) => {
                    self.recognized.set(true);
                }
                Ok(Frame::Close(_) | Frame::Data(..) | Frame::Recognized(_)) => {} // Previous channel.
                Ok(_) => return Err(ErrorKind::InvalidData.into()),
                Err(TryRecvError::Empty) => return Ok(true),
                Err(TryRecvError::Disconnected) => {
                    self.mode(0);
                    return Ok(false);
                }
            }
        }
        cx.waker().wake_by_ref();
        Ok(true)
    }

    async fn send(&self, frame: Frame) -> io::Result<()> {
        let mut item = Some(frame);
        poll_fn(|_| match self.outgoing.try_send(item.take().unwrap()) {
            Ok(()) => Poll::Ready(Ok(())),
            Err(TrySendError::Disconnected(_)) => Poll::Ready(Err(ErrorKind::BrokenPipe.into())),
            Err(TrySendError::Full(frame)) => {
                item = Some(frame);
                Poll::Pending
            }
        })
        .await
    }

    async fn close(&self) -> io::Result<()> {
        self.data.borrow_mut().clear();
        if let Some(id) = self.open.get() {
            // Do not lose the close if the panel changes state mid-send.
            self.send(Frame::Close(id)).await?;
            self.open.set(None);
            embassy_futures::yield_now().await;
        }
        Ok(())
    }

    async fn transfer(
        &self,
        stack: &Host<'_>,
        channel: L2capChannel<'_, DefaultPacketPool>,
    ) -> io::Result<()> {
        if channel.peer_mtu() < 23 || channel.peer_mps() < 23 {
            return Ok(());
        }
        let chunk = SDU
            .min(channel.peer_mtu() as usize)
            .min(channel.peer_mps() as usize - 2);
        let id = self
            .serial
            .get()
            .checked_add(1)
            .ok_or(ErrorKind::InvalidData)?;
        self.serial.set(id);
        self.send(Frame::Open(id)).await?;
        self.open.set(Some(id));
        let (mut tx, mut rx) = channel.split();
        let to_phone = async {
            loop {
                let item = poll_fn(|cx| {
                    if let Some(item) = self.data.borrow_mut().pop_front() {
                        cx.waker().wake_by_ref();
                        Poll::Ready(item)
                    } else {
                        Poll::Pending
                    }
                })
                .await;
                let Some(data) = item else { return };
                for part in data.chunks(chunk) {
                    if !matches!(
                        with_timeout(Duration::from_secs(3), tx.send(stack, part)).await,
                        Ok(Ok(()))
                    ) {
                        return;
                    }
                }
            }
        };
        let from_phone = async {
            let mut bytes = [0; SDU];
            while let Ok(n @ 1..=SDU) = rx.receive(stack, &mut bytes).await {
                self.send(Frame::Data(id, bytes[..n].to_vec())).await?;
            }
            Ok(())
        };
        match select(to_phone, from_phone).await {
            Either::First(()) => Ok(()),
            Either::Second(r) => r,
        }
    }

    async fn channels(
        &self,
        stack: &Host<'_>,
        link: &Connection<'_, DefaultPacketPool>,
    ) -> io::Result<()> {
        let config = L2capChannelConfig {
            mtu: Some(SDU as u16),
            mps: Some(128),
            ..Default::default()
        };
        // Register once for this link. A request racing with the old
        // channel's close waits in the stack while Base releases it.
        // Only one channel at a time can pass bytes to Phone Control.
        let listener = L2capChannel::listen(stack, link);
        loop {
            // The first channel follows GATT setup. Only a recognized
            // channel earns another window on the same connection.
            let Ok(Ok(channel)) = with_timeout(CHANNEL_WAIT, listener.accept(&config)).await else {
                return Ok(());
            };
            self.recognized.set(false);
            self.transfer(stack, channel).await?;
            self.close().await?;
            if !self.recognized.get() {
                return Ok(());
            }
        }
    }

    async fn interval_changed(&self, fast: bool) {
        loop {
            let deadline = self.fast.get();
            if (Instant::now() < deadline) != fast {
                return;
            }
            if fast {
                Timer::at(deadline).await;
            } else {
                until(|| self.fast.get() != deadline).await;
            }
        }
    }

    async fn advertise(
        &self,
        stack: &Host<'_>,
        address: [u8; 6],
        links: &Shared,
    ) -> io::Result<()> {
        // An empty scan response in the high-level API skips the write.
        // Clear any response left behind by a previous program explicitly.
        stack
            .command(LeSetScanResponseData::new(0, [0; 31]))
            .await
            .map_err(|_| ErrorKind::ConnectionAborted)?;
        let mut announce = true;
        let mut failures = 0;
        loop {
            until(|| self.allowed.get()).await;
            self.starting.set(true);
            let fast = Instant::now() < self.fast.get();
            let interval = beacon_interval(fast, self.flags.get());
            let params = AdvertisementParameters {
                interval_min: interval,
                interval_max: interval,
                ..Default::default()
            };
            let mut peripheral = stack.peripheral();
            let advert = peripheral
                .advertise(
                    &params,
                    Advertisement::ConnectableScannableUndirected {
                        adv_data: &BEACON,
                        scan_data: &[],
                    },
                )
                .await;
            self.starting.set(false);
            if advert.is_err() && links.borrow_mut().refused(0x0a) {
                self.allowed.set(false);
                embassy_futures::yield_now().await;
                continue;
            }
            let advert = advert.map_err(|_| ErrorKind::ConnectionAborted)?;
            if announce {
                self.send(Frame::Address(address)).await?;
                announce = false;
            }
            let Either3::First(connection) = select3(
                advert.accept(),
                self.interval_changed(fast),
                until(|| !self.allowed.get()),
            )
            .await
            else {
                continue;
            };
            let Ok(link) = connection else { continue };
            self.recognized.set(false);
            if link.set_bondable(false).is_err() {
                continue;
            }
            // Some phone stacks initiate MTU exchange and service discovery
            // even for a direct L2CAP connection. Answer them with a fresh
            // empty table, no characteristics, names or persistent state.
            let server = AttributeServer::<NoopRawMutex, DefaultPacketPool, 1, 1>::new(
                AttributeTable::new(),
            );
            let Ok(peer) = link.with_attribute_server(&server) else {
                continue;
            };
            let attend = async {
                let mut asked = false;
                loop {
                    // The phone is central. A slower link can cost several
                    // intervals per key. Ask once and respect its decision.
                    let params = peer.raw().params();
                    if !asked
                        && (params.conn_interval > Duration::from_millis(50)
                            || params.supervision_timeout > Duration::from_secs(4))
                    {
                        asked = true;
                        let faster = RequestedConnParams {
                            min_connection_interval: Duration::from_millis(15),
                            max_connection_interval: Duration::from_millis(30),
                            supervision_timeout: Duration::from_secs(4),
                            ..Default::default()
                        };
                        let _ = peer.raw().update_connection_params(stack, &faster).await;
                    }
                    match peer.next().await {
                        GattConnectionEvent::RequestConnectionParams(request) => {
                            let _ = crate::parameters::answer(stack, request).await;
                        }
                        GattConnectionEvent::Gatt { event } => {
                            if let Ok(reply) = event.accept() {
                                reply.send().await;
                            }
                        }
                        GattConnectionEvent::ConnectionParamsUpdated { .. }
                        | GattConnectionEvent::PhyUpdated { .. }
                        | GattConnectionEvent::DataLengthUpdated { .. } => {}
                        _ => break,
                    }
                }
            };
            if let Either::Second(r) = select(attend, self.channels(stack, peer.raw())).await {
                r?;
            }
            // The phone may have declined our request or changed its
            // parameters later. A missing peer can take this full interval
            // to disappear. Only the phone slot waits for the controller.
            let wait = peer.raw().params().supervision_timeout + Duration::from_secs(1);
            drop(peer);
            self.close().await?;
            // Dropping the host connection orders a disconnect. Do not
            // offer the slot again before the controller confirms it.
            with_timeout(wait, until(|| !links.borrow().phone_link()))
                .await
                .map_err(|_| ErrorKind::TimedOut)?;
            if cooldown(&mut failures, self.recognized.get()) {
                Timer::after_secs(2).await;
            }
        }
    }

    pub async fn run(&self, stack: &Host<'_>, links: &Shared, address: Address) -> io::Result<()> {
        let mut bytes = [0; 6];
        bytes.copy_from_slice(address.addr.raw());
        bytes.reverse();
        loop {
            until(|| self.flags.get() & PHONE != 0).await;
            let generation = self.generation.get();
            links.borrow_mut().permit_remote(true);
            let off = until(|| self.generation.get() != generation);
            let r = select(off, self.advertise(stack, bytes, links)).await;
            self.starting.set(false);
            links.borrow_mut().permit_remote(false);
            if let Either::Second(r) = r {
                return r;
            }
            self.close().await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_and_cooldown_have_bounded_delays() {
        assert_eq!(beacon_interval(true, PHONE), Duration::from_millis(100));
        assert_eq!(
            beacon_interval(false, PHONE | AWAKE),
            Duration::from_millis(250)
        );
        assert_eq!(beacon_interval(false, PHONE), Duration::from_secs(1));
        let mut missed = 0;
        for (known, wait) in [
            (false, false),
            (false, false),
            (true, false),
            (false, false),
            (false, false),
            (false, true),
            (false, false),
        ] {
            assert_eq!(cooldown(&mut missed, known), wait);
        }
    }
}
