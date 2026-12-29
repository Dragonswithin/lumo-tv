// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use lumo_base::worker::web_queue::Segment;
use std::time::Duration;

const V: bool = false;
const A: bool = true;

fn record(sound: bool, generation: u32, op: u32, pts: u64, payload: &[u8]) -> Vec<u8> {
    let index = u32::from(sound);
    let mut out = if sound {
        b"LPC2".to_vec()
    } else {
        b"LWT2".to_vec()
    };
    for n in [
        0xfedcba98,
        1,
        2 + index,
        4 + index + generation * 2,
        7 + index,
        op,
        payload.len() as u32,
    ] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    let start = 18_000_000_000 + 5_000_000 * u64::from(generation);
    let times = if op == 1 {
        [start, 0, 0]
    } else if payload.is_empty() {
        [0; 3]
    } else {
        [
            start + pts,
            pts,
            if sound {
                payload.len() as u64 / 4 * 1_000_000 / 48000
            } else {
                41666
            },
        ]
    };
    for t in times {
        out.extend_from_slice(&t.to_le_bytes());
    }
    out.extend_from_slice(payload);
    out
}

fn ctrl(sound: bool, generation: u32, op: u32) -> Vec<u8> {
    record(sound, generation, op, 0, &[])
}

fn video(generation: u32, t: u64) -> Vec<u8> {
    record(
        V,
        generation,
        0x200,
        t,
        b"LWV1\x02\x00\x02\x00\x00\x01\x10\x10\x10\x10\x80\x80",
    )
}

fn audio(generation: u32, t: u64) -> Vec<u8> {
    record(A, generation, 0x200, t, &[1; 1920])
}

struct Test {
    reader: Reader,
    frame: Frame,
}

impl Test {
    fn new() -> Self {
        let permit = Permit::new(9);
        let mut reader = Reader::new(APP, permit);
        let mut page = b"LWE1".as_slice().chain(io::repeat(0));
        let Message::Picture(frame) = reader.read(&mut page, None, || {}).unwrap() else {
            panic!()
        };
        Self { reader, frame }
    }

    fn key(&self, key: u8) {
        assert!(self.reader.permit.key(&Input::Key(key)));
    }

    fn raw(&mut self, mut bytes: Vec<u8>) -> io::Result<()> {
        // A normal non-picture tag terminates a run of controls.
        bytes.extend_from_slice(b"LWB1");
        let mut input = bytes.as_slice();
        let m = self.reader.read(&mut input, Some(&self.frame), || {})?;
        if let Message::Picture(f) = m {
            self.frame = f;
            assert_eq!(input, b"LWB1");
        } else {
            assert!(matches!(m, Message::BackInside(true)) && input.is_empty());
        }
        Ok(())
    }

    fn send(&mut self, data: Vec<u8>) {
        self.raw(data).unwrap();
    }

    fn tick(&self, serial: u32, count: u32) -> Option<Segment> {
        self.reader
            .permit
            .state()
            .unwrap()
            .tick(Some((serial, count)), Instant::now())
            .unwrap()
            .0
    }

    fn rolling(&mut self) -> Segment {
        self.key(b'O');
        self.send(ctrl(A, 0, 1));
        self.send(ctrl(A, 0, 2));
        self.send(audio(0, 0));
        self.send(ctrl(V, 0, 1));
        assert!(self.tick(0, 0).is_none());
        self.send(ctrl(V, 0, 2));
        let seg = self.tick(0, 0).unwrap();
        assert!(!seg.playable(Instant::now()));
        self.send(video(0, 0));
        assert!(self.tick(2, 1).is_none());
        assert!(seg.playable(Instant::now()));
        seg
    }
}

#[test]
fn authorized_preroll_can_open_the_clock_without_waiting_for_picture_two() {
    let mut t = Test::new();
    for stream in [V, A] {
        t.send(ctrl(stream, 0, 1));
        t.send(ctrl(stream, 0, 3));
    }
    t.send(video(0, 0));
    assert!(t.reader.permit.feedback().is_none());
    t.key(b'O');
    t.send(ctrl(A, 0, 2));
    t.send(audio(0, 0));
    assert!(t.tick(0, 0).is_none());
    t.send(ctrl(V, 0, 2));
    assert!(t.frame.video().is_some());
    let seg = t.tick(0, 0).unwrap();
    let preparing = t.reader.permit.feedback().unwrap();
    assert_eq!(&preparing[..5], b"\xffLCK1");
    assert_eq!(
        preparing[5..25]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&s| u32::from_le_bytes(s))
            .collect::<Vec<_>>(),
        [1, 3, 5, 1, 1]
    );
    assert!(seg.next(0, Instant::now()).unwrap().is_none());
    t.tick(2, 1);
    let data = seg.next(0, Instant::now()).unwrap().unwrap();
    seg.accepted(&data, Instant::now()).unwrap();
    seg.next(3_000, Instant::now()).unwrap();
    let clock = t.reader.permit.feedback().unwrap();
    assert_eq!(clock[21], 2);
    assert_eq!(&clock[25..], &3_000u64.to_le_bytes());
    t.send(ctrl(A, 0, 3));
    assert!(t.reader.permit.feedback().is_none());
    seg.pause_at(3000).unwrap();
    t.send(ctrl(V, 0, 3));
    t.send(ctrl(A, 0, 2));
    t.send(ctrl(V, 0, 2));
    let _resume = t.tick(2, 1).unwrap();
    let frozen = t.reader.permit.feedback().unwrap();
    assert_eq!(frozen[17], 2);
    assert_eq!(frozen[21], 1);
    assert_eq!(&frozen[25..], &3_000u64.to_le_bytes());
    t.send(ctrl(A, 0, 4));
    assert!(t.reader.permit.feedback().is_none());
}

#[test]
fn audio_can_start_before_the_initial_paused_picture_arrives() {
    let mut t = Test::new();
    t.key(b'O');
    t.send(ctrl(V, 0, 1));
    t.send(ctrl(V, 0, 3));
    t.send(ctrl(A, 0, 1));
    t.send(ctrl(A, 0, 2));
    t.send(audio(0, 0));
    t.send(video(0, 0));
    assert!(t.frame.video().is_none());
    t.send(ctrl(V, 0, 2));
    assert!(t.frame.video().is_some());
    let grant = t.tick(1, 0).unwrap();
    assert!(!grant.playable(Instant::now()));
    t.tick(2, 1);
    assert!(grant.playable(Instant::now()));
}

#[test]
fn staging_coalesces_overlays_without_authorizing_or_renumbering_the_picture() {
    let mut t = Test::new();
    t.key(b'O');
    for stream in [A, V] {
        t.send(ctrl(stream, 0, 1));
        t.send(ctrl(stream, 0, 2));
    }
    t.send(video(0, 0));
    let permit = t.reader.permit.clone();
    assert!(permit.state().unwrap().stage(&mut t.frame));
    assert_eq!(t.frame.serial(), 2);
    assert!(t.tick(1, 0).is_none());
    t.send(audio(0, 0));
    let s = t.tick(1, 0).unwrap();
    t.send(b"LWO1\0\0\0\0".to_vec());
    assert!(permit.state().unwrap().stage(&mut t.frame));
    assert_eq!(t.frame.serial(), 3);
    assert!(permit.state().unwrap().release().is_none());
    assert!(!s.playable(Instant::now()));
    t.send(ctrl(A, 0, 4));
    assert!(s.interrupted());
    assert!(permit.state().unwrap().release().is_none());
    t.send(b"LWX1".to_vec());
    assert!(!permit.state().unwrap().stage(&mut t.frame));
    assert_eq!(t.frame.serial(), 4);
}

#[test]
fn clock_retries_a_missed_tail_but_never_writes_half_a_record() {
    struct Blocked;
    impl io::Write for Blocked {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(ErrorKind::WouldBlock.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Feedback::default();
    let mut t = Test::new();
    let _segment = t.rolling();
    let now = Instant::now();
    let mut out = vec![];
    let track = t.reader.tracks[1];
    let live = track.feedback(2, 4_000);
    let tail = track.feedback(3, 10_023);
    assert_eq!(&tail[25..], &10_000u64.to_le_bytes());
    writer.send(live, now, &mut Blocked).unwrap();
    writer.send(live, now, &mut out).unwrap();
    writer.send(live, now, &mut out).unwrap();
    assert_eq!(out, live);
    writer.send(tail, now, &mut out).unwrap();
    writer
        .send(tail, now + Duration::from_millis(29), &mut out)
        .unwrap();
    assert_eq!(out.len(), 66);
    writer
        .send(tail, now + Duration::from_millis(30), &mut out)
        .unwrap();
    assert_eq!(out[66..], tail);
    assert!(writer.send(live, now, &mut &mut [0u8; 10][..]).is_err());
}

#[test]
fn leaving_a_paused_or_seeking_player_retires_the_grant() {
    for op in [3, 4] {
        let mut t = Test::new();
        let old = t.rolling();
        t.send(ctrl(V, 0, op));
        if op == 3 {
            old.pause_at(0).unwrap();
        }
        t.send(b"LWX1".to_vec());
        assert!(old.interrupted());
        assert!(t.tick(3, 1).is_none());
        assert!(t.reader.permit.feedback().is_none());
    }
}

#[test]
fn preloaded_picture_cannot_start_output() {
    let mut t = Test::new();
    t.send(ctrl(V, 0, 1));
    t.send(ctrl(V, 0, 3));
    t.send(video(0, 0));
    assert!(t.frame.video().is_none());
    t.send(ctrl(A, 0, 1));
    t.send(ctrl(A, 0, 3));
    assert!(t.tick(0, 0).is_none());
    assert!(t.raw(ctrl(A, 0, 2)).is_err());
}

#[test]
fn seek_cuts_old_track_before_either_new_segment_arrives() {
    let mut t = Test::new();
    let seg = t.rolling();
    let original = t.frame.clone();
    t.send(ctrl(V, 0, 4));
    assert!(seg.interrupted());
    t.send(ctrl(V, 1, 1));
    t.send(ctrl(V, 1, 2));
    t.send(video(1, 0));
    assert!(!t.frame.same_clip(&original));
    t.send(audio(0, 10000)); // still in the other socket
    assert!(t.tick(3, 2).is_none());
    t.send(ctrl(A, 0, 4));
    t.send(ctrl(A, 1, 1));
    t.send(ctrl(A, 1, 2));
    t.send(audio(1, 0));
    let new = t.tick(3, 2).unwrap();
    assert_eq!(new.identity(), (9, 2));
    assert_eq!(new.origin_us(), 18_005_000_000);
    assert!(new.playable(Instant::now()));
    seg.revoke();
    assert!(!new.interrupted());
}

#[test]
fn paused_pcm_is_retained_and_redraws_do_not_open_a_grant() {
    let mut t = Test::new();
    let seg = t.rolling();
    let packet = seg.next(0, Instant::now()).unwrap().unwrap();
    seg.accepted(&packet, Instant::now()).unwrap();
    t.send(ctrl(V, 0, 3));
    t.send(audio(0, 10000));
    t.send(ctrl(A, 0, 3));
    assert!(seg.pause_requested());
    t.send(ctrl(A, 0, 2));
    t.send(ctrl(V, 0, 2));
    assert!(t.tick(2, 1).is_none());
    seg.pause_at(5_000).unwrap();
    let resumed = t.tick(2, 1).unwrap();
    assert!(!resumed.playable(Instant::now()));
    t.send(b"LWO1\0\0\0\0".to_vec());
    assert!(t.tick(3, 1).is_none());
    assert!(!resumed.playable(Instant::now()));
    t.send(video(0, 41666));
    t.tick(4, 2);
    let rest = resumed.next(5000, Instant::now()).unwrap().unwrap();
    assert_eq!(rest.samples().len(), 960);
    resumed.accepted(&rest, Instant::now()).unwrap();
    let next = resumed.next(5000, Instant::now()).unwrap().unwrap();
    assert_eq!(next.running_us(), 10000);
}

#[test]
fn resume_picture_can_arrive_before_audio_restarts() {
    for late_pause in [false, true] {
        let mut t = Test::new();
        let old = t.rolling();
        t.send(ctrl(V, 0, 3));
        old.pause_at(0).unwrap();
        if !late_pause {
            t.send(ctrl(A, 0, 3));
        }
        // Both streams have their own socket. The clock may withhold
        // the second video sample until this first one reaches the TV.
        t.send(ctrl(V, 0, 2));
        t.send(video(0, 41666));
        let permit = t.reader.permit.clone();
        assert!(permit.state().unwrap().stage(&mut t.frame));
        assert!(permit.state().unwrap().release().is_none());
        assert!(t.tick(2, 1).is_none());
        assert!(permit.feedback().is_none());
        if late_pause {
            t.send(ctrl(A, 0, 3));
        }
        t.send(ctrl(A, 0, 2));
        let new = t.tick(2, 1).unwrap();
        assert_eq!(new.identity(), (9, 2));
        assert!(!new.playable(Instant::now()));
        // An old picture cannot start sound. Exchanging the single
        // fresh sample is sufficient, even without another packet.
        t.tick(2, 1);
        assert!(!new.playable(Instant::now()));
        t.tick(3, 2);
        assert!(new.playable(Instant::now()));
    }
}

#[test]
fn interrupted_resume_retires_only_the_unused_first_serial() {
    for early_picture in [false, true] {
        for (prior, seek) in [
            (None, false),
            (None, true),
            (Some(b"LWO1\0\0\0\0".to_vec()), false),
            (Some(video(0, 41666)), false),
        ] {
            let mut t = Test::new();
            let old = t.rolling();
            for stream in [V, A] {
                t.send(ctrl(stream, 0, 3));
            }
            old.pause_at(0).unwrap();
            for stream in [A, V] {
                t.send(ctrl(stream, 0, 2));
            }
            // The worker has reserved serial 3. Interrupt this resume
            // before any exchange, with or without a picture in flight.
            let interrupted = t.tick(2, 1).unwrap();
            if let Some(bytes) = prior {
                t.send(bytes);
                t.reader.stage(&mut t.frame, || {}).unwrap();
            }
            let (generation, pts) = if seek {
                for stream in [A, V] {
                    t.send(ctrl(stream, 0, 4));
                    t.send(ctrl(stream, 1, 1));
                }
                (1, 0)
            } else {
                for stream in [A, V] {
                    t.send(ctrl(stream, 0, 3));
                }
                interrupted.pause_at(0).unwrap();
                (0, 83333)
            };
            t.send(ctrl(V, generation, 2));
            if early_picture {
                t.send(video(generation, pts));
            }
            t.send(ctrl(A, generation, 2));
            if seek {
                t.send(audio(generation, 0));
            }
            let resumed = t.tick(2, 1).unwrap();
            assert_eq!(resumed.identity(), (9, 3));
            assert_eq!(resumed.origin_us() != interrupted.origin_us(), seek);
            if !early_picture {
                t.send(video(generation, pts));
            }
            assert_eq!(t.reader.stage(&mut t.frame, || {}).unwrap(), SYNC_START);
            assert_eq!(t.frame.serial(), 4);
            t.tick(3, 1);
            assert!(!resumed.playable(Instant::now()));
            assert!(resumed.next(0, Instant::now()).unwrap().is_none());
            t.tick(4, 2);
            let pcm = resumed.next(0, Instant::now()).unwrap().unwrap();
            assert_eq!(pcm.samples().len(), 1920);
        }
    }
}

#[test]
fn resume_ignores_an_old_video_sample_in_flight_at_audio_pause() {
    let mut t = Test::new();
    let old = t.rolling();
    t.send(ctrl(A, 0, 3));
    old.pause_at(0).unwrap();
    t.send(video(0, 41666));
    let permit = t.reader.permit.clone();
    assert!(!permit.state().unwrap().stage(&mut t.frame));
    t.send(ctrl(A, 0, 2));
    assert!(t.tick(3, 2).is_none());
    assert!(permit.feedback().is_none());
    t.send(ctrl(V, 0, 3));
    t.send(ctrl(V, 0, 2));
    let new = t.tick(3, 2).unwrap();
    assert!(!new.playable(Instant::now()));
    t.send(video(0, 83333));
    t.tick(4, 3);
    assert!(new.playable(Instant::now()));
}

#[test]
fn second_video_pause_retires_the_staged_resume_before_audio_arrives() {
    let mut t = Test::new();
    let old = t.rolling();
    t.send(ctrl(V, 0, 3));
    old.pause_at(0).unwrap();
    t.send(ctrl(A, 0, 3));
    t.send(ctrl(V, 0, 2));
    t.send(video(0, 41666));
    let permit = t.reader.permit.clone();
    assert!(permit.state().unwrap().stage(&mut t.frame));
    t.send(ctrl(V, 0, 3));
    t.send(ctrl(A, 0, 2));
    assert!(t.tick(2, 1).is_none());
    t.send(ctrl(V, 0, 2));
    let new = t.tick(2, 1).unwrap();
    t.tick(3, 2);
    assert!(!new.playable(Instant::now()));
    assert!(permit.state().unwrap().release().is_none());
    t.send(video(0, 83333));
    t.tick(4, 3);
    assert!(new.playable(Instant::now()));
}

#[test]
fn seek_while_paused_keeps_preroll_muted() {
    let mut t = Test::new();
    let seg = t.rolling();
    t.send(ctrl(A, 0, 3));
    t.send(ctrl(V, 0, 3));
    seg.pause_at(0).unwrap();
    for s in [A, V] {
        t.send(ctrl(s, 0, 4));
        t.send(ctrl(s, 1, 1));
        t.send(ctrl(s, 1, 3));
    }
    t.send(video(1, 0));
    assert!(t.tick(3, 2).is_none());
    for s in [V, A] {
        t.send(ctrl(s, 1, 2));
    }
    t.send(audio(1, 0));
    let new = t.tick(3, 2).unwrap();
    assert!(!new.playable(Instant::now()));
    t.send(video(1, 41666));
    t.tick(4, 3);
    assert!(new.playable(Instant::now()));
}

#[test]
fn mismatched_and_stale_streams_are_rejected_before_allocation() {
    let mut t = Test::new();
    let _ = t.rolling();
    for index in [0, 4, 8, 12, 16, 20, 24, 28, 32, 40, 48] {
        let mut bad = audio(0, 10000);
        bad[index] ^= 0x40;
        assert!(t.raw(bad).is_err(), "offset {index}");
    }
    let mut bad = video(0, 41666);
    bad[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(t.raw(bad).is_err());
    let mut bad = video(0, 41666);
    bad[56..60].copy_from_slice(b"LWK1");
    assert!(t.raw(bad).is_err());
    assert!(t.raw(video(0, 41666)[56..].to_vec()).is_err());
    let mut bad = video(0, 41666);
    bad[64] = 2;
    assert!(t.raw(bad).is_err());
    t.send(ctrl(A, 0, 4));
    assert!(t.raw(ctrl(A, 0, 1)).is_err());
}

#[test]
fn no_media_from_another_app_or_ticket() {
    let permit = Permit::new(3);
    let mut reader = Reader::new("screen", permit);
    assert!(reader.read(&mut &ctrl(V, 0, 1)[..], None, || {}).is_err());
    let mut t = Test::new();
    let seg = t.rolling();
    drop(t);
    assert!(seg.interrupted());
}

#[test]
fn stop_expiry_and_page_change_revoke_immediately() {
    for action in 0..3 {
        let mut t = Test::new();
        let seg = t.rolling();
        match action {
            0 => t.send(ctrl(A, 0, 6)),
            1 => t.send(b"LWX1".to_vec()),
            _ => assert!(!seg.alive(Instant::now() + Duration::from_millis(351))),
        }
        assert!(seg.interrupted());
    }
}

#[test]
fn eos_allows_only_the_committed_tail() {
    let mut t = Test::new();
    let seg = t.rolling();
    let packet = seg.next(0, Instant::now()).unwrap().unwrap();
    seg.accepted(&packet, Instant::now()).unwrap();
    t.send(ctrl(A, 0, 5));
    t.send(ctrl(V, 0, 5));
    t.send(b"LWX1".to_vec());
    t.tick(2, 1);
    assert!(seg.next(10000, Instant::now()).unwrap().is_none());
    assert!(seg.drained());
    assert!(t.raw(audio(0, 10000)).is_err());
}

// playbin can either flush its old sinks or replace them after EOS.
// A fresh pair may retain its group and pipeline, or choose new ones.
fn reopen(mut record: Vec<u8>, pipeline: u32) -> Vec<u8> {
    let index = u32::from(record[1] == b'P');
    let serial = 10 + index;
    for (offset, value) in [(8, pipeline), (12, serial), (16, serial + 2)] {
        record[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    record
}

fn draining() -> (Test, Segment) {
    let mut t = Test::new();
    let seg = t.rolling();
    let packet = seg.next(0, Instant::now()).unwrap().unwrap();
    seg.accepted(&packet, Instant::now()).unwrap();
    for stream in [V, A] {
        t.send(ctrl(stream, 0, 5));
    }
    t.tick(2, 1);
    t.send(b"LWX1".to_vec());
    assert!(seg.next(10000, Instant::now()).unwrap().is_none());
    assert!(seg.drained() && !seg.settled());
    (t, seg)
}

#[test]
fn replay_waits_for_teardown_and_never_reuses_the_previous_ok() {
    for pipeline in [1, 8] {
        let (mut t, old) = draining();
        t.send(reopen(ctrl(A, 1, 1), pipeline));
        t.send(reopen(ctrl(V, 1, 1), pipeline));
        assert!(t.raw(reopen(ctrl(A, 1, 2), pipeline)).is_err());
        assert!(!old.settled());

        let (mut t, old) = draining();
        t.key(b'O');
        for stream in [V, A] {
            t.send(reopen(ctrl(stream, 1, 1), pipeline));
            t.send(reopen(ctrl(stream, 1, 3), pipeline));
        }
        t.send(reopen(video(1, 0), pipeline));
        t.send(reopen(ctrl(V, 1, 2), pipeline));
        t.send(reopen(ctrl(A, 1, 2), pipeline));
        t.send(reopen(audio(1, 0), pipeline));
        assert!(t.tick(3, 1).is_none());
        assert!(old.drained() && !old.settled());
        let mut state = t.reader.permit.state().unwrap();
        assert!(
            state
                .tick(Some((4, 2)), Instant::now() + Duration::from_secs(3))
                .is_err()
        );
    }
}

#[test]
fn replay_needs_a_whole_fresh_pair() {
    let mut t = Test::new();
    let _ = t.rolling();
    t.send(ctrl(V, 0, 5));
    assert!(t.raw(reopen(ctrl(V, 1, 1), 1)).is_err());
    let (mut t, _) = draining();
    t.key(b'O');
    assert!(t.raw(ctrl(A, 1, 1)).is_err());
    t.send(reopen(ctrl(A, 1, 1), 1));
    assert!(t.raw(reopen(ctrl(V, 1, 1), 8)).is_err());
    assert!(t.raw(audio(0, 0)).is_err());
}

#[test]
fn both_old_flushes_count_as_one_replay_boundary() {
    let (mut t, old) = draining();
    t.key(b'O');
    for stream in [A, V] {
        t.send(ctrl(stream, 0, 4));
        t.send(ctrl(stream, 1, 1));
        t.send(ctrl(stream, 1, 2));
    }
    t.send(audio(1, 0));
    t.send(video(1, 0));
    assert!(t.tick(3, 1).is_none());
    assert!(old.drained());
    t.reader.permit.close();
    assert!(old.position_us().is_err());
}

#[test]
fn a_cover_withdraws_sound_before_the_next_draw() {
    let mut t = Test::new();
    assert!(!t.reader.permit.withdraw_if_active());
    let job = t.rolling();
    assert!(t.reader.permit.withdraw_if_active());
    assert!(job.interrupted());
    assert!(job.next(0, Instant::now()).is_err());
    assert!(!t.reader.permit.withdraw_if_active());
    assert!(t.tick(2, 1).is_none());

    let (mut t, old) = draining();
    t.key(b'O');
    t.send(reopen(ctrl(V, 1, 1), 1));
    assert!(t.reader.permit.withdraw_if_active());
    assert!(old.position_us().is_err());
}

#[test]
fn leaving_a_page_before_play_cancels_the_pending_ok() {
    for covered in [false, true] {
        for stream in [V, A] {
            for new_ok in [false, true] {
                let mut t = Test::new();
                t.reader.permit.state().unwrap().fixture_keys(false);
                t.key(b'O');
                // The publisher may prefetch both tracks while its
                // response to Play is still loading.
                for which in [V, A] {
                    t.send(ctrl(which, 0, 1));
                    t.send(ctrl(which, 0, 3));
                }
                t.send(video(0, 0));
                if covered {
                    assert!(!t.reader.permit.withdraw_if_active());
                } else {
                    t.key(b'B');
                }
                assert!(t.tick(0, 0).is_none());
                if new_ok {
                    t.key(b'O');
                }
                let late = t.raw(ctrl(stream, 0, 2));
                assert_eq!(late.is_ok(), new_ok);
                if new_ok {
                    t.send(ctrl(!stream, 0, 2));
                    t.send(audio(0, 0));
                    let segment = t.tick(0, 0).unwrap();
                    assert!(!segment.playable(Instant::now()));
                    t.tick(2, 1);
                    assert!(segment.playable(Instant::now()));
                } else {
                    assert!(t.frame.video().is_none());
                    assert!(t.reader.permit.feedback().is_none());
                }
            }
        }
    }
}

// The publisher may use Back to dismiss only its controls. Returning
// from a player also sends STOP on each sink and removes the video.
fn leaving() -> (Test, Segment) {
    let mut t = Test::new();
    t.reader.permit.state().unwrap().fixture_keys(false);
    let job = t.rolling();
    t.key(b'B');
    (t, job)
}

fn second_movie(t: &mut Test, pipeline: u32) -> io::Result<()> {
    for stream in [V, A] {
        for op in [1, 3] {
            t.raw(reopen(ctrl(stream, 1, op), pipeline))?;
        }
    }
    t.raw(reopen(video(1, 0), pipeline))?;
    t.raw(reopen(ctrl(A, 1, 2), pipeline))?;
    t.raw(reopen(audio(1, 0), pipeline))?;
    t.raw(reopen(ctrl(V, 1, 2), pipeline))
}

#[test]
fn back_can_close_controls_or_retire_a_pair_in_either_order() {
    let (mut t, job) = leaving();
    t.send(b"LWO1\0\0\0\0".to_vec());
    t.send(video(0, 41666));
    assert!(t.tick(4, 2).is_none());
    assert!(job.playable(Instant::now()));

    for order in [
        [0, 1, 2],
        [2, 1, 0],
        [1, 2, 0],
        [0, 2, 1],
        [2, 0, 1],
        [1, 0, 2],
    ] {
        let (mut t, old) = leaving();
        t.send(ctrl(V, 0, 3));
        t.send(ctrl(A, 0, 3));
        for step in order {
            match step {
                0 => t.send(b"LWX1".to_vec()),
                1 => t.send(ctrl(A, 0, 6)),
                _ => t.send(ctrl(V, 0, 6)),
            }
            assert!(old.interrupted());
            assert!(t.reader.permit.feedback().is_none());
            assert!(t.tick(2, 1).is_none());
        }
        assert!(t.tick(3, 1).is_none());
        t.key(b'O');
        second_movie(&mut t, 8).unwrap();
        let next = t.tick(3, 1).unwrap();
        assert!(old.same_visit(&next));
        assert_eq!(next.identity(), (9, 2));
        assert!(!next.playable(Instant::now()));
        assert!(t.tick(4, 2).is_none());
        assert!(next.playable(Instant::now()));
        assert!(old.position_us().is_err());
        assert!(t.raw(audio(0, 10000)).is_err());
    }
}

#[test]
fn leaving_needs_both_stops_a_displayed_page_and_a_fresh_ok() {
    for missing in 0..6 {
        let (mut t, old) = leaving();
        if missing != 0 {
            t.send(ctrl(A, 0, 6));
        }
        if missing != 1 {
            t.send(ctrl(V, 0, 6));
        }
        if missing != 2 {
            t.send(b"LWX1".to_vec());
        }
        t.key(b'O'); // No exchange yet.
        if missing != 3 {
            assert!(t.tick(3, 1).is_none());
        }
        if missing != 4 {
            t.key(b'O');
        }
        let pipeline = if missing == 5 { 1 } else { 8 };
        assert!(second_movie(&mut t, pipeline).is_err());
        assert!(old.interrupted());
    }
}

#[test]
fn back_drops_inflight_samples_and_cannot_outlive_a_visit() {
    let (mut t, old) = leaving();
    t.send(b"LWX1".to_vec());
    t.send(video(0, 41666));
    t.send(audio(0, 10000));
    assert!(t.frame.video().is_none());
    assert!(old.interrupted());
    t.send(ctrl(A, 0, 6));
    t.send(ctrl(V, 0, 6));
    t.tick(3, 1);
    t.key(b'O');
    second_movie(&mut t, 8).unwrap();
    let next = t.tick(3, 1).unwrap();
    t.tick(4, 2);
    assert!(next.playable(Instant::now()));
    let packet = next.next(0, Instant::now()).unwrap().unwrap();
    assert_eq!(packet.running_us(), 0);
    assert!(old.next(0, Instant::now()).is_err());

    let (mut t, _) = leaving();
    t.send(ctrl(V, 0, 6));
    let expired = Instant::now() + Duration::from_secs(3);
    let mut state = t.reader.permit.state().unwrap();
    assert!(state.tick(Some((2, 1)), expired).is_err());
    assert!(state.tick(None, Instant::now()).is_err());
}

#[test]
fn a_cover_or_standalone_stop_cannot_start_a_second_player() {
    for reason in 0..6 {
        let (mut t, old) = leaving();
        match reason {
            0 => t.key(b'R'), // Back only dismissed controls.
            1 => t.reader.permit.close(),
            2 => {
                t.send(ctrl(A, 0, 6));
                assert!(t.reader.permit.withdraw_if_active());
            }
            3 => {
                t.send(ctrl(A, 0, 4)); // STOP after a flushing seek.
            }
            4 => t
                .reader
                .permit
                .state()
                .unwrap()
                .page(b"LWK1", &Message::Keyboard { secret: false })
                .unwrap(),
            _ => {
                let before = Instant::now() - Duration::from_secs(3);
                t.reader
                    .permit
                    .state()
                    .unwrap()
                    .key(&Input::Key(b'B'), before)
                    .unwrap();
            }
        }
        if reason != 2 {
            t.send(ctrl(A, 0, 6));
        }
        t.send(ctrl(V, 0, 6));
        t.send(b"LWX1".to_vec());
        t.tick(3, 1);
        t.key(b'O');
        second_movie(&mut t, 8).unwrap();
        assert!(t.tick(4, 2).is_none());
        assert!(old.interrupted() && old.position_us().is_err());
    }
}

#[test]
fn stopped_replacement_rejects_stale_pipelines_and_mixed_identities() {
    for pipeline in [1, 4, 5, 8] {
        let (mut t, _) = leaving();
        t.send(ctrl(V, 0, 6));
        t.send(ctrl(A, 0, 6));
        t.send(b"LWX1".to_vec());
        t.tick(3, 1);
        t.key(b'O');
        let first = t.raw(reopen(ctrl(A, 1, 1), pipeline));
        if pipeline == 8 {
            first.unwrap();
            assert!(t.raw(reopen(ctrl(V, 1, 1), 7)).is_err());
        } else {
            assert!(first.is_err());
        }
    }
}

#[test]
fn back_before_first_display_retires_both_start_orders() {
    for first in [V, A] {
        for at in ["first", "pair", "job", "picture"] {
            let mut t = Test::new();
            let permit = t.reader.permit.clone();
            permit.state().unwrap().fixture_keys(false);
            t.key(b'O');
            t.send(ctrl(first, 0, 1));
            t.send(ctrl(first, 0, 2));
            if at == "first" {
                t.key(b'B');
            }
            t.send(ctrl(!first, 0, 1));
            t.send(ctrl(!first, 0, 2));
            t.send(audio(0, 0));
            if at == "pair" {
                t.key(b'B');
            }
            let job = t.tick(1, 0);
            assert_eq!(job.is_some(), matches!(at, "job" | "picture"));
            if at == "job" {
                t.key(b'B');
            }
            t.send(video(0, 0));
            let page = if at == "picture" {
                assert_eq!(t.reader.stage(&mut t.frame, || {}).unwrap(), SYNC_START);
                t.key(b'B');
                t.send(b"LWO1\0\0\0\0".to_vec());
                assert!(t.reader.stage(&mut t.frame, || {}).unwrap());
                assert_eq!(t.frame.serial(), 3);
                4
            } else {
                assert!(t.frame.video().is_none());
                2
            };
            t.send(audio(0, 10000));
            t.send(video(0, 41666));
            assert!(t.tick(2, 1).is_none());
            assert!(permit.state().unwrap().release().is_none());
            assert!(permit.feedback().is_none());
            if let Some(old) = job {
                assert!(old.interrupted());
                assert!(old.next(0, Instant::now()).is_err());
            }

            // A loading page with no video has no LWX1. A regular
            // page exchange and both STOPs still precede a fresh OK.
            t.send(ctrl(A, 0, 6));
            if at == "picture" {
                t.send(b"LWX1".to_vec());
            } else {
                t.send(b"LWR1\0\0\0\0\x01\0\x01\0\0\0\0\0".to_vec());
            }
            t.send(ctrl(V, 0, 6));
            assert!(!t.reader.stage(&mut t.frame, || {}).unwrap());
            assert_eq!(t.frame.serial(), page);
            assert!(t.tick(page, 1).is_none());
            t.key(b'O');
            second_movie(&mut t, 8).unwrap();
            let new = t.tick(page, 1).unwrap();
            assert!(!new.playable(Instant::now()));
            t.tick(page + 1, 2);
            assert!(new.playable(Instant::now()));
        }
    }
}

#[test]
fn back_during_resume_can_hide_controls_but_a_new_player_needs_its_own_display() {
    let mut t = Test::new();
    t.reader.permit.state().unwrap().fixture_keys(false);
    let old = t.rolling();
    for stream in [A, V] {
        t.send(ctrl(stream, 0, 3));
    }
    old.pause_at(0).unwrap();
    for stream in [A, V] {
        t.send(ctrl(stream, 0, 2));
    }
    let resumed = t.tick(2, 1).unwrap();
    t.key(b'B');
    t.send(b"LWO1\0\0\0\0".to_vec());
    t.send(video(0, 41666));
    t.tick(4, 2);
    assert!(resumed.playable(Instant::now()));

    t.key(b'B');
    t.send(b"LWX1".to_vec());
    for stream in [A, V] {
        t.send(ctrl(stream, 0, 6));
    }
    t.tick(5, 2);
    t.key(b'O');
    second_movie(&mut t, 8).unwrap();
    let loading = t.tick(5, 2).unwrap();
    t.key(b'B');
    t.tick(6, 3);
    assert!(loading.interrupted());
}

#[test]
fn cancelled_start_still_parses_controls_and_close_for_a_withheld_picture() {
    for preloaded in [false, true] {
        let mut t = Test::new();
        let permit = t.reader.permit.clone();
        permit.state().unwrap().fixture_keys(false);
        t.key(b'O');
        t.send(ctrl(V, 0, 1));
        t.send(ctrl(V, 0, 3));
        if preloaded {
            t.send(video(0, 0));
        }
        t.send(ctrl(A, 0, 1));
        t.send(ctrl(A, 0, 2));
        t.send(audio(0, 0));
        if !preloaded {
            t.send(ctrl(V, 0, 2));
        }
        let job = t.tick(1, 0);
        assert_eq!(job.is_none(), preloaded);
        t.key(b'B');
        if preloaded {
            t.send(ctrl(V, 0, 2));
        } else {
            t.send(video(0, 0));
        }
        // The viewer saw a movie and may send its controls and close.
        // All three records are consumed without a synthetic exchange.
        t.send(b"LWO1\0\0\0\0".to_vec());
        t.send(b"LWO2\x01\0\0\0\0\0\0\0\0\0\0\0".to_vec());
        t.send(b"LWX1".to_vec());
        assert!(t.frame.video().is_none());
        assert!(permit.state().unwrap().release().is_none());
        if let Some(old) = job {
            assert!(old.interrupted());
        }
        t.send(ctrl(V, 0, 6));
        t.send(ctrl(A, 0, 6));
        t.tick(1, 0);
        assert!(permit.cancelling_start());
        t.send(b"LWR1\0\0\0\0\x01\0\x01\0\0\0\0\0".to_vec());
        t.tick(2, 0);
        assert!(!permit.cancelling_start());
        t.key(b'O');
        second_movie(&mut t, 8).unwrap();
        let new = t.tick(2, 0).unwrap();
        assert!(!new.playable(Instant::now()));
        t.tick(3, 1);
        assert!(new.playable(Instant::now()));
    }
}

#[test]
fn controls_for_a_cancelled_start_still_require_a_valid_unclosed_movie() {
    for case in ["no picture", "duplicate", "bad span", "after page"] {
        let mut t = Test::new();
        t.reader.permit.state().unwrap().fixture_keys(false);
        t.key(b'O');
        for stream in [A, V] {
            t.send(ctrl(stream, 0, 1));
            t.send(ctrl(stream, 0, 2));
        }
        t.key(b'B');
        if case != "no picture" {
            t.send(video(0, 0));
        }
        match case {
            "duplicate" => {
                t.send(b"LWX1".to_vec());
                t.send(video(0, 41666));
            }
            "after page" => t.send(b"LWR1\0\0\0\0\x01\0\x01\0\0\0\0\0".to_vec()),
            "bad span" => {
                assert!(
                    t.raw(b"LWO2\x01\0\0\0\xff\xff\0\0\0\0\0\0".to_vec())
                        .is_err()
                );
                continue;
            }
            _ => (),
        }
        assert!(t.raw(b"LWX1".to_vec()).is_err());
    }
}

#[test]
fn back_after_a_paused_seek_can_leave_the_player_without_a_live_job() {
    for return_first in [false, true] {
        let mut t = Test::new();
        let permit = t.reader.permit.clone();
        permit.state().unwrap().fixture_keys(false);
        let old = t.rolling();
        for stream in [A, V] {
            t.send(ctrl(stream, 0, 3));
        }
        old.pause_at(0).unwrap();
        for stream in [V, A] {
            t.send(ctrl(stream, 0, 4));
            t.send(ctrl(stream, 1, 1));
            t.send(ctrl(stream, 1, 3));
        }
        assert!(old.interrupted());
        t.send(video(1, 0));
        assert!(t.tick(3, 2).is_none());
        // Back may hide the controls and leave the paused frame up.
        t.key(b'B');
        t.send(b"LWO1\0\0\0\0".to_vec());
        assert!(!permit.cancelling_start());
        assert!(t.tick(4, 2).is_none());

        t.key(b'B');
        if return_first {
            t.send(b"LWX1".to_vec());
        }
        t.send(ctrl(A, 1, 6));
        t.send(ctrl(V, 1, 6));
        if !return_first {
            t.send(b"LWX1".to_vec());
        }
        assert!(t.frame.video().is_none());
        assert!(!t.reader.stage(&mut t.frame, || {}).unwrap());
        assert_eq!(t.frame.serial(), 5);
        t.tick(5, 2);
        t.key(b'O');
        second_movie(&mut t, 8).unwrap();
        let next = t.tick(5, 2).unwrap();
        assert!(!next.playable(Instant::now()));
        t.tick(6, 3);
        assert!(next.playable(Instant::now()));
    }
}
