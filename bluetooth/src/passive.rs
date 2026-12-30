// SPDX-License-Identifier: GPL-2.0-or-later
//! One count only. No stack startup, identity reads, bonds, active
//! requests, connections or advertisement payload handling.
use super::{Command, Controller, News, tell};
use bt_hci::ControllerToHostPacket;
use bt_hci::cmd::SyncCmd;
use bt_hci::cmd::controller_baseband::SetEventMask;
use bt_hci::cmd::le::{LeSetEventMask, LeSetScanEnable, LeSetScanParams};
use bt_hci::controller::Controller as _;
use bt_hci::event::{Event, le::LeEvent};
use bt_hci::param::{AddrKind, EventMask, LeEventMask, LeScanKind, ScanningFilterPolicy};
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Timer, with_timeout};
use std::{cell::Cell, future::poll_fn, io, os::unix::net::UnixStream, sync::mpsc, task::Poll};

pub async fn count(
    controller: Controller,
    socket: &UnixStream,
    commands: mpsc::Receiver<Command>,
    links: &crate::clean::Shared,
) -> io::Result<()> {
    let total = Cell::new(0u32);
    let reader = async {
        let mut bytes = [0; 259];
        loop {
            match controller.read(&mut bytes).await {
                Ok(ControllerToHostPacket::Event(packet)) => {
                    if let Ok(Event::Le(LeEvent::LeAdvertisingReport(report))) =
                        Event::try_from(packet)
                    {
                        total.set(total.get().saturating_add(report.reports.len() as u32));
                    }
                }
                Ok(_) => {}
                Err(_) => return Err(io::ErrorKind::ConnectionAborted.into()),
            }
        }
    };
    let listen = async {
        let prepare = async {
            SetEventMask::new(
                EventMask::new()
                    .enable_le_meta(true)
                    .enable_disconnection_complete(true),
            )
            .exec(&controller)
            .await?;
            LeSetEventMask::new(LeEventMask::new().enable_le_adv_report(true))
                .exec(&controller)
                .await?;
            LeSetScanParams::new(
                LeScanKind::Passive,
                bt_hci::param::Duration::from_micros(120000),
                bt_hci::param::Duration::from_micros(30000),
                AddrKind::PUBLIC,
                ScanningFilterPolicy::BasicUnfiltered,
            )
            .exec(&controller)
            .await?;
            LeSetScanEnable::new(true, false).exec(&controller).await
        };
        let started = matches!(
            with_timeout(Duration::from_secs(3), prepare).await,
            Ok(Ok(()))
        );
        if started {
            let cancel = poll_fn(|_| match commands.try_recv() {
                Err(mpsc::TryRecvError::Empty) => Poll::Pending,
                _ => Poll::Ready(()),
            });
            if let Either::Second(failed) = select(
                select(Timer::after_secs(10), cancel),
                crate::clean::listen(&controller, links),
            )
            .await
            {
                return failed;
            }
        }
        let stop = async { LeSetScanEnable::new(false, false).exec(&controller).await };
        if !matches!(with_timeout(Duration::from_secs(2), stop).await, Ok(Ok(()))) || !started {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if !links.borrow().idle() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        tell(socket, News::Count(total.get()))
    };
    match select(reader, listen).await {
        Either::First(result) | Either::Second(result) => result,
    }
}
