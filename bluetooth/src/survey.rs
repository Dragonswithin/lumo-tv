// SPDX-License-Identifier: GPL-2.0-or-later
//! The real list of saved identities never goes to the menu. A search
//! gets temporary numbers which stay fixed while new devices arrive.
use super::Host;
use bt_hci::param::LeAdvEventKind;
use embassy_time::{Duration, with_timeout};
use lumo_line::radio::{Device, Kind, Link, NEARBY, SAVED};
use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::task::Poll;
use trouble_host::prelude::*;

#[derive(Clone)]
pub struct Peer {
    pub address: Address,
    pub offered: bool,
    pub device: Device,
}

pub fn add(list: &mut Vec<Peer>, mut peer: Peer) {
    if list.len() >= NEARBY || list.iter().any(|other| other.address == peer.address) {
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

fn identify(mut ad: &[u8]) -> Option<Device> {
    let mut name = String::new();
    let mut kind = Kind::Unknown;
    let mut hid = false;
    while let Some((&len, rest)) = ad.split_first() {
        if len == 0 {
            break;
        }
        let (item, more) = rest.split_at_checked(len as usize)?;
        ad = more;
        match item {
            [2 | 3, values @ ..] => hid |= values.as_chunks::<2>().0.contains(&[0x12, 0x18]),
            [8 | 9, label @ ..] => {
                if let Ok(value) = std::str::from_utf8(label) {
                    name = value
                        .chars()
                        .filter(|c| {
                            !c.is_control()
                                && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                        })
                        .take(48)
                        .collect();
                }
            }
            [0x19, a, b] => {
                kind = match u16::from_le_bytes([*a, *b]) {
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
    (hid || kind != Kind::Unknown).then_some(Device {
        slot: 0,
        name,
        kind,
        battery: None,
        link: Link::Nearby,
    })
}

#[derive(Default)]
pub struct Survey(RefCell<Vec<Peer>>);
impl Survey {
    pub fn take(&self) -> Vec<Peer> {
        self.0.take()
    }
}
impl EventHandler for Survey {
    fn on_adv_reports(&self, reports: LeAdvReportsIter<'_>) {
        let mut found = self.0.borrow_mut();
        for ad in reports.flatten() {
            if found.len() >= 32 {
                break;
            }
            if matches!(
                ad.event_kind,
                LeAdvEventKind::AdvInd | LeAdvEventKind::AdvDirectInd
            ) {
                // A directed wake-up may have no data at all. Only a
                // previously paired identity can use such an advertisement.
                let device = identify(ad.data);
                found.push(Peer {
                    address: Address::new(ad.addr_kind, ad.addr),
                    offered: device.is_some(),
                    device: device.unwrap_or(Device {
                        slot: 0,
                        name: String::new(),
                        kind: Kind::Unknown,
                        battery: None,
                        link: Link::Nearby,
                    }),
                });
            }
        }
    }
}

pub async fn listen(stack: &Host<'_>, wanted: &Cell<bool>) -> bool {
    let mut central = stack.central();
    let mut scanner = Scanner::new(&mut central);
    let config = ScanConfig {
        active: false,
        interval: Duration::from_millis(120),
        window: Duration::from_millis(30),
        ..Default::default()
    };
    let Ok(Ok(scan)) = with_timeout(Duration::from_secs(3), scanner.scan(&config)).await else {
        return false;
    };
    poll_fn(|_| {
        if wanted.get() {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    with_timeout(Duration::from_secs(2), scan.stop())
        .await
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let peer = Peer {
                address: Address::random([(i + 1) as u8, 0, 0, 0, 0, 0xc0]),
                offered: true,
                device: identify(&[3, 25, 0xc2, 3]).unwrap(),
            };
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
}
