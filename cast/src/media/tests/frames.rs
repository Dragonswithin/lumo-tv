// SPDX-License-Identifier: GPL-2.0-or-later
//! Sound that the TV decodes itself: what the player gets of it, when, and how loud it is to be.
use super::*;
use lumo_line::cast::sound::SILENT;

pub(super) const AAC: i32 = 1;
pub(super) const PLUS: i32 = 7;
pub(super) const DOLBY: i32 = 8;

/// A frame of Dolby Digital with 448 kbit/s at 48 kHz, up to its size. It plays for 32 ms.
fn dolby(mark: u8) -> Vec<u8> {
    let mut frame = vec![0x0b, 0x77, 0, 0, 0x1e, 0x40];
    frame.resize(1792, mark);
    frame
}

/// The same for AAC with 5.1 channels at 44.1 kHz. 1,024 samples are 23.2 ms.
pub(super) fn aac() -> Vec<u8> {
    let mut frame = vec![0xff, 0xf1, 0x51, 0x80, 0x20, 0x1f, 0xfc];
    frame.resize(256, 9);
    frame
}

fn configure(t: &Trial, codec: i32, channels: i32) -> bool {
    configure_at(t, codec, channels, 48_000)
}

pub(super) fn configure_at(t: &Trial, codec: i32, channels: i32, rate: i32) -> bool {
    let mut config = audio::Config {
        id: 0,
        codec,
        #[cfg(not(chrome_72))]
        layout: if channels == 6 { 3 } else { 2 },
        // The receiver's demuxer names some format of the decoded samples.
        format: 6,
        width: 4,
        channels,
        rate,
        extra: Bytes::default(),
        encryption: 0,
    };
    unsafe { sound_config(t.audio, ptr(&mut config)) }
}

/// A running stream of this sound from the given time on.
pub(super) fn play(codec: i32, from: i64) -> Trial {
    let mut t = Trial::new();
    unsafe { stop(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    assert!(configure(&t, codec, 6));
    assert!(unsafe { start(t.backend, from) });
    assert_eq!(t.take(), Message::new(2, Kind::Start, from));
    t
}

fn send(t: &Trial, pts: i64, bytes: &[u8]) -> i32 {
    unsafe { push(t.audio, ptr(&mut Packet::new(pts, bytes))) }
}

fn frame(pts: i64, data: Vec<u8>) -> Message {
    Message {
        data,
        ..Message::new(2, Kind::Frame, pts)
    }
}

#[test]
fn a_frame_goes_out_as_it_came() {
    let mut t = play(DOLBY, 0);
    for mark in 1..5 {
        let pts = i64::from(mark) * 32_000;
        assert_eq!(send(&t, pts, &dolby(mark)), SUCCESS);
        assert_eq!(t.take(), frame(pts, dolby(mark)));
    }
    // Without a time of its own it follows the one before.
    assert_eq!(send(&t, i64::MIN, &dolby(6)), SUCCESS);
    assert_eq!(t.take(), frame(160_000, dolby(6)));
    let mut t = play(AAC, 0);
    for pts in [0, i64::MIN, i64::MIN] {
        assert_eq!(send(&t, pts, &aac()), SUCCESS);
    }
    assert_eq!([(); 3].map(|()| t.take().pts), [0, 23_219, 46_438]);
}

#[test]
fn what_is_no_frame_ends_the_stream_and_never_leaves() {
    for bytes in [&[0; 3840][..], &dolby(1)[..1791], &[0x7f, 0xfe, 0x80, 0x01]] {
        let mut t = play(PLUS, 0);
        assert_eq!(send(&t, 0, bytes), FAILED);
        assert!(t.takes_nothing());
    }
}

#[test]
fn after_a_strange_kind_of_aac_the_receiver_decodes_stereo_itself() {
    let mut t = play(PLUS, 0);
    assert_eq!(send(&t, 0, &dolby(1)[..1791]), FAILED);
    assert!(configure(&t, AAC, 2));
    // The main profile. Its number is 0, and that of the usual one is 1.
    let mut main = aac();
    main[2] &= 0x3f;
    unsafe { stop(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    assert!(unsafe { start(t.backend, 0) });
    assert_eq!(t.take().kind, Kind::Start);
    assert_eq!(send(&t, 0, &main), FAILED);
    assert!(t.takes_nothing());
    assert_eq!(configure(&t, AAC, 2), !audio::BROWSER_DECODES);
    // For more channels there is nobody else.
    assert!(configure(&t, AAC, 6));
}

#[test]
fn a_movie_begins_with_the_whole_frame_around_its_place() {
    let mut t = play(DOLBY, 3_000_000);
    for pts in [2_930_000, 2_968_000] {
        assert_eq!(send(&t, pts, &dolby(1)), SUCCESS);
        assert!(t.takes_nothing());
    }
    assert_eq!(send(&t, 2_968_001, &dolby(2)), SUCCESS);
    assert_eq!(t.take(), frame(2_968_001, dolby(2)));
}

#[test]
fn a_third_of_a_second_is_enough() {
    let mut t = play(DOLBY, 0);
    let sent: Vec<_> = (0..11).map(|i| send(&t, i * 32_000, &dolby(1))).collect();
    // The last one ends 352 ms after the start.
    assert!(sent[..10].iter().all(|status| *status == SUCCESS));
    assert_eq!(sent[10], PENDING);
    for _ in 0..11 {
        assert_eq!(t.take().kind, Kind::Frame);
    }
    t.base.send(&Message::new(2, Kind::Clock, 10_000)).unwrap();
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events, [Event::Complete(SUCCESS)]);
}

/// Send frames from this time on until one has to wait, and say where that one ends.
fn fill(t: &mut Trial, from: i64) -> i64 {
    let mut end = from;
    loop {
        let status = send(t, end, &dolby(1));
        assert_eq!(t.take().kind, Kind::Frame);
        end += 32_000;
        if status == PENDING {
            return end;
        }
    }
}

#[test]
fn sound_for_the_tv_goes_as_far_ahead_as_the_pictures_there() {
    let mut t = play(DOLBY, 0);
    let picture = |t: &mut Trial, i: i64| {
        let bytes = [0, 0, 0, 1, 101, 12];
        let status = unsafe { push(t.video, ptr(&mut Packet::new(i * 40_000, &bytes))) };
        assert_eq!(t.take().kind, Kind::Picture);
        status
    };
    assert_eq!(picture(&mut t, 0), SUCCESS);
    t.tell(2, Kind::VideoTaken, 0);
    let end = fill(&mut t, 0);
    assert_eq!(end, 352_000);
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events, []);
    // A second of pictures. The sound may follow now, and still ends before them.
    let statuses: Vec<_> = (1..=25).map(|i| picture(&mut t, i)).collect();
    assert_eq!((statuses[23], statuses[24]), (SUCCESS, PENDING));
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events, [Event::Complete(SUCCESS)]);
    let end = fill(&mut t, end);
    assert_eq!(end, 832_000);
    // No more pictures come for a while. The sound does not get ahead of them.
    t.tell(2, Kind::Clock, 300_000);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Complete(SUCCESS)]);
    assert_eq!(t.sound.data.events.len(), 1);
    // They are over, so it has nothing to wait for.
    let mut last = Packet::new(0, &[]);
    last.eos = true;
    assert_eq!(unsafe { push(t.video, ptr(&mut last)) }, SUCCESS);
    assert_eq!(t.take().kind, Kind::VideoEnd);
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events.len(), 2);
    assert_eq!(fill(&mut t, end), 1_312_000);
}

#[test]
fn the_volume_goes_ahead_of_the_frame_that_it_is_for() {
    let mut t = play(DOLBY, 0);
    let mut volumes = Vec::new();
    // 0.5 is 6.02 dB below, and 0.0005 is beyond what counts.
    for (i, level) in (0..).zip([1.0, 0.5, 0.5, 0.0005, 0.0, 1.0]) {
        assert!(unsafe { multiplier(t.audio, level) });
        assert_eq!(send(&t, i * 32_000, &dolby(1)), SUCCESS);
        let mut m = t.take();
        if m.kind == Kind::Volume {
            volumes.push((i, m.pts));
            m = t.take();
        }
        assert_eq!((m.kind, m.pts), (Kind::Frame, i * 32_000));
        assert!(t.takes_nothing());
    }
    assert_eq!(volumes, [(1, 24), (3, SILENT), (5, 0)]);
    // The base begins every stream at the full level.
    assert!(unsafe { multiplier(t.audio, 0.5) });
    assert_eq!(send(&t, 192_000, &dolby(1)), SUCCESS);
    assert_eq!((t.take().pts, t.take().kind), (24, Kind::Frame));
    unsafe { stop(t.backend) };
    assert!(unsafe { start(t.backend, 0) });
    assert_eq!((t.take().kind, t.take().kind), (Kind::Stop, Kind::Start));
    assert_eq!(send(&t, 0, &dolby(1)), SUCCESS);
    assert_eq!((t.take().pts, t.take().kind), (24, Kind::Frame));
}

#[test]
fn a_movie_goes_on_with_the_volume_that_it_got_in_a_pause() {
    let mut t = play(DOLBY, 0);
    assert_eq!(send(&t, 0, &dolby(1)), SUCCESS);
    assert_eq!(t.take().kind, Kind::Frame);
    for (level, told) in [(0.5, Some(24)), (0.5, None), (0.0, Some(SILENT))] {
        assert!(unsafe { pause(t.backend) });
        assert_eq!(t.take().kind, Kind::Pause);
        assert!(unsafe { multiplier(t.audio, level) });
        assert!(t.takes_nothing());
        assert!(unsafe { resume(t.backend) });
        if let Some(level) = told {
            assert_eq!(t.take(), Message::new(2, Kind::Volume, level));
        }
        assert_eq!(t.take(), Message::new(2, Kind::Resume, 0));
    }
    // Stereo has it in its samples.
    assert!(configure(&t, 3, 2));
    assert!(unsafe { multiplier(t.audio, 1.0) } && unsafe { pause(t.backend) });
    assert!(unsafe { resume(t.backend) });
    assert_eq!((t.take().kind, t.take().kind), (Kind::Pause, Kind::Resume));
}

#[test]
fn the_end_needs_no_silence_and_comes_after_the_last_frame() {
    let mut t = play(DOLBY, 0);
    assert_eq!(send(&t, 0, &dolby(1)), SUCCESS);
    assert_eq!(t.take().kind, Kind::Frame);
    let mut end = Packet::new(0, &[]);
    end.eos = true;
    assert_eq!(unsafe { push(t.audio, ptr(&mut end)) }, SUCCESS);
    assert_eq!(t.take(), Message::new(2, Kind::SoundEnd, 32_000));
    assert!(t.takes_nothing());
    for (clock, events) in [(31_000, 0), (32_000, 1)] {
        t.base.send(&Message::new(2, Kind::Clock, clock)).unwrap();
        tick(&mut t.tasks);
        assert_eq!(t.sound.data.events.len(), events, "{clock}");
    }
    assert_eq!(t.sound.data.events, [Event::Eos]);
}

/// Another language, or another quality of the same film.
#[test]
fn samples_and_frames_can_follow_each_other() {
    let mut t = play(DOLBY, 0);
    assert_eq!(send(&t, 0, &dolby(1)), SUCCESS);
    // The receiver decodes Vorbis itself. It first asks for that and hears no. Chrome 72 hears it for
    // its samples, too.
    assert!(!configure(&t, 5, 2));
    assert_eq!(configure(&t, 3, 2), audio::BROWSER_DECODES);
    assert!(configure(&t, 3, 2));
    assert_eq!(send(&t, 32_000, &[0; 8 * 480]), SUCCESS);
    assert!(configure(&t, AAC, 6));
    assert_eq!(send(&t, 42_000, &aac()), SUCCESS);
    let found = [(); 3].map(|()| t.take()).map(|m| (m.kind, m.pts));
    let expected = [
        (Kind::Frame, 0),
        (Kind::Sound, 32_000),
        (Kind::Frame, 42_000),
    ];
    assert_eq!(found, expected);
}

#[test]
fn an_app_hears_yes_to_what_the_tv_or_the_receiver_decodes() {
    let yes = (0..16).filter(|codec| unsafe { crate::plays_audio(&[0, *codec]) });
    let yes: Vec<_> = yes.collect();
    // AAC, MP3, plain samples twice and Vorbis, then Dolby Digital Plus and Dolby Digital.
    #[cfg(not(chrome_72))]
    assert_eq!(yes, [1, 2, 3, 4, 5, 7, 8]);
    // Without those that only the browser's own decoder has.
    #[cfg(chrome_72)]
    assert_eq!(yes, [1, 2, 3, 7, 8]);
}
