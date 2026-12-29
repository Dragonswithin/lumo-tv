// SPDX-License-Identifier: GPL-2.0-or-later
// Included in the host copy only. Exercise the actual handoff between
// the remote key, the visit's permission and the TV presentation gate.
#[test]
fn player_gate_after_release_and_on_a_new_play() {
    use super::super::{Event, Player};
    use crate::{graphics::Status, keys::Key, tv::Tv, view::WebView};
    use std::sync::mpsc::{channel, sync_channel};

    let mut player = Player::new(channel().0);
    let visit = player.queue(9, None).unwrap().unwrap();
    let mut reader = Reader::new(APP, visit.media.clone());
    let mut page = b"LWE1".as_slice().chain(io::repeat(0));
    let Message::Picture(frame) = reader.read(&mut page, None, || {}).unwrap() else {
        panic!()
    };
    let mut t = Test { reader, frame };
    let mut tv = Tv::notice_fixture(9, APP);
    let (jobs, requests) = channel();
    let send = |tv: &mut Tv, message| {
        let (reply, ack) = sync_channel(1);
        Event::FromView(9, message, reply).apply(tv, Instant::now());
        ack.try_recv().unwrap();
    };
    let press = |player: &mut Player, tv: &mut Tv, key| {
        tv.press(key, Instant::now());
        tv.release();
        player.follow(tv);
        let byte = if key == Key::Back { b'B' } else { b'O' };
        assert_eq!(visit.next(Duration::ZERO), Ok(Input::Key(byte)));
    };
    let current = |tv: &Tv| {
        let Some(WebView::Ready(frame)) = tv.hub_frame().unwrap().web else {
            panic!()
        };
        (frame.serial(), tv.web_allows_frame(&frame))
    };
    let start = |player: &mut Player, tv: &mut Tv, t: &mut Test| {
        assert_eq!(t.reader.stage(&mut t.frame, || {}).unwrap(), SYNC_START);
        assert!(!player.progress(tv, &jobs).unwrap().1);
        let Job::Web(job) = requests.try_recv().unwrap() else {
            panic!()
        };
        if SYNC_START {
            job.mark_primed(Instant::now()).unwrap();
            assert!(player.progress(tv, &jobs).unwrap().1);
        } else {
            send(tv, Message::Picture(t.frame.clone()));
        }
        assert!(!job.playable(Instant::now()));
        job
    };

    let ready = Status {
        visit: Some(9),
        phase: Some("ready"),
        ..Status::default()
    };
    tv.web_graphics(ready);
    assert!(!t.reader.stage(&mut t.frame, || {}).unwrap());
    send(&mut tv, Message::Picture(t.frame.clone()));
    tv.presented(&crate::screen::scene(&tv, false));
    press(&mut player, &mut tv, Key::Ok);
    for side in [A, V] {
        t.send(ctrl(side, 0, 1));
        t.send(ctrl(side, 0, 2));
    }
    t.send(audio(0, 0));
    t.send(video(0, 0));
    let old = start(&mut player, &mut tv, &mut t);
    assert_eq!(current(&tv), (2, true));

    // Already read before Back, delivered after it. An impatient OK
    // must not release either picture during the return to Details.
    t.send(video(0, 41666));
    assert!(!t.reader.stage(&mut t.frame, || {}).unwrap());
    send(&mut tv, Message::BackInside(true));
    press(&mut player, &mut tv, Key::Back);
    assert!(old.interrupted());
    assert_eq!(current(&tv), (2, false));
    send(&mut tv, Message::Picture(t.frame.clone()));
    press(&mut player, &mut tv, Key::Ok);
    assert_eq!(current(&tv), (3, false));

    // The missing paint must leave a real gap in both clock modes.
    t.send(b"LWO1\0\0\0\0".to_vec());
    assert!(t.reader.stage(&mut t.frame, || {}).unwrap());
    t.send(b"LWX1".to_vec());
    assert!(!t.reader.stage(&mut t.frame, || {}).unwrap());
    send(&mut tv, Message::Picture(t.frame.clone()));
    assert_eq!(current(&tv), (5, true));
    for side in [V, A] {
        t.send(ctrl(side, 0, 6));
    }
    assert!(!player.progress(&mut tv, &jobs).unwrap().1);
    assert!(visit.media.cancelling_start());
    tv.presented(&crate::screen::scene(&tv, false));
    assert!(!player.progress(&mut tv, &jobs).unwrap().1);
    assert!(!visit.media.cancelling_start());

    press(&mut player, &mut tv, Key::Ok);
    second_movie(&mut t, 8).unwrap();
    let fresh = start(&mut player, &mut tv, &mut t);
    assert_eq!(current(&tv), (6, true));
    for ticket in [8, 9] {
        tv.web_graphics(Status {
            visit: Some(ticket),
            video: 1,
            video_serial: 6,
            ..ready
        });
        assert!(!player.progress(&mut tv, &jobs).unwrap().1);
        assert_eq!(fresh.playable(Instant::now()), ticket == 9);
    }

    // Once visible, Back may merely dismiss the player's controls.
    send(&mut tv, Message::BackInside(true));
    press(&mut player, &mut tv, Key::Back);
    assert_eq!(current(&tv), (6, true));
    assert!(fresh.playable(Instant::now()));

    // The old worker is still alive while its replacement is opening.
    tv.press(Key::Exit, Instant::now());
    player.follow(&mut tv);
    assert!(fresh.interrupted());
    let mut next = Tv::notice_fixture(10, APP);
    player.follow(&mut next);
    send(&mut next, Message::Picture(t.frame));
    assert_eq!(next.hub_frame().unwrap().web, Some(WebView::Opening));
}
