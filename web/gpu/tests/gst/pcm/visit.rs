// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab only. One explicit OK for one generated clip. A second key or
//! loss of the visit revokes the permission outside the read backlog.
use super::{Input, Message};
use lumo_base::worker::{Job, WebPcm};
use lumo_line::web::Frame;
use std::io::{Error, ErrorKind, Read, Result};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

// Only the separately selected offline Litefin fixture uses a longer path.
const KEYS: &[u8] = b"O";
const FRESH: Duration = Duration::from_millis(350);

pub struct Permission {
    step: AtomicUsize,
    armed: AtomicBool,
    received: AtomicBool,
    pcm: Arc<WebPcm>,
}

impl Permission {
    pub fn new(ticket: u64) -> Arc<Self> {
        Arc::new(Self {
            step: AtomicUsize::new(0),
            armed: AtomicBool::new(false),
            received: AtomicBool::new(false),
            // This lab permits exactly one playback generation per visit.
            pcm: WebPcm::new(ticket, 1),
        })
    }

    pub fn key(&self, key: &Input) {
        let step = self.step.load(Ordering::Relaxed);
        if matches!(key, Input::Key(code) if KEYS.get(step) == Some(code)) {
            self.step.store(step + 1, Ordering::Relaxed);
            if step + 1 == KEYS.len() {
                self.armed.store(true, Ordering::Release);
            }
            return;
        }
        if KEYS.len() > 1 || self.armed.load(Ordering::Acquire) {
            self.close();
        }
    }

    pub fn close(&self) {
        self.pcm.revoke();
    }
}

#[derive(Default)]
pub struct Display {
    flips: u32,
    progress: Option<Instant>,
    sent: bool,
}

impl Display {
    pub fn deadline(&self, permit: &Permission) -> Option<Instant> {
        self.progress
            .filter(|_| permit.pcm.active())
            .map(|last| last + FRESH)
    }

    // Crashing or stalling the renderer cannot leave working audio
    // behind a blank page. Redrawing an overlay is not movie progress.
    pub fn update(&mut self, permit: &Permission, visible: Option<u32>, jobs: &Sender<Job>) {
        self.update_at(permit, visible, jobs, Instant::now());
    }

    fn update_at(
        &mut self,
        permit: &Permission,
        visible: Option<u32>,
        jobs: &Sender<Job>,
        now: Instant,
    ) {
        if !permit.armed.load(Ordering::Acquire) {
            // An older picture on the same visit cannot authorize playback.
            self.flips = visible.unwrap_or(self.flips);
            return;
        }
        if !permit.pcm.active() {
            return;
        }
        let Some(count) = visible else {
            return permit.close();
        };
        // A reset belongs to another renderer. A visit cannot restart it.
        if count < self.flips {
            return permit.close();
        }
        if count > self.flips {
            self.flips = count;
            self.progress = Some(now);
        }
        let Some(last) = self.progress else { return };
        // Audio arriving late cannot renew the lifetime of a stalled picture.
        if now.saturating_duration_since(last) >= FRESH {
            return permit.close();
        }
        if !self.sent && permit.received.load(Ordering::Acquire) {
            if jobs.send(Job::WebPcm(permit.pcm.clone())).is_err() {
                return permit.close();
            }
            self.sent = true;
        }
    }
}

#[derive(Default)]
struct Timeline {
    sequence: Option<u32>,
    pairs: u64,
    ended: bool,
}

fn invalid() -> Error {
    ErrorKind::InvalidData.into()
}

impl Timeline {
    // Check the known clip independently of the sandbox and the plugin.
    // A regular Web visit has no such record type or sound route.
    fn block(&mut self, source: &mut impl Read) -> Result<Option<(u64, Vec<u8>)>> {
        let mut fields = [0; 36];
        source.read_exact(&mut fields)?;
        let word = |i: usize| u32::from_le_bytes(fields[i..i + 4].try_into().unwrap());
        let time = |i: usize| u64::from_le_bytes(fields[i..i + 8].try_into().unwrap());
        let (seq, flags, bytes) = (word(0), word(4), word(8) as usize);
        let (pts, running, duration) = (time(12), time(20), time(28));
        if self.ended || seq == 0 || self.sequence.is_some_and(|prev| seq != prev) {
            return Err(invalid());
        }
        if flags == 4 {
            // A clipped end may include one final silent stereo pair.
            if bytes != 0
                || pts | running | duration != 0
                || !(576000..=576001).contains(&self.pairs)
            {
                return Err(invalid());
            }
            self.ended = true;
            return Ok(None);
        }
        let pairs = bytes as u64 / 4;
        if !bytes.is_multiple_of(4)
            || !(1..=4800).contains(&pairs)
            || self.pairs + pairs > 576001
            || flags != if self.sequence.is_none() { 2 } else { 0 }
            || running.abs_diff(self.pairs * 1_000_000 / 48000) > 1
            || pts.abs_diff(running + 21333) > 1
            || duration != pairs * 1_000_000 / 48000
        {
            return Err(invalid());
        }
        let mut data = vec![0; bytes];
        source.read_exact(&mut data)?;
        for (i, pair) in data.as_chunks::<4>().0.iter().enumerate() {
            let samples = self.pairs + i as u64;
            let second = samples / 48000;
            // AAC has some ringing around each 125 ms chirp. Allow 25 ms
            // on either side. Elsewhere allow only rounding noise.
            let cue = (22800..31200).contains(&(samples % 48000));
            for (channel, &sample) in pair.as_chunks::<2>().0.iter().enumerate() {
                let cap = if cue && channel as u64 == second % 2 {
                    64
                } else {
                    4
                };
                if i16::from_le_bytes(sample).unsigned_abs() > cap {
                    return Err(invalid());
                }
            }
        }
        self.sequence = Some(seq);
        self.pairs += pairs;
        Ok(Some((running, data)))
    }
}

pub struct Trial {
    allowed: bool,
    permit: Arc<Permission>,
    time: Timeline,
}

impl Trial {
    pub fn new(allowed: bool, permit: Arc<Permission>) -> Self {
        Self {
            allowed,
            permit,
            time: Timeline::default(),
        }
    }

    pub fn read(&mut self, output: impl Read, last: Option<&Frame>) -> Result<Message> {
        self.next(output, last).inspect_err(|_| self.permit.close())
    }

    fn next(&mut self, mut output: impl Read, last: Option<&Frame>) -> Result<Message> {
        loop {
            let mut tag = [0; 4];
            output.read_exact(&mut tag)?;
            if !matches!(&tag, b"LPC1" | b"LPX1") {
                let message = Message::following(tag.as_slice().chain(output), last)?;
                if last.is_some_and(|frame| frame.video().is_some())
                    && matches!(&message, Message::Picture(frame) if frame.video().is_none())
                    && !(&tag == b"LWX1" && self.time.ended)
                {
                    // The viewer can clear a picture independently of LPX1.
                    // Only a verified end may still have sound to drain.
                    self.permit.close();
                }
                return Ok(message);
            }
            if !self.allowed || last.is_none() || !self.permit.armed.load(Ordering::Acquire) {
                return Err(invalid());
            }
            if &tag == b"LPX1" {
                self.permit.close();
                continue;
            }
            let block = self.time.block(&mut output)?;
            let pcm = &self.permit.pcm;
            if !pcm.active() {
                continue;
            }
            if let Some((running, samples)) = block {
                if pcm.push(running, samples).is_err() {
                    self.permit.close();
                } else {
                    self.permit.received.store(true, Ordering::Release);
                }
            } else if pcm.end().is_err() {
                self.permit.close();
            }
        }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.permit.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::web::MAGIC;
    use std::sync::{OnceLock, mpsc::channel};

    fn page() -> &'static Frame {
        static PAGE: OnceLock<Frame> = OnceLock::new();
        PAGE.get_or_init(|| Frame::read(MAGIC.as_slice().chain(std::io::repeat(0))).unwrap())
    }

    fn start() -> Trial {
        let permit = Permission::new(7);
        for &key in KEYS {
            permit.key(&Input::Key(key));
        }
        Trial::new(true, permit)
    }

    fn packet(at: u64, pairs: u32) -> Vec<u8> {
        let mut bytes = b"LPC1".to_vec();
        for word in [17u32, if at == 0 { 2 } else { 0 }, pairs * 4] {
            bytes.extend(word.to_le_bytes());
        }
        let running = at * 1_000_000 / 48_000;
        for time in [
            running + 21_333,
            running,
            u64::from(pairs) * 1_000_000 / 48_000,
        ] {
            bytes.extend(time.to_le_bytes());
        }
        bytes.resize(40 + pairs as usize * 4, 0);
        bytes
    }

    fn send(trial: &mut Trial, record: &[u8]) {
        // The reader consumes PCM records without swallowing the next Web message.
        let data = record.chain(b"LWB1".as_slice());
        assert!(matches!(
            trial.read(data, Some(page())),
            Ok(Message::BackInside(true))
        ));
    }

    #[test]
    fn needs_the_lab_app_a_page_and_a_fresh_ok() {
        let record = packet(0, 1);
        for (allowed, shown, play) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            let mut trial = Trial::new(allowed, Permission::new(0));
            for &key in if play { KEYS } else { b"R" } {
                trial.permit.key(&Input::Key(key));
            }
            assert!(trial.read(record.as_slice(), shown.then(page)).is_err());
            assert!(!trial.permit.pcm.active());
        }
        let mut trial = Trial::new(false, Permission::new(1));
        assert!(matches!(
            trial.read(b"LWK1".as_slice(), None),
            Ok(Message::Keyboard { secret: false })
        ));
    }

    #[test]
    fn no_audio_before_the_last_intent_key_or_after_an_extra_key() {
        let permit = Permission::new(7);
        for &code in KEYS {
            assert!(!permit.armed.load(Ordering::Acquire));
            permit.key(&Input::Key(code));
        }
        assert!(permit.armed.load(Ordering::Acquire) && permit.pcm.active());
        permit.key(&Input::Key(b'O'));
        assert!(!permit.pcm.active());
        if KEYS.len() > 1 {
            assert_eq!(KEYS, b"DOO");
            for wrong in [b"OOO", b"DRO", b"DOD"] {
                let p = Permission::new(2);
                for &code in wrong {
                    p.key(&Input::Key(code));
                }
                assert!(!p.pcm.active());
            }
        }
    }

    #[test]
    fn one_job_after_both_sound_and_picture_then_refresh_only_on_real_progress() {
        let (tx, rx) = channel();
        let mut trial = start();
        let p = trial.permit.clone();
        let mut display = Display::default();
        let now = Instant::now();
        display.update_at(&p, Some(0), &tx, now);
        assert!(rx.try_recv().is_err());
        send(&mut trial, &packet(0, 1024));
        display.update_at(&p, Some(0), &tx, now);
        assert!(rx.try_recv().is_err());
        display.update_at(&p, Some(1), &tx, now);
        assert!(matches!(rx.try_recv(), Ok(Job::WebPcm(pcm)) if Arc::ptr_eq(&p.pcm, &pcm)));
        for (ms, count) in [(349, 1), (350, 2), (699, 2)] {
            display.update_at(&p, Some(count), &tx, now + Duration::from_millis(ms));
            assert!(p.pcm.active());
        }
        display.update_at(&p, Some(2), &tx, now + Duration::from_millis(700));
        display.update_at(&p, Some(3), &tx, now + Duration::from_millis(701));
        assert!(!p.pcm.active() && rx.try_recv().is_err());
    }

    #[test]
    fn delayed_audio_neither_arms_on_an_old_picture_nor_extends_its_deadline() {
        for delay in [349, 350] {
            let (tx, rx) = channel();
            let mut trial = Trial::new(true, Permission::new(3));
            let p = trial.permit.clone();
            let mut display = Display::default();
            let now = Instant::now();
            display.update_at(&p, Some(4), &tx, now);
            assert_eq!(display.deadline(&p), None);
            for &key in KEYS {
                p.key(&Input::Key(key));
            }
            display.update_at(&p, Some(4), &tx, now);
            assert!(display.progress.is_none());
            display.update_at(&p, Some(5), &tx, now);
            assert_eq!(display.progress, Some(now));
            assert_eq!(display.deadline(&p), Some(now + FRESH));
            assert!(rx.try_recv().is_err());
            send(&mut trial, &packet(0, 1024));
            display.update_at(&p, Some(5), &tx, now + Duration::from_millis(delay));
            assert_eq!(rx.try_recv().is_ok(), delay < 350);
            assert_eq!(p.pcm.active(), delay < 350);
            display.update_at(&p, Some(5), &tx, now + Duration::from_millis(350));
            assert!(!p.pcm.active());
            assert_eq!(display.deadline(&p), None);
        }
    }

    #[test]
    fn clearing_video_only_preserves_a_verified_tail_and_abort_still_cancels_it() {
        let video = b"LWV1\x02\0\x02\0\0\0\x10\x10\x10\x10\x80\x80";
        for ended in [false, true] {
            let mut t = start();
            let Message::Picture(film) = t.read(video.as_slice(), Some(page())).unwrap() else {
                panic!()
            };
            send(&mut t, &packet(0, 1024));
            // Model the already validated END without queuing twelve seconds.
            t.time.ended = ended;
            assert!(matches!(
                t.read(b"LWX1".as_slice(), Some(&film)),
                Ok(Message::Picture(frame)) if frame.video().is_none()
            ));
            assert_eq!(t.permit.pcm.active(), ended);
            send(&mut t, b"LPX1");
            assert!(!t.permit.pcm.active());
        }
    }

    #[test]
    fn renderer_loss_counter_reset_or_missing_worker_revokes_the_queued_job() {
        for visible in [None, Some(0), Some(1)] {
            let (tx, rx) = channel();
            let mut trial = start();
            send(&mut trial, &packet(0, 1024));
            let mut display = Display::default();
            display.update(&trial.permit, Some(2), &tx);
            display.update(&trial.permit, visible, &tx);
            assert!(matches!(rx.try_recv(), Ok(Job::WebPcm(pcm)) if !pcm.active()));
        }
        let mut trial = start();
        send(&mut trial, &packet(0, 1));
        let (tx, rx) = channel();
        drop(rx);
        Display::default().update(&trial.permit, Some(1), &tx);
        assert!(!trial.permit.pcm.active());
    }

    #[test]
    fn stale_sequence_malformed_record_and_partial_read_stop_sound_before_reader_drop() {
        for index in [4, 8, 12, 16, 24, 32, 40] {
            let mut trial = start();
            send(&mut trial, &packet(0, 1024));
            let mut next = packet(1024, 1024);
            next[index] ^= 7;
            assert!(
                matches!(trial.read(next.as_slice(), Some(page())), Err(e) if e.kind() == ErrorKind::InvalidData)
            );
            assert!(!trial.permit.pcm.active());
        }
        for cut in [0, 2, 39, 40, 43] {
            let mut trial = start();
            send(&mut trial, &packet(0, 1));
            let next = packet(1, 1);
            assert!(
                matches!(trial.read(&next[..cut], Some(page())), Err(e) if e.kind() == ErrorKind::UnexpectedEof)
            );
            assert!(!trial.permit.pcm.active());
        }
    }

    #[test]
    fn chirps_are_quiet_and_alternate_between_channels_at_the_prescribed_times() {
        for (at, left, right, ok) in [
            (24_000, 64i16, -4i16, true),
            (24_000, -65, 0, false),
            (24_000, 0, 5, false),
            (72_000, -4, -64, true),
            (72_000, 5, 0, false),
            (31_200, 5, 0, false),
            (22_799, i16::MIN, 0, false),
        ] {
            let mut timeline = Timeline {
                sequence: Some(17),
                pairs: at,
                ended: false,
            };
            let mut record = packet(at, 1);
            record[40..42].copy_from_slice(&left.to_le_bytes());
            record[42..44].copy_from_slice(&right.to_le_bytes());
            assert_eq!(timeline.block(&mut &record[4..]).is_ok(), ok);
        }
    }

    #[test]
    fn end_is_exact_once_and_only_after_the_complete_clip() {
        let mut end = [0u8; 36];
        end[0] = 17;
        end[4] = 4;
        for pairs in [575_999, 576_000, 576_001, 576_002] {
            let mut timeline = Timeline {
                sequence: Some(17),
                pairs,
                ended: false,
            };
            let accepted = matches!(timeline.block(&mut end.as_slice()), Ok(None));
            assert_eq!(accepted, (576_000..=576_001).contains(&pairs));
            assert!(timeline.block(&mut end.as_slice()).is_err());
            if accepted {
                assert!(timeline.block(&mut &packet(pairs, 1)[4..]).is_err());
            }
        }
    }

    #[test]
    fn a_second_key_abort_or_shutdown_cannot_be_undone_by_late_packets() {
        for key in [
            Some(Input::Key(b'O')),
            Some(Input::Key(b'R')),
            Some(Input::Cancel),
            None,
        ] {
            let mut trial = start();
            send(&mut trial, &packet(0, 1));
            if let Some(key) = key {
                trial.permit.key(&key);
            } else {
                send(&mut trial, b"LPX1");
            }
            send(&mut trial, &packet(1, 1));
            let (tx, rx) = channel();
            Display::default().update(&trial.permit, Some(1), &tx);
            assert!(!trial.permit.pcm.active() && rx.try_recv().is_err());
        }
        let mut trial = start();
        let pcm = trial.permit.pcm.clone();
        send(&mut trial, &packet(0, 1));
        drop(trial);
        assert!(!pcm.active());
    }

    #[test]
    fn changing_ticket_invalidates_old_permission_before_the_next_reader_starts() {
        let mut player = super::super::Player::new(channel().0);
        let old = player.queue(8, Some(Input::Key(KEYS[0]))).unwrap().unwrap();
        assert!(old.permit.pcm.active());
        assert!(player.queue(9, None).unwrap().is_none());
        assert!(!old.permit.pcm.active());
        drop(old);
        let next = player.queue(9, None).unwrap().unwrap();
        assert!(next.permit.pcm.active() && !next.permit.armed.load(Ordering::Acquire));
        drop(player);
        assert!(!next.permit.pcm.active());
    }
}
