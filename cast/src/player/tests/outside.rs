// SPDX-License-Identifier: GPL-2.0-or-later
//! A movie that the TV's own decoder gets first: what goes to the base, what the receiver hears of
//! it, and how FFmpeg takes over after a refusal.
use super::*;
use lumo_line::cast::media::PICTURE;
use lumo_line::cast::seal::{KeyName, Seal};

/// A player as it runs on the TV, with both of its neighbors and the screen.
struct Running {
    receiver: Link,
    base: Link,
    display: Channel,
    child: std::thread::JoinHandle<Result<()>>,
}

fn picture(number: u32, index: usize) -> Message {
    let (pts, data) = clip()[index];
    let mut message = Message::new(number, Kind::Picture, pts);
    message.data = data.to_vec();
    message
}

fn run() -> Running {
    let (receiver, sender) = UnixStream::pair().unwrap();
    let (base, tv) = UnixStream::pair().unwrap();
    let (screen, display) = Channel::test_pair().unwrap();
    Running {
        receiver: Link::new(sender).unwrap(),
        base: Link::new(tv).unwrap(),
        display,
        child: std::thread::spawn(move || Player::new(receiver, base, screen)?.follow()),
    }
}

impl Running {
    /// The receiver sends this, and the base gets it unchanged.
    fn pass(&mut self, message: &Message) {
        assert!(self.receiver.send(message).unwrap());
        assert_eq!(&next(&mut self.base), message);
    }

    /// The base answers this, and the receiver gets it unchanged.
    fn answer(&mut self, message: &Message) {
        assert!(self.base.send(message).unwrap());
        assert_eq!(&next(&mut self.receiver), message);
    }

    /// The player may still have something for the receiver, so a write can be the first to fail.
    fn quit(self) {
        drop(self.receiver);
        let error = self.child.join().unwrap().unwrap_err();
        let kinds = [
            ErrorKind::UnexpectedEof,
            ErrorKind::ConnectionReset,
            ErrorKind::BrokenPipe,
        ];
        assert!(kinds.contains(&error.kind()), "{error}");
    }
}

#[test]
fn a_movie_passes_to_the_tvs_decoder_and_nothing_is_decoded_here() {
    let mut player = run();
    player.pass(&Message::new(1, Kind::Start, 0));
    player.pass(&Message::of_code(1, Code::H264));
    player.pass(&Message::of_shape(1, [160, 90]));
    player.pass(&picture(1, 0));
    player.answer(&Message::new(1, Kind::VideoTaken, 0));
    for index in 1..10 {
        player.pass(&picture(1, index));
    }
    player.answer(&Message::new(1, Kind::VideoReady, 0));
    player.pass(&Message::new(1, Kind::VideoEnd, 400_000));
    for (kind, pts) in [
        (Kind::Held, 0),
        (Kind::Clock, 400_000),
        (Kind::LeftOut, 3),
        (Kind::VideoDrained, 0),
    ] {
        player.answer(&Message::new(1, kind, pts));
    }
    // The page has the whole layer: no picture ever came to it.
    let screen = [player.display.control.as_fd()];
    assert_eq!(lumo_line::wait(&screen, Duration::ZERO).unwrap(), [false]);
    player.quit();
}

#[test]
fn a_refusal_before_the_first_picture_starts_again_here_without_a_gap() {
    for taken in [false, true] {
        let mut player = run();
        player.pass(&Message::new(1, Kind::Start, 0));
        for index in 0..5 {
            player.pass(&picture(1, index));
        }
        if taken {
            player.answer(&Message::new(1, Kind::VideoTaken, 0));
        }
        player.answer(&Message::new(1, Kind::VideoRefused, 0));
        // From here on this decodes, beginning with the five from before.
        assert_eq!(next(&mut player.base), Message::new(1, Kind::VideoReady, 0));
        let mut count = 6;
        for index in 5..10 {
            if index == count {
                let credit = next(&mut player.receiver);
                assert_eq!(credit.kind, Kind::VideoCredit);
                count = credit.pts as usize;
            }
            assert!(player.receiver.send(&picture(1, index)).unwrap());
        }
        let end = Message::new(1, Kind::VideoEnd, 400_000);
        assert!(player.receiver.send(&end).unwrap());
        // Sound passes the pictures.
        let mut sound = Message::new(1, Kind::Sound, 0);
        sound.data = vec![9, 0, 2, 0];
        player.pass(&sound);
        // The screen gets the first picture for the first clock.
        assert!(player.base.send(&Message::new(1, Kind::Clock, 0)).unwrap());
        let mut bytes = Vec::new();
        readable(&player.display.control);
        assert!(player.display.take(&mut bytes).unwrap().is_some());
        player.quit();
    }
}

#[test]
fn sound_and_controls_pass_the_refused_pictures() {
    let (mut player, mut sender, mut tv, _display) = connected();
    player.outside = true;
    player.request(Message::new(1, Kind::Start, 0)).unwrap();
    for index in 0..4 {
        player.request(picture(1, index)).unwrap();
    }
    for _ in 0..5 {
        next(&mut tv);
    }
    player
        .reply(Message::new(1, Kind::VideoRefused, 0))
        .unwrap();
    player.feed().unwrap();
    // FFmpeg has the first one until somebody collects it.
    assert!(player.decoding().is_some());
    assert!(sender.send(&picture(1, 4)).unwrap());
    assert!(sender.send(&Message::new(1, Kind::Pause, 0)).unwrap());
    player.read_request().unwrap();
    player.read_request().unwrap();
    assert_eq!(next(&mut tv).kind, Kind::Pause);
    let waiting = &mut player.movie.as_mut().unwrap().waiting;
    let next = std::iter::from_fn(|| waiting.next(0, 0));
    let times: Vec<_> = next.map(|picture| picture.unwrap().1).collect();
    assert_eq!(times, [120_000, 40_000, 80_000, 240_000]);
    // A seek has no use for any of them.
    player.request(Message::new(2, Kind::Start, 0)).unwrap();
    assert!(player.movie.as_mut().unwrap().waiting.is_empty());
}

#[test]
fn the_base_cannot_give_a_movie_back_that_nobody_has_anymore() {
    for kind in [Kind::VideoRefused, Kind::VideoTaken, Kind::VideoDrained] {
        let mut player = run();
        player.pass(&Message::new(1, Kind::Start, 0));
        player.pass(&picture(1, 0));
        player.answer(&Message::new(1, Kind::VideoReady, 0));
        if kind != Kind::VideoRefused {
            player.answer(&Message::new(1, kind, 0));
            player.quit();
            continue;
        }
        assert!(player.base.send(&Message::new(1, kind, 0)).unwrap());
        assert_eq!(next(&mut player.base), Message::new(1, Kind::Failed, 0));
        assert_eq!(next(&mut player.receiver), Message::new(1, Kind::Failed, 0));
        player.quit();
    }
}

#[test]
fn a_refused_movie_in_another_code_is_over() {
    for (code, taken) in [(Code::Hevc, false), (Code::Vp9, true), (Code::Vp8, false)] {
        let mut player = run();
        player.pass(&Message::new(1, Kind::Start, 0));
        player.pass(&Message::of_code(1, code));
        player.pass(&Message::of_shape(1, [1920, 1080]));
        player.pass(&picture(1, 0));
        if taken {
            player.answer(&Message::new(1, Kind::VideoTaken, 0));
        }
        let refusal = Message::new(1, Kind::VideoRefused, 0);
        assert!(player.base.send(&refusal).unwrap());
        assert_eq!(next(&mut player.base), Message::new(1, Kind::Failed, 0));
        assert_eq!(next(&mut player.receiver), Message::new(1, Kind::Failed, 0));
        // What was on its way goes nowhere, and the next movie can be of any code.
        assert!(player.receiver.send(&picture(1, 1)).unwrap());
        player.pass(&Message::new(2, Kind::Start, 0));
        player.pass(&Message::of_code(2, Code::H264));
        player.pass(&picture(2, 0));
        player.quit();
    }
}

#[test]
fn a_protected_movie_stays_with_the_tvs_decoder_or_ends() {
    let name = KeyName::new(&[8; 16]).unwrap();
    let sealed = || {
        let mut picture = picture(1, 1).sealed();
        let seal = Seal::new(name.as_bytes(), &[1; 16], vec![], picture.data.len());
        picture.data.extend(seal.unwrap().to_bytes());
        picture
    };
    let mut player = run();
    player.pass(&Message::new(1, Kind::Start, 0));
    player.pass(&Message::of_code(1, Code::H264).sealed());
    // Its beginning can still be clear.
    player.pass(&picture(1, 0));
    player.answer(&Message::new(1, Kind::VideoTaken, 0));
    player.pass(&sealed());
    // The receiver asks for more time, and the movie goes on.
    player.answer(&Message::of_key(1, name));
    player.answer(&Message::new(1, Kind::VideoReady, 0));
    player.quit();

    let (mut player, mut sender, mut tv, _display) = connected();
    player.outside = true;
    player.request(Message::new(1, Kind::Start, 0)).unwrap();
    player
        .request(Message::of_code(1, Code::H264).sealed())
        .unwrap();
    player.request(picture(1, 0)).unwrap();
    // FFmpeg could do nothing with the pictures behind this one, so nobody keeps a copy.
    assert_eq!(player.movie.as_ref().unwrap().route, Route::Outside);
    player
        .reply(Message::new(1, Kind::VideoRefused, 0))
        .unwrap();
    assert!(player.movie.is_none());
    assert_eq!(next(&mut sender), Message::new(1, Kind::Failed, 0));
    for kind in [Kind::Start, Kind::VideoShape, Kind::Picture, Kind::Failed] {
        assert_eq!(next(&mut tv).kind, kind);
    }
    // One that comes without a word, and one here that has only FFmpeg.
    for (is_said, outside) in [(false, false), (true, false)] {
        let (mut player, mut sender, _tv, _display) = connected();
        player.outside = outside;
        player.request(Message::new(1, Kind::Start, 0)).unwrap();
        if is_said {
            let code = Message::of_code(1, Code::H264).sealed();
            player.request(code).unwrap();
        } else {
            player.request(sealed()).unwrap();
        }
        assert!(player.movie.is_none());
        assert_eq!(next(&mut sender), Message::new(1, Kind::Failed, 0));
    }
    // Only the base knows about the time of a key.
    let (mut player, _sender, _tv, _display) = connected();
    assert!(player.request(Message::of_key(1, name)).is_err());
}

#[test]
fn only_h264_leaves_copies_here() {
    for code in [Code::H264, Code::Hevc, Code::Vp9, Code::Vp8] {
        let (mut player, _sender, _tv, _display) = connected();
        player.outside = true;
        player.request(Message::new(1, Kind::Start, 0)).unwrap();
        player.request(Message::of_code(1, code)).unwrap();
        player.request(picture(1, 0)).unwrap();
        let route = &player.movie.as_ref().unwrap().route;
        assert_eq!(*route == Route::Outside, code != Code::H264);
    }
    // Without the TV's decoder there is none for this movie.
    let (mut player, mut sender, _tv, _display) = connected();
    player.request(Message::new(1, Kind::Start, 0)).unwrap();
    player.request(Message::of_code(1, Code::Hevc)).unwrap();
    assert!(player.movie.is_none());
    assert_eq!(next(&mut sender), Message::new(1, Kind::Failed, 0));
}

#[test]
fn a_full_queue_in_the_base_leaves_the_rest_with_the_receiver() {
    let (mut player, mut sender, mut tv, _display) = connected();
    player.outside = true;
    player.request(Message::new(1, Kind::Start, 0)).unwrap();
    let mut large = Message::new(1, Kind::Picture, 0);
    large.data = vec![1; PICTURE];
    player
        .request(Message {
            data: large.data.clone(),
            ..Message::new(1, Kind::Picture, 0)
        })
        .unwrap();
    assert!(player.base.has_pending() && !player.can_read());
    assert!(sender.send(&Message::new(1, Kind::Pause, 0)).unwrap());
    player.read_request().unwrap();
    assert!(!player.movie.as_ref().unwrap().paused);
    assert_eq!(next(&mut tv), Message::new(1, Kind::Start, 0));
    while player.base.has_pending() {
        assert!(tv.take().unwrap().is_none());
        player.base.flush().unwrap();
    }
    assert_eq!(next(&mut tv), large);
    player.read_request().unwrap();
    assert!(player.movie.as_ref().unwrap().paused);
}
