// SPDX-License-Identifier: GPL-2.0-or-later
mod outside;

use super::decoder::Decoder;
use super::*;
use lumo_line::cast::seal::KeyName;

impl Movie {
    /// Synchronous test convenience. Production also serves the screen
    /// and base while waiting for the next worker notification.
    fn decode(&mut self, packet: Option<(&[u8], i64)>) -> Result<Option<i64>> {
        self.submit(packet.map(|(bytes, pts)| (bytes.to_vec(), pts)), false)?;
        let mut first = None;
        while let Some(fd) = self.pending() {
            readable(&fd);
            first = self.collect()?.or(first);
        }
        Ok(first)
    }
}

/// Decode everything that waits.
fn finish_packet(player: &mut Player) {
    player.feed().unwrap();
    while let Some(fd) = player.decoding() {
        readable(&fd);
        player.collect().unwrap();
        player.feed().unwrap();
    }
}
use std::process::Command;
use std::sync::OnceLock;

#[test]
fn cap_the_player_without_relaxing_an_inherited_limit() {
    for (soft, hard, capped_soft, capped_hard) in [
        (96, 112, 96, 112),
        (128, 512, 128, 224),
        (480, 512, 224, 224),
    ] {
        let limits = ceiling(libc::rlimit {
            rlim_cur: soft << 20,
            rlim_max: hard << 20,
        });
        assert_eq!(limits.rlim_cur, capped_soft << 20);
        assert_eq!(limits.rlim_max, capped_hard << 20);
    }
}

fn generate(source: &str, options: &[&str]) -> Vec<u8> {
    let result = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", source])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-threads", "1"])
        .args(options)
        .args(["-f", "h264", "pipe:1"])
        .output()
        .unwrap();
    assert!(result.status.success());
    result.stdout
}

/// Generate a closed GOP with two B pictures between successive
/// references. Each AUD marks the start of one receiver push.
fn clip() -> Vec<(i64, &'static [u8])> {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = BYTES.get_or_init(|| {
        generate(
            "testsrc2=size=160x90:rate=25",
            &[
                "-frames:v",
                "10",
                "-bf",
                "2",
                "-x264-params",
                "aud=1:b-adapt=0:b-pyramid=none:scenecut=0",
            ],
        )
    });
    let starts: Vec<usize> = bytes
        .windows(5)
        .enumerate()
        .filter_map(|(i, x)| (x == [0, 0, 0, 1, 9]).then_some(i))
        .chain([bytes.len()])
        .collect();
    assert_eq!(starts.len(), 11);
    [0, 3, 1, 2, 6, 4, 5, 9, 7, 8]
        .into_iter()
        .zip(starts.windows(2))
        .map(|(index, p)| (index * 40_000, &bytes[p[0]..p[1]]))
        .collect()
}

#[test]
fn decoder_reorders_and_releases_delayed_frames_at_the_end() {
    let mut decoder = Decoder::open().unwrap();
    let mut frames = Vec::new();
    for (pts, data) in clip() {
        decoder.push(Some((data, pts))).unwrap();
        while let Some(frame) = decoder.take().unwrap() {
            frames.push(frame);
        }
    }
    assert!(!frames.is_empty() && frames.len() < 10);
    decoder.push(None).unwrap();
    while let Some(frame) = decoder.take().unwrap() {
        frames.push(frame);
    }
    drop(decoder);
    assert_eq!(frames.len(), 10);
    let mut previous = Vec::new();
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(frame.pts, index as i64 * 40_000);
        assert_eq!((frame.shape.width, frame.shape.height), (160, 90));
        let mut pixels = Vec::new();
        frame.copy(&mut pixels).unwrap();
        assert_eq!(pixels.len(), 160 * 90 * 3 / 2);
        assert_ne!(pixels, previous);
        previous = pixels;
    }
}

#[test]
fn a_late_picture_gets_less_work_but_none_is_missing() {
    let decode = |late: std::ops::Range<usize>| {
        let mut decoder = Decoder::open().unwrap();
        let mut pictures = vec![];
        let packets = clip().into_iter().map(|(pts, data)| Some((data, pts)));
        for (i, packet) in packets.chain([None]).enumerate() {
            decoder.hurry(late.contains(&i));
            decoder.push(packet).unwrap();
            while let Some(frame) = decoder.take().unwrap() {
                let mut pixels = vec![];
                frame.copy(&mut pixels).unwrap();
                pictures.push((frame.pts / 40_000, pixels));
            }
        }
        pictures
    };
    let (all, less) = (decode(0..0), decode(4..7));
    let times = |pictures: &[(i64, Vec<u8>)]| pictures.iter().map(|p| p.0).collect::<Vec<_>>();
    assert_eq!(times(&all), Vec::from_iter(0..10));
    assert_eq!(times(&less), times(&all));
    // Picture 6 comes in front of 4 and 5 in the stream.
    assert!(all[..4] == less[..4]);
    assert!(all[4..7] != less[4..7]);
}

#[test]
fn a_size_change_keeps_each_picture_in_its_own_planes() {
    let mut movie = Movie::new(1, 0);
    let mut notices = vec![];
    for (index, size) in ["1280x720", "1920x1080"].iter().enumerate() {
        let image = generate(&format!("color=c=red:s={size}:r=25"), &["-frames:v", "1"]);
        notices.extend(movie.decode(Some((&image, index as i64 * 40_000))).unwrap());
    }
    notices.extend(movie.decode(None).unwrap());
    assert_eq!(notices, [0]);
    let mut pixels = Vec::new();
    for (index, (width, height)) in [(1280, 720), (1920, 1080)].into_iter().enumerate() {
        movie.clock = Some(index as i64 * 40_000);
        let (frame, _) = movie.due(Instant::now()).unwrap();
        assert_eq!((frame.shape.width, frame.shape.height), (width, height));
        frame.copy(&mut pixels).unwrap();
        let luma = width * height;
        assert_eq!(pixels.len(), luma * 3 / 2);
        assert!(pixels[luma] < 128 && pixels[luma + luma / 4] > 200);
    }
}

#[test]
fn anamorphic_frames_keep_their_own_ratio_and_original_plane_size() {
    let mut movie = Movie::new(1, 0);
    let samples = [
        ("1440x1080", "4/3", (1440, 1080), (1920, 1080)),
        ("720x576", "64/45", (720, 576), (1920, 1080)),
        ("720x576", "16/15", (720, 576), (1440, 1080)),
        ("720x576", "1/1", (720, 576), (1350, 1080)),
        ("1080x1920", "1/1", (1080, 1920), (608, 1080)),
        ("720x1280", "1/1", (720, 1280), (608, 1080)),
    ];
    for (i, (size, ratio, ..)) in samples.iter().enumerate() {
        let image = generate(
            &format!("color=c=red:s={size}:r=25,setsar={ratio}"),
            &["-frames:v", "1"],
        );
        movie.decode(Some((&image, i as i64 * 40_000))).unwrap();
    }
    movie.decode(None).unwrap();
    let mut pixels = vec![];
    for (i, (_, _, coded, display)) in samples.into_iter().enumerate() {
        movie.clock = Some(i as i64 * 40_000);
        let (frame, _) = movie.due(Instant::now()).unwrap();
        let shape = frame.shape;
        assert_eq!((shape.width, shape.height), coded);
        assert_eq!(shape.aspect.fit(shape.width, shape.height), display);
        frame.copy(&mut pixels).unwrap();
        assert_eq!(pixels.len(), coded.0 * coded.1 * 3 / 2);
    }
}

#[test]
fn refuse_corrupt_input_and_a_cropped_4k_frame() {
    let cropped = generate(
        "color=c=red:s=3840x2160:r=25",
        &[
            "-frames:v",
            "1",
            "-bsf:v",
            "h264_metadata=crop_right=1920:crop_bottom=1080",
        ],
    );
    for packet in [cropped.as_slice(), &[0, 0, 0, 1, 0x65, 0]] {
        let mut movie = Movie::new(1, 0);
        let result = movie
            .decode(Some((packet, 0)))
            .and_then(|_| movie.decode(None));
        assert!(result.is_err());
        assert_eq!(movie.stage, Stage::Empty);
        assert!(movie.queue.is_empty());
    }
}

#[test]
fn one_picture_per_second_can_start_before_the_initial_allowance_runs_out() {
    let mut movie = Movie::new(1, 0);
    let mut first = None;
    for (frame, (pts, data)) in clip().into_iter().enumerate() {
        if movie.decode(Some((data, pts * 25))).unwrap().is_some() {
            first = Some(frame + 1);
        }
    }
    assert!(first.is_some_and(|count| count <= 6));
    movie.decode(None).unwrap();
    for frame in 0..10 {
        let pts = frame * 1_000_000;
        movie.clock = Some(pts);
        assert_eq!(movie.due(Instant::now()).unwrap().0.pts, pts);
        assert!(movie.due(Instant::now()).is_none());
    }
}

fn ready_movie() -> Movie {
    let mut movie = Movie::new(1, 0);
    for (pts, data) in clip() {
        movie.decode(Some((data, pts))).unwrap();
    }
    movie.decode(None).unwrap();
    movie
}

#[test]
fn measure_late_arrivals_before_dropping_them_and_ignore_seek_references() {
    let mut decoded = ready_movie();
    assert_eq!(decoded.diagnostics.high, 10);
    let mut movie = Movie::new(2, 100_000);
    movie.clock = Some(1_000_000);
    movie.displayed = Some(400_000);
    movie.enqueue(decoded.queue.pop_front().unwrap());
    assert_eq!(movie.diagnostics.lag, 0);
    movie.enqueue(decoded.queue.pop_back().unwrap());
    assert_eq!(movie.diagnostics.lag, 640_000);
    assert_eq!(movie.diagnostics.high, 0);
    assert_eq!(movie.timing.obsolete, 2);
}

#[test]
fn a_failed_decoder_reports_the_operation_without_sender_data() {
    let mut movie = Movie::new(1, 0);
    assert!(movie.decode(Some((&[0], 0))).is_err());
    let worker = movie.decoder.as_mut().unwrap();
    assert_eq!(worker.finish(), Some("packet"));
    assert_eq!(worker.finish(), None);
}

#[test]
fn report_the_longest_completed_or_unfinished_wait_once_per_video() {
    let mut d = Diagnostics::default();
    let now = Instant::now();
    assert!(d.line(Cause::Stop, "none", now).is_none());
    d.video = true;
    d.high = 16;
    d.lag = 151_999;
    d.packet.start = Some(now);
    d.packet.finish(now + Duration::from_millis(93));
    d.packet.start = Some(now + Duration::from_millis(200));
    d.screen.start = Some(now);
    let end = now + Duration::from_millis(250);
    assert_eq!(
        d.line(Cause::Drained, "none", end).unwrap(),
        "video: cause drained queue 16 lag ms 151 decode none blocked ms packet 93 screen 250\n"
    );
    assert!(d.line(Cause::Stop, "none", end).is_none());
}

#[test]
fn present_between_ticks_and_freeze_after_a_missing_clock() {
    let mut movie = ready_movie();
    let at = Instant::now();
    assert_eq!(movie.wait(at), None);
    assert_eq!(movie.measure(0, false, at), 0);
    assert_eq!(movie.due(at).unwrap().0.pts, 0);
    let next = Duration::from_micros(40_000 - EARLY as u64) - PREPARE;
    assert_eq!(movie.wait(at), Some(next));
    assert!(movie.due(at + next - Duration::from_micros(1)).is_none());
    let (picture, ahead) = movie.due(at + next).unwrap();
    assert_eq!(picture.pts, 40_000);
    assert_eq!(ahead, PREPARE);
    assert_eq!((next + ahead).as_micros(), (picture.pts - EARLY) as u128);
    let later = at + Duration::from_secs(1);
    assert!(movie.due(later).is_none());
    assert_eq!(movie.wait(later), None);
    // A fresh reading skips all but the most recent late frame.
    assert_eq!(movie.measure(125_000, false, later), 125_000);
    assert_eq!(movie.due(later).unwrap().0.pts, 120_000);
    assert_eq!(movie.measure(10_000, false, later), 125_000);
    assert!(movie.due(later).is_none());
}

#[test]
fn pause_and_another_input_allow_no_lead_even_just_before_a_frame() {
    let mut movie = ready_movie();
    let at = Instant::now();
    movie.measure(0, false, at);
    assert_eq!(movie.due(at).unwrap().0.pts, 0);
    movie.pause(true);
    let later = at + Duration::from_secs(2);
    // Even a running report already in flight cannot undo the pause.
    movie.measure(39_999, false, at);
    assert!(movie.due(later).is_none());
    assert_eq!(movie.wait(later), None);
    movie.pause(false);
    assert!(movie.due(later).is_none());
    movie.measure(39_999, true, at);
    assert!(movie.due(later).is_none());
    assert_eq!(movie.wait(later), None);
    movie.measure(40_000, true, at);
    assert_eq!(movie.due(later).unwrap().0.pts, 40_000);
    movie.measure(40_000, false, later);
    assert!(movie.wait(later).is_some());
    assert_eq!(
        movie.due(later + Duration::from_millis(40)).unwrap().0.pts,
        80_000
    );
}

#[test]
fn do_not_flash_an_earlier_key_frame_during_a_seek() {
    let mut movie = Movie::new(1, 340_000);
    movie.clock = Some(340_000);
    for (pts, data) in clip() {
        movie.decode(Some((data, pts))).unwrap();
        assert!(movie.due(Instant::now()).is_none());
    }
    movie.decode(None).unwrap();
    assert_eq!(movie.due(Instant::now()).unwrap().0.pts, 320_000);
}

#[test]
fn seek_and_a_slow_screen_keep_the_current_picture_and_bound_memory() {
    let mut movie = Movie::new(7, 140_000);
    let mut ready = vec![];
    for start in [0, 400_000, 800_000] {
        for (pts, data) in clip() {
            ready.extend(movie.decode(Some((data, pts + start))).unwrap());
            assert!(movie.queue.len() <= FRAMES);
        }
    }
    ready.extend(movie.decode(None).unwrap());
    assert_eq!(ready, [0]);
    assert!(movie.decode(None).is_err());
    assert!(movie.queue.len() <= FRAMES);
    assert!(movie.due(Instant::now()).is_none());
    movie.clock = Some(140_000);
    assert_eq!(movie.due(Instant::now()).unwrap().0.pts, 120_000);
    assert!(movie.due(Instant::now()).is_none());
    movie.clock = Some(1_160_000);
    assert_eq!(movie.due(Instant::now()).unwrap().0.pts, 1_160_000);
    assert!(movie.queue.is_empty());
}

fn readable(file: &impl AsFd) {
    assert!(lumo_line::wait(&[file.as_fd()], Duration::from_secs(3)).unwrap()[0]);
}

fn next(link: &mut Link) -> Message {
    readable(link);
    link.take().unwrap().unwrap()
}

fn connected() -> (Player, Link, Link, Channel) {
    let (receiver, sender) = UnixStream::pair().unwrap();
    let (base, tv) = UnixStream::pair().unwrap();
    let (screen, display) = Channel::test_pair().unwrap();
    let mut player = Player::new(receiver, base, screen).unwrap();
    // Everything here is about pictures that FFmpeg decodes. See `outside` for the others.
    player.outside = false;
    (
        player,
        Link::new(sender).unwrap(),
        Link::new(tv).unwrap(),
        display,
    )
}

fn finishing() -> (Player, Link, Link, Channel) {
    let (mut player, sender, tv, display) = connected();
    player.request(Message::new(1, Kind::Start, 0)).unwrap();
    for (pts, data) in clip() {
        let mut packet = Message::new(1, Kind::Picture, pts);
        packet.data = data.to_vec();
        player.request(packet).unwrap();
        finish_packet(&mut player);
    }
    player
        .request(Message::new(1, Kind::VideoEnd, 400_000))
        .unwrap();
    finish_packet(&mut player);
    (player, sender, tv, display)
}

#[test]
fn an_early_refusal_reaches_only_the_base_and_only_for_the_active_stream() {
    let (mut player, mut sender, mut tv, _display) = connected();
    let send = |p: &mut Player, number, kind| p.request(Message::new(number, kind, 0)).unwrap();
    send(&mut player, 1, Kind::Start);
    assert_eq!(next(&mut tv).kind, Kind::Start);
    send(&mut player, 1, Kind::Failed);
    assert_eq!(next(&mut tv), Message::new(1, Kind::Failed, 0));
    assert!(player.movie.is_none());
    send(&mut player, 1, Kind::Stop);
    send(&mut player, 1, Kind::Failed);
    send(&mut player, 2, Kind::Start);
    send(&mut player, 1, Kind::Failed);
    assert_eq!(next(&mut tv), Message::new(2, Kind::Start, 0));
    assert_eq!(player.movie.as_ref().unwrap().number, 2);
    assert!(tv.take().unwrap().is_none());
    assert!(sender.take().unwrap().is_none());
    send(&mut player, 2, Kind::Stop);
    assert_eq!(next(&mut tv), Message::new(2, Kind::Stop, 0));
}

#[test]
fn only_the_first_playable_data_arms_the_reply_timer() {
    let (mut player, mut sender, mut tv, _display) = connected();
    let mut sound = Message::new(1, Kind::Sound, 0);
    sound.data = vec![0; 4];
    for kind in [Kind::Start, Kind::Pause, Kind::Resume] {
        player.request(Message::new(1, kind, 0)).unwrap();
        assert_eq!(next(&mut tv).kind, kind);
        if kind == Kind::Pause {
            player.reply(Message::new(1, Kind::Held, 0)).unwrap();
            assert_eq!(next(&mut sender).kind, Kind::Held);
        }
        assert_eq!(
            player.reply_wait(Instant::now() + REPLY_LIMIT * 3).unwrap(),
            Duration::MAX
        );
    }
    player.request(sound).unwrap();
    assert_eq!(next(&mut tv).kind, Kind::Sound);
    let due = player.movie.as_ref().unwrap().reply_by.unwrap();
    // A frame counts like samples. Its volume goes on as well, and nobody answers that.
    let mut frame = Message::new(1, Kind::Frame, 30_000);
    frame.data = vec![0x0b, 0x77, 1];
    for m in [Message::new(1, Kind::Volume, 24), frame] {
        let (kind, pts, data) = (m.kind, m.pts, m.data.clone());
        player.request(m).unwrap();
        let m = next(&mut tv);
        assert_eq!((m.kind, m.pts, m.data), (kind, pts, data));
    }
    // An encrypted one goes on together with its seal, and so does the answer if its key is too old.
    let mut sealed = Message::new(1, Kind::Frame, 62_000).sealed();
    sealed.data = vec![0xee; 64];
    let data = sealed.data.clone();
    player.request(sealed).unwrap();
    let m = next(&mut tv);
    assert!(m.is_sealed && (m.kind, m.pts, m.data) == (Kind::Frame, 62_000, data));
    let expired = || Message::of_key(1, KeyName::new(b"a key").unwrap());
    player.reply(expired()).unwrap();
    assert_eq!(next(&mut sender), expired());
    player.reply(Message::new(2, Kind::Clock, 0)).unwrap();
    let tick = Duration::from_millis(1);
    assert_eq!(player.reply_wait(due - tick).unwrap(), tick);
    assert_eq!(player.reply_wait(due).unwrap(), Duration::MAX);
    assert_eq!(next(&mut tv), Message::new(1, Kind::Failed, 0));
    assert_eq!(next(&mut sender), Message::new(1, Kind::Failed, 0));
    player.reply(Message::new(1, Kind::Clock, 0)).unwrap();
    assert_eq!(player.reply_wait(due + REPLY_LIMIT).unwrap(), Duration::MAX);
    assert!(sender.take().unwrap().is_none());
    assert!(tv.take().unwrap().is_none());
}

#[test]
fn repeated_held_reports_keep_the_movie_alive_and_a_seek_cancels_its_timer() {
    let (mut player, mut sender, mut tv, _display) = finishing();
    assert_eq!(next(&mut tv).kind, Kind::Start);
    assert_eq!(next(&mut tv).kind, Kind::VideoReady);
    let mut at = player.movie.as_ref().unwrap().reply_by.unwrap();
    for held in [true, true, true, false] {
        at -= Duration::from_millis(100);
        player.movie.as_mut().unwrap().measure(0, held, at);
        assert_eq!(player.reply_wait(at).unwrap(), REPLY_LIMIT);
        at += REPLY_LIMIT;
    }
    player
        .request(Message::new(2, Kind::Start, 500_000))
        .unwrap();
    assert_eq!(next(&mut tv).number, 2);
    player.reply(Message::new(1, Kind::Clock, 0)).unwrap();
    assert_eq!(player.reply_wait(at + REPLY_LIMIT).unwrap(), Duration::MAX);
    assert_eq!(player.movie.as_ref().unwrap().number, 2);
    assert!(sender.take().unwrap().is_none());
    assert!(tv.take().unwrap().is_none());
}

#[test]
fn a_full_receiver_and_old_replies_allow_the_current_clock_to_arrive() {
    let (mut player, mut sender, mut tv, _display) = finishing();
    let held = Message::new(1, Kind::Held, 0);
    assert!((0..65_536).any(|_| !player.receiver.send(&held).unwrap()));
    // The current reply is waiting behind a whole batch from another movie.
    for _ in 0..16 {
        assert!(tv.send(&Message::new(2, Kind::Clock, 0)).unwrap());
    }
    assert!(tv.send(&held).unwrap());
    player.movie.as_mut().unwrap().reply_by = Some(Instant::now());
    assert_eq!(player.read_replies().unwrap(), REPLY_LIMIT);
    while sender.take().unwrap().is_some() {}
    assert!(player.receiver.flush().unwrap());
    assert_eq!(next(&mut sender), held);
    player.movie.as_mut().unwrap().reply_by = Some(Instant::now());
    assert_eq!(player.read_replies().unwrap(), Duration::ZERO);
    assert!(player.read_replies().unwrap() <= REPLY_LIMIT);
    assert_eq!(next(&mut sender), held);
    assert!(player.movie.is_some());
}

#[test]
fn missing_clock_aborts_the_final_screen_exchange() {
    let (mut player, mut sender, mut tv, mut display) = finishing();
    assert_eq!(next(&mut tv).kind, Kind::Start);
    assert_eq!(next(&mut tv).kind, Kind::VideoReady);
    player.reply(Message::new(1, Kind::Clock, 400_000)).unwrap();
    assert_eq!(next(&mut sender).kind, Kind::Clock);
    assert!(player.show().unwrap());
    let mut bytes = vec![];
    assert!(display.take(&mut bytes).unwrap().is_some());
    assert!(player.show().unwrap());
    assert!(display.drain_requested().unwrap());
    player.movie.as_mut().unwrap().reply_by = Some(Instant::now());
    assert_eq!(player.read_replies().unwrap(), Duration::MAX);
    assert_eq!(next(&mut tv), Message::new(1, Kind::Failed, 0));
    assert_eq!(next(&mut sender), Message::new(1, Kind::Failed, 0));
    assert!(player.show().unwrap());
    display.exchanged().unwrap();
    assert!(display.take(&mut bytes).unwrap().is_none());
    assert!(!player.show().unwrap());
    assert!(sender.take().unwrap().is_none());
}

#[test]
fn drained_follows_the_last_screen_ack_exactly_once() {
    let (mut player, mut sender, mut tv, mut display) = finishing();
    let mut bytes = vec![];
    assert_eq!(next(&mut tv), Message::new(1, Kind::Start, 0));
    assert_eq!(next(&mut tv), Message::new(1, Kind::VideoReady, 0));
    assert!(!player.show().unwrap());
    for pts in [0, 360_000] {
        player.reply(Message::new(1, Kind::Held, pts)).unwrap();
        assert_eq!(next(&mut sender), Message::new(1, Kind::Held, pts));
        assert!(player.show().unwrap());
        assert!(player.show().unwrap()); // the screen is still busy
        assert!(sender.take().unwrap().is_none());
        assert!(display.take(&mut bytes).unwrap().is_some());
        assert_eq!(player.show().unwrap(), pts == 360_000);
    }
    // The last picture was copied, but the driver hasn't exchanged it.
    assert!(display.drain_requested().unwrap());
    assert!(player.show().unwrap());
    assert!(sender.take().unwrap().is_none());
    display.exchanged().unwrap();
    assert!(!player.show().unwrap());
    assert_eq!(next(&mut sender), Message::new(1, Kind::VideoDrained, 0));
    assert!(!player.show().unwrap());
    assert!(sender.take().unwrap().is_none());
    assert!(tv.take().unwrap().is_none());
}

#[test]
fn regular_frames_need_only_the_copy_receipt() {
    let (mut player, mut sender, _tv, mut display) = finishing();
    let mut bytes = vec![];
    for pts in [0, 40_000, 80_000] {
        player.reply(Message::new(1, Kind::Held, pts)).unwrap();
        assert_eq!(next(&mut sender), Message::new(1, Kind::Held, pts));
        assert!(player.show().unwrap());
        assert!(!display.drain_requested().unwrap());
        assert!(display.take(&mut bytes).unwrap().is_some());
        // No exchange receipt. The next picture can already be sent.
    }
    assert!(sender.take().unwrap().is_none());
}

#[test]
fn disconnect_or_seek_during_the_final_exchange_cannot_confirm_the_old_movie() {
    for seek in [false, true] {
        let (mut player, mut sender, _tv, mut display) = finishing();
        player.reply(Message::new(1, Kind::Clock, 400_000)).unwrap();
        assert_eq!(next(&mut sender), Message::new(1, Kind::Clock, 400_000));
        assert!(player.show().unwrap());
        let mut bytes = vec![];
        assert!(display.take(&mut bytes).unwrap().is_some());
        assert!(player.show().unwrap());
        assert!(display.drain_requested().unwrap());
        if seek {
            player.request(Message::new(2, Kind::Start, 0)).unwrap();
            display.exchanged().unwrap();
            assert!(player.show().unwrap());
            assert!(display.take(&mut bytes).unwrap().is_none());
            assert!(!player.show().unwrap());
        } else {
            drop(display);
            assert!(player.show().is_err());
        }
        assert!(sender.take().unwrap().is_none());
    }
}

#[test]
fn replacing_or_failing_a_movie_cancels_its_pending_drain() {
    for failed in [false, true] {
        let (mut player, mut sender, _tv, mut display) = finishing();
        player.reply(Message::new(1, Kind::Clock, 400_000)).unwrap();
        assert!(player.show().unwrap());
        assert_eq!(next(&mut sender), Message::new(1, Kind::Clock, 400_000));
        if failed {
            player.reply(Message::new(1, Kind::Failed, 0)).unwrap();
            assert_eq!(next(&mut sender), Message::new(1, Kind::Failed, 0));
        } else {
            player.request(Message::new(2, Kind::Start, 0)).unwrap();
            let mut sound = Message::new(2, Kind::Sound, 0);
            sound.data = vec![0; 4];
            player.request(sound).unwrap();
        }
        let mut bytes = vec![];
        assert!(display.take(&mut bytes).unwrap().is_some());
        assert!(player.show().unwrap());
        assert!(display.take(&mut bytes).unwrap().is_none());
        assert!(!player.show().unwrap());
        assert!(sender.take().unwrap().is_none());
    }
}

#[test]
fn neither_side_can_supply_the_players_acknowledgement() {
    let (mut player, _sender, _tv, _display) = finishing();
    for kind in [Kind::VideoReady, Kind::VideoDrained, Kind::VideoCredit] {
        assert!(player.request(Message::new(1, kind, 0)).is_err());
        assert!(player.reply(Message::new(1, kind, 0)).is_err());
    }
}

#[test]
fn a_seek_returns_credits_for_input_even_when_references_do_not_reach_the_screen() {
    let (mut player, mut receiver, mut base, _display) = connected();
    player
        .request(Message::new(1, Kind::Start, 1_000_000))
        .unwrap();
    assert_eq!(next(&mut base), Message::new(1, Kind::Start, 1_000_000));
    for (i, (pts, data)) in clip().into_iter().take(6).enumerate() {
        let mut picture = Message::new(1, Kind::Picture, pts);
        picture.data = data.to_vec();
        player.request(picture).unwrap();
        finish_packet(&mut player);
        player.grant().unwrap();
        if i >= 4 {
            assert_eq!(
                next(&mut receiver),
                Message::new(1, Kind::VideoCredit, i as i64 + 3)
            );
        }
        assert!(receiver.take().unwrap().is_none());
    }
    assert!(player.movie.as_ref().unwrap().queue.len() <= 1);
    player.request(Message::new(1, Kind::VideoEnd, 0)).unwrap();
    finish_packet(&mut player);
    // Two that no other needs, and nobody hears about them: they are from before the chosen place.
    assert_eq!(player.movie.as_ref().unwrap().timing.decoded, 3);
    assert_eq!(next(&mut base).kind, Kind::VideoReady);
    assert!(base.take().unwrap().is_none());
    player.request(Message::new(2, Kind::Start, 0)).unwrap();
    player.grant().unwrap();
    assert_eq!(player.movie.as_ref().unwrap().granted, FIRST_PICTURES);
    assert!(receiver.take().unwrap().is_none());
}

#[test]
fn a_full_screen_queue_holds_back_the_decoder_but_not_the_receiver() {
    let (mut player, mut receiver, mut base, mut display) = connected();
    let mut movie = ready_movie();
    for (i, mut frame) in ready_movie().queue.into_iter().take(2).enumerate() {
        frame.pts = 400_000 + i as i64 * 40_000;
        movie.enqueue(frame);
    }
    assert_eq!(movie.queue.len(), RETAINED);
    movie.received = 12;
    movie.granted = 14;
    movie.stage = Stage::Pictures;
    player.movie = Some(movie);
    let mut picture = Message::new(1, Kind::Picture, 480_000);
    picture.data = clip()[0].1.to_vec();
    player.request(picture).unwrap();
    for _ in 0..2 {
        player.feed().unwrap();
        player.grant().unwrap();
    }
    assert!(player.decoding().is_none());
    assert_eq!(next(&mut receiver), Message::new(1, Kind::VideoCredit, 15));
    assert!(receiver.take().unwrap().is_none());
    player.reply(Message::new(1, Kind::Held, 0)).unwrap();
    assert_eq!(next(&mut receiver).kind, Kind::Held);
    // The receipt of the screen is enough to go on.
    assert!(player.show().unwrap());
    player.feed().unwrap();
    assert!(player.decoding().is_some());
    assert!(display.take(&mut Vec::new()).unwrap().is_some());
    assert!(base.take().unwrap().is_none());
}

#[test]
fn web_count_requests_do_not_cross_the_cast_player() -> Result<()> {
    let (receiver, _sender) = UnixStream::pair()?;
    let (base, tv) = UnixStream::pair()?;
    let (screen, _display) = Channel::test_pair()?;
    let mut player = Player::new(receiver, base, screen)?;
    let mut tv = Link::new(tv)?;
    player.request(Message::new(1, Kind::Start, 0))?;
    assert_eq!(next(&mut tv).kind, Kind::Start);
    assert_eq!(
        player
            .request(Message::new(1, Kind::VideoCounts, 0))
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(tv.take()?, None);
    Ok(())
}

#[test]
fn disconnect_still_reaches_the_player_when_the_sound_socket_is_full() {
    let (receiver, sender) = UnixStream::pair().unwrap();
    let (base, tv) = UnixStream::pair().unwrap();
    let (screen, _display) = Channel::test_pair().unwrap();
    let (sent, done) = std::sync::mpsc::channel();
    let child = std::thread::spawn(move || {
        let mut player = Player::new(receiver, base, screen).unwrap();
        let mut sound = Message::new(1, Kind::Sound, 0);
        sound.data = vec![0; lumo_line::cast::media::SOUND];
        assert!((0..128).any(|_| !player.base.send(&sound).unwrap()));
        sent.send(player.follow().unwrap_err().kind()).unwrap();
    });
    drop(sender);
    let how = done.recv_timeout(Duration::from_secs(3));
    drop(tv);
    child.join().unwrap();
    assert_eq!(how.unwrap(), ErrorKind::UnexpectedEof);
}

#[test]
fn the_player_wakes_for_the_next_frame_without_an_extra_base_reading() {
    let (receiver, sender) = UnixStream::pair().unwrap();
    let (base, tv) = UnixStream::pair().unwrap();
    let (screen, mut display) = Channel::test_pair().unwrap();
    let mut sender = Link::new(sender).unwrap();
    let mut tv = Link::new(tv).unwrap();
    let child = std::thread::spawn(move || {
        let mut player = Player::new(receiver, base, screen)?;
        player.movie = Some(ready_movie());
        player.follow()
    });
    // Show picture zero on a held clock, then resume at exactly the
    // same position. No further reading arrives to wake the 40 ms frame.
    let mut bytes = vec![];
    for kind in [Kind::Held, Kind::Clock] {
        assert!(tv.send(&Message::new(1, kind, 0)).unwrap());
        assert_eq!(next(&mut sender), Message::new(1, kind, 0));
        readable(&display.control);
        assert!(display.take(&mut bytes).unwrap().is_some());
    }
    assert!(tv.send(&Message::new(1, Kind::Clock, 400_000)).unwrap());
    assert_eq!(next(&mut sender), Message::new(1, Kind::Clock, 400_000));
    // Ten pictures came, and the clock has passed seven of them.
    assert_eq!(next(&mut sender), Message::new(1, Kind::LeftOut, 7));
    readable(&display.control);
    assert!(display.take(&mut bytes).unwrap().is_some());
    readable(&display.control);
    assert!(display.drain_requested().unwrap());
    display.exchanged().unwrap();
    assert_eq!(next(&mut sender), Message::new(1, Kind::VideoDrained, 0));
    drop(sender);
    assert_eq!(
        child.join().unwrap().unwrap_err().kind(),
        ErrorKind::UnexpectedEof
    );
}

#[test]
fn video_stays_in_the_player_and_a_busy_screen_cannot_hold_up_a_seek() {
    let (receiver, sender) = UnixStream::pair().unwrap();
    let (base, tv) = UnixStream::pair().unwrap();
    let (screen, mut display) = Channel::test_pair().unwrap();
    let mut sender = Link::new(sender).unwrap();
    let mut tv = Link::new(tv).unwrap();
    let child = std::thread::spawn(move || {
        let mut player = Player::new(receiver, base, screen)?;
        player.outside = false;
        player.follow()
    });

    let start = Message::new(1, Kind::Start, 0);
    assert!(sender.send(&start).unwrap());
    let mut grant = FIRST_PICTURES as i64;
    for (index, (pts, data)) in clip().into_iter().enumerate() {
        if index as i64 == grant {
            grant += 1;
            assert_eq!(next(&mut sender), Message::new(1, Kind::VideoCredit, grant));
        }
        let mut m = Message::new(1, Kind::Picture, pts);
        m.data = data.to_vec();
        assert!(sender.send(&m).unwrap());
    }
    assert!(
        sender
            .send(&Message::new(1, Kind::VideoEnd, 400_000))
            .unwrap()
    );
    let mut sound = Message::new(1, Kind::Sound, 0);
    sound.data = vec![9, 0, 2, 0];
    assert!(sender.send(&sound).unwrap());
    assert_eq!(next(&mut tv), start);
    // The sound does not wait for FFmpeg.
    let mut both = [next(&mut tv), next(&mut tv)];
    both.sort_by_key(|m| m.kind == Kind::Sound);
    assert_eq!(both[0], Message::new(1, Kind::VideoReady, 0));
    assert_eq!(both[1], sound);
    let clock = Message::new(1, Kind::Clock, 0);
    assert!(tv.send(&clock).unwrap());
    for count in grant + 1..=12 {
        assert_eq!(next(&mut sender), Message::new(1, Kind::VideoCredit, count));
    }
    assert_eq!(next(&mut sender), clock);
    readable(&display.control);

    // Delay the screen acknowledgement until after the new timeline.
    for m in [
        Message::new(1, Kind::Pause, 0),
        Message::new(1, Kind::Resume, 0),
        Message::new(2, Kind::Start, 300_000),
    ] {
        assert!(sender.send(&m).unwrap());
        assert_eq!(next(&mut tv), m);
    }
    assert!(tv.send(&clock).unwrap());
    assert!(tv.send(&Message::new(1, Kind::Held, 400_000)).unwrap());
    assert!(tv.send(&Message::new(2, Kind::Held, 300_000)).unwrap());
    assert_eq!(next(&mut sender), Message::new(2, Kind::Held, 300_000));
    // Repeated running samples after a hold keep their identity even
    // when the timestamp is unchanged and the previous frame is busy.
    for _ in 0..2 {
        assert!(tv.send(&Message::new(2, Kind::Clock, 300_000)).unwrap());
        assert_eq!(next(&mut sender), Message::new(2, Kind::Clock, 300_000));
    }
    let mut bytes = Vec::new();
    assert!(display.take(&mut bytes).unwrap().is_some());
    readable(&display.control);
    assert_eq!(display.take(&mut bytes).unwrap(), None);

    // A stream with no decodable picture fails only that timeline.
    assert!(sender.send(&Message::new(2, Kind::VideoEnd, 0)).unwrap());
    assert_eq!(next(&mut tv), Message::new(2, Kind::Failed, 0));
    assert_eq!(next(&mut sender), Message::new(2, Kind::Failed, 0));
    sound.number = 3;
    for m in [
        Message::new(3, Kind::Start, 0),
        sound,
        Message::new(3, Kind::Stop, 0),
    ] {
        assert!(sender.send(&m).unwrap());
        assert_eq!(next(&mut tv), m);
    }
    drop(sender);
    assert_eq!(
        child.join().unwrap().unwrap_err().kind(),
        ErrorKind::UnexpectedEof
    );
}

#[test]
fn clock_and_picture_can_advance_with_an_uncollected_decode() -> Result<()> {
    let (mut player, mut sender, mut tv, mut display) = connected();
    player.request(Message::new(1, Kind::Start, 0))?;
    assert_eq!(next(&mut tv).kind, Kind::Start);
    for (pts, data) in clip() {
        let mut packet = Message::new(1, Kind::Picture, pts);
        packet.data = data.to_vec();
        player.request(packet)?;
        finish_packet(&mut player);
    }
    assert_eq!(next(&mut tv), Message::new(1, Kind::VideoReady, 0));
    player.request(Message::new(1, Kind::VideoEnd, 400_000))?;
    player.feed()?;
    assert!(player.decoding().is_some());
    let clock = Message::new(1, Kind::Clock, 0);
    tv.send(&clock)?;
    player.read_replies()?;
    assert_eq!(next(&mut sender), clock);
    assert!(player.show()?);
    readable(&display.control);
    let mut pixels = Vec::new();
    assert_eq!(display.take(&mut pixels)?.unwrap().width, 160);
    assert_eq!(player.movie.as_ref().unwrap().displayed, Some(0));
    assert!(player.decoding().is_some());

    // A Pause already at the head of the socket must freeze the movie
    // before a second picture becomes visible during that same decode.
    let movie = player.movie.as_mut().unwrap();
    movie.running.as_mut().unwrap().at -= Duration::from_millis(35);
    let pause = Message::new(1, Kind::Pause, 0);
    assert!(sender.send(&pause)?);
    player.read_request()?;
    assert_eq!(next(&mut tv), pause);
    assert!(!player.show()?);
    assert_eq!(player.movie.as_ref().unwrap().displayed, Some(0));

    // A new timeline must also be able to release a worker delivering
    // delayed frames without first receiving the old drain response.
    readable(&player.decoding().unwrap());
    assert!(sender.send(&Message::new(2, Kind::Start, 800_000))?);
    player.read_request()?;
    assert!(player.decoding().is_none());
    assert!(player.movie.as_ref().unwrap().queue.is_empty());
    assert_eq!(next(&mut tv), Message::new(2, Kind::Start, 800_000));
    Ok(())
}

#[test]
fn controls_pass_the_pictures_that_wait_for_the_decoder() -> Result<()> {
    let (mut player, mut sender, mut tv, _display) = connected();
    player.request(Message::new(1, Kind::Start, 0))?;
    assert_eq!(next(&mut tv).kind, Kind::Start);
    for (pts, data) in clip().into_iter().take(2) {
        let mut picture = Message::new(1, Kind::Picture, pts);
        picture.data = data.to_vec();
        assert!(sender.send(&picture)?);
    }
    assert!(sender.send(&Message::new(1, Kind::Pause, 0))?);
    let is_measured = |player: &Player| {
        let movie = player.movie.as_ref().unwrap();
        movie.diagnostics.packet.start.is_some()
    };
    player.read_request()?;
    player.feed()?;
    assert!(player.decoding().is_some() && !is_measured(&player));
    player.read_request()?;
    player.feed()?;
    assert!(is_measured(&player));
    // The first one is still in the decoder, and the second one behind it.
    player.read_request()?;
    assert_eq!(next(&mut tv).kind, Kind::Pause);
    readable(&player.decoding().unwrap());
    player.collect()?;
    player.feed()?;
    assert!(player.decoding().is_some() && !is_measured(&player));
    assert!(player.movie.as_ref().unwrap().waiting.is_empty());
    player.stop(Cause::Stop);
    assert!(player.decoding().is_none());
    Ok(())
}

/// Three groups, each with a key picture and two pictures between every two others.
fn groups() -> Vec<Message> {
    let bytes = generate(
        "testsrc2=size=160x90:rate=25",
        &[
            "-frames:v",
            "30",
            "-bf",
            "2",
            "-x264-params",
            "aud=1:b-adapt=0:b-pyramid=none:scenecut=0:keyint=10:min-keyint=10:open-gop=0",
        ],
    );
    let starts: Vec<_> = (0..bytes.len())
        .filter(|&i| bytes[i..].starts_with(&[0, 0, 0, 1, 9]))
        .chain([bytes.len()])
        .collect();
    let order = [0, 3, 1, 2, 6, 4, 5, 9, 7, 8];
    let pictures = starts.windows(2).enumerate().map(|(i, part)| {
        let place = i / 10 * 10 + order[i % 10];
        let mut picture = Message::new(1, Kind::Picture, place as i64 * 40_000);
        picture.data = bytes[part[0]..part[1]].to_vec();
        picture
    });
    let pictures: Vec<_> = pictures.collect();
    assert_eq!(pictures.len(), 30);
    pictures
}

/// What FFmpeg gets of three groups when the clock is already at this place, and what the receiver
/// hears about the others.
fn late(place: i64) -> (Vec<i64>, i64) {
    let (mut player, mut receiver, _tv, _display) = connected();
    player.request(Message::new(1, Kind::Start, 0)).unwrap();
    let mut pictures = groups().into_iter();
    // The beginning is on time.
    for picture in pictures.by_ref().take(4) {
        player.request(picture).unwrap();
        finish_packet(&mut player);
    }
    assert_eq!(player.movie.as_ref().unwrap().hurried, 0);
    player.reply(Message::new(1, Kind::Clock, place)).unwrap();
    for picture in pictures {
        player.request(picture).unwrap();
    }
    let end = Message::new(1, Kind::VideoEnd, 1_200_000);
    player.request(end).unwrap();
    finish_packet(&mut player);
    player.grant().unwrap();
    let movie = player.movie.as_ref().unwrap();
    assert_eq!((movie.stage, movie.inside), (Stage::Finishing, 0));
    assert!(movie.hurried > 0);
    let shown: Vec<_> = movie.queue.iter().map(|frame| frame.pts / 40_000).collect();
    let mut count = 0;
    while let Some(m) = receiver.take().unwrap() {
        if m.kind == Kind::LeftOut {
            count = m.pts;
        }
    }
    (shown, count)
}

#[test]
fn a_late_movie_goes_on_at_a_key_picture_and_the_receiver_hears_what_is_missing() {
    // The clock is in the last group: nothing from before it is worth the time.
    let (shown, count) = late(21 * 40_000);
    assert_eq!(shown.last(), Some(&29));
    assert!(shown[0] >= 20 && shown.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(shown.len() as i64 + count, 30, "{shown:?}");
}

#[test]
fn the_presentation_estimate_filters_jitter_but_the_receiver_gets_the_measured_clock() {
    let mut movie = Movie::new(1, 0);
    let at = Instant::now();
    assert_eq!(movie.measure(0, false, at), 0);
    let later = |ms| at + Duration::from_millis(ms);
    assert_eq!(movie.measure(30_000, false, later(34)), 30_000);
    assert_eq!(movie.running.unwrap().position, 33_000);
    // A jump, missing reports and explicit pauses all reset the estimate.
    assert_eq!(movie.measure(110_000, false, later(62)), 110_000);
    assert_eq!(movie.running.unwrap().position, 110_000);
    movie.measure(200_000, false, later(160));
    assert_eq!(movie.running.unwrap().position, 200_000);
    movie.measure(220_000, true, later(190));
    assert!(movie.running.is_none());
    movie.measure(220_000, false, later(196));
    assert_eq!(movie.running.unwrap().position, 220_000);
}
