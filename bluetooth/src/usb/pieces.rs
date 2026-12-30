// SPDX-License-Identifier: GPL-2.0-or-later
//! One advertising report can span three USB transfers. All bytes in
//! its variable part, including a convincing event header, are data.
use super::*;

const STOP: &[u8] = &[14, 4, 1, 12, 32, 0];
const DISCONNECT: &[u8] = &[5, 4, 0, 1, 0, 19];
const COMPLETED: &[u8] = &[19, 5, 1, 1, 0, 1, 0];
const CONNECTION: &[u8] = &[
    62, 19, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0, 0, 0, 144, 1, 0,
];

fn ad(size: usize) -> Vec<u8> {
    let mut bytes = vec![0; size];
    bytes[..4].copy_from_slice(&[62, (size - 2) as u8, 2, 1]);
    bytes[12] = (size - 14) as u8;
    bytes
}

fn events() -> Reader {
    Reader {
        events: true,
        ..Reader::default()
    }
}

fn feed(input: &mut Reader, parts: &[&[u8]]) -> Vec<Vec<u8>> {
    parts
        .iter()
        .filter_map(|part| input.receive(Ok(part), Instant::now()).unwrap())
        .collect()
}

// Model interrupt IN with no terminating zero-length packet. A full
// 16-byte packet only completes a request when its buffer fills. Split
// completed requests back into endpoint packets for the real reader.
fn request(
    length: usize,
    pending: &mut Vec<u8>,
    reader: &mut Reader,
    bytes: &[u8],
) -> Vec<Vec<u8>> {
    let mut delivered = Vec::new();
    for packet in bytes.chunks(16) {
        pending.extend_from_slice(packet);
        if pending.len() == length || packet.len() < 16 {
            delivered.extend(feed(reader, &pending.chunks(16).collect::<Vec<_>>()));
            pending.clear();
        }
    }
    delivered
}

#[test]
fn longer_requests_can_hold_complete_discovery_events_until_another_packet() {
    use bt_hci::event::le::LeEvent;

    let mut small = ad(16);
    small[13..15].copy_from_slice(&[1, 3]); // Empty complete 16-bit service list.
    let mut response = ad(32);
    response[4] = 4; // Scan response with the HID service.
    response[13..17].copy_from_slice(&[3, 3, 18, 24]);
    // A 48-byte event needs two reports to stay within 31 bytes of
    // advertising data per report. Include both kinds used by discovery.
    let mut pair = ad(26);
    pair[1] = 46;
    pair[3] = 2;
    pair.extend_from_slice(&ad(26)[4..]);
    pair[26] = 4;
    pair[35..39].copy_from_slice(&[3, 3, 18, 24]);
    for event in [small, response, pair, ad(45)] {
        let Ok(Event::Le(LeEvent::LeAdvertisingReport(report))) =
            Event::from_hci_bytes_complete(&event)
        else {
            panic!("invalid discovery fixture")
        };
        assert_eq!(report.reports.len(), if event.len() == 48 { 2 } else { 1 });
        assert!(report.reports.iter().all(|r| r.is_ok()));
        for length in [16, 64, 272] {
            let mut reader = events();
            let mut pending = Vec::new();
            let got = request(length, &mut pending, &mut reader, &event);
            if length == 16 || event.len() == 45 {
                // The 45-byte control has a 13-byte final packet.
                assert_eq!(got, [event.as_slice()]);
            } else {
                assert!(got.is_empty() && pending == event);
                assert!(reader.bytes.is_empty() && reader.deadline.is_none());
                let released = request(length, &mut pending, &mut reader, STOP);
                assert_eq!(released, [event.as_slice(), STOP]);
            }
            assert!(pending.is_empty());
        }
    }
}

#[test]
fn answer_before_silence_is_immediate() {
    let mut r = events();
    assert_eq!(feed(&mut r, &[&ad(45)[..16], STOP]), [STOP]);
    assert_eq!(r.bytes.len(), 16);
}

#[test]
fn answer_between_transfers_preserves_the_report() {
    let bytes = ad(45);
    let got = feed(
        &mut events(),
        &[&bytes[..16], STOP, &bytes[16..32], &bytes[32..]],
    );
    assert_eq!(got, [STOP, &bytes]);
}

#[test]
fn missing_middle_does_not_lose_the_stop_answer() {
    let bytes = ad(45);
    assert_eq!(
        feed(&mut events(), &[&bytes[..16], &bytes[32..], STOP]),
        [STOP]
    );
}

#[test]
fn missing_tail_then_two_short_events_and_a_long_one() {
    let bytes = ad(45);
    let got = feed(
        &mut events(),
        &[
            &bytes[..16],
            &bytes[16..32],
            DISCONNECT,
            COMPLETED,
            &CONNECTION[..16],
            &CONNECTION[16..],
        ],
    );
    assert_eq!(got, [DISCONNECT, COMPLETED, CONNECTION]);
}

#[test]
fn matching_tail_is_data_even_if_it_looks_like_an_event() {
    for lookalike in [STOP, DISCONNECT] {
        for interrupted in [false, true] {
            let mut bytes = ad(16 + lookalike.len());
            bytes[16..].copy_from_slice(lookalike);
            let mut r = events();
            assert!(feed(&mut r, &[&bytes[..16]]).is_empty());
            if interrupted {
                r.receive(Err(ErrorKind::Interrupted.into()), Instant::now())
                    .unwrap();
            }
            assert_eq!(feed(&mut r, &[&bytes[16..]]), [bytes]);
        }
    }
}
