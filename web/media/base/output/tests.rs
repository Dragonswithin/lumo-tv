// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::media::web_queue::Visit;
use lumo_line::cast::media::{Kind, Link, Message};
use std::io::Write;
use std::os::unix::net::UnixStream;

#[derive(Default)]
struct Fake {
    events: Vec<&'static str>,
    now: u64,
    read_at: Option<(bool, Instant)>,
    enabled: bool,
    full: bool,
    rise: Option<u64>,
    fail: Option<&'static str>,
    cancel: Option<(&'static str, Segment)>,
    cast_on_rise: Option<Link>,
    silent_until: i64,
    packets: Vec<(i64, Vec<u8>)>,
    returned: Vec<(Duration, Option<Input>)>,
}

impl Fake {
    fn event(&mut self, name: &'static str) -> Result<()> {
        self.events.push(name);
        if let Some((when, segment)) = &self.cancel
            && *when == name
        {
            segment.request_pause().unwrap();
            self.cancel = None;
        }
        if self.fail == Some(name) {
            return Err(ErrorKind::Other.into());
        }
        if self.fail == Some("EINTR") && name == "start" {
            return Err(ErrorKind::Interrupted.into());
        }
        Ok(())
    }
}

impl Target for Fake {
    type Stream = ();

    fn route(&mut self) -> Duration {
        self.event("route").unwrap();
        Duration::from_millis(37)
    }
    fn done(&mut self, delay: Duration, restore: Option<Input>) {
        assert!(!self.enabled);
        self.returned.push((delay, restore));
        self.events.push("done");
    }
    fn open(&mut self, turn: Turn) -> Result<()> {
        turn.check()?;
        self.now = 0;
        self.silent_until = 0;
        self.event("open")
    }
    fn put(&mut self, _: &(), pcm: &[u8], pts: i64) -> Result<bool> {
        if !self.enabled {
            assert_eq!(pts, self.silent_until);
            assert!(!pcm.is_empty() && pcm.iter().all(|&v| v == 0));
            self.silent_until += pcm.len() as i64 / (48 * 4) * 1000;
            assert!(self.silent_until - self.now as i64 <= PRIME_US as i64);
            self.event("prime")?;
        } else {
            assert!(pts >= self.silent_until);
            self.event("write")?;
            if self.full {
                return Ok(false);
            }
            self.packets.push((pts, pcm.to_owned()));
        }
        Ok(true)
    }
    fn start(&mut self, _: &mut (), turn: Turn) -> Result<()> {
        turn.check()?;
        self.event("start")
    }
    fn gate(&mut self, on: bool) {
        self.enabled = on;
        self.event(if on { "on" } else { "off" }).unwrap();
        if on {
            self.now += self.rise.unwrap_or(165_000);
            if let Some(link) = &mut self.cast_on_rise {
                link.send(&Message::new(1, Kind::Start, 0)).unwrap();
            }
        }
    }
    fn position(&mut self, _: &(), turn: Turn) -> Result<(u64, Instant)> {
        turn.check()?;
        self.event("measure")?;
        let read = self
            .read_at
            .filter(|(on, _)| *on == self.enabled)
            .map_or_else(Instant::now, |(_, at)| at);
        Ok((self.now, read))
    }
    fn stop(&mut self, _: &mut ()) -> Result<()> {
        self.event("stop")
    }
    fn release(&mut self, _: ()) -> Result<()> {
        self.event("release")
    }
}

fn player() -> Player {
    let mut player = Player::new();
    player.select(Some(Input::HDMI_1), None);
    player
}

fn begin() -> (Visit, Segment) {
    let visit = Visit::new(0);
    let segment = visit.begin(1, 0, 1, Instant::now()).unwrap();
    segment.push(0, 100_000, vec![1; 19_200]).unwrap();
    (visit, segment)
}

struct Rig {
    target: Fake,
    slot: Option<Session<()>>,
    player: Player,
}

impl Rig {
    fn new() -> Self {
        Self {
            target: Fake::default(),
            slot: None,
            player: player(),
        }
    }

    fn submit(&mut self, segment: &Segment) {
        jobs(
            &mut self.slot,
            &self.player,
            Some(&mut self.target),
            Some(segment.clone()),
            false,
            false,
        )
        .unwrap();
    }

    fn tick(&mut self, clock: u64) {
        self.target.now = clock;
        follow(&mut self.slot, &self.player, Some(&mut self.target)).unwrap();
    }

    fn start(&mut self, segment: &Segment, serial: u32) {
        assert!(segment.present(serial, serial, Instant::now()).unwrap());
        self.submit(segment);
        self.tick(0);
        self.tick(CLEAR_US);
        assert!(self.target.enabled);
    }
}

#[test]
fn a_real_frame_and_fresh_silence_precede_audible_data() {
    let (_visit, segment) = begin();
    let player = player();
    let mut slot = None;
    let mut target = Fake::default();
    jobs(
        &mut slot,
        &player,
        Some(&mut target),
        Some(segment.clone()),
        false,
        false,
    )
    .unwrap();
    slot.as_mut().unwrap().early = false;
    follow(&mut slot, &player, Some(&mut target)).unwrap();
    assert_eq!(target.events, ["route"]);
    segment.present(1, 1, Instant::now()).unwrap();
    follow(&mut slot, &player, Some(&mut target)).unwrap();
    target.now = CLEAR_US - 1;
    follow(&mut slot, &player, Some(&mut target)).unwrap();
    assert!(target.packets.is_empty() && !target.enabled);
    target.now = CLEAR_US;
    follow(&mut slot, &player, Some(&mut target)).unwrap();
    assert_eq!(target.packets, [(PRIME_US as i64, vec![1; 19_200])]);
    assert!(!segment.primed());
}

#[test]
fn early_clock_needs_pcm_and_only_adds_zeros_behind_a_closed_gate() {
    let visit = Visit::new(0);
    let s = visit.begin(1, 0, 2, Instant::now()).unwrap();
    let mut rig = Rig::new();
    rig.submit(&s);
    rig.slot.as_mut().unwrap().early = true;
    rig.tick(0);
    assert_eq!(rig.target.events, ["route"]);
    assert!(!s.primed());
    s.push(0, 100_000, vec![3; 19_200]).unwrap();
    rig.tick(0);
    assert!(!s.primed());
    assert!(!s.present(1, 1, Instant::now()).unwrap());
    for us in (10_000..=250_000).step_by(10_000) {
        rig.tick(us);
        assert!(!rig.target.enabled && rig.target.packets.is_empty());
        assert_eq!(s.primed(), us >= CLEAR_US);
    }
    assert_eq!(s.clock(Instant::now()).unwrap().age_us, None);
    assert!(rig.target.silent_until > 250_000);
    assert!(!s.present(2, 1, Instant::now()).unwrap());
    rig.tick(260_000);
    assert!(!rig.target.enabled);
    s.present(3, 2, Instant::now()).unwrap();
    rig.slot.as_mut().unwrap().primed = Instant::now() - Duration::from_millis(260);
    rig.tick(270_000);
    let onset = 270_000 + 165_000 + 30_000;
    assert_eq!(rig.target.silent_until, onset);
    assert_eq!(rig.target.packets, [(onset, vec![3; 19_200])]);
    let clock = s.clock(Instant::now()).unwrap();
    assert!(clock.age_us.is_some());
    assert_eq!((clock.state, clock.position_us), (1, 0));
    rig.tick(onset as u64 + 5_000);
    let clock = s.clock(Instant::now()).unwrap();
    assert_eq!((clock.state, clock.position_us), (2, 5_000));
}

#[test]
fn first_picture_handoff_is_fresh_after_pause_then_two_seeks() {
    let (visit, mut s) = begin();
    let mut rig = Rig::new();
    for serial in 1..=4 {
        if serial > 1 {
            let old = s;
            let epoch = u64::from(serial);
            if serial == 2 {
                old.request_pause().unwrap();
                assert!(!old.primed());
                rig.tick(PRIME_US + 10_000);
                assert!(old.paused());
                s = old.resume(epoch, serial, Instant::now()).unwrap();
            } else {
                old.seek().unwrap();
                assert!(!old.primed());
                s = visit
                    .begin(epoch, epoch * 1_000_000, serial, Instant::now())
                    .unwrap();
                s.push(0, 100_000, vec![serial as u8; 19_200]).unwrap();
            }
            assert!(!old.primed() && !s.primed());
        }
        let startup = s.deadline();
        rig.submit(&s);
        rig.slot.as_mut().unwrap().early = true;
        if serial > 1 {
            assert_eq!(rig.target.events.last(), Some(&"release"));
        }
        rig.tick(0);
        rig.tick(CLEAR_US - 1);
        assert!(!s.primed());
        rig.tick(CLEAR_US);
        assert!(s.primed());
        assert!(!rig.target.enabled && !s.playable(Instant::now()));
        assert_eq!(rig.target.packets.len(), serial as usize - 1);
        assert_eq!(s.displayed().unwrap(), None);
        assert_eq!(s.deadline(), startup);
        assert!(s.present(serial, serial, Instant::now()).unwrap());
        let fresh = s.deadline();
        rig.tick(CLEAR_US + 10_000);
        assert!(s.primed() && rig.target.enabled);
        assert_eq!(s.deadline(), fresh);
    }
    assert_eq!(rig.target.packets.len(), 4);
    visit.revoke();
    assert!(!s.primed());
    rig.tick(PRIME_US);
    assert_eq!(rig.target.returned.len(), 1);
}

#[test]
fn first_picture_handoff_cannot_survive_cancellation_or_renew_startup() {
    for cancel in [false, true] {
        let (_owner, s) = begin();
        let mut rig = Rig::new();
        rig.submit(&s);
        rig.slot.as_mut().unwrap().early = true;
        rig.tick(0);
        if cancel {
            rig.target.cancel = Some(("measure", s.clone()));
        }
        rig.tick(CLEAR_US);
        if cancel {
            assert!(s.paused());
        } else {
            assert!(s.primed());
            assert!(!s.alive(s.deadline().unwrap()));
        }
        assert!(!s.primed() && !rig.target.enabled && rig.target.packets.is_empty());
    }
}

#[test]
fn cancellation_survives_each_startup_step_including_an_accepted_write() {
    for event in ["open", "prime", "start", "measure", "on", "write"] {
        let (_visit, s) = begin();
        let mut rig = Rig::new();
        rig.submit(&s);
        s.present(1, 1, Instant::now()).unwrap();
        rig.target.cancel = Some((event, s.clone()));
        rig.tick(0);
        rig.tick(CLEAR_US);
        assert!(s.paused() && !rig.target.enabled, "{event}");
        assert!(rig.target.returned.is_empty());
        assert_eq!(rig.target.packets.len(), usize::from(event == "write"));
        assert_eq!(s.position_us().unwrap(), 0);
        let next = s.resume(2, 2, Instant::now()).unwrap();
        rig.start(&next, 2);
        assert_eq!(rig.target.packets.last().unwrap().1.len(), 19_200);
    }
}

#[test]
fn pause_freezes_before_fade_and_resume_replays_only_the_unheard_suffix() {
    let (_visit, s) = begin();
    s.push(100_000, 100_000, vec![2; 19_200]).unwrap();
    let mut rig = Rig::new();
    rig.start(&s, 1);
    s.request_pause().unwrap();
    assert!(s.pause_requested() && !s.paused());
    assert!(s.resume(2, 2, Instant::now()).is_err());
    rig.tick(PRIME_US + 61_000);
    assert!(
        rig.target
            .events
            .ends_with(&["stop", "off", "measure", "release"])
    );
    assert!(s.paused());
    assert_eq!(s.position_us().unwrap(), 61_000);
    assert_eq!(s.clock(Instant::now()).unwrap().state, 1);
    let next = s.resume(2, 2, Instant::now()).unwrap();
    rig.submit(&next);
    rig.tick(0);
    assert!(!rig.target.enabled && rig.target.returned.is_empty());
    assert!(!next.present(2, 1, Instant::now()).unwrap());
    rig.tick(0);
    assert!(!rig.target.enabled);
    rig.start(&next, 3);
    let clock = next.clock(Instant::now()).unwrap();
    assert_eq!((clock.state, clock.position_us), (1, 61_000));
    assert_eq!(
        rig.target.packets[2..],
        [
            (PRIME_US as i64, vec![1; 39 * 48 * 4]),
            (PRIME_US as i64 + 39_000, vec![2; 19_200]),
        ]
    );
}

#[test]
fn revocation_before_a_job_or_while_priming_never_reaches_the_gate() {
    for before in [false, true] {
        let (visit, s) = begin();
        let mut rig = Rig::new();
        if before {
            visit.revoke();
            rig.submit(&s);
            assert!(rig.target.events.is_empty());
        } else {
            rig.submit(&s);
            rig.slot.as_mut().unwrap().early = true;
            rig.tick(0);
            visit.revoke();
        }
        rig.tick(CLEAR_US);
        assert!(rig.slot.is_none() && !rig.target.events.contains(&"on"));
    }
}

#[test]
fn seek_retires_first_keeps_hdmi_silent_and_only_the_new_pcm_is_submitted() {
    for between in [true, false] {
        let (visit, first) = begin();
        let mut rig = Rig::new();
        rig.start(&first, 1);
        first.seek().unwrap();
        if between {
            rig.tick(PRIME_US + 1_000);
            assert!(!rig.target.enabled);
        }
        let second = visit.begin(2, 9_000_000, 2, Instant::now()).unwrap();
        second.push(0, 100_000, vec![9; 19_200]).unwrap();
        rig.submit(&second);
        rig.submit(&first);
        assert!(rig.target.returned.is_empty() && !rig.target.enabled);
        assert!(rig.target.events.ends_with(&["release"]));
        rig.start(&second, 2);
        assert_eq!(rig.target.packets.len(), 2);
        assert_eq!(rig.target.packets[1], (PRIME_US as i64, vec![9; 19_200]));
        assert_eq!(
            rig.target.events.iter().filter(|e| **e == "route").count(),
            1
        );
        drop(visit);
        rig.tick(PRIME_US);
        assert_eq!(
            rig.target.returned,
            [(Duration::from_millis(37), Some(Input::HDMI_1))]
        );
    }
}

#[test]
fn full_ring_preserves_the_block_and_submitted_end_is_capped_at_a_quarter_second() {
    let (_visit, s) = begin();
    for i in 1..=3 {
        s.push(i * 100_000, 100_000, vec![1 + i as u8; 19_200])
            .unwrap();
    }
    let mut rig = Rig::new();
    rig.target.full = true;
    rig.start(&s, 1);
    assert!(rig.target.packets.is_empty());
    rig.target.full = false;
    rig.tick(PRIME_US);
    assert_eq!(rig.target.packets.len(), 2);
    rig.tick(PRIME_US + 49_999);
    assert_eq!(rig.target.packets.len(), 2);
    rig.tick(PRIME_US + 50_000);
    assert_eq!(rig.target.packets.len(), 3);
    assert_eq!(rig.target.packets[2].1[0], 3);
}

#[test]
fn eos_has_a_measured_end_an_interruptible_tail_and_a_checked_teardown() {
    for cancel in [false, true] {
        let (visit, s) = begin();
        let mut rig = Rig::new();
        s.end().unwrap();
        rig.start(&s, 1);
        rig.tick(PRIME_US + 99_999);
        assert!(!s.drained() && !s.settled());
        rig.tick(PRIME_US + 100_000);
        assert!(s.drained() && !s.settled() && rig.target.enabled);
        if cancel {
            visit.revoke();
        } else {
            rig.slot.as_mut().unwrap().tail = Some(Instant::now() - TAIL);
        }
        rig.tick(PRIME_US + 100_000);
        assert!(!rig.target.enabled);
        assert_eq!(s.settled(), !cancel);
        assert_eq!(rig.target.returned.len(), usize::from(cancel));
        drop(visit);
        rig.tick(0);
        assert_eq!(rig.target.returned.len(), 1);
    }
}

#[test]
fn replay_after_verified_eos_keeps_the_route_but_requires_a_new_frame() {
    let (visit, first) = begin();
    first.end().unwrap();
    let mut rig = Rig::new();
    rig.start(&first, 1);
    rig.tick(PRIME_US + 100_000);
    assert!(first.drained() && !first.settled());
    rig.slot.as_mut().unwrap().tail = Some(Instant::now() - TAIL);
    rig.tick(PRIME_US + 100_000);
    assert!(first.settled() && !rig.target.enabled);
    assert!(rig.target.events.ends_with(&["stop", "off", "release"]));
    let replay = visit.begin(2, 0, 2, Instant::now()).unwrap();
    replay.push(0, 100_000, vec![7; 19_200]).unwrap();
    rig.submit(&replay);
    rig.submit(&first);
    first.revoke();
    assert!(!first.settled() && !replay.primed());
    assert!(!replay.present(2, 1, Instant::now()).unwrap());
    rig.tick(0);
    rig.tick(CLEAR_US);
    assert!(rig.target.returned.is_empty() && !rig.target.enabled);
    assert_eq!(rig.target.packets.len(), 1);
    assert!(replay.present(3, 2, Instant::now()).unwrap());
    if rig.slot.as_ref().unwrap().stream.is_none() {
        rig.tick(0);
    }
    rig.tick(CLEAR_US + 10_000);
    assert!(rig.target.enabled);
    assert_eq!(rig.target.packets[1], (PRIME_US as i64, vec![7; 19_200]));
    assert_eq!(
        rig.target.events.iter().filter(|e| **e == "route").count(),
        1
    );
}

#[test]
fn standby_during_the_tail_or_loss_of_a_live_source_never_restores_the_old_input() {
    for input in [None, Some(Input::ALL[4]), Some(Input::CAST)] {
        let (visit, s) = begin();
        let mut rig = Rig::new();
        s.end().unwrap();
        rig.start(&s, 1);
        if input.is_none() {
            rig.tick(PRIME_US + 100_000);
            assert!(s.drained() && !s.settled());
            jobs(
                &mut rig.slot,
                &rig.player,
                Some(&mut rig.target),
                None,
                false,
                true,
            )
            .unwrap();
        }
        rig.player.select(input, None);
        rig.tick(PRIME_US + 100_000);
        assert!(rig.slot.is_none() && !rig.target.enabled && !s.settled());
        assert_eq!(rig.target.returned, [(Duration::from_millis(37), None)]);
        assert!(visit.begin(2, 0, 2, Instant::now()).is_err());
    }
}

#[test]
fn losing_a_real_display_revokes_queued_audio_and_closes_the_decoder_once() {
    let (_owner, s) = begin();
    s.push(100_000, 100_000, vec![2; 19_200]).unwrap();
    s.push(200_000, 100_000, vec![3; 19_200]).unwrap();
    let mut rig = Rig::new();
    rig.start(&s, 1);
    let expiry = s.deadline().unwrap();
    assert!(s.present(2, 2, expiry).is_err());
    rig.tick(PRIME_US + 50_000);
    rig.submit(&s);
    rig.tick(PRIME_US + 100_000);
    assert_eq!(rig.target.packets.len(), 2);
    assert!(
        rig.target
            .events
            .ends_with(&["stop", "off", "release", "done"])
    );
    assert_eq!(rig.target.returned.len(), 1);
    assert!(rig.slot.is_none() && !rig.target.enabled);
}

#[test]
fn late_amplifier_or_failed_natural_retirement_cannot_authorize_replay() {
    for late in [false, true] {
        let (visit, s) = begin();
        let mut rig = Rig::new();
        s.end().unwrap();
        if late {
            rig.target.rise = Some(PRIME_US - CLEAR_US + 1);
            s.present(1, 1, Instant::now()).unwrap();
            rig.submit(&s);
            rig.tick(0);
            rig.tick(CLEAR_US);
            assert!(rig.target.packets.is_empty());
        } else {
            rig.start(&s, 1);
            rig.tick(PRIME_US + 100_000);
            rig.target.fail = Some("release");
            rig.slot.as_mut().unwrap().tail = Some(Instant::now() - TAIL);
            assert!(follow(&mut rig.slot, &rig.player, Some(&mut rig.target)).is_err());
            assert_eq!(rig.target.returned[0].1, None);
        }
        assert!(!s.settled() && !rig.target.enabled);
        assert!(visit.begin(2, 0, 2, Instant::now()).is_err());
    }
}

#[test]
fn shutdown_failures_never_hand_pins_to_a_successor() {
    for fault in ["stop", "release"] {
        for replace in [false, true] {
            let (visit, s) = begin();
            let mut rig = Rig::new();
            rig.start(&s, 1);
            rig.target.fail = Some(fault);
            if replace {
                s.seek().unwrap();
                let next = visit.begin(2, 4_000_000, 2, Instant::now()).unwrap();
                let step = jobs(
                    &mut rig.slot,
                    &rig.player,
                    Some(&mut rig.target),
                    Some(next.clone()),
                    false,
                    false,
                );
                assert!(step.is_err() && !next.owns_route());
            } else {
                s.request_pause().unwrap();
                let step = follow(&mut rig.slot, &rig.player, Some(&mut rig.target));
                assert!(step.is_err() && !s.paused());
            }
            assert!(rig.slot.is_none() && !rig.target.enabled);
            assert_eq!(rig.target.returned[0].1, None);
            assert_eq!(
                rig.target
                    .events
                    .iter()
                    .filter(|e| **e == "release")
                    .count(),
                1
            );
        }
    }
}

#[test]
fn a_muted_amplifier_still_counts_generated_silence_against_queued_lead() {
    let (_visit, s) = begin();
    s.push(100_000, 100_000, vec![2; 19_200]).unwrap();
    let mut rig = Rig::new();
    rig.target.rise = Some(0);
    rig.start(&s, 1);
    assert!(rig.target.packets.is_empty());
    rig.tick(90_000);
    assert_eq!(rig.target.packets.len(), 1);
    rig.tick(190_000);
    assert_eq!(rig.target.packets.len(), 2);
}

#[test]
fn screen_or_input_barrier_expires_old_authorizations_before_the_job_arrives() {
    let (_visit, s) = begin();
    let mut output = Output::default();
    assert_eq!(output.pause(STALLED), STALLED);
    output.jobs(&player(), None, None, false, true).unwrap();
    assert!(!s.began_after(output.barrier.unwrap()));
    output
        .jobs(&player(), None, Some(s.clone()), false, false)
        .unwrap();
    assert!(!s.owns_route());
    let (_visit, next) = begin();
    assert!(next.began_after(output.barrier.unwrap()));
}

#[test]
fn ordinary_errors_abort_the_grant_and_restore_the_source_once() {
    for fault in ["open", "prime", "start", "EINTR", "measure", "write"] {
        let (_visit, s) = begin();
        let mut rig = Rig::new();
        rig.submit(&s);
        rig.target.fail = Some(fault);
        s.present(1, 1, Instant::now()).unwrap();
        rig.tick(0);
        rig.tick(CLEAR_US);
        assert!(!s.owns_route() && !rig.target.enabled, "{fault}");
        assert_eq!(rig.target.returned.len(), 1);
        assert_eq!(rig.target.returned[0].1, Some(Input::HDMI_1));
    }
}

#[test]
fn a_pending_pause_is_serviced_ahead_of_slow_picture_and_sound_jobs() {
    for before_first_job in [false, true] {
        let (_visit, s) = begin();
        let mut rig = Rig::new();
        if !before_first_job {
            rig.start(&s, 1);
        }
        s.request_pause().unwrap();
        if before_first_job {
            rig.submit(&s);
            rig.tick(0);
        } else {
            jobs(
                &mut rig.slot,
                &rig.player,
                Some(&mut rig.target),
                None,
                false,
                false,
            )
            .unwrap();
        }
        assert!(s.paused() && !rig.target.enabled);
        assert!(rig.target.returned.is_empty());
        assert_eq!(s.position_us().unwrap(), 0);
    }
}

#[test]
fn a_fresh_picture_cannot_renew_a_late_primer_or_playback_clock_read() {
    let limit = Duration::from_micros(MAX_SKEW_US);
    let now = Instant::now();
    assert!(check_read(now - limit + Duration::from_micros(1), now).is_ok());
    assert_eq!(
        check_read(now - limit, now).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
    for early in [false, true] {
        for active in [false, true] {
            let (_visit, s) = begin();
            s.push(100_000, 100_000, vec![2; 19_200]).unwrap();
            s.push(200_000, 100_000, vec![3; 19_200]).unwrap();
            let mut rig = Rig::new();
            rig.submit(&s);
            rig.slot.as_mut().unwrap().early = early;
            s.present(1, 1, Instant::now()).unwrap();
            rig.tick(0);
            if active {
                rig.tick(CLEAR_US);
                assert_eq!(rig.target.packets.len(), 2);
            }
            let clock = if active { PRIME_US + 50_000 } else { CLEAR_US };
            let read = Instant::now() - limit;
            // Align timer and request perfectly. Only the late reply
            // invalidates the observation, even with a new exchange.
            let session = rig.slot.as_mut().unwrap();
            session.primed = read - Duration::from_micros(clock);
            session.advanced = session.primed;
            rig.target.read_at = Some((active, read));
            assert!(s.present(2, 2, Instant::now()).unwrap());
            rig.tick(clock);
            assert!(rig.slot.is_none() && !s.primed() && !rig.target.enabled);
            assert_eq!(rig.target.events.contains(&"on"), active);
            assert_eq!(rig.target.packets.len(), if active { 2 } else { 0 });
        }
    }
}

#[test]
fn a_late_timer_reply_after_amplifier_rise_can_only_expose_generated_silence() {
    let (_visit, s) = begin();
    let mut rig = Rig::new();
    rig.submit(&s);
    s.present(1, 1, Instant::now()).unwrap();
    rig.tick(0);
    rig.target.read_at = Some((true, Instant::now() - Duration::from_micros(MAX_SKEW_US)));
    rig.tick(CLEAR_US);
    assert!(rig.target.events.contains(&"on"));
    assert!(!rig.target.enabled && rig.target.packets.is_empty());
    assert!(!s.owns_route() && rig.slot.is_none());
}

#[test]
fn stale_first_picture_and_clock_lag_regression_or_underflow_fail_closed() {
    let visit = Visit::new(3);
    let old = visit.begin(1, 0, 1, Instant::now() - STALLED).unwrap();
    let mut rig = Rig::new();
    rig.submit(&old);
    assert!(rig.slot.is_none() && !old.owns_route() && rig.target.events.is_empty());

    for fault in ["slow", "regressed", "hungry"] {
        let (_visit, s) = begin();
        let mut rig = Rig::new();
        rig.start(&s, 1);
        match fault {
            "slow" => {
                rig.slot.as_mut().unwrap().primed = Instant::now() - Duration::from_secs(1);
                rig.tick(PRIME_US);
            }
            "regressed" => rig.tick(10_000),
            _ => rig.tick(PRIME_US + 100_001),
        }
        assert!(rig.slot.is_none() && !s.owns_route() && !rig.target.enabled);
    }
}

#[test]
fn queued_and_stale_jobs_cannot_cancel_a_fresh_epoch_or_restore_a_switched_input() {
    let (visit, s) = begin();
    let mut pending = None;
    queue(&mut pending, s.clone());
    s.seek().unwrap();
    let next = visit.begin(2, 0, 2, Instant::now()).unwrap();
    queue(&mut pending, next.clone());
    queue(&mut pending, s);
    queue(&mut pending, next.clone());
    assert_eq!(pending.unwrap().identity(), (0, 2));
    assert!(next.alive(Instant::now()));

    let mut rig = Rig::new();
    next.push(0, 100_000, vec![2; 19_200]).unwrap();
    rig.start(&next, 2);
    next.seek().unwrap();
    let late = visit.begin(3, 0, 3, Instant::now()).unwrap();
    jobs(
        &mut rig.slot,
        &rig.player,
        Some(&mut rig.target),
        None,
        false,
        true,
    )
    .unwrap();
    assert!(!late.owns_route() && !rig.target.enabled);
    assert_eq!(rig.target.returned[0].1, None);
    rig.submit(&late);
    assert!(rig.slot.is_none());
}

#[test]
fn standby_cast_input_screen_off_missing_sound_and_overlapping_owners_are_denied() {
    for input in [None, Some(Input::CAST)] {
        let (_visit, s) = begin();
        let mut rig = Rig::new();
        rig.player.select(input, None);
        rig.submit(&s);
        assert!(rig.target.events.is_empty() && !s.owns_route());
    }
    for conflict in [false, true] {
        let (_visit, s) = begin();
        let mut rig = Rig::new();
        jobs(
            &mut rig.slot,
            &rig.player,
            conflict.then_some(&mut rig.target),
            Some(s.clone()),
            conflict,
            false,
        )
        .unwrap();
        assert!(rig.target.events.is_empty() && !s.owns_route());
    }
    let (_first, one) = begin();
    let (_second, two) = begin();
    let mut rig = Rig::new();
    rig.start(&one, 1);
    rig.submit(&two);
    assert!(!one.owns_route() && !two.owns_route() && !rig.target.enabled);
}

#[test]
fn idle_cast_can_coexist_but_an_unread_or_buffered_partial_start_prevents_open() {
    let (mut sender, file) = UnixStream::pair().unwrap();
    let mut rig = Rig::new();
    rig.player.connect(file, None);
    assert_eq!(source(&rig.player), Some(Input::HDMI_1));
    sender.write_all(&1u32.to_le_bytes()).unwrap();
    assert_eq!(source(&rig.player), None);
    rig.player.follow(false, None);
    assert_eq!(source(&rig.player), None);
    let (_visit, s) = begin();
    rig.submit(&s);
    assert!(rig.target.events.is_empty() && !s.owns_route());
}

#[test]
fn cast_start_beyond_the_read_budget_owns_priority_even_when_away() {
    let (sender, file) = UnixStream::pair().unwrap();
    let mut link = Link::new(sender).unwrap();
    let mut rig = Rig::new();
    rig.player.connect(file, None);
    for _ in 0..PER_LOOK {
        link.send(&Message::new(1, Kind::Stop, 0)).unwrap();
    }
    link.send(&Message::new(2, Kind::Start, 0)).unwrap();
    rig.player.follow(false, None);
    assert!(rig.player.movie.is_none());
    assert_eq!(source(&rig.player), None);
    let (_visit, s) = begin();
    rig.submit(&s);
    assert!(rig.target.events.is_empty() && !s.owns_route());
    rig.player.follow(false, None);
    assert!(rig.player.movie.is_some());
    assert_eq!(source(&rig.player), None);
    link.send(&Message::new(2, Kind::Stop, 0)).unwrap();
    rig.player.follow(false, None);
    assert_eq!(source(&rig.player), Some(Input::HDMI_1));
}

#[test]
fn cast_request_during_rise_blocks_every_web_packet_and_is_not_consumed() {
    let (sender, file) = UnixStream::pair().unwrap();
    let mut rig = Rig::new();
    rig.player.connect(file, None);
    rig.target.cast_on_rise = Some(Link::new(sender).unwrap());
    let (_visit, s) = begin();
    rig.submit(&s);
    s.present(1, 1, Instant::now()).unwrap();
    rig.tick(0);
    rig.tick(CLEAR_US);
    assert!(!s.owns_route() && !rig.target.enabled && rig.target.packets.is_empty());
    rig.player.follow(false, None);
    assert!(rig.player.movie.is_some());
}
