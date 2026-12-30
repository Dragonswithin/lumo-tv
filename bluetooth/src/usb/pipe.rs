// SPDX-License-Identifier: GPL-2.0-or-later
//! One endpoint, restored to submission order. Count inactivity only
//! while a fragment or a missing completion holds up this endpoint.
use super::{COUNT, EVENTS, Reader};
use crate::usb::IDLE;
use bt_hci::transport::PacketKind;
use lumo_bluetooth::{diagnostics, wire::Inbox};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::time::Instant;

pub(super) struct Pipe {
    reader: Reader,
    next: u64,
    early: BTreeMap<u64, io::Result<Vec<u8>>>,
    missing: Option<Instant>,
}

pub(super) fn timeout(pipes: &[Pipe; 2], now: Instant) -> i32 {
    pipes
        .iter()
        .flat_map(|p| [p.reader.deadline, p.missing])
        .flatten()
        .min()
        .map_or(-1, |due| {
            due.saturating_duration_since(now)
                .as_nanos()
                .div_ceil(1_000_000)
                .min(100) as i32
        })
}

impl Pipe {
    pub(super) fn new(events: bool) -> Self {
        Self {
            reader: Reader {
                events,
                ..Reader::default()
            },
            next: 0,
            early: BTreeMap::new(),
            missing: None,
        }
    }

    pub(super) fn expire(&mut self, now: Instant, out: &Inbox) -> io::Result<bool> {
        let hole = self.missing.is_some_and(|due| now >= due);
        if hole || self.reader.deadline.is_some_and(|due| now >= due) {
            diagnostics::idle(self.reader.events);
            self.reader.discard()?;
        }
        if hole {
            // Skip the absent positions only. The first buffered read
            // must begin a plausible new record after discard().
            let (order, data) = self.early.pop_first().ok_or(ErrorKind::InvalidData)?;
            self.next = order;
            return self.deliver(order, data, out, now);
        }
        Ok(true)
    }
    pub(super) fn deliver(
        &mut self,
        order: u64,
        mut data: io::Result<Vec<u8>>,
        out: &Inbox,
        now: Instant,
    ) -> io::Result<bool> {
        // An outstanding URB skipped at an idle deadline still belongs
        // to the USB queue. It has been reaped and refilled by the caller.
        if order < self.next {
            return Ok(true);
        }
        if order != self.next {
            // Each endpoint is ordered independently. A late completion
            // may hold up at most a queue's worth of other transfers.
            let depth = if self.reader.events {
                EVENTS
            } else {
                COUNT - EVENTS
            };
            if order - self.next >= depth as u64 || self.early.insert(order, data).is_some() {
                return Err(ErrorKind::InvalidData.into());
            }
            self.missing.get_or_insert(now + IDLE);
            return Ok(true);
        }
        loop {
            // Restore request order first. A longer interrupt completion
            // contains full endpoint packets and possibly one short tail.
            // All pieces share one receipt time. Forward a zero completion
            // once, and leave bulk data and errors whole.
            if let Ok(bytes) = &data
                && self.reader.events
                && bytes.len() > 16
            {
                for part in bytes.chunks(16) {
                    if !self.piece(Ok(part), out, now)? {
                        return Ok(false);
                    }
                }
            } else {
                let piece = match data {
                    Ok(ref bytes) => Ok(bytes.as_slice()),
                    Err(error) => Err(error),
                };
                if !self.piece(piece, out, now)? {
                    return Ok(false);
                }
            }
            self.next += 1;
            let Some(waiting) = self.early.remove(&self.next) else {
                self.missing = (!self.early.is_empty()).then_some(now + IDLE);
                return Ok(true);
            };
            data = waiting;
        }
    }

    fn piece(&mut self, piece: io::Result<&[u8]>, out: &Inbox, now: Instant) -> io::Result<bool> {
        let events = self.reader.events;
        let next = self.reader.receive(piece, now).inspect_err(|_| {
            if !self.reader.bytes.is_empty() {
                diagnostics::partial(events);
            }
        })?;
        let Some(record) = next else { return Ok(true) };
        diagnostics::received(events);
        let kind = if events {
            PacketKind::Event
        } else {
            PacketKind::AclData
        };
        Ok(out.put(Some((kind, record))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_bluetooth::wire;
    use std::time::Duration;

    const STOP: [u8; 6] = [14, 4, 1, 12, 32, 0];
    const ACL: [u8; 9] = [1, 32, 5, 0, 1, 0, 64, 0, 1];

    #[test]
    fn a_long_read_starts_one_partial_deadline_and_bulk_keeps_its_boundary() {
        let (_wire, out) = wire::channel(|_, _| Ok(()));
        let now = Instant::now();
        let mut events = Pipe::new(true);
        let mut first = vec![0; 64];
        // Two 16-byte events then the first 32 bytes of a 45-byte event.
        for (at, size) in [(0, 16), (16, 16), (32, 45)] {
            first[at..at + 4].copy_from_slice(&[62, size - 2, 2, 1]);
            first[at + 12] = size - 14;
        }
        events.deliver(0, Ok(first), &out, now).unwrap();
        assert_eq!(events.reader.bytes.len(), 32);
        assert_eq!(events.reader.deadline, Some(now + IDLE));
        events
            .deliver(1, Ok(STOP.to_vec()), &out, now + IDLE / 2)
            .unwrap();
        assert_eq!(events.reader.deadline, Some(now + IDLE));
        events
            .deliver(2, Ok(vec![0; 13]), &out, now + IDLE / 2)
            .unwrap();
        assert!(events.reader.bytes.is_empty() && events.reader.deadline.is_none());

        let mut acl = Pipe::new(false);
        let mut whole = vec![0; 40];
        whole[..4].copy_from_slice(&[1, 32, 36, 0]);
        acl.deliver(0, Ok(whole), &out, now).unwrap();
        assert!(acl.reader.bytes.is_empty() && acl.reader.deadline.is_none());
        assert_eq!(acl.next, 1);
    }

    #[test]
    fn independent_deadlines_do_not_expire_early_or_extend_on_other_traffic() {
        let (_wire, out) = wire::channel(|_, _| Ok(()));
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut pair = [Pipe::new(true), Pipe::new(false)];
        assert_eq!(timeout(&pair, now), -1);
        let mut first = vec![0; 16];
        first[..3].copy_from_slice(&[62, 43, 2]);
        pair[0].deliver(0, Ok(first), &out, now).unwrap();
        assert_eq!(timeout(&pair, now), 100);
        pair[1]
            .deliver(0, Ok(ACL[..4].to_vec()), &out, at(25))
            .unwrap();
        pair[0].deliver(1, Ok(STOP.to_vec()), &out, at(45)).unwrap();
        pair[0].deliver(2, Ok(vec![]), &out, at(80)).unwrap();
        assert_eq!(timeout(&pair, at(99)), 1);
        assert_eq!(timeout(&pair, at(100)), 0);
        for pipe in &mut pair {
            pipe.expire(at(100), &out).unwrap();
        }
        assert!(pair[0].reader.bytes.is_empty());
        assert_eq!(pair[1].reader.bytes, ACL[..4]);
        assert_eq!(timeout(&pair, at(100)), 25);
        pair[0]
            .deliver(3, Ok(STOP.to_vec()), &out, at(120))
            .unwrap();
        pair[1].expire(at(125), &out).unwrap();
        assert!(pair[1].reader.bytes.is_empty());
        assert_eq!(timeout(&pair, at(125)), -1);
        pair[1].deliver(1, Ok(ACL.to_vec()), &out, at(126)).unwrap();
        assert_eq!(pair[1].reader.discarded, 0);
    }

    #[test]
    fn missing_order_expires_but_an_on_time_completion_preserves_order() {
        let (_wire, out) = wire::channel(|_, _| Ok(()));
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        for (events, bytes) in [(true, STOP.as_slice()), (false, ACL.as_slice())] {
            let mut pipe = Pipe::new(events);
            let send = |p: &mut Pipe, order, ms| {
                assert!(p.deliver(order, Ok(bytes.to_vec()), &out, at(ms)).unwrap());
            };
            send(&mut pipe, 1, 0);
            pipe.expire(at(99), &out).unwrap();
            assert_eq!(pipe.next, 0);
            send(&mut pipe, 0, 99);
            assert!(pipe.early.is_empty() && pipe.missing.is_none());
            assert_eq!(pipe.next, 2);
            send(&mut pipe, 3, 100);
            send(&mut pipe, 4, 199);
            pipe.expire(at(200), &out).unwrap();
            assert_eq!(pipe.next, 5);
            assert!(pipe.early.is_empty() && pipe.missing.is_none());
            // A delayed tail of order 2 must never prefix order 5.
            pipe.deliver(2, Ok(vec![0]), &out, at(201)).unwrap();
            send(&mut pipe, 5, 202);
            assert!(pipe.reader.bytes.is_empty() && pipe.reader.deadline.is_none());
            assert_eq!(pipe.next, 6);
        }
    }
}
