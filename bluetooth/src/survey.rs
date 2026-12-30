// SPDX-License-Identifier: GPL-2.0-or-later
//! The real list of saved identities never goes to the menu. A search
//! gets temporary numbers which stay fixed while new devices arrive.
use super::Host;
use bt_hci::param::LeAdvEventKind;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use lumo_line::radio::{Device, Kind, Link, NEARBY, SAVED};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::poll_fn;
use std::pin::Pin;
use std::task::{Context, Poll};
use trouble_host::prelude::*;

#[derive(Clone)]
pub struct Peer {
    pub address: Address,
    pub offered: bool,
    pub device: Device,
    complete: bool,
}

impl Peer {
    fn new(address: Address) -> Self {
        Self {
            address,
            offered: false,
            complete: false,
            device: Device {
                slot: 0,
                name: String::new(),
                kind: Kind::Unknown,
                battery: None,
                link: Link::Nearby,
            },
        }
    }

    fn read(address: Address, mut ad: &[u8]) -> Option<Self> {
        let mut peer = Self::new(address);
        while let Some((&len, rest)) = ad.split_first() {
            if len == 0 {
                break;
            }
            let (item, more) = rest.split_at_checked(len as usize)?;
            ad = more;
            match item {
                [2 | 3, values @ ..] => {
                    peer.offered |= values.as_chunks::<2>().0.contains(&[0x12, 0x18])
                }
                [tag @ (8 | 9), label @ ..] => {
                    if let Ok(value) = std::str::from_utf8(label) {
                        peer.label(lumo_line::radio::label(value), *tag == 9);
                    }
                }
                [0x19, a, b] => {
                    peer.device.kind = match u16::from_le_bytes([*a, *b]) {
                        0x03c1 => Kind::Keyboard,
                        0x03c2 => Kind::Mouse,
                        0x03c3 | 0x03c4 => Kind::Controller,
                        0x0180 => Kind::Remote,
                        _ => Kind::Unknown,
                    }
                }
                _ => {}
            }
        }
        peer.offered |= peer.device.kind != Kind::Unknown;
        Some(peer)
    }

    // Fill in a missing name or replace a shortened name with a complete
    // one. Repeated announcements must not flash between two labels.
    fn label(&mut self, name: String, complete: bool) {
        if !name.is_empty() && (self.device.name.is_empty() || complete && !self.complete) {
            self.device.name = name;
            self.complete = complete;
        }
    }

    fn merge(&mut self, more: Self) {
        self.label(more.device.name, more.complete);
        self.offered |= more.offered;
        if self.device.kind == Kind::Unknown {
            self.device.kind = more.device.kind;
        }
    }
}

pub fn add(list: &mut Vec<Peer>, mut peer: Peer) {
    if let Some(other) = list.iter_mut().find(|other| other.address == peer.address) {
        other.merge(peer);
        return;
    }
    let Some(slot) =
        (SAVED..SAVED + NEARBY).find(|&i| list.iter().all(|other| other.device.slot != i as u8))
    else {
        return;
    };
    peer.device.slot = slot as u8;
    list.push(peer);
}

// Give a waking accessory one search period at the usual reconnect
// cadence. A failed automatic attempt must not renew this period.
pub struct Reconnect(Option<Timer>);

impl Reconnect {
    pub fn recent() -> Self {
        Self(Some(Timer::after_secs(30)))
    }

    pub fn pace(&mut self, cx: &mut Context<'_>, search: Option<Instant>) -> Pace {
        if let Some(due) = search {
            Pace::Search(due)
        } else if let Some(timer) = &mut self.0
            && Pin::new(timer).poll(cx).is_pending()
        {
            Pace::Recent
        } else {
            self.0 = None;
            Pace::Quiet
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pace {
    // The deadline identifies this search, even across a quick Stop/Find.
    Search(Instant),
    Recent,
    Quiet,
}

impl Pace {
    fn config(self) -> ScanConfig<'static> {
        // Leave at least one quarter for other radio work. Only an explicit
        // search asks for scan responses. Background reconnects just listen.
        let (interval, window) = match self {
            Self::Search(_) => (120_000, 90_000),
            Self::Recent => (120_000, 30_000),
            Self::Quiet => (640_000, 10_625), // 17 controller ticks of 625 us
        };
        ScanConfig {
            active: matches!(self, Self::Search(_)),
            interval: Duration::from_micros(interval),
            window: Duration::from_micros(window),
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Reports {
    found: Vec<Peer>,
    // Keep just enough connectable advertisements to join a later scan
    // response, including across interrupt transfers. Nothing goes to disk.
    recent: VecDeque<Peer>,
}

impl Reports {
    fn hear(&mut self, active: bool, kind: LeAdvEventKind, address: Address, data: &[u8]) {
        let peer = match kind {
            LeAdvEventKind::AdvInd | LeAdvEventKind::ScanRsp if active => {
                let Some(peer) = Peer::read(address, data) else {
                    return;
                };
                if let Some(other) = self.recent.iter_mut().find(|p| p.address == address) {
                    other.merge(peer);
                    other.clone()
                } else {
                    // A response alone does not prove the sender accepts connections.
                    if matches!(kind, LeAdvEventKind::ScanRsp) {
                        return;
                    }
                    if self.recent.len() == 32 {
                        self.recent.pop_front();
                    }
                    self.recent.push_back(peer.clone());
                    peer
                }
            }
            // A directed wake-up may have no data. Only a previously saved
            // identity can use it. Passive scanning never needs device names.
            LeAdvEventKind::AdvInd | LeAdvEventKind::AdvDirectInd => Peer::new(address),
            _ => return,
        };
        if let Some(other) = self.found.iter_mut().find(|p| p.address == address) {
            other.merge(peer);
        } else if self.found.len() < 32 {
            self.found.push(peer);
        }
    }
}

#[derive(Default)]
pub struct Survey {
    current: Cell<Option<Pace>>,
    pub listening: Cell<u16>,
    reports: RefCell<Reports>,
}

impl Survey {
    pub fn take(&self, search: Option<Instant>) -> Vec<Peer> {
        // Commands and controller events can arrive in the same turn. Never
        // offer a result queued before a new Search, even during scan.stop().
        let current = match self.current.get() {
            Some(Pace::Search(due)) => search == Some(due),
            Some(_) => search.is_none(),
            None => false,
        };
        if current {
            std::mem::take(&mut self.reports.borrow_mut().found)
        } else {
            self.reports.take();
            Vec::new()
        }
    }

    pub async fn listen(&self, stack: &Host<'_>, wanted: &Cell<Option<Pace>>, pace: Pace) -> bool {
        let mut central = stack.central();
        let mut scanner = Scanner::new(&mut central);
        let config = pace.config();
        self.current.set(Some(pace));
        let scan = match with_timeout(Duration::from_secs(5), scanner.scan(&config)).await {
            Ok(Ok(scan)) => scan,
            result => {
                if result.is_err() {
                    crate::diagnostics::failed(lumo_line::radio::end::Reason::TimeLimit);
                }
                self.current.set(None);
                return false;
            }
        };
        // Report the configured listening share per mille only after
        // the controller has confirmed that it is scanning.
        let interval = config.interval.as_micros();
        self.listening
            .set(((config.window.as_micros() * 1000 + interval / 2) / interval) as u16);
        poll_fn(|_| {
            if wanted.get() == Some(pace) {
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
        self.current.set(None);
        self.reports.take();
        // Stay out of discovery immediately, but the radio can still
        // be listening. Keep the original command alive for the retry.
        if with_timeout(Duration::from_millis(4250), scan.stop())
            .await
            .is_err()
        {
            crate::diagnostics::failed(lumo_line::radio::end::Reason::TimeLimit);
            return false;
        }
        self.listening.set(0);
        true
    }
}

impl EventHandler for Survey {
    fn on_adv_reports(&self, reports: LeAdvReportsIter<'_>) {
        let Some(pace) = self.current.get() else {
            return;
        };
        let mut pending = self.reports.borrow_mut();
        for ad in reports.flatten() {
            pending.hear(
                matches!(pace, Pace::Search(_)),
                ad.event_kind,
                Address::new(ad.addr_kind, ad.addr),
                ad.data,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LeAdvEventKind::*;
    use std::task::Waker;

    fn address(i: u8) -> Address {
        Address::random([i, 0, 0, 0, 0, 0xc0])
    }

    fn identify(ad: &[u8]) -> Option<Device> {
        Peer::read(address(1), ad)
            .filter(|p| p.offered)
            .map(|p| p.device)
    }

    #[test]
    fn only_input_advertisements_are_offered_and_labels_stay_on_one_line() {
        assert!(identify(&[]).is_none());
        assert!(identify(&[2, 1, 6, 3, 3, 15, 24]).is_none());
        assert!(identify(&[3, 3, 18, 24, 3, 9, 32]).is_none());
        let item = identify(&[3, 3, 18, 24, 4, 9, b'X', b'\n', b'Y']).unwrap();
        assert!(item.kind == Kind::Unknown && item.name == "XY");
        assert!(identify(&[3, 25, 0xc4, 3]).unwrap().kind == Kind::Controller);
    }

    #[test]
    fn search_slots_stay_stable_through_duplicates_and_a_full_list() {
        let mut found = Vec::new();
        for i in 0..=NEARBY {
            let peer = Peer::read(address(i as u8 + 1), &[3, 25, 0xc2, 3]).unwrap();
            add(&mut found, peer.clone());
            add(&mut found, peer);
        }
        assert_eq!(found.len(), NEARBY);
        assert!(
            found
                .iter()
                .enumerate()
                .all(|(i, p)| p.device.slot as usize == SAVED + i)
        );
    }

    #[test]
    fn responses_enrich_only_the_matching_connectable_ad_in_this_search() {
        let survey = Survey::default();
        let due = Instant::from_secs(30);
        survey.current.set(Some(Pace::Search(due)));
        let mut list = Vec::new();
        let collect = |list: &mut Vec<Peer>, kind, n, bytes: &[u8]| {
            survey
                .reports
                .borrow_mut()
                .hear(true, kind, address(n), bytes);
            for peer in survey.take(Some(due)).into_iter().filter(|p| p.offered) {
                add(list, peer);
            }
        };
        let mouse = [3, 25, 0xc2, 3];
        let hid = [3, 3, 18, 24];
        collect(&mut list, AdvInd, 1, &[2, 8, b'M']);
        collect(&mut list, AdvScanInd, 2, &hid);
        collect(&mut list, ScanRsp, 2, &mouse);
        collect(&mut list, AdvDirectInd, 3, &[]);
        collect(&mut list, ScanRsp, 3, &hid);
        assert!(list.is_empty());
        collect(&mut list, ScanRsp, 1, &mouse);
        assert!(list[0].device.name == "M" && list[0].device.kind == Kind::Mouse);
        collect(&mut list, AdvInd, 4, &hid);
        assert!(list[1].device.name.is_empty());
        collect(&mut list, ScanRsp, 4, &[2, 9, b'X']);
        collect(&mut list, ScanRsp, 1, &[3, 9, b'M', b'1']);
        collect(&mut list, AdvInd, 1, &[2, 8, b'M']);
        assert_eq!(list.len(), 2);
        assert!(list[0].device.name == "M1" && list[0].device.slot == SAVED as u8);
        assert!(list[1].device.name == "X");
        survey
            .reports
            .borrow_mut()
            .hear(true, AdvInd, address(1), &hid);
        let next = Instant::from_secs(31);
        assert!(survey.take(Some(next)).is_empty());
        survey.current.set(Some(Pace::Search(next)));
        survey
            .reports
            .borrow_mut()
            .hear(true, ScanRsp, address(1), &hid);
        assert!(survey.take(Some(next)).is_empty());
    }

    // Model the scan window, not link quality. A one-second beacon and
    // 120 ms scans can miss each other forever at the old 30 ms window.
    #[test]
    fn the_search_window_catches_a_one_second_beacon_within_five_seconds() {
        let catches = |pace: Pace| {
            let config = pace.config();
            let (window, period) = (config.window.as_millis(), config.interval.as_millis());
            (0..1000).all(|phase| (phase..5000).step_by(1000).any(|ms| ms % period < window))
        };
        assert!(!catches(Pace::Recent));
        assert!(catches(Pace::Search(Instant::now())));
    }

    #[test]
    fn only_manual_search_sends_requests_and_a_late_reconnect_listens_less() {
        let mut cx = Context::from_waker(Waker::noop());
        let mut reconnect = Reconnect::recent();
        let ticks = |pace: Pace| {
            let c = pace.config();
            let units = |d: Duration| {
                bt_hci::param::Duration::<625>::from_micros(d.as_micros()).as_micros()
            };
            (c.active, units(c.interval), units(c.window))
        };
        let due = Instant::now() + Duration::from_secs(30);
        assert_eq!(
            ticks(reconnect.pace(&mut cx, None)),
            (false, 120_000, 30_000)
        );
        assert_eq!(
            ticks(reconnect.pace(&mut cx, Some(due))),
            (true, 120_000, 90_000)
        );
        reconnect.0 = Some(Timer::at(Instant::now()));
        // An Embassy timer always yields once before signalling expiry.
        let _ = reconnect.pace(&mut cx, None);
        assert_eq!(
            ticks(reconnect.pace(&mut cx, None)),
            (false, 640_000, 10_625)
        );
        assert_eq!(
            ticks(reconnect.pace(&mut cx, Some(due))),
            (true, 120_000, 90_000)
        );
        let mut reports = Reports::default();
        for kind in [AdvInd, AdvDirectInd, ScanRsp] {
            reports.hear(false, kind, address(1), &[3, 3, 18, 24, 2, 9, b'X']);
        }
        assert!(reports.recent.is_empty());
        assert_eq!(reports.found.len(), 1);
        assert!(
            reports
                .found
                .iter()
                .all(|p| !p.offered && p.device.name.is_empty())
        );
    }
}
