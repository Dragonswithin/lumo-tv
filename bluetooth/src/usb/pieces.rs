// SPDX-License-Identifier: GPL-2.0-or-later
//! One advertising report can span three USB transfers. All bytes in
//! its variable part, including a convincing event header, are data.
use super::*;

const STOP: &[u8] = &[14, 4, 1, 12, 32, 0];
const ACCEPTED: &[u8] = &[15, 4, 0, 1, 13, 32];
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

#[test]
fn full_interrupt_packets_deliver_discovery_events_without_a_following_packet() {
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
        let parts = event.chunks(16).collect::<Vec<_>>();
        assert_eq!(feed(&mut events(), &parts), [event.as_slice()]);
        if event.len().is_multiple_of(16) {
            for next in [
                ad(45).as_slice(),
                STOP,
                ACCEPTED,
                CONNECTION,
                COMPLETED,
                DISCONNECT,
            ] {
                let mut input = events();
                let mut got = feed(&mut input, &parts);
                got.extend(feed(&mut input, &[&[0xb7]]));
                got.extend(feed(&mut input, &next.chunks(16).collect::<Vec<_>>()));
                assert_eq!(got, [event.as_slice(), next]);
            }
        }
    }
}

#[test]
fn stray_before_a_real_empty_transfer_cannot_join_the_next_header() {
    let report = ad(32);
    let mut input = events();
    let got = feed(&mut input, &[&report[..16], &report[16..], &[0], &[], STOP]);
    assert_eq!(got, [report.as_slice(), STOP]);
    assert_eq!(input.discarded, 0);
}

#[test]
fn one_byte_remaining_at_the_end_of_an_event_is_payload() {
    let mut report = ad(33);
    report[32] = 0xba;
    let mut input = events();
    let got = feed(
        &mut input,
        &[&report[..16], &report[16..32], &report[32..], STOP],
    );
    assert_eq!(got, [report.as_slice(), STOP]);
}

#[test]
fn a_one_byte_prefix_must_not_turn_the_next_le_event_code_into_a_length() {
    // Reconstruct the eight observed header/length combinations with
    // synthetic reports. Their original contents were never recorded.
    for (prefix, total) in [
        (0, 43),
        (0, 45),
        (0, 46),
        (183, 45),
        (186, 25),
        (186, 46),
        (195, 25),
        (195, 45),
    ] {
        let mut input = events();
        let report = ad(32);
        let next = ad(total - 1);
        let mut got = feed(&mut input, &[&report[..16], &report[16..], &[prefix]]);
        got.extend(feed(&mut input, &next.chunks(16).collect::<Vec<_>>()));
        assert_eq!(got, [report, next]);
        assert_eq!(input.discarded, 0);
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
fn accepted_connection_ends_an_unfinished_scan_report() {
    for size in [32, 36, 45] {
        let mut report = ad(size);
        report[4] = 4;
        let got = feed(
            &mut events(),
            &[
                &report[..16],
                STOP,
                ACCEPTED,
                &CONNECTION[..16],
                &CONNECTION[16..],
            ],
        );
        assert_eq!(got, [STOP, ACCEPTED, CONNECTION]);
    }
}

#[test]
fn short_scan_tail_then_connection_is_still_two_distinct_records() {
    for n in [3, 5, 14, 15] {
        let got = feed(
            &mut events(),
            &[
                &ad(32)[..16],
                &[0; 15][..n],
                &CONNECTION[..16],
                &CONNECTION[16..],
            ],
        );
        assert_eq!(got, [CONNECTION]);
    }
}

#[test]
fn rejection_and_non_advertising_fragments_keep_their_continuation() {
    let mut rejected = ACCEPTED.to_vec();
    rejected[2] = 12;
    let report = ad(32);
    assert_eq!(
        feed(&mut events(), &[&report[..16], &rejected, &report[16..]]),
        [rejected, report]
    );
    assert_eq!(
        feed(
            &mut events(),
            &[&CONNECTION[..16], ACCEPTED, &CONNECTION[16..]]
        ),
        [ACCEPTED, CONNECTION]
    );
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
    for lookalike in [STOP, DISCONNECT, ACCEPTED, &CONNECTION[..16]] {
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
