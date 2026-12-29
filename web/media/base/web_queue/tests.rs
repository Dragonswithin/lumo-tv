// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;

fn samples(start: usize, count: usize) -> Vec<u8> {
    (start..start + count)
        .flat_map(|n| (n as u32).to_le_bytes())
        .collect()
}

fn open(now: Instant) -> (Visit, Segment) {
    let owner = Visit::new(0);
    let segment = owner.begin(1, 42_000, 2, now).unwrap();
    (owner, segment)
}

fn deliver(segment: &Segment, position: u64, now: Instant) -> Packet {
    let packet = segment.next(position, now).unwrap().unwrap();
    segment.accepted(&packet, now).unwrap();
    packet
}

#[test]
fn feedback_dates_the_measurement_and_holds_the_exact_nonzero_resume_base() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    let us = |n| now + Duration::from_micros(n);
    assert_eq!(
        s.clock(now).unwrap(),
        Clock {
            state: 1,
            position_us: 0,
            age_us: None
        }
    );
    s.push(0, 100_000, samples(0, 4800)).unwrap();
    s.present(2, 1, now).unwrap();
    let block = s.next_at(0, us(1_000), us(1_100)).unwrap().unwrap();
    s.accepted(&block, us(1_300)).unwrap();
    assert!(s.next_at(0, us(1_000), us(1_500)).unwrap().is_none());
    assert_eq!(
        s.clock(us(2_000)).unwrap(),
        Clock {
            state: 1,
            position_us: 0,
            age_us: Some(1_000)
        }
    );
    assert!(s.next_at(13_000, us(14_000), us(14_100)).unwrap().is_none());
    assert_eq!(
        s.clock(us(15_000)).unwrap(),
        Clock {
            state: 2,
            position_us: 13_000,
            age_us: Some(1_000)
        }
    );
    assert_eq!(s.clock(us(29_000)).unwrap().age_us, Some(15_000));
    s.request_pause().unwrap();
    assert_eq!(s.clock(us(30_000)).unwrap().state, 1);
    s.freeze(30_000, Some(us(31_000))).unwrap();
    assert_eq!(
        s.clock(us(131_000)).unwrap(),
        Clock {
            state: 1,
            position_us: 30_000,
            age_us: Some(100_000)
        }
    );
    let next = s.resume(2, 3, us(150_000)).unwrap();
    assert!(s.clock(us(151_000)).is_err());
    assert_eq!(
        next.clock(us(151_000)).unwrap(),
        Clock {
            state: 1,
            position_us: 30_000,
            age_us: None
        }
    );
    next.present(3, 2, us(160_000)).unwrap();
    deliver(&next, 30_000, us(170_000));
    assert_eq!(next.clock(us(172_000)).unwrap().state, 1);
    assert!(next.next(30_001, us(180_000)).unwrap().is_none());
    assert_eq!(next.clock(us(182_000)).unwrap().state, 2);
    next.seek().unwrap();
    assert!(next.clock(us(183_000)).is_err());
}

#[test]
fn feedback_clamps_a_late_end_observation_without_restamping_settlement() {
    let now = Instant::now();
    let (owner, s) = open(now);
    s.push(0, 21_333, samples(0, 1024)).unwrap();
    s.end().unwrap();
    s.present(2, 1, now).unwrap();
    deliver(&s, 0, now);
    let done = now + Duration::from_millis(30);
    assert!(s.next(30_000, done).unwrap().is_none());
    assert!(s.drained() && !s.settled());
    assert_eq!(
        s.clock(done).unwrap(),
        Clock {
            state: 3,
            position_us: 21_333,
            age_us: Some(0)
        }
    );
    s.settle();
    assert_eq!(
        s.clock(done + FRESH).unwrap(),
        Clock {
            state: 3,
            position_us: 21_333,
            age_us: Some(350_000)
        }
    );
    let next = owner.begin(2, 5_000_000, 3, done + FRESH).unwrap();
    assert_eq!(
        next.clock(done + FRESH).unwrap(),
        Clock {
            state: 1,
            position_us: 0,
            age_us: None
        }
    );
    owner.revoke();
    assert!(next.clock(done + FRESH).is_err());
}

#[test]
fn end_of_input_does_not_extend_the_last_display_deadline() {
    let now = Instant::now();
    for late in [false, true] {
        let (_owner, s) = open(now);
        s.push(0, 100_000, samples(0, 4800)).unwrap();
        s.end().unwrap();
        s.present(2, 1, now).unwrap();
        deliver(&s, 0, now);
        let last = now + FRESH - Duration::from_micros(u64::from(!late));
        if late {
            assert!(s.clock(last).is_err());
            assert!(s.next(100_000, last).is_err());
        } else {
            assert!(s.next(100_000, last).unwrap().is_none());
            assert_eq!(s.clock(last).unwrap().state, 3);
        }
    }
}

#[test]
fn new_visit_does_not_reuse_handles_even_with_the_same_ticket_and_content() {
    let now = Instant::now();
    let (old, a) = open(now);
    let (_owner, b) = open(now);
    assert_eq!(a.identity(), (0, 1));
    assert!(!a.same_visit(&b));
    assert_eq!(b.origin_us(), 42_000);
    for s in [&a, &b] {
        s.push(0, 125, samples(0, 6)).unwrap();
        s.present(2, 1, now).unwrap();
    }
    let old_packet = a.next(0, now).unwrap().unwrap();
    assert!(b.accepted(&old_packet, now).is_err());
    drop(old);
    assert!(!a.alive(now));
    assert!(a.accepted(&old_packet, now).is_err());
    assert!(a.push(125, 125, samples(6, 6)).is_err());
    assert!(a.present(3, 2, now).is_err());
    assert_eq!(deliver(&b, 0, now).samples(), samples(0, 6));
}

#[test]
fn first_picture_needs_real_progress_and_late_receipts_cannot_renew_it() {
    let now = Instant::now();
    let (owner, s) = open(now);
    assert!(s.alive(now));
    assert_eq!(s.deadline(), Some(now + FIRST));
    s.push(0, 125, samples(0, 6)).unwrap();
    assert!(s.next(0, now).unwrap().is_none());
    assert!(!s.present(1, 1, now).unwrap());
    assert!(!s.playable(now));
    let first = now + Duration::from_millis(10);
    assert!(s.present(2, 2, first).unwrap());
    let last = first + Duration::from_millis(100);
    assert!(s.present(3, 3, last).unwrap());
    assert!(!s.present(3, 4, last + Duration::from_millis(10)).unwrap());
    assert!(!s.present(4, 3, last + Duration::from_millis(20)).unwrap());
    assert_eq!(s.displayed().unwrap(), Some((first, last)));
    assert_eq!(s.deadline(), Some(last + FRESH));
    assert!(s.playable(last + FRESH - Duration::from_nanos(1)));
    assert!(s.present(5, 5, last + FRESH).is_err());
    assert!(!s.alive(last));
    assert!(s.deadline().is_none());
    assert!(owner.begin(2, 0, 6, last).is_err());
}

#[test]
fn startup_expiry_cannot_be_extended_by_audio_or_a_first_late_exchange() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    s.push(0, 125, samples(0, 6)).unwrap();
    assert!(s.present(2, 1, now + FIRST).is_err());
    assert!(!s.playable(now));
    let (_owner, s) = open(now);
    assert!(s.present(2, 1, now).unwrap());
    assert!(!s.playable(now));
    assert!(s.next(0, now + FRESH).is_err());
    assert!(s.push(0, 125, samples(0, 6)).is_err());
}

#[test]
fn full_output_does_not_skip_and_accepted_data_counts_against_memory_until_heard() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    s.present(2, 1, now).unwrap();
    for n in 0..10 {
        s.push(n * 100_000, 100_000, samples(n as usize * 4800, 4800))
            .unwrap();
    }
    let offered = s.next(0, now).unwrap().unwrap();
    let retry = deliver(&s, 0, now);
    assert_eq!(offered.samples(), retry.samples());
    assert_eq!(retry.running_us(), 0);
    assert!(s.accepted(&offered, now).is_err());
    assert_eq!(deliver(&s, 0, now).running_us(), 100_000);
    assert!(s.next(49_999, now).unwrap().is_none());
    assert_eq!(deliver(&s, 50_000, now).running_us(), 200_000);
    assert_eq!(s.current().unwrap().audio.bytes, MAX_BYTES);
    assert!(s.next(100_000, now).unwrap().is_none());
    assert_eq!(s.current().unwrap().audio.bytes, MAX_BYTES - MAX_PACKET);
    s.push(1_000_000, 100_000, samples(48_000, 4800)).unwrap();
    assert!(s.push(1_100_000, 20, vec![0; 4]).is_err());
    assert!(!s.alive(now));
}

#[test]
fn tiny_packet_count_is_bounded_separately() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    for i in 0..MAX_BLOCKS {
        s.push(i as u64 * 125, 125, samples(i * 6, 6)).unwrap();
    }
    assert!(s.push(MAX_BLOCKS as u64 * 125, 125, samples(0, 6)).is_err());
    assert!(!s.alive(now));
}

#[test]
fn repeated_pause_replays_only_the_unheard_tail_after_a_new_sample() {
    let now = Instant::now();
    let (_owner, mut s) = open(now);
    for i in 0..4 {
        s.push(i * 100_000, 100_000, samples(i as usize * 4800, 4800))
            .unwrap();
    }
    s.end().unwrap();
    s.present(2, 1, now).unwrap();
    deliver(&s, 0, now);
    deliver(&s, 0, now);
    for (n, freeze) in [25_001, 33_333, 125_000, 187_500].into_iter().enumerate() {
        let first = first_unheard(freeze) as usize;
        let old = s.clone();
        let epoch = 2 + n as u64;
        old.request_pause().unwrap();
        assert!(!old.alive(now));
        assert!(old.next(freeze, now).is_err());
        assert!(old.resume(epoch, 3 + n as u32, now).is_err());
        old.pause_at(freeze).unwrap();
        let resume = now + Duration::from_secs((n + 1) as u64 * 15);
        let serial = 3 + 2 * n as u32;
        s = old.resume(epoch, serial, resume).unwrap();
        assert!(old.same_visit(&s));
        assert_eq!(s.position_us().unwrap(), freeze);
        assert!(old.seek().is_err());
        assert!(old.push(400_000, 20, samples(0, 1)).is_err());
        assert!(!s.present(serial, 1 + n as u32, resume).unwrap());
        assert!(s.next(freeze, resume).unwrap().is_none());
        assert!(s.present(serial + 1, 2 + n as u32, resume).unwrap());
        let replay = deliver(&s, freeze, resume);
        assert_eq!(replay.running_us(), micros(first as u64).unwrap());
        assert_eq!(replay.samples(), samples(first, 4800 - first % 4800));
        while let Some(packet) = s.next(freeze, resume).unwrap() {
            s.accepted(&packet, resume).unwrap();
        }
    }
}

#[test]
fn seeking_from_a_pause_discards_the_entire_previous_epoch() {
    let now = Instant::now();
    let (owner, mut s) = open(now);
    s.push(0, 125, samples(0, 6)).unwrap();
    s.present(2, 1, now).unwrap();
    let packet = deliver(&s, 0, now);
    s.request_pause().unwrap();
    s.pause_at(0).unwrap();
    for epoch in 2..=50 {
        let old = s.clone();
        old.seek().unwrap();
        assert!(owner.begin(epoch + 1, 0, 3, now).is_err());
        assert!(owner.begin(epoch, 0, epoch as u32, now).is_err());
        s = owner
            .begin(epoch, epoch * 1_000_000, epoch as u32 + 1, now)
            .unwrap();
        assert!(s.next(0, now).unwrap().is_none());
        assert!(old.end().is_err());
        assert!(old.request_pause().is_err());
        assert!(s.accepted(&packet, now).is_err());
        assert_eq!(s.position_us().unwrap(), 0);
        s.present(epoch as u32 + 1, epoch as u32, now).unwrap();
        s.push(0, 125, samples(epoch as usize, 6)).unwrap();
        assert_eq!(deliver(&s, 0, now).samples(), samples(epoch as usize, 6));
    }
    owner.revoke();
    assert!(!s.alive(now));
    assert!(s.seek().is_err());
}

#[test]
fn gaps_are_silent_and_end_requires_the_actual_clock_to_drain() {
    let now = Instant::now();
    let (owner, s) = open(now);
    s.present(2, 1, now).unwrap();
    s.push(21_333, 125, samples(12, 6)).unwrap();
    s.gap(21_458, 250, 12).unwrap();
    s.push(21_708, 125, samples(18, 6)).unwrap();
    s.end().unwrap();
    let first = deliver(&s, 0, now);
    assert_eq!(first.running_us(), 21_333);
    assert_eq!(first.samples(), samples(12, 6));
    assert_eq!(deliver(&s, 0, now).samples(), [0; 48]);
    assert_eq!(deliver(&s, 0, now).samples(), samples(18, 6));
    assert!(!s.drained());
    assert!(s.next(21_832, now).unwrap().is_none());
    assert!(!s.drained());
    assert!(s.next(21_833, now).unwrap().is_none());
    assert!(s.drained());
    assert!(!s.playable(now));
    assert!(owner.begin(2, 0, 3, now).is_ok());
}

#[test]
fn clipped_first_boundary_keeps_every_audible_pair_and_carries_only_one_correction() {
    let now = Instant::now();
    for shift in [-1i64, 1] {
        let (_owner, s) = open(now);
        s.present(2, 1, now).unwrap();
        let first = 385;
        s.push(0, 8020, samples(0, first)).unwrap();
        for i in 0..8 {
            let start = first + i * 1024;
            let wire = (start as u64).checked_add_signed(shift).unwrap();
            s.push(micros(wire).unwrap(), 21_333, samples(start, 1024))
                .unwrap();
        }
        let mut output = Vec::new();
        while let Some(packet) = s.next(0, now).unwrap() {
            assert_eq!(
                packet.running_us(),
                micros(output.len() as u64 / 4).unwrap()
            );
            output.extend_from_slice(packet.samples());
            s.accepted(&packet, now).unwrap();
        }
        assert_eq!(output, samples(0, first + 8 * 1024));
        assert!(
            s.push(
                micros((first + 8 * 1024) as u64).unwrap(),
                125,
                samples(0, 6)
            )
            .is_err()
        );
    }
}

#[test]
fn cumulative_timestamps_cross_the_32_bit_multiplication_limit_without_drift() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    s.present(2, 1, now).unwrap();
    let mut pairs = 0;
    for i in 0..36_000 {
        let length = 1024 + i % 3;
        let at = micros(pairs).unwrap();
        let rounded = (length * 125 + 3) / 6;
        s.gap(at, rounded, length as usize).unwrap();
        assert_eq!(deliver(&s, at, now).running_us(), at);
        pairs += length;
    }
    assert!(pairs * 125 > u64::from(u32::MAX));
    s.end().unwrap();
    assert!(s.next(micros(pairs).unwrap(), now).unwrap().is_none());
    assert!(s.drained());
}

#[test]
fn invalid_lengths_time_overflow_and_discontinuities_close_only_the_current_visit() {
    let now = Instant::now();
    for (at, duration, bytes) in [
        (125, 0, 0),
        (125, 20, 3),
        (125, 20, MAX_PACKET + 4),
        (125, 1, 4),
        (125, u64::MAX, 4),
        (u64::MAX, 20, 4),
        (0, 20, 4),
        (127, 20, 4),
        (200, 20, 4),
    ] {
        let (_owner, s) = open(now);
        s.push(0, 125, samples(0, 6)).unwrap();
        assert!(s.push(at, duration, vec![0; bytes]).is_err());
        assert!(!s.alive(now));
    }
    assert!(micros(u64::MAX).is_err());
    let owner = Visit::new(1);
    assert!(owner.begin(0, 0, 1, now).is_err());
    let s = owner.begin(1, u64::MAX, 1, now).unwrap();
    assert!(s.push(0, 125, samples(0, 6)).is_err());
    let (_owner, s) = open(now);
    assert!(s.gap(0, 20, usize::MAX).is_err());
    let (_owner, s) = open(now);
    assert!(s.push(100_001, 20, vec![0; 4]).is_err());
}

#[test]
fn bad_clock_or_duplicate_end_cannot_leave_a_playable_prefix() {
    let now = Instant::now();
    for bad in 0..4 {
        let (_owner, s) = open(now);
        s.present(2, 1, now).unwrap();
        s.push(0, 125, samples(0, 6)).unwrap();
        deliver(&s, 0, now);
        match bad {
            0 => assert!(s.next(126, now).is_err()),
            1 => {
                s.next(50, now).unwrap();
                assert!(s.next(49, now).is_err());
            }
            2 => {
                s.end().unwrap();
                assert!(s.end().is_err());
            }
            _ => {
                s.end().unwrap();
                assert!(s.push(125, 125, samples(0, 6)).is_err());
            }
        }
        assert!(!s.alive(now));
    }
}

#[test]
fn pause_overtaking_an_in_flight_write_keeps_the_correct_tail() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    s.present(2, 1, now).unwrap();
    s.push(0, 10_000, samples(0, 480)).unwrap();
    let packet = s.next(0, now).unwrap().unwrap();
    s.request_pause().unwrap();
    assert!(s.interrupted() && s.pause_requested());
    assert_eq!(
        s.accepted(&packet, now).unwrap_err().kind(),
        ErrorKind::Interrupted
    );
    assert!(!s.playable(now));
    s.pause_at(2_500).unwrap();
    assert!(!s.pause_requested());
    assert!(s.accepted(&packet, now).is_err());
    let resumed = s.resume(2, 3, now).unwrap();
    assert!(resumed.present(3, 2, now).unwrap());
    resumed.push(10_000, 10_000, samples(480, 480)).unwrap();
    assert_eq!(deliver(&resumed, 2500, now).samples(), samples(120, 360));
    assert_eq!(deliver(&resumed, 2500, now).samples(), samples(480, 480));
}

#[test]
fn caught_up_resume_needs_new_pcm_as_well_as_a_new_displayed_sample() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    s.present(2, 1, now).unwrap();
    s.push(0, 125, samples(0, 6)).unwrap();
    deliver(&s, 0, now);
    s.request_pause().unwrap();
    assert!(s.deadline().is_none());
    s.pause_at(125).unwrap();
    let resumed = s.resume(2, 3, now).unwrap();
    resumed.present(3, 2, now).unwrap();
    assert!(!resumed.playable(now));
    assert!(resumed.next(125, now).unwrap().is_none());
    resumed.push(125, 125, samples(6, 6)).unwrap();
    assert!(resumed.playable(now));
    assert_eq!(deliver(&resumed, 125, now).samples(), samples(6, 6));
}

#[test]
fn a_held_sample_cannot_reopen_the_route_even_after_an_old_flip_arrives() {
    let now = Instant::now();
    let (_owner, s) = open(now);
    s.present(2, 1, now).unwrap();
    s.push(0, 125, samples(0, 6)).unwrap();
    s.request_pause().unwrap();
    s.pause_at(0).unwrap();
    let later = now + Duration::from_secs(300);
    let resumed = s.resume(2, 5, later).unwrap();
    assert!(!resumed.present(4, 2, later).unwrap()); // Late, before the fence.
    assert!(!resumed.present(5, 2, later).unwrap()); // Redrew that same sample.
    assert!(!resumed.present(5, 3, later).unwrap()); // Repeated serial.
    assert!(!resumed.present(6, 3, later).unwrap());
    assert!(!resumed.playable(later));
    assert!(resumed.present(7, 3, later + FIRST).is_err());
    assert!(!resumed.alive(later));
}

#[test]
fn revocation_reaches_the_worker_even_if_the_queue_is_temporarily_busy() {
    let now = Instant::now();
    for action in 0..4 {
        let (owner, s) = open(now);
        let guard = s.current().unwrap();
        std::thread::scope(|scope| {
            let interrupt = scope.spawn(|| match action {
                0 => owner.revoke(),
                1 => s.request_pause().unwrap(),
                2 => s.revoke(),
                _ => s.seek().unwrap(),
            });
            let until = Instant::now() + Duration::from_secs(2);
            while !s.interrupted() && Instant::now() < until {
                std::thread::yield_now();
            }
            let already_stopped = s.interrupted();
            drop(guard);
            interrupt.join().unwrap();
            assert!(already_stopped);
        });
        assert!(!s.alive(now));
    }
}

#[test]
fn a_worker_error_targets_only_the_current_segment() {
    let now = Instant::now();
    let (owner, old) = open(now);
    old.seek().unwrap();
    let live = owner.begin(2, 80_000_000, 3, now).unwrap();
    old.revoke();
    assert!(live.alive(now));
    live.present(3, 1, now).unwrap();
    live.gap(0, 125, 6).unwrap();
    assert!(live.playable(now));
    live.revoke();
    assert!(live.interrupted());
    assert!(!live.playable(now));
    assert!(owner.begin(3, 0, 4, now).is_err());
}

#[test]
fn expired_grants_cannot_be_paused_or_sought_into_a_fresh_epoch() {
    let start = Instant::now() - FIRST;
    for action in 0..2 {
        let (owner, s) = open(start);
        if action == 0 {
            assert!(s.request_pause().is_err());
            assert!(s.pause_at(0).is_err());
        } else {
            assert!(s.seek().is_err());
        }
        assert!(owner.begin(2, 0, 3, Instant::now()).is_err());
    }
}
