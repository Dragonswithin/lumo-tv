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
